//! Fuentes de Google Fonts (como la extensión "Google Fonts" de Raycast).
//!
//! `gf ` (o `fuentes `, `fonts `) abre una cuadrícula de fuentes, como la de
//! Raycast: 5 fichas grandes por fila, cada una con el nombre de la familia
//! escrito con esa misma fuente,
//! con "Fijadas" y "Usadas recientemente" arriba, una sección por categoría y
//! un filtro de categorías. Enter copia el `<link>` para usarla en una página
//! web; Ctrl+K: el `@import`, la regla `font-family`, el nombre, la dirección
//! del CSS, bajar los .ttf a Descargas, abrirla en Google Fonts o fijarla.
//!
//! - El catálogo (unas 1.900 familias) se baja de `fonts.google.com/metadata/fonts`
//!   (~2,7 MB, sin clave de API) una vez y se guarda resumido (~250 KB) en
//!   `%LOCALAPPDATA%\vermar\google-fonts.json`; se renueva cada 7 días.
//!   Buscar es local: no se consulta internet en cada tecla.
//! - La vista previa de cada ficha se pide solo cuando su fila se ve: la API
//!   de Google da una fuente recortada con solo las letras del nombre (~5 KB); sus
//!   contornos se pasan a un SVG que queda en `%LOCALAPPDATA%\vermar\google-fonts\`.
//!
//! La cuadrícula la dibuja el launcher; este crate le da los datos con
//! [`FontsControl`]. El proveedor solo aporta el comando "Buscar fuentes".

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use vermar_core::{Action, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, i18n, score, t};

pub const PREFIX: &str = "gf";
/// Otras formas de entrar al modo: `fuentes ` y `fonts `.
pub const LONG_PREFIXES: [&str; 2] = ["fuentes", "fonts"];
/// Clave de uso: `gfonts:<familia>` (para "Usadas recientemente").
pub const USAGE_PREFIX: &str = "gfonts:";

const METADATA: &str = "https://fonts.google.com/metadata/fonts";
const CSS_API: &str = "https://fonts.googleapis.com/css2";
const SITE: &str = "https://fonts.google.com";
const RENEW_AFTER: Duration = Duration::from_secs(7 * 24 * 3600);
const TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOADERS: usize = 4;
/// Versión de las vistas previas en la caché (cambia si cambia el dibujo).
const PREVIEW_VERSION: &str = "name";
/// Color de la vista previa con tema oscuro y con tema claro.
const FILL_DARK_THEME: &str = "#ececf1";
const FILL_LIGHT_THEME: &str = "#1d1d22";

const OPEN_MODE: u32 = 0;

/// Un estilo de la familia: peso (100–900) y si es itálica.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Style {
    // El orden de los campos importa: se ordena primero las normales.
    pub italic: bool,
    pub weight: u16,
}

impl Style {
    pub const REGULAR: Style = Style {
        italic: false,
        weight: 400,
    };

    /// `"400"` → Regular, `"700i"` → Bold itálica.
    pub fn parse(key: &str) -> Option<Self> {
        let (num, italic) = match key.strip_suffix('i') {
            Some(n) => (n, true),
            None => (key, false),
        };
        let weight: u16 = num.parse().ok()?;
        (1..=1000).contains(&weight).then_some(Self { italic, weight })
    }

    /// La clave tal como la usa Google (`"400"`, `"700i"`).
    pub fn key(&self) -> String {
        format!("{}{}", self.weight, if self.italic { "i" } else { "" })
    }

    /// Nombre del peso en inglés, como en los archivos de las fuentes.
    pub fn weight_name(&self) -> &'static str {
        match self.weight {
            0..=149 => "Thin",
            150..=249 => "ExtraLight",
            250..=349 => "Light",
            350..=449 => "Regular",
            450..=549 => "Medium",
            550..=649 => "SemiBold",
            650..=749 => "Bold",
            750..=849 => "ExtraBold",
            _ => "Black",
        }
    }

    /// Para nombres de archivo: `Regular`, `Italic`, `BoldItalic`.
    pub fn file_suffix(&self) -> String {
        match (self.weight_name(), self.italic) {
            ("Regular", true) => "Italic".into(),
            (name, true) => format!("{name}Italic"),
            (name, false) => name.into(),
        }
    }
}

/// Un eje de una fuente variable (`wght` 100..900, `wdth`…).
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub tag: String,
    pub min: f32,
    pub max: f32,
}

/// Una familia del catálogo.
#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    pub family: String,
    /// Como la da Google: "Sans Serif", "Serif", "Display", "Handwriting", "Monospace".
    pub category: String,
    /// Estilos, primero las normales y de más fino a más grueso.
    pub styles: Vec<Style>,
    pub axes: Vec<Axis>,
    /// Puesto en popularidad (1 = la más usada).
    pub popularity: u32,
    pub designers: Vec<String>,
}

fn category_label_es(category: &str) -> &str {
    match category {
        "Sans Serif" => "Sans serif",
        "Handwriting" => "Manuscritas",
        "Monospace" => "Monoespaciadas",
        other => other,
    }
}

/// Nombre localizado de una categoría de Google Fonts.
pub fn category_label(category: &str) -> &str {
    if i18n::is_en() {
        category
    } else {
        category_label_es(category)
    }
}

/// Orden de las secciones (las que no estén aquí van al final).
const CATEGORY_ORDER: [&str; 5] = ["Sans Serif", "Serif", "Display", "Handwriting", "Monospace"];

/// `100.0` → `"100"`, `62.5` → `"62.5"`.
fn num(n: f32) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

impl Font {
    pub fn has_italic(&self) -> bool {
        self.styles.iter().any(|s| s.italic)
    }

    fn wght(&self) -> Option<&Axis> {
        self.axes.iter().find(|a| a.tag == "wght" && a.max > a.min)
    }

    /// El valor de `family=` de la API css2 con todos los estilos, igual que
    /// el código para insertar que da Google Fonts:
    /// `Roboto:ital,wght@0,100..900;1,100..900`, `Lato:ital,wght@0,400;1,700`,
    /// `Lobster`.
    pub fn css_family(&self) -> String {
        let name = self.family.replace(' ', "+");
        let italic = self.has_italic();
        if let Some(axis) = self.wght() {
            let range = format!("{}..{}", num(axis.min), num(axis.max));
            return if italic {
                format!("{name}:ital,wght@0,{range};1,{range}")
            } else {
                format!("{name}:wght@{range}")
            };
        }
        if self.styles.is_empty() || self.styles == [Style::REGULAR] {
            return name;
        }
        let list: Vec<String> = if italic {
            self.styles
                .iter()
                .map(|s| format!("{},{}", s.italic as u8, s.weight))
                .collect()
        } else {
            self.styles.iter().map(|s| s.weight.to_string()).collect()
        };
        let axes = if italic { "ital,wght" } else { "wght" };
        format!("{name}:{axes}@{}", list.join(";"))
    }

    /// La dirección del CSS con todos los estilos.
    pub fn css_url(&self) -> String {
        format!("{CSS_API}?family={}&display=swap", self.css_family())
    }

    /// Lo que va en el `<head>` de la página.
    pub fn link_html(&self) -> String {
        format!(
            "<link rel=\"preconnect\" href=\"https://fonts.googleapis.com\">\n\
             <link rel=\"preconnect\" href=\"https://fonts.gstatic.com\" crossorigin>\n\
             <link href=\"{}\" rel=\"stylesheet\">",
            self.css_url()
        )
    }

    /// La otra forma: un `@import` dentro de `<style>`.
    pub fn import_html(&self) -> String {
        format!("<style>\n@import url('{}');\n</style>", self.css_url())
    }

    /// La familia genérica de respaldo para CSS.
    pub fn generic(&self) -> &'static str {
        match self.category.as_str() {
            "Serif" => "serif",
            "Monospace" => "monospace",
            "Handwriting" => "cursive",
            _ => "sans-serif",
        }
    }

    /// `font-family: "Roboto", sans-serif;`
    pub fn font_family_css(&self) -> String {
        format!("font-family: \"{}\", {};", self.family, self.generic())
    }

    pub fn specimen_url(&self) -> String {
        format!("{SITE}/specimen/{}", self.family.replace(' ', "+"))
    }

    /// El estilo de la vista previa: el Regular, o el más parecido.
    fn preview_style(&self) -> Style {
        self.styles
            .iter()
            .copied()
            .min_by_key(|s| (s.italic, s.weight.abs_diff(400)))
            .unwrap_or(Style::REGULAR)
    }

    /// La fuente recortada con solo las letras de su nombre (la vista previa).
    fn preview_url(&self) -> String {
        let name = self.family.replace(' ', "+");
        let s = self.preview_style();
        let spec = match (s.italic, s.weight) {
            (false, 400) => String::new(),
            (false, w) => format!(":wght@{w}"),
            (true, w) => format!(":ital,wght@1,{w}"),
        };
        format!("{CSS_API}?family={name}{spec}&text={}", url_encode(&self.family))
    }

    /// Texto que se ve en la barra de abajo: "Roboto · Sans serif · 18 estilos".
    pub fn summary(&self) -> String {
        let n = self.styles.len().max(1);
        let styles = if self.wght().is_some() {
            t("variable", "variable").to_string()
        } else if n == 1 {
            t("1 estilo", "1 style").to_string()
        } else {
            format!("{n} {}", t("estilos", "styles"))
        };
        format!("{} · {}", category_label(&self.category), styles)
    }
}

/// Codifica `text` para ponerlo en una dirección (`Open Sans` → `Open%20Sans`).
fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Lee el catálogo tal como lo da `fonts.google.com/metadata/fonts`. Puede
/// venir con el `)]}'` que Google pone adelante para que no se ejecute como JS.
pub fn parse_metadata(text: &str) -> Option<Vec<Font>> {
    let text = text.trim_start();
    let text = text.strip_prefix(")]}'").unwrap_or(text);
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let list = json.get("familyMetadataList")?.as_array()?;
    let fonts: Vec<Font> = list
        .iter()
        .filter_map(|f| {
            let mut styles: Vec<Style> = f
                .get("fonts")?
                .as_object()?
                .keys()
                .filter_map(|k| Style::parse(k))
                .collect();
            styles.sort();
            let axes = f
                .get("axes")
                .and_then(|a| a.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            Some(Axis {
                                tag: x.get("tag")?.as_str()?.to_string(),
                                min: x.get("min")?.as_f64()? as f32,
                                max: x.get("max")?.as_f64()? as f32,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(Font {
                family: f.get("family")?.as_str()?.to_string(),
                category: f
                    .get("category")
                    .and_then(|c| c.as_str())
                    .unwrap_or("Sans Serif")
                    .to_string(),
                styles,
                axes,
                popularity: f
                    .get("popularity")
                    .and_then(|p| p.as_u64())
                    .unwrap_or(u32::MAX as u64)
                    .min(u32::MAX as u64) as u32,
                designers: strings(f.get("designers")),
            })
        })
        .collect();
    (!fonts.is_empty()).then_some(fonts)
}

fn strings(v: Option<&serde_json::Value>) -> Vec<String> {
    v.and_then(|d| d.as_array())
        .map(|d| d.iter().filter_map(|s| s.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

/// El catálogo resumido que se guarda en la caché (solo lo que se usa).
pub fn to_cache(fonts: &[Font]) -> String {
    let list: Vec<serde_json::Value> = fonts
        .iter()
        .map(|f| {
            serde_json::json!({
                "f": f.family,
                "c": f.category,
                "s": f.styles.iter().map(Style::key).collect::<Vec<_>>(),
                "a": f.axes.iter().map(|a| serde_json::json!([a.tag, a.min, a.max])).collect::<Vec<_>>(),
                "p": f.popularity,
                "d": f.designers,
            })
        })
        .collect();
    serde_json::Value::Array(list).to_string()
}

/// Lee el catálogo resumido de la caché.
pub fn parse_cache(text: &str) -> Option<Vec<Font>> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let fonts: Vec<Font> = json
        .as_array()?
        .iter()
        .filter_map(|f| {
            let mut styles: Vec<Style> = strings(f.get("s"))
                .iter()
                .filter_map(|k| Style::parse(k))
                .collect();
            styles.sort();
            let axes = f
                .get("a")
                .and_then(|a| a.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            Some(Axis {
                                tag: x.get(0)?.as_str()?.to_string(),
                                min: x.get(1)?.as_f64()? as f32,
                                max: x.get(2)?.as_f64()? as f32,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(Font {
                family: f.get("f")?.as_str()?.to_string(),
                category: f.get("c")?.as_str()?.to_string(),
                styles,
                axes,
                popularity: f.get("p")?.as_u64()?.min(u32::MAX as u64) as u32,
                designers: strings(f.get("d")),
            })
        })
        .collect();
    (!fonts.is_empty()).then_some(fonts)
}

/// Nombre de archivo para una familia: `Open Sans` → `open-sans`.
pub fn slug(family: &str) -> String {
    let mut out = String::with_capacity(family.len());
    for c in family.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Las direcciones `url(...)` de un CSS de Google Fonts, cada una con su estilo.
fn css_sources(css: &str) -> Vec<(Style, String)> {
    let mut out = Vec::new();
    for block in css.split("@font-face").skip(1) {
        let value = |prop: &str| -> Option<&str> {
            let start = block.find(prop)? + prop.len();
            let rest = block[start..].trim_start().strip_prefix(':')?;
            Some(rest[..rest.find(';')?].trim())
        };
        let italic = value("font-style").is_some_and(|s| s == "italic");
        let weight = value("font-weight")
            .and_then(|w| w.split_whitespace().next()?.parse().ok())
            .unwrap_or(400);
        let Some(src) = value("src") else { continue };
        let Some(url) = src
            .find("url(")
            .map(|i| &src[i + 4..])
            .and_then(|s| s.find(')').map(|j| s[..j].trim_matches(['\'', '"'])))
        else {
            continue;
        };
        out.push((Style { italic, weight }, url.to_string()));
    }
    out
}

/// Pasa los contornos de una fuente (TTF/OTF) a trazos SVG.
struct SvgPath {
    d: String,
    dx: f32,
}

impl SvgPath {
    fn pt(&mut self, x: f32, y: f32) {
        // En la fuente la "y" crece hacia arriba; en SVG, hacia abajo.
        let _ = write!(self.d, "{} {} ", num_short(x + self.dx), num_short(-y));
    }
}

fn num_short(n: f32) -> String {
    let r = (n * 10.0).round() / 10.0;
    num(r)
}

impl ttf_parser::OutlineBuilder for SvgPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.d.push('M');
        self.pt(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.d.push('L');
        self.pt(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.d.push('Q');
        self.pt(x1, y1);
        self.pt(x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.d.push('C');
        self.pt(x1, y1);
        self.pt(x2, y2);
        self.pt(x, y);
    }
    fn close(&mut self) {
        self.d.push('Z');
    }
}

/// El SVG de `text` escrito con la fuente `data`, con un `{FILL}` en lugar
/// del color. `None` si la fuente no tiene esas letras.
pub fn preview_svg(data: &[u8], text: &str) -> Option<String> {
    let face = ttf_parser::Face::parse(data, 0).ok()?;
    let mut path = SvgPath {
        d: String::new(),
        dx: 0.0,
    };
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut drawn = 0;
    for ch in text.chars() {
        let Some(gid) = face.glyph_index(ch) else {
            continue;
        };
        if let Some(r) = face.outline_glyph(gid, &mut path) {
            x0 = x0.min(path.dx + r.x_min as f32);
            x1 = x1.max(path.dx + r.x_max as f32);
            y0 = y0.min(-(r.y_max as f32));
            y1 = y1.max(-(r.y_min as f32));
            drawn += 1;
        }
        path.dx += face.glyph_hor_advance(gid).unwrap_or(0) as f32;
    }
    if drawn == 0 || x1 <= x0 || y1 <= y0 {
        return None;
    }
    // Un poco de aire alrededor, y nunca más bajo que 3/4 de "eme": así los
    // nombres cortos o sin letras altas no se ven gigantes.
    let em = face.units_per_em() as f32;
    let pad = (x1 - x0).max(y1 - y0) * 0.04;
    let mut h = (y1 - y0) + 2.0 * pad;
    let w = (x1 - x0) + 2.0 * pad;
    let min_h = em * 0.75;
    let mut top = y0 - pad;
    if h < min_h {
        top -= (min_h - h) / 2.0;
        h = min_h;
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"{} {} {w} {h}\">\
         <path fill=\"{{FILL}}\" d=\"{}\"/></svg>",
        num_short(x0 - pad),
        num_short(top),
        path.d.trim_end(),
        w = num_short(w),
        h = num_short(h),
    ))
}

/// Qué muestra la cuadrícula (el filtro de arriba a la derecha).
#[derive(Debug, Clone, PartialEq)]
pub enum FontFilter {
    All,
    Pinned,
    Recent,
    Category(String),
}

/// Una ficha de la cuadrícula.
#[derive(Debug, Clone, PartialEq)]
pub struct FontCell {
    pub family: String,
    /// La vista previa con el color del tema (si ya está, o cuando llegue).
    /// `None` si la fuente no tiene vista previa (no tiene letras latinas).
    pub path: Option<PathBuf>,
}

/// Una sección de la cuadrícula: título y fichas.
#[derive(Debug, Clone, PartialEq)]
pub struct FontSection {
    pub title: String,
    pub cells: Vec<FontCell>,
}

/// Estado del catálogo, para que el launcher sepa qué mostrar.
#[derive(Debug, Clone, PartialEq)]
pub enum Catalog {
    Missing,
    Loading,
    Ready,
    Failed(String),
}

/// Lo que se puede hacer con una fuente (las acciones de Ctrl+K, en orden).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontAction {
    CopyLink,
    CopyImport,
    CopyFamilyCss,
    CopyName,
    CopyCssUrl,
    Download,
    OpenSpecimen,
    TogglePin,
}

/// Qué pasó tras una acción, para que el launcher lo muestre.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    /// Se copió algo al portapapeles: cerrar el launcher.
    Copied,
    /// Abrir esta dirección.
    Open(String),
    /// Un aviso abajo (el launcher sigue abierto).
    Message(String),
}

enum Job {
    Catalog,
    Preview(String),
    Download(Font),
}

/// Lo compartido entre el proveedor, el control y los hilos de descarga.
struct Inner {
    fonts: Mutex<Vec<Font>>,
    catalog: Mutex<Catalog>,
    /// Vistas previas pedidas (para no pedirlas dos veces).
    requested: Mutex<HashSet<String>>,
    /// Familias fijadas, en el orden en que se fijaron.
    pinned: Mutex<Vec<String>>,
    pinned_loaded: AtomicBool,
    workers_started: AtomicBool,
    /// Receptor compartido para arrancar los hilos de descarga solo al usarse.
    jobs_rx: Mutex<Option<Arc<Mutex<Receiver<Job>>>>>,
    /// Llegó algo nuevo (catálogo o una vista previa): el launcher redibuja.
    changed: AtomicBool,
    /// Aviso para la barra de abajo (p. ej. al terminar una descarga).
    notice: Mutex<Option<Result<String, String>>>,
    dark: AtomicBool,
    jobs: Mutex<Sender<Job>>,
    dir: Option<PathBuf>,
    catalog_file: Option<PathBuf>,
    pinned_file: Option<PathBuf>,
}

impl Inner {
    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ensure_workers(self: &Arc<Self>) {
        if self.workers_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(rx) = Self::lock(&self.jobs_rx).take() else {
            return;
        };
        for i in 0..DOWNLOADERS {
            let (rx, inner) = (rx.clone(), self.clone());
            let _ = std::thread::Builder::new()
                .name(format!("gfonts-{i}"))
                .spawn(move || work(rx, inner));
        }
    }

    fn ensure_pinned(&self) {
        if self.pinned_loaded.load(Ordering::Acquire)
            || self.pinned_loaded.swap(true, Ordering::AcqRel)
        {
            return;
        }
        if let Some(file) = &self.pinned_file
            && let Ok(text) = std::fs::read_to_string(file)
        {
            let loaded: Vec<String> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect();
            let mut pinned = Self::lock(&self.pinned);
            if pinned.is_empty() {
                *pinned = loaded;
            }
        }
    }

    fn send(self: &Arc<Self>, job: Job) {
        self.ensure_workers();
        let _ = Self::lock(&self.jobs).send(job);
    }

    fn preview_path(&self, family: &str, dark: bool) -> Option<PathBuf> {
        let theme = if dark { "dark" } else { "light" };
        Some(
            self.dir
                .as_ref()?
                .join(format!("{}.{PREVIEW_VERSION}.{theme}.svg", slug(family))),
        )
    }

    /// Marca de "esta fuente no tiene vista previa" (no se vuelve a pedir).
    fn none_path(&self, family: &str) -> Option<PathBuf> {
        Some(
            self.dir
                .as_ref()?
                .join(format!("{}.{PREVIEW_VERSION}.none", slug(family))),
        )
    }

    fn find(&self, family: &str) -> Option<Font> {
        Self::lock(&self.fonts)
            .iter()
            .find(|f| f.family == family)
            .cloned()
    }

    fn cell(&self, font: &Font, dark: bool) -> FontCell {
        let none = self.none_path(&font.family).is_some_and(|p| p.exists());
        FontCell {
            family: font.family.clone(),
            path: if none {
                None
            } else {
                self.preview_path(&font.family, dark)
            },
        }
    }

    fn save_pinned(&self, pinned: &[String]) {
        if let Some(file) = &self.pinned_file {
            let text: String = pinned.iter().map(|f| format!("{f}\n")).collect();
            save(file, text.as_bytes());
        }
    }
}

/// Para el launcher: los datos de la cuadrícula y las acciones.
#[derive(Clone)]
pub struct FontsControl {
    inner: Arc<Inner>,
}

impl FontsControl {
    /// ¿Llegó algo desde la última vez que se preguntó?
    pub fn take_changed(&self) -> bool {
        self.inner.changed.swap(false, Ordering::SeqCst)
    }

    /// El aviso pendiente (p. ej. "Roboto quedó en Descargas"), si hay.
    pub fn take_notice(&self) -> Option<Result<String, String>> {
        Inner::lock(&self.inner.notice).take()
    }

    /// Con tema oscuro las vistas previas van en claro, y al revés.
    pub fn set_dark(&self, dark: bool) {
        self.inner.dark.store(dark, Ordering::SeqCst);
    }

    /// Limpia un fallo guardado del catálogo para reintentar (y no dejar
    /// mensajes en el idioma anterior al cambiar de idioma en vivo).
    pub fn clear_failed(&self) {
        let mut state = Inner::lock(&self.inner.catalog);
        if matches!(*state, Catalog::Failed(_)) {
            *state = Catalog::Missing;
        }
    }

    /// Carga el catálogo de la caché la primera vez, y lo pide a internet si
    /// no hay o tiene más de 7 días. Devuelve en qué estado quedó.
    pub fn ensure_catalog(&self) -> Catalog {
        let inner = &self.inner;
        inner.ensure_pinned();
        let mut state = Inner::lock(&inner.catalog);
        if let Catalog::Failed(_) = *state {
            // Reintentar cuando se vuelve a entrar.
            *state = Catalog::Missing;
        }
        if *state == Catalog::Missing {
            let file = inner.catalog_file.as_deref();
            let cached = file
                .and_then(|f| std::fs::read_to_string(f).ok())
                .and_then(|t| parse_cache(&t));
            let old = file
                .and_then(|f| std::fs::metadata(f).ok())
                .and_then(|m| m.modified().ok())
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .is_none_or(|age| age > RENEW_AFTER);
            match cached {
                Some(fonts) => {
                    *Inner::lock(&inner.fonts) = fonts;
                    *state = Catalog::Ready;
                    if old {
                        inner.send(Job::Catalog); // renovar sin esperar
                    }
                }
                None => {
                    *state = Catalog::Loading;
                    inner.send(Job::Catalog);
                }
            }
        }
        state.clone()
    }

    /// Las categorías con cuántas familias tiene cada una, en el orden de
    /// las secciones: (nombre de Google, cantidad).
    pub fn categories(&self) -> Vec<(String, usize)> {
        count_categories(&Inner::lock(&self.inner.fonts))
    }

    /// Las secciones de la cuadrícula para `text` (lo escrito después de
    /// `gf `), el filtro elegido y las familias usadas hace poco.
    pub fn sections(&self, text: &str, filter: &FontFilter, recent: &[String]) -> Vec<FontSection> {
        let inner = &self.inner;
        inner.ensure_pinned();
        let dark = inner.dark.load(Ordering::SeqCst);
        let fonts = Inner::lock(&inner.fonts);
        let pinned = Inner::lock(&inner.pinned).clone();
        let by_name = |name: &String| fonts.iter().find(|f| &f.family == name);
        let text = text.trim();

        // Coincide con lo escrito (nombre, diseñador o categoría).
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(text);
        let mut score_of = |f: &Font| -> Option<u32> {
            if text.is_empty() {
                return Some(0);
            }
            let name = fuzzy.score(&f.family).map(|s| s * 2);
            let designer = fuzzy.best_score(f.designers.iter().map(String::as_str));
            let category = fuzzy.best_score([f.category.as_str(), category_label_es(&f.category)]);
            name.max(designer).max(category)
        };
        let section = |title: &str, list: Vec<&Font>| FontSection {
            title: title.to_string(),
            cells: list.into_iter().map(|f| inner.cell(f, dark)).collect(),
        };
        let mut out = Vec::new();
        match filter {
            FontFilter::Pinned => {
                let list = pinned
                    .iter()
                    .filter_map(by_name)
                    .filter(|f| score_of(f).is_some())
                    .collect();
                out.push(section(t("Fijadas", "Pinned"), list));
            }
            FontFilter::Recent => {
                let list = recent
                    .iter()
                    .filter_map(by_name)
                    .filter(|f| score_of(f).is_some())
                    .collect();
                out.push(section(t("Usadas recientemente", "Recently Used"), list));
            }
            FontFilter::Category(cat) => {
                let mut list: Vec<(u32, &Font)> = fonts
                    .iter()
                    .filter(|f| &f.category == cat)
                    .filter_map(|f| score_of(f).map(|s| (s, f)))
                    .collect();
                sort_found(&mut list);
                out.push(section(
                    category_label(cat),
                    list.into_iter().map(|(_, f)| f).collect(),
                ));
            }
            FontFilter::All if !text.is_empty() => {
                let mut list: Vec<(u32, &Font)> = fonts
                    .iter()
                    .filter_map(|f| score_of(f).map(|s| (s, f)))
                    .collect();
                sort_found(&mut list);
                out.push(section(
                    t("Resultados", "Results"),
                    list.into_iter().map(|(_, f)| f).collect(),
                ));
            }
            FontFilter::All => {
                out.push(section(
                    t("Fijadas", "Pinned"),
                    pinned.iter().filter_map(by_name).collect(),
                ));
                out.push(section(
                    t("Usadas recientemente", "Recently Used"),
                    recent.iter().filter_map(by_name).collect(),
                ));
                for (cat, _) in count_categories(&fonts) {
                    let mut list: Vec<&Font> = fonts.iter().filter(|f| f.category == cat).collect();
                    list.sort_by_key(|f| f.popularity);
                    out.push(section(category_label(&cat), list));
                }
            }
        }
        out.retain(|s| !s.cells.is_empty());
        out
    }

    /// Pide la vista previa de una ficha (si no está en la caché ni pedida).
    pub fn request(&self, cell: &FontCell) {
        let inner = &self.inner;
        if cell.path.as_ref().is_some_and(|p| !p.exists())
            && Inner::lock(&inner.requested).insert(cell.family.clone())
        {
            inner.send(Job::Preview(cell.family.clone()));
        }
    }

    /// Texto para la barra de abajo: "Roboto · Sans serif · variable".
    pub fn describe(&self, family: &str) -> Option<String> {
        let font = self.inner.find(family)?;
        Some(format!("{} · {}", font.family, font.summary()))
    }

    /// Las acciones de una fuente (Ctrl+K), con su texto.
    pub fn actions(&self, family: &str) -> Vec<(String, FontAction)> {
        self.inner.ensure_pinned();
        if self.inner.find(family).is_none() {
            return Vec::new();
        }
        let pinned = Inner::lock(&self.inner.pinned).iter().any(|f| f == family);
        vec![
            (
                t("Copiar HTML: <link>", "Copy HTML: <link>").into(),
                FontAction::CopyLink,
            ),
            (
                t("Copiar HTML: @import", "Copy HTML: @import").into(),
                FontAction::CopyImport,
            ),
            (
                t("Copiar CSS: font-family", "Copy CSS: font-family").into(),
                FontAction::CopyFamilyCss,
            ),
            (
                t("Copiar nombre de la fuente", "Copy Font Name").into(),
                FontAction::CopyName,
            ),
            (
                t("Copiar dirección del CSS", "Copy CSS URL").into(),
                FontAction::CopyCssUrl,
            ),
            (
                t("Guardar en Descargas (.ttf)", "Save to Downloads (.ttf)").into(),
                FontAction::Download,
            ),
            (
                t("Ver en Google Fonts", "View on Google Fonts").into(),
                FontAction::OpenSpecimen,
            ),
            (
                if pinned {
                    t("Quitar de fijadas", "Unpin")
                } else {
                    t("Fijar", "Pin")
                }
                .into(),
                FontAction::TogglePin,
            ),
        ]
    }

    /// Hace la acción con la familia `family`.
    pub fn run(&self, family: &str, action: FontAction) -> Result<Done, String> {
        let inner = &self.inner;
        let font = inner.find(family).ok_or_else(|| {
            t(
                "esa fuente ya no está en el catálogo",
                "that font is no longer in the catalog",
            )
            .to_string()
        })?;
        let copy = |text: String| -> Result<Done, String> {
            vermar_clipboard::set_text(&text)?;
            Ok(Done::Copied)
        };
        match action {
            FontAction::CopyLink => copy(font.link_html()),
            FontAction::CopyImport => copy(font.import_html()),
            FontAction::CopyFamilyCss => copy(font.font_family_css()),
            FontAction::CopyName => copy(font.family.clone()),
            FontAction::CopyCssUrl => copy(font.css_url()),
            FontAction::OpenSpecimen => Ok(Done::Open(font.specimen_url())),
            FontAction::Download => {
                let message = if i18n::is_en() {
                    format!("Downloading “{}” to Downloads…", font.family)
                } else {
                    format!("Bajando «{}» a Descargas…", font.family)
                };
                inner.send(Job::Download(font));
                Ok(Done::Message(message))
            }
            FontAction::TogglePin => {
                inner.ensure_pinned();
                let mut pinned = Inner::lock(&inner.pinned);
                let message = if let Some(pos) = pinned.iter().position(|f| f == family) {
                    pinned.remove(pos);
                    if i18n::is_en() {
                        format!("“{family}” unpinned")
                    } else {
                        format!("«{family}» ya no está fijada")
                    }
                } else {
                    pinned.insert(0, family.to_string());
                    if i18n::is_en() {
                        format!("“{family}” pinned to top")
                    } else {
                        format!("«{family}» fijada arriba")
                    }
                };
                inner.save_pinned(&pinned);
                Ok(Done::Message(message))
            }
        }
    }
}

fn count_categories(fonts: &[Font]) -> Vec<(String, usize)> {
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for font in fonts {
        *count.entry(font.category.clone()).or_default() += 1;
    }
    let mut list: Vec<(String, usize)> = count.into_iter().collect();
    list.sort_by_key(|(name, _)| {
        CATEGORY_ORDER
            .iter()
            .position(|c| c == name)
            .unwrap_or(CATEGORY_ORDER.len())
    });
    list
}

/// Más parecidas primero; entre iguales, la más popular.
fn sort_found(list: &mut [(u32, &Font)]) {
    list.sort_by_key(|(s, f)| (std::cmp::Reverse(*s), f.popularity));
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .build()
        .into()
}

fn get_text(url: &str) -> Result<String, String> {
    agent()
        .get(url)
        .call()
        .map_err(|_| {
            t(
                "sin conexión con Google Fonts",
                "could not connect to Google Fonts",
            )
            .to_string()
        })?
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .map_err(|_| {
            t(
                "Google Fonts devolvió algo que no se puede leer",
                "Google Fonts returned an unreadable response",
            )
            .to_string()
        })
}

fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    agent()
        .get(url)
        .call()
        .map_err(|_| {
            t(
                "sin conexión con Google Fonts",
                "could not connect to Google Fonts",
            )
            .to_string()
        })?
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| {
            t(
                "Google Fonts devolvió algo que no se puede leer",
                "Google Fonts returned an unreadable response",
            )
            .to_string()
        })
}

/// Escribe sin dejar archivos a medias (se ven como imágenes rotas).
fn save(path: &Path, data: &[u8]) -> bool {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, path).is_ok()
}

/// La vista previa de `font`: `Ok(Some(svg))`, `Ok(None)` si la fuente no
/// tiene esas letras, o `Err` si no hubo conexión (se reintenta luego).
fn fetch_preview(font: &Font) -> Result<Option<String>, String> {
    let css = match agent().get(&font.preview_url()).call() {
        Ok(mut r) => r
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?,
        // 400: Google no tiene esa familia o estilo en la API.
        Err(ureq::Error::StatusCode(400 | 404)) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let Some((_, url)) = css_sources(&css).into_iter().next() else {
        return Ok(None);
    };
    let data = get_bytes(&url)?;
    Ok(preview_svg(&data, &font.family))
}

/// Baja todos los estilos de la familia como .ttf a `Descargas\<Familia>`.
fn download_family(font: &Font) -> Result<PathBuf, String> {
    let downloads = std::env::var_os("USERPROFILE")
        .map(|h| PathBuf::from(h).join("Downloads"))
        .ok_or_else(|| {
            t(
                "no se encontró la carpeta Descargas",
                "Downloads folder not found",
            )
            .to_string()
        })?;
    let folder: String = font
        .family
        .chars()
        .filter(|c| !"\\/:*?\"<>|".contains(*c))
        .collect();
    let dir = downloads.join(folder.trim());
    let css = get_text(&font.css_url())?;
    let mut sources = css_sources(&css);
    sources.sort();
    sources.dedup_by(|a, b| a.0 == b.0);
    if sources.is_empty() {
        return Err(t(
            "Google Fonts no dio archivos para esta fuente",
            "Google Fonts returned no files for this font",
        )
        .into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| {
        if i18n::is_en() {
            format!("could not create folder: {e}")
        } else {
            format!("no se pudo crear la carpeta: {e}")
        }
    })?;
    let base = font.family.replace(' ', "");
    for (style, url) in sources {
        let data = get_bytes(&url)?;
        let ext = if data.starts_with(b"OTTO") { "otf" } else { "ttf" };
        let name = format!("{base}-{}.{ext}", style.file_suffix());
        if !save(&dir.join(&name), &data) {
            return Err(if i18n::is_en() {
                format!("could not save {name}")
            } else {
                format!("no se pudo guardar {name}")
            });
        }
    }
    Ok(dir)
}

/// Hilo de descargas: el catálogo, las vistas previas que se van mostrando
/// y las familias que se bajan a Descargas.
fn work(rx: Arc<Mutex<Receiver<Job>>>, inner: Arc<Inner>) {
    loop {
        let job = match rx.lock() {
            Ok(rx) => match rx.recv() {
                Ok(job) => job,
                Err(_) => return,
            },
            Err(_) => return,
        };
        match job {
            Job::Catalog => {
                let fonts = get_text(METADATA).ok().and_then(|t| parse_metadata(&t));
                let mut state = Inner::lock(&inner.catalog);
                match fonts {
                    Some(fonts) => {
                        if let Some(f) = &inner.catalog_file {
                            save(f, to_cache(&fonts).as_bytes());
                        }
                        *Inner::lock(&inner.fonts) = fonts;
                        *state = Catalog::Ready;
                    }
                    // Si ya había catálogo (era una renovación), se sigue con él.
                    None if *state == Catalog::Ready => {}
                    None => {
                        *state = Catalog::Failed(
                            t(
                                "No se pudo bajar el catálogo de Google Fonts (¿sin internet?)",
                                "Could not download the Google Fonts catalog (offline?)",
                            )
                            .into(),
                        )
                    }
                }
            }
            Job::Preview(family) => {
                let result = match inner.find(&family) {
                    Some(font) => fetch_preview(&font),
                    None => Ok(None),
                };
                match result {
                    Ok(Some(svg)) => {
                        for dark in [true, false] {
                            let fill = if dark { FILL_DARK_THEME } else { FILL_LIGHT_THEME };
                            if let Some(path) = inner.preview_path(&family, dark) {
                                save(&path, svg.replace("{FILL}", fill).as_bytes());
                            }
                        }
                    }
                    Ok(None) => {
                        if let Some(path) = inner.none_path(&family) {
                            save(&path, b"");
                        }
                    }
                    // Que se pueda reintentar más tarde.
                    Err(_) => {
                        Inner::lock(&inner.requested).remove(&family);
                    }
                }
            }
            Job::Download(font) => {
                let notice = match download_family(&font) {
                    Ok(dir) => {
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                        Ok(if i18n::is_en() {
                            format!("Saved “{}” to Downloads", font.family)
                        } else {
                            format!("«{}» quedó en Descargas", font.family)
                        })
                    }
                    Err(e) => Err(if i18n::is_en() {
                        format!("Could not download “{}”: {e}", font.family)
                    } else {
                        format!("No se pudo bajar «{}»: {e}", font.family)
                    }),
                };
                *Inner::lock(&inner.notice) = Some(notice);
            }
        }
        inner.changed.store(true, Ordering::SeqCst);
    }
}

/// El proveedor: solo el comando "Buscar fuentes" (la cuadrícula la maneja
/// el launcher con [`FontsControl`]).
pub struct FontsProvider {
    inner: Arc<Inner>,
}

impl FontsProvider {
    /// `cache`: carpeta de caché de Vermar (`%LOCALAPPDATA%\vermar`).
    pub fn new(cache: Option<PathBuf>) -> Self {
        let (tx, rx) = channel();
        let pinned_file = cache.as_ref().map(|c| c.join("google-fonts-pinned.txt"));
        let inner = Arc::new(Inner {
            fonts: Mutex::new(Vec::new()),
            catalog: Mutex::new(Catalog::Missing),
            requested: Mutex::new(HashSet::new()),
            pinned: Mutex::new(Vec::new()),
            pinned_loaded: AtomicBool::new(pinned_file.is_none()),
            workers_started: AtomicBool::new(false),
            jobs_rx: Mutex::new(Some(Arc::new(Mutex::new(rx)))),
            changed: AtomicBool::new(false),
            notice: Mutex::new(None),
            dark: AtomicBool::new(true),
            jobs: Mutex::new(tx),
            dir: cache.as_ref().map(|c| c.join("google-fonts")),
            catalog_file: cache.as_ref().map(|c| c.join("google-fonts.json")),
            pinned_file,
        });
        Self { inner }
    }

    pub fn control(&self) -> FontsControl {
        FontsControl {
            inner: self.inner.clone(),
        }
    }
}

const OPEN_KEY: &str = "gfonts:open";

fn open_item() -> ResultItem {
    ResultItem::new(
        OPEN_KEY,
        t("Buscar fuentes", "Search Fonts"),
        Action::Custom(OPEN_MODE),
    )
    .alt_title(t("Search Fonts", "Buscar fuentes"))
    .icon(Icon::Builtin("fonts"))
    .command()
    .primary_label(t("Abrir", "Open"))
    .primary_icon("app")
}

/// `gf texto`, `fuentes texto` o `fonts texto` → `Some("texto")`.
pub fn filter_of(raw: &str) -> Option<&str> {
    vermar_core::strip_prefix(raw, PREFIX).or_else(|| {
        LONG_PREFIXES
            .iter()
            .find_map(|p| vermar_core::strip_prefix(raw, p))
    })
}

impl Provider for FontsProvider {
    fn name(&self) -> &'static str {
        "google-fonts"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if !query.text.is_empty()
            && filter_of(query.raw).is_none()
            && let Some(s) = query.fuzzy.best_score([
                "Buscar fuentes",
                "Search Fonts",
                "Google Fonts",
                "fuentes tipografias tipografía letras fonts google css link search fonts",
            ])
        {
            out.push(
                open_item()
                    .subtitle("Google Fonts")
                    .score(score::FUZZY_BASE + s),
            );
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(open_item().subtitle("Google Fonts"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == OPEN_KEY).then(|| open_item().subtitle("Google Fonts"))
    }

    fn run_custom(&mut self, _item: &ResultItem, _id: u32) -> Result<Outcome, String> {
        Ok(Outcome::SetQuery(format!("{PREFIX} ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#")]}'
    {"axisRegistry": [], "familyMetadataList": [
        {"family": "Roboto", "category": "Sans Serif", "popularity": 2,
         "designers": ["Christian Robertson"],
         "fonts": {"400": {}, "400i": {}, "700": {}, "100": {}, "100i": {}},
         "axes": [{"tag": "wdth", "min": 75.0, "max": 100.0}, {"tag": "wght", "min": 100.0, "max": 900.0}]},
        {"family": "Lato", "category": "Sans Serif", "popularity": 9,
         "fonts": {"700": {}, "400": {}, "400i": {}}, "axes": []},
        {"family": "Lobster", "category": "Display", "popularity": 80, "fonts": {"400": {}}, "axes": []},
        {"family": "Buda", "category": "Display", "popularity": 900, "fonts": {"300": {}}, "axes": []},
        {"family": "Molle", "category": "Handwriting", "popularity": 950, "fonts": {"400i": {}}, "axes": []},
        {"family": "Fira Code", "category": "Monospace", "popularity": 40, "fonts": {"400": {}}, "axes": [{"tag": "wght", "min": 300.0, "max": 700.0}]},
        {"sin": "familia"}
    ]}"#;

    fn control_with_sample() -> FontsControl {
        let p = FontsProvider::new(None);
        *p.inner.fonts.lock().unwrap() = parse_metadata(SAMPLE).unwrap();
        *p.inner.catalog.lock().unwrap() = Catalog::Ready;
        p.control()
    }

    #[test]
    fn lee_el_catalogo_y_la_cache() {
        let fonts = parse_metadata(SAMPLE).unwrap();
        assert_eq!(fonts.len(), 6, "la que no tiene familia se salta");
        assert_eq!(fonts[1].family, "Lato");
        let lato: Vec<String> = fonts[1].styles.iter().map(Style::key).collect();
        assert_eq!(lato, ["400", "700", "400i"], "primero las normales");
        // La caché guarda lo mismo.
        assert_eq!(parse_cache(&to_cache(&fonts)).unwrap(), fonts);
    }

    #[test]
    fn codigo_para_insertar_como_google_fonts() {
        let fonts = parse_metadata(SAMPLE).unwrap();
        let by = |n: &str| fonts.iter().find(|f| f.family == n).unwrap().clone();
        assert_eq!(by("Roboto").css_family(), "Roboto:ital,wght@0,100..900;1,100..900");
        assert_eq!(by("Fira Code").css_family(), "Fira+Code:wght@300..700");
        assert_eq!(by("Lato").css_family(), "Lato:ital,wght@0,400;0,700;1,400");
        assert_eq!(by("Lobster").css_family(), "Lobster");
        assert_eq!(by("Buda").css_family(), "Buda:wght@300");
        assert_eq!(by("Molle").css_family(), "Molle:ital,wght@1,400");
        let link = by("Lobster").link_html();
        assert!(link.contains(
            "<link href=\"https://fonts.googleapis.com/css2?family=Lobster&display=swap\" rel=\"stylesheet\">"
        ));
        assert!(link.starts_with("<link rel=\"preconnect\""));
        assert_eq!(
            by("Lobster").import_html(),
            "<style>\n@import url('https://fonts.googleapis.com/css2?family=Lobster&display=swap');\n</style>"
        );
        assert_eq!(by("Fira Code").font_family_css(), "font-family: \"Fira Code\", monospace;");
        assert_eq!(by("Fira Code").specimen_url(), "https://fonts.google.com/specimen/Fira+Code");
    }

    #[test]
    fn vista_previa_con_el_estilo_mas_parecido_al_regular() {
        let fonts = parse_metadata(SAMPLE).unwrap();
        let by = |n: &str| fonts.iter().find(|f| f.family == n).unwrap().clone();
        assert!(by("Roboto").preview_url().ends_with("?family=Roboto&text=Roboto"));
        assert!(by("Buda").preview_url().ends_with("?family=Buda:wght@300&text=Buda"));
        assert!(by("Molle").preview_url().ends_with("?family=Molle:ital,wght@1,400&text=Molle"));
        assert!(by("Fira Code").preview_url().ends_with("?family=Fira+Code:wght@300..700&text=Fira%20Code")
            || by("Fira Code").preview_url().ends_with("?family=Fira+Code&text=Fira%20Code"));
    }

    #[test]
    fn secciones_por_categoria_y_popularidad() {
        let c = control_with_sample();
        let cats: Vec<String> = c.categories().into_iter().map(|(n, _)| n).collect();
        assert_eq!(cats, ["Sans Serif", "Display", "Handwriting", "Monospace"]);
        let s = c.sections("", &FontFilter::All, &["Lobster".into()]);
        let titles: Vec<&str> = s.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Usadas recientemente", "Sans serif", "Display", "Manuscritas", "Monoespaciadas"]
        );
        let display: Vec<&str> = s[2].cells.iter().map(|c| c.family.as_str()).collect();
        assert_eq!(display, ["Lobster", "Buda"], "la más popular primero");
        // Con texto: una sola sección; también por diseñador.
        let s = c.sections("robert", &FontFilter::All, &[]);
        assert_eq!(s[0].cells[0].family, "Roboto");
        let s = c.sections("", &FontFilter::Category("Monospace".into()), &[]);
        assert_eq!(s[0].title, "Monoespaciadas");
        assert_eq!(s[0].cells.len(), 1);
    }

    #[test]
    fn acciones_y_fijadas() {
        let c = control_with_sample();
        let labels: Vec<String> = c.actions("Lato").into_iter().map(|(l, _)| l).collect();
        assert_eq!(labels[0], "Copiar HTML: <link>");
        assert_eq!(labels.last().unwrap(), "Fijar");
        assert!(matches!(c.run("Lato", FontAction::TogglePin), Ok(Done::Message(_))));
        assert_eq!(c.sections("", &FontFilter::Pinned, &[])[0].cells[0].family, "Lato");
        assert_eq!(c.actions("Lato").last().unwrap().0, "Quitar de fijadas");
        assert!(c.actions("No existe").is_empty());
        assert_eq!(c.describe("Roboto").unwrap(), "Roboto · Sans serif · variable");
        assert_eq!(c.describe("Lato").unwrap(), "Lato · Sans serif · 3 estilos");
    }

    #[test]
    fn lee_el_css_de_google() {
        let css = "@font-face {\n  font-family: 'Roboto';\n  font-style: italic;\n  font-weight: 700;\n  \
                   src: url(https://fonts.gstatic.com/s/roboto/a.ttf) format('truetype');\n}\n\
                   @font-face {\n  font-family: 'Roboto';\n  font-style: normal;\n  font-weight: 400;\n  \
                   src: url(https://fonts.gstatic.com/l/font?kit=x&skey=y&v=v1) format('truetype');\n}\n";
        let s = css_sources(css);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].0, Style { italic: true, weight: 700 });
        assert_eq!(s[0].1, "https://fonts.gstatic.com/s/roboto/a.ttf");
        assert_eq!(s[1].1, "https://fonts.gstatic.com/l/font?kit=x&skey=y&v=v1");
        assert_eq!(s[0].0.file_suffix(), "BoldItalic");
        assert_eq!(Style::REGULAR.file_suffix(), "Regular");
        assert_eq!(Style { italic: true, weight: 400 }.file_suffix(), "Italic");
    }

    #[test]
    fn nombres_y_prefijos() {
        assert_eq!(slug("Open Sans"), "open-sans");
        assert_eq!(slug("M PLUS 1p"), "m-plus-1p");
        assert_eq!(filter_of("gf roboto"), Some("roboto"));
        assert_eq!(filter_of("fuentes "), Some(""));
        assert_eq!(filter_of("fonts serif"), Some("serif"));
        assert_eq!(filter_of("gfx"), None);
    }

    #[test]
    fn dibuja_la_vista_previa_con_una_fuente_real() {
        // Cualquier fuente de Windows sirve para probar el paso a SVG.
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        let Ok(data) = std::fs::read(Path::new(&windir).join("Fonts").join("arial.ttf")) else {
            return;
        };
        let svg = preview_svg(&data, "Aa").expect("Arial tiene A y a");
        assert!(svg.starts_with("<svg") && svg.contains("fill=\"{FILL}\""));
        assert!(svg.contains(" d=\"M"));
        assert!(preview_svg(&data, "\u{10FFFD}").is_none(), "sin letras no hay vista previa");
    }

    #[test]
    fn textos_y_busqueda_bilingue_en_ingles() {
        use vermar_core::{ActionStyle, Lang};

        i18n::with_lang(Lang::En, || {
            let c = control_with_sample();
            assert_eq!(category_label("Sans Serif"), "Sans Serif");
            assert_eq!(category_label("Serif"), "Serif");
            assert_eq!(category_label("Display"), "Display");
            assert_eq!(category_label("Handwriting"), "Handwriting");
            assert_eq!(category_label("Monospace"), "Monospace");

            let s = c.sections("", &FontFilter::All, &["Lobster".into()]);
            let titles: Vec<&str> = s.iter().map(|s| s.title.as_str()).collect();
            assert_eq!(
                titles,
                [
                    "Recently Used",
                    "Sans Serif",
                    "Display",
                    "Handwriting",
                    "Monospace",
                ]
            );

            // Buscar por nombre de categoría en español funciona también en inglés.
            let s = c.sections("manuscritas", &FontFilter::All, &[]);
            assert_eq!(s[0].title, "Results");
            assert_eq!(s[0].cells[0].family, "Molle");

            let s = c.sections("monoespaciadas", &FontFilter::All, &[]);
            assert_eq!(s[0].cells[0].family, "Fira Code");

            let labels: Vec<String> = c.actions("Lato").into_iter().map(|(l, _)| l).collect();
            assert_eq!(
                labels,
                [
                    "Copy HTML: <link>",
                    "Copy HTML: @import",
                    "Copy CSS: font-family",
                    "Copy Font Name",
                    "Copy CSS URL",
                    "Save to Downloads (.ttf)",
                    "View on Google Fonts",
                    "Pin",
                ]
            );
            assert_eq!(
                c.run("Lato", FontAction::TogglePin),
                Ok(Done::Message("“Lato” pinned to top".into()))
            );
            assert_eq!(c.sections("", &FontFilter::Pinned, &[])[0].title, "Pinned");
            assert_eq!(c.actions("Lato").last().unwrap().0, "Unpin");
            assert_eq!(
                c.run("Lato", FontAction::TogglePin),
                Ok(Done::Message("“Lato” unpinned".into()))
            );
            assert_eq!(
                c.describe("Roboto").unwrap(),
                "Roboto · Sans Serif · variable"
            );
            assert_eq!(
                c.describe("Lato").unwrap(),
                "Lato · Sans Serif · 3 styles"
            );
            assert_eq!(
                c.describe("Lobster").unwrap(),
                "Lobster · Display · 1 style"
            );

            let mut p = FontsProvider::new(None);
            let mut fuzzy = Fuzzy::new();
            fuzzy.set_query("search fonts");
            let mut q = Query {
                text: "search fonts",
                raw: "search fonts",
                fuzzy: &mut fuzzy,
            };
            let mut out = Vec::new();
            p.query(&mut q, &mut out);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].title, "Search Fonts");
            assert_eq!(out[0].alt_title.as_deref(), Some("Buscar fuentes"));
            assert!(out[0].is_command);
            assert_eq!(out[0].kind, "Command");
            assert_eq!(out[0].primary_label, Some("Open"));
            assert_eq!(out[0].primary_style, ActionStyle::icon("app"));
        });
    }

    #[test]
    fn clear_failed_limpia_solo_fallos() {
        let p = FontsProvider::new(None);
        let c = p.control();
        *p.inner.catalog.lock().unwrap() = Catalog::Failed("error".into());
        c.clear_failed();
        assert_eq!(*p.inner.catalog.lock().unwrap(), Catalog::Missing);

        *p.inner.catalog.lock().unwrap() = Catalog::Ready;
        c.clear_failed();
        assert_eq!(*p.inner.catalog.lock().unwrap(), Catalog::Ready);
    }

    /// Contra Google Fonts de verdad: `cargo test -p vermar-fonts -- --ignored`.
    #[test]
    #[ignore]
    fn con_internet() {
        let fonts = parse_metadata(&get_text(METADATA).unwrap()).unwrap();
        assert!(fonts.len() > 1000, "{} familias", fonts.len());
        let cache = to_cache(&fonts);
        assert!(cache.len() < 600_000, "caché de {} bytes", cache.len());
        for name in ["Roboto", "Lobster", "Molle", "Buda", "Noto Sans Arabic"] {
            let font = fonts.iter().find(|f| f.family == name).unwrap();
            let svg = fetch_preview(font).unwrap();
            println!("{name}: {:?}", svg.as_ref().map(|s| s.len()));
            assert!(svg.is_some() || name == "Noto Sans Arabic", "{name}");
        }
        let css = get_text(&fonts.iter().find(|f| f.family == "Lato").unwrap().css_url()).unwrap();
        assert_eq!(css_sources(&css).len(), 10, "Lato: 5 pesos x 2");
    }
}
