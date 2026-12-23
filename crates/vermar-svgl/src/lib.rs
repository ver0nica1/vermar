//! Logos de svgl.app (como la extensión "SVGL" de Raycast).
//!
//! `svgl ` (o `logo `) abre una cuadrícula de logos, como la de los emojis:
//! secciones por categoría con su cantidad, "Fijados" y "Usados
//! recientemente" arriba, y un filtro de categorías. Enter copia el SVG;
//! Ctrl+K: copiar la otra variante (clara u oscura) o el logo con nombre,
//! guardarlo en Descargas, copiar la dirección, abrir el sitio de la marca o
//! fijarlo.
//!
//! - El catálogo (unos 680 logos, ~130 KB) se baja de `api.svgl.app` una vez y
//!   se guarda en `%LOCALAPPDATA%\vermar\svgl.json`; se renueva cada 7 días.
//!   Buscar es local: no se consulta internet en cada tecla.
//! - Cada SVG se baja solo cuando su ficha se ve (en hilos aparte) y queda en
//!   `%LOCALAPPDATA%\vermar\svgl\`. Primero los que están en pantalla, y
//!   todos por las mismas conexiones (abrir una nueva tarda más que bajarlo).
//! - Se muestra la variante del tema: la clara con tema oscuro y al revés.
//!
//! La cuadrícula la dibuja el launcher; este crate le da los datos con
//! [`SvglControl`]. El proveedor solo aporta el comando "SVG Logos".

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use vermar_core::{Action, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, i18n, score, t};

pub const PREFIX: &str = "svgl";
pub const LONG_PREFIX: &str = "logo";
const API: &str = "https://api.svgl.app";
const RENEW_AFTER: Duration = Duration::from_secs(7 * 24 * 3600);
const TIMEOUT: Duration = Duration::from_secs(8);
const DOWNLOADERS: usize = 4;
/// Fichas pedidas con menos que esto entre ellas: se dibujaron juntas.
const SAME_FRAME: Duration = Duration::from_millis(30);
/// Cuánto se espera para volver a pedir un logo que no se pudo bajar.
const RETRY_AFTER: Duration = Duration::from_secs(15);

const OPEN_MODE: u32 = 0;

/// Una imagen con variante para fondo claro y para fondo oscuro (pueden ser
/// la misma).
#[derive(Debug, Clone, PartialEq)]
pub struct Variants {
    /// Para fondos claros (suele ser el logo oscuro).
    pub light: String,
    /// Para fondos oscuros.
    pub dark: String,
}

impl Variants {
    fn from_json(v: &serde_json::Value) -> Option<Self> {
        match v {
            serde_json::Value::String(s) => Some(Self {
                light: s.clone(),
                dark: s.clone(),
            }),
            serde_json::Value::Object(o) => {
                let light = o.get("light")?.as_str()?.to_string();
                let dark = o
                    .get("dark")
                    .and_then(|d| d.as_str())
                    .unwrap_or(&light)
                    .to_string();
                Some(Self { light, dark })
            }
            _ => None,
        }
    }

    pub fn pick(&self, dark_theme: bool) -> &str {
        if dark_theme { &self.dark } else { &self.light }
    }

    pub fn has_two(&self) -> bool {
        self.light != self.dark
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Logo {
    pub id: u64,
    pub title: String,
    pub categories: Vec<String>,
    pub route: Variants,
    pub wordmark: Option<Variants>,
    pub url: Option<String>,
}

/// Lee el catálogo de la API (una lista de logos). Los que no se entienden
/// se saltan.
pub fn parse_catalog(text: &str) -> Option<Vec<Logo>> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let list = json.as_array()?;
    Some(
        list.iter()
            .filter_map(|l| {
                let categories = match l.get("category") {
                    Some(serde_json::Value::String(s)) => vec![s.clone()],
                    Some(serde_json::Value::Array(a)) => a
                        .iter()
                        .filter_map(|c| c.as_str().map(String::from))
                        .collect(),
                    _ => Vec::new(),
                };
                Some(Logo {
                    id: l.get("id")?.as_u64()?,
                    title: l.get("title")?.as_str()?.to_string(),
                    categories,
                    route: Variants::from_json(l.get("route")?)?,
                    wordmark: l.get("wordmark").and_then(Variants::from_json),
                    url: l.get("url").and_then(|u| u.as_str()).map(String::from),
                })
            })
            .collect(),
    )
}

/// Nombre de archivo de un SVG de svgl (el final de la dirección), sin
/// caracteres raros.
pub fn file_name(url: &str) -> String {
    let last = url.rsplit('/').next().unwrap_or(url);
    last.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// ¿Parece un SVG de verdad? (y no una página de error).
fn looks_like_svg(text: &str) -> bool {
    let t = text.trim_start();
    (t.starts_with("<svg") || t.starts_with("<?xml")) && t.contains("<svg")
}

/// Qué muestra la cuadrícula (el filtro de arriba a la derecha).
#[derive(Debug, Clone, PartialEq)]
pub enum LogoFilter {
    All,
    Pinned,
    Recent,
    Category(String),
}

/// Una ficha de la cuadrícula.
#[derive(Debug, Clone, PartialEq)]
pub struct LogoCell {
    pub id: u64,
    pub title: String,
    /// Dirección del SVG que se muestra (la variante del tema).
    pub url: String,
    /// Dónde queda (o quedará) en la caché.
    pub path: Option<PathBuf>,
}

/// Una sección de la cuadrícula: título y fichas.
#[derive(Debug, Clone, PartialEq)]
pub struct LogoSection {
    pub title: String,
    pub cells: Vec<LogoCell>,
}

/// Estado del catálogo, para que el launcher sepa qué mostrar.
#[derive(Debug, Clone, PartialEq)]
pub enum Catalog {
    Missing,
    Loading,
    Ready,
    Failed(String),
}

/// Lo que se puede hacer con un logo (las acciones de Ctrl+K, en orden).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoAction {
    CopySvg,
    CopyOther,
    CopyWordmark,
    Save,
    CopyUrl,
    OpenSite,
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

#[derive(Debug, PartialEq)]
enum Job {
    Catalog,
    Svg(String),
}

/// Lo que falta bajar. Cada vez que se dibuja una ficha sin imagen se vuelve
/// a pedir, así que lo último pedido es lo que está en pantalla: eso va
/// primero, y lo que ya se pasó de largo queda para después.
#[derive(Default)]
struct Queue {
    catalog: bool,
    /// Los SVG que esperan, del que se vio hace más al más reciente.
    waiting: Vec<(Instant, String)>,
    /// Los que se están bajando ahora.
    busy: HashSet<String>,
    /// Los que no se pudieron bajar, y cuándo.
    failed: HashMap<String, Instant>,
}

impl Queue {
    /// Pide un SVG, o lo pasa al frente si ya esperaba. `false`: no hace falta
    /// (se está bajando o acaba de fallar).
    fn want(&mut self, url: &str, now: Instant) -> bool {
        if self.busy.contains(url) || self.failed.contains_key(url) {
            return false;
        }
        self.waiting.retain(|(_, u)| u != url);
        self.waiting.push((now, url.to_string()));
        true
    }

    /// Lo siguiente por bajar: de lo último que se dibujó, de arriba abajo.
    fn next(&mut self) -> Option<Job> {
        if std::mem::take(&mut self.catalog) {
            return Some(Job::Catalog);
        }
        let newest = self.waiting.last()?.0;
        let first = self
            .waiting
            .iter()
            .position(|(seen, _)| newest.duration_since(*seen) <= SAME_FRAME)?;
        let (_, url) = self.waiting.remove(first);
        self.busy.insert(url.clone());
        Some(Job::Svg(url))
    }

    fn finished(&mut self, url: &str, saved: bool, now: Instant) {
        self.busy.remove(url);
        if !saved {
            self.failed.insert(url.to_string(), now);
        }
    }

    /// Olvida los fallos viejos. `true`: hay alguno para volver a pedir.
    fn retry(&mut self, now: Instant) -> bool {
        let before = self.failed.len();
        self.failed
            .retain(|_, at| now.duration_since(*at) < RETRY_AFTER);
        self.failed.len() != before
    }
}

/// Lo compartido entre el proveedor, el control y los hilos de descarga.
struct Inner {
    logos: Mutex<Vec<Logo>>,
    catalog: Mutex<Catalog>,
    /// Lo que falta bajar, y el aviso a los hilos cuando entra algo.
    queue: Mutex<Queue>,
    more: Condvar,
    /// Guarda las conexiones abiertas con svgl.app para el logo siguiente.
    agent: ureq::Agent,
    /// Logos fijados (por id), en el orden en que se fijaron.
    pinned: Mutex<Vec<u64>>,
    pinned_loaded: AtomicBool,
    workers_started: AtomicBool,
    /// Llegó algo nuevo (catálogo o un logo): el launcher redibuja.
    changed: AtomicBool,
    dark: AtomicBool,
    dir: Option<PathBuf>,
    catalog_file: Option<PathBuf>,
    pinned_file: Option<PathBuf>,
}

impl Inner {
    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ensure_workers(self: &Arc<Self>) {
        if !self.workers_started.swap(true, Ordering::AcqRel) {
            for i in 0..DOWNLOADERS {
                let inner = self.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("svgl-{i}"))
                    .spawn(move || work(inner));
            }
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
            let loaded: Vec<u64> = text.lines().filter_map(|l| l.trim().parse().ok()).collect();
            let mut pinned = Self::lock(&self.pinned);
            if pinned.is_empty() {
                *pinned = loaded;
            }
        }
    }

    fn ask_catalog(self: &Arc<Self>) {
        self.ensure_workers();
        Self::lock(&self.queue).catalog = true;
        self.more.notify_one();
    }

    /// Espera hasta que haya algo por bajar.
    fn next_job(&self) -> Job {
        let mut queue = Self::lock(&self.queue);
        loop {
            if let Some(job) = queue.next() {
                return job;
            }
            queue = self.more.wait(queue).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn svg_path(&self, url: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(file_name(url)))
    }

    fn find(&self, id: u64) -> Option<Logo> {
        Self::lock(&self.logos).iter().find(|l| l.id == id).cloned()
    }

    fn cell(&self, logo: &Logo, dark: bool) -> LogoCell {
        let url = logo.route.pick(dark).to_string();
        LogoCell {
            id: logo.id,
            title: logo.title.clone(),
            path: self.svg_path(&url),
            url,
        }
    }

    /// El SVG de `url`: de la caché, o se baja ahora (y queda en la caché).
    fn svg_text(&self, url: &str) -> Result<String, String> {
        if let Some(path) = self.svg_path(url)
            && let Ok(text) = std::fs::read_to_string(&path)
            && looks_like_svg(&text)
        {
            return Ok(text);
        }
        let text = download(&self.agent, url)?;
        if let Some(path) = self.svg_path(url) {
            save(&path, &text);
        }
        Ok(text)
    }

    fn save_pinned(&self, pinned: &[u64]) {
        if let Some(file) = &self.pinned_file {
            let text: String = pinned.iter().map(|id| format!("{id}\n")).collect();
            save(file, &text);
        }
    }
}

/// Para el launcher: los datos de la cuadrícula y las acciones.
#[derive(Clone)]
pub struct SvglControl {
    inner: Arc<Inner>,
}

impl SvglControl {
    /// ¿Llegó algo desde la última vez que se preguntó?
    pub fn take_changed(&self) -> bool {
        let retry = Inner::lock(&self.inner.queue).retry(Instant::now());
        self.inner.changed.swap(false, Ordering::SeqCst) || retry
    }

    /// Con tema oscuro se muestran (y copian) las variantes claras.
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
                .and_then(|t| parse_catalog(&t))
                .filter(|l| !l.is_empty());
            let old = file
                .and_then(|f| std::fs::metadata(f).ok())
                .and_then(|m| m.modified().ok())
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .is_none_or(|age| age > RENEW_AFTER);
            match cached {
                Some(logos) => {
                    *Inner::lock(&inner.logos) = logos;
                    *state = Catalog::Ready;
                    if old {
                        inner.ask_catalog(); // renovar sin esperar
                    }
                }
                None => {
                    *state = Catalog::Loading;
                    inner.ask_catalog();
                }
            }
        }
        state.clone()
    }

    /// Las categorías con cuántos logos tiene cada una, de la más grande a
    /// la más chica.
    pub fn categories(&self) -> Vec<(String, usize)> {
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for logo in Inner::lock(&self.inner.logos).iter() {
            for c in &logo.categories {
                *count.entry(c.clone()).or_default() += 1;
            }
        }
        let mut list: Vec<(String, usize)> = count.into_iter().collect();
        list.sort_by_key(|(name, n)| (std::cmp::Reverse(*n), name.to_lowercase()));
        list
    }

    /// Las secciones de la cuadrícula para `text` (lo escrito después de
    /// `svgl `), el filtro elegido y los ids usados hace poco.
    pub fn sections(&self, text: &str, filter: &LogoFilter, recent: &[u64]) -> Vec<LogoSection> {
        let inner = &self.inner;
        inner.ensure_pinned();
        let dark = inner.dark.load(Ordering::SeqCst);
        let logos = Inner::lock(&inner.logos).clone();
        let pinned = Inner::lock(&inner.pinned).clone();
        let by_id = |id: &u64| logos.iter().find(|l| l.id == *id);
        let text = text.trim();

        // Coincide con lo escrito (nombre o categoría).
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(text);
        let mut score_of = |l: &Logo| -> Option<u32> {
            if text.is_empty() {
                return Some(0);
            }
            let title = fuzzy.score(&l.title).map(|s| s * 2);
            let cat = fuzzy.best_score(l.categories.iter().map(String::as_str));
            title.max(cat)
        };
        let section = |title: &str, list: Vec<&Logo>| LogoSection {
            title: title.to_string(),
            cells: list.into_iter().map(|l| inner.cell(l, dark)).collect(),
        };
        let mut out = Vec::new();
        match filter {
            LogoFilter::Pinned => {
                let list: Vec<&Logo> = pinned
                    .iter()
                    .filter_map(by_id)
                    .filter(|l| score_of(l).is_some())
                    .collect();
                out.push(section(t("Fijados", "Pinned"), list));
            }
            LogoFilter::Recent => {
                let list: Vec<&Logo> = recent
                    .iter()
                    .filter_map(by_id)
                    .filter(|l| score_of(l).is_some())
                    .collect();
                out.push(section(t("Usados recientemente", "Recently Used"), list));
            }
            LogoFilter::Category(cat) => {
                let mut list: Vec<(u32, &Logo)> = logos
                    .iter()
                    .filter(|l| l.categories.iter().any(|c| c == cat))
                    .filter_map(|l| score_of(l).map(|s| (s, l)))
                    .collect();
                sort_found(&mut list, text.is_empty());
                out.push(section(cat, list.into_iter().map(|(_, l)| l).collect()));
            }
            LogoFilter::All if !text.is_empty() => {
                let mut list: Vec<(u32, &Logo)> = logos
                    .iter()
                    .filter_map(|l| score_of(l).map(|s| (s, l)))
                    .collect();
                sort_found(&mut list, false);
                out.push(section(
                    t("Resultados", "Results"),
                    list.into_iter().map(|(_, l)| l).collect(),
                ));
            }
            LogoFilter::All => {
                // Como Raycast: fijados, recientes y luego cada categoría
                // (cada logo una sola vez, en su primera categoría).
                out.push(section(
                    t("Fijados", "Pinned"),
                    pinned.iter().filter_map(by_id).collect(),
                ));
                out.push(section(
                    t("Usados recientemente", "Recently Used"),
                    recent.iter().filter_map(by_id).collect(),
                ));
                for (cat, _) in self.categories() {
                    let mut list: Vec<&Logo> = logos
                        .iter()
                        .filter(|l| l.categories.first() == Some(&cat))
                        .collect();
                    list.sort_by_key(|l| l.title.to_lowercase());
                    out.push(section(&cat, list));
                }
            }
        }
        out.retain(|s| !s.cells.is_empty());
        out
    }

    /// Pide bajar el SVG de una ficha, si no está en la caché. Pedirlo otra
    /// vez (sigue en pantalla) lo mantiene entre los primeros.
    pub fn request(&self, cell: &LogoCell) {
        let inner = &self.inner;
        if cell.path.as_ref().is_some_and(|p| !p.exists())
            && Inner::lock(&inner.queue).want(&cell.url, Instant::now())
        {
            inner.ensure_workers();
            inner.more.notify_one();
        }
    }

    /// Las acciones de un logo (Ctrl+K), con su texto.
    pub fn actions(&self, id: u64) -> Vec<(String, LogoAction)> {
        self.inner.ensure_pinned();
        let Some(logo) = self.inner.find(id) else {
            return Vec::new();
        };
        let dark = self.inner.dark.load(Ordering::SeqCst);
        let mut list = vec![(t("Copiar SVG", "Copy SVG").to_string(), LogoAction::CopySvg)];
        if logo.route.has_two() {
            let other = if dark {
                t(
                    "Copiar versión para fondo claro",
                    "Copy Light Background Version",
                )
            } else {
                t(
                    "Copiar versión para fondo oscuro",
                    "Copy Dark Background Version",
                )
            };
            list.push((other.into(), LogoAction::CopyOther));
        }
        if logo.wordmark.is_some() {
            list.push((
                t("Copiar logo con nombre", "Copy Wordmark SVG").into(),
                LogoAction::CopyWordmark,
            ));
        }
        list.push((
            t("Guardar en Descargas", "Save to Downloads").into(),
            LogoAction::Save,
        ));
        list.push((
            t("Copiar dirección del SVG", "Copy SVG URL").into(),
            LogoAction::CopyUrl,
        ));
        if logo.url.is_some() {
            list.push((
                t("Abrir sitio de la marca", "Open Brand Website").into(),
                LogoAction::OpenSite,
            ));
        }
        let pinned = Inner::lock(&self.inner.pinned).contains(&id);
        list.push((
            if pinned {
                t("Quitar de fijados", "Unpin")
            } else {
                t("Fijar", "Pin")
            }
            .into(),
            LogoAction::TogglePin,
        ));
        list
    }

    /// Hace la acción con el logo `id`.
    pub fn run(&self, id: u64, action: LogoAction) -> Result<Done, String> {
        let inner = &self.inner;
        let logo = inner.find(id).ok_or_else(|| {
            t(
                "ese logo ya no está en el catálogo",
                "that logo is no longer in the catalog",
            )
            .to_string()
        })?;
        let dark = inner.dark.load(Ordering::SeqCst);
        let url = match action {
            LogoAction::CopyOther => logo.route.pick(!dark).to_string(),
            LogoAction::CopyWordmark => logo
                .wordmark
                .as_ref()
                .ok_or_else(|| {
                    t(
                        "este logo no tiene versión con nombre",
                        "this logo has no wordmark version",
                    )
                    .to_string()
                })?
                .pick(dark)
                .to_string(),
            _ => logo.route.pick(dark).to_string(),
        };
        match action {
            LogoAction::OpenSite => Ok(Done::Open(logo.url.unwrap_or_default())),
            LogoAction::CopyUrl => {
                vermar_clipboard::set_text(&url)?;
                Ok(Done::Copied)
            }
            LogoAction::TogglePin => {
                inner.ensure_pinned();
                let mut pinned = Inner::lock(&inner.pinned);
                let message = if let Some(pos) = pinned.iter().position(|p| *p == id) {
                    pinned.remove(pos);
                    if i18n::is_en() {
                        format!("“{}” unpinned", logo.title)
                    } else {
                        format!("«{}» ya no está fijado", logo.title)
                    }
                } else {
                    pinned.insert(0, id);
                    if i18n::is_en() {
                        format!("“{}” pinned to top", logo.title)
                    } else {
                        format!("«{}» fijado arriba", logo.title)
                    }
                };
                inner.save_pinned(&pinned);
                Ok(Done::Message(message))
            }
            LogoAction::Save => {
                let svg = inner.svg_text(&url)?;
                let downloads = std::env::var_os("USERPROFILE")
                    .map(|h| PathBuf::from(h).join("Downloads"))
                    .ok_or_else(|| {
                        t(
                            "no se encontró la carpeta Descargas",
                            "Downloads folder not found",
                        )
                        .to_string()
                    })?;
                let name = file_name(&url);
                std::fs::write(downloads.join(&name), &svg).map_err(|e| {
                    if i18n::is_en() {
                        format!("could not save: {e}")
                    } else {
                        format!("no se pudo guardar: {e}")
                    }
                })?;
                Ok(Done::Message(if i18n::is_en() {
                    format!("Saved to Downloads: {name}")
                } else {
                    format!("Guardado en Descargas: {name}")
                }))
            }
            LogoAction::CopySvg | LogoAction::CopyOther | LogoAction::CopyWordmark => {
                let svg = inner.svg_text(&url)?;
                vermar_clipboard::set_text(&svg)?;
                Ok(Done::Copied)
            }
        }
    }
}

/// Ordena lo encontrado: por puntaje y nombre corto (o alfabético si no se
/// escribió nada).
fn sort_found(list: &mut [(u32, &Logo)], alphabetical: bool) {
    if alphabetical {
        list.sort_by_key(|(_, l)| l.title.to_lowercase());
    } else {
        list.sort_by_key(|(s, l)| (std::cmp::Reverse(*s), l.title.len()));
    }
}

fn new_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        // Una conexión para cada hilo, si no se cierran al sobrar.
        .max_idle_connections_per_host(DOWNLOADERS)
        .build()
        .into()
}

fn download(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let text = agent
        .get(url)
        .call()
        .map_err(|_| {
            t("sin conexión con svgl.app", "could not connect to svgl.app").to_string()
        })?
        .body_mut()
        .read_to_string()
        .map_err(|_| {
            t(
                "svgl.app devolvió algo que no se puede leer",
                "svgl.app returned an unreadable response",
            )
            .to_string()
        })?;
    if looks_like_svg(&text) {
        Ok(text)
    } else {
        Err(t("svgl.app no devolvió un SVG", "svgl.app did not return an SVG").into())
    }
}

/// Escribe sin dejar archivos a medias (se ven como imágenes rotas).
fn save(path: &Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Hilo de descargas: el catálogo y los SVG que se van mostrando.
fn work(inner: Arc<Inner>) {
    loop {
        match inner.next_job() {
            Job::Catalog => {
                let result = inner
                    .agent
                    .get(API)
                    .call()
                    .ok()
                    .and_then(|mut r| r.body_mut().read_to_string().ok())
                    .and_then(|t| parse_catalog(&t).filter(|l| !l.is_empty()).map(|l| (t, l)));
                let mut state = Inner::lock(&inner.catalog);
                match result {
                    Some((text, logos)) => {
                        if let Some(f) = &inner.catalog_file {
                            save(f, &text);
                        }
                        *Inner::lock(&inner.logos) = logos;
                        *state = Catalog::Ready;
                    }
                    // Si ya había catálogo (era una renovación), se sigue con él.
                    None if *state == Catalog::Ready => {}
                    None => {
                        *state = Catalog::Failed(
                            t(
                                "No se pudo bajar el catálogo de svgl.app (¿sin internet?)",
                                "Could not download the svgl.app catalog (offline?)",
                            )
                            .into(),
                        )
                    }
                }
            }
            Job::Svg(url) => {
                let path = inner.svg_path(&url);
                if let (Some(path), Ok(text)) = (&path, download(&inner.agent, &url)) {
                    save(path, &text);
                }
                let saved = path.is_some_and(|p| p.exists());
                Inner::lock(&inner.queue).finished(&url, saved, Instant::now());
                if !saved {
                    continue; // nada nuevo que dibujar; se reintenta más tarde
                }
            }
        }
        inner.changed.store(true, Ordering::SeqCst);
    }
}

/// El proveedor: solo el comando "SVG Logos" (la cuadrícula la maneja el
/// launcher con [`SvglControl`]).
pub struct SvglProvider {
    inner: Arc<Inner>,
}

impl SvglProvider {
    /// `cache`: carpeta de caché de Vermar (`%LOCALAPPDATA%\vermar`).
    pub fn new(cache: Option<PathBuf>) -> Self {
        let pinned_file = cache.as_ref().map(|c| c.join("svgl-pinned.txt"));
        let inner = Arc::new(Inner {
            logos: Mutex::new(Vec::new()),
            catalog: Mutex::new(Catalog::Missing),
            queue: Mutex::new(Queue::default()),
            more: Condvar::new(),
            agent: new_agent(),
            pinned: Mutex::new(Vec::new()),
            pinned_loaded: AtomicBool::new(pinned_file.is_none()),
            workers_started: AtomicBool::new(false),
            changed: AtomicBool::new(false),
            dark: AtomicBool::new(true),
            dir: cache.as_ref().map(|c| c.join("svgl")),
            catalog_file: cache.as_ref().map(|c| c.join("svgl.json")),
            pinned_file,
        });
        Self { inner }
    }

    pub fn control(&self) -> SvglControl {
        SvglControl {
            inner: self.inner.clone(),
        }
    }
}

fn open_item() -> ResultItem {
    ResultItem::new("svgl:open", "SVG Logos", Action::Custom(OPEN_MODE))
        .alt_title("Logos SVG")
        .icon(Icon::Builtin("svgl"))
        .command()
        .primary_label(t("Abrir", "Open"))
        .primary_icon("app")
}

/// `svgl texto` o `logo texto` → `Some("texto")`.
pub fn filter_of(raw: &str) -> Option<&str> {
    vermar_core::strip_prefix(raw, PREFIX).or_else(|| vermar_core::strip_prefix(raw, LONG_PREFIX))
}

impl Provider for SvglProvider {
    fn name(&self) -> &'static str {
        "svgl"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if !query.text.is_empty()
            && filter_of(query.raw).is_none()
            && let Some(s) = query.fuzzy.best_score([
                "SVG Logos",
                "Logos SVG",
                "svgl buscar logo logos marca svg iconos brand icons",
            ])
        {
            out.push(
                open_item()
                    .subtitle(t("Logos de marcas en SVG", "Brand logos in SVG"))
                    .score(score::FUZZY_BASE + s),
            );
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(open_item().subtitle("SVGL"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "svgl:open").then(|| open_item().subtitle("SVGL"))
    }

    fn run_custom(&mut self, _item: &ResultItem, _id: u32) -> Result<Outcome, String> {
        Ok(Outcome::SetQuery(format!("{PREFIX} ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
        {"id":582,"title":"GitHub","category":"Software",
         "route":{"light":"https://svgl.app/library/github_light.svg","dark":"https://svgl.app/library/github_dark.svg"},
         "wordmark":{"light":"https://svgl.app/library/github_wordmark_light.svg","dark":"https://svgl.app/library/github_wordmark_dark.svg"},
         "url":"https://github.com/"},
        {"id":1,"title":"Figma","category":["Design","Software"],"route":"https://svgl.app/library/figma.svg"},
        {"id":3,"title":"Blender","category":"Design","route":"https://svgl.app/library/blender.svg"},
        {"id":2,"sin":"título"}
    ]"#;

    fn control_with_sample() -> SvglControl {
        let p = SvglProvider::new(None);
        *p.inner.logos.lock().unwrap() = parse_catalog(SAMPLE).unwrap();
        *p.inner.catalog.lock().unwrap() = Catalog::Ready;
        p.control()
    }

    #[test]
    fn primero_lo_que_esta_en_pantalla() {
        let mut q = Queue::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let svg = |u: &str| Some(Job::Svg(u.to_string()));
        // Una pantalla, y después se bajó por la lista hasta otra.
        for u in ["a", "b", "c"] {
            assert!(q.want(u, at(0)));
        }
        for u in ["x", "y", "b"] {
            assert!(q.want(u, at(200)));
        }
        q.catalog = true;
        assert_eq!(q.next(), Some(Job::Catalog), "sin catálogo no hay nada");
        assert_eq!(q.next(), svg("x"), "lo de ahora, de arriba abajo");
        assert_eq!(q.next(), svg("y"));
        assert_eq!(q.next(), svg("b"), "seguía en pantalla");
        assert_eq!(q.next(), svg("a"), "al final, lo que ya se pasó");
        assert_eq!(q.next(), svg("c"));
        assert_eq!(q.next(), None);
    }

    #[test]
    fn no_baja_dos_veces_ni_insiste_si_falla() {
        let mut q = Queue::default();
        let start = Instant::now();
        assert!(q.want("a", start));
        q.next();
        assert!(!q.want("a", start), "ya se está bajando");
        q.finished("a", false, start);
        assert!(!q.want("a", start), "acaba de fallar");
        assert!(!q.retry(start));
        assert!(q.retry(start + RETRY_AFTER), "ya se puede volver a pedir");
        assert!(q.want("a", start + RETRY_AFTER));
    }

    #[test]
    fn lee_el_catalogo() {
        let logos = parse_catalog(SAMPLE).unwrap();
        assert_eq!(logos.len(), 3, "el que no tiene título se salta");
        assert_eq!(logos[0].title, "GitHub");
        assert!(logos[0].route.has_two());
        assert!(logos[0].route.pick(true).ends_with("github_dark.svg"));
        assert!(logos[0].wordmark.is_some());
        assert_eq!(logos[1].categories, ["Design", "Software"]);
        assert!(!logos[1].route.has_two());
    }

    #[test]
    fn secciones_como_raycast() {
        let c = control_with_sample();
        // Categorías de la más grande a la más chica.
        assert_eq!(
            c.categories(),
            [("Design".to_string(), 2), ("Software".to_string(), 2)]
        );
        // Todo: recientes arriba y cada logo en su primera categoría.
        let s = c.sections("", &LogoFilter::All, &[582]);
        let titles: Vec<&str> = s.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Usados recientemente", "Design", "Software"]);
        let design: Vec<&str> = s[1].cells.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(design, ["Blender", "Figma"]);
        // Con texto: una sola sección.
        let s = c.sections("git", &LogoFilter::All, &[]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].cells[0].title, "GitHub");
        // Por categoría: los que la tienen (aunque no sea la primera).
        let s = c.sections("", &LogoFilter::Category("Software".into()), &[]);
        let soft: Vec<&str> = s[0].cells.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(soft, ["Figma", "GitHub"]);
    }

    #[test]
    fn acciones_y_fijados() {
        let c = control_with_sample();
        let actions = c.actions(582);
        let labels: Vec<&str> = actions.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels[0], "Copiar SVG");
        assert!(labels.contains(&"Copiar logo con nombre"));
        assert_eq!(*labels.last().unwrap(), "Fijar");
        assert!(matches!(
            c.run(582, LogoAction::TogglePin),
            Ok(Done::Message(_))
        ));
        assert_eq!(c.sections("", &LogoFilter::Pinned, &[])[0].cells[0].id, 582);
        assert_eq!(c.actions(582).last().unwrap().0, "Quitar de fijados");
        // Figma no tiene versión con nombre ni dos variantes.
        let figma: Vec<LogoAction> = c.actions(1).into_iter().map(|(_, a)| a).collect();
        assert!(!figma.contains(&LogoAction::CopyWordmark));
        assert!(!figma.contains(&LogoAction::CopyOther));
    }

    #[test]
    fn nombres_de_archivo_seguros() {
        assert_eq!(
            file_name("https://svgl.app/library/github_dark.svg"),
            "github_dark.svg"
        );
        assert_eq!(file_name("https://x/a b?.svg"), "a_b_.svg");
    }

    #[test]
    fn reconoce_un_svg() {
        assert!(looks_like_svg("<svg xmlns='…'></svg>"));
        assert!(looks_like_svg("<?xml version='1.0'?><svg></svg>"));
        assert!(!looks_like_svg("<!DOCTYPE html><html>404</html>"));
    }

    #[test]
    fn prefijos() {
        assert_eq!(filter_of("svgl github"), Some("github"));
        assert_eq!(filter_of("logo "), Some(""));
        assert_eq!(filter_of("logos"), None);
    }

    #[test]
    fn textos_y_acciones_en_ingles() {
        use vermar_core::{ActionStyle, Lang};

        i18n::with_lang(Lang::En, || {
            let c = control_with_sample();
            let s = c.sections("", &LogoFilter::All, &[582]);
            let titles: Vec<&str> = s.iter().map(|s| s.title.as_str()).collect();
            assert_eq!(titles, ["Recently Used", "Design", "Software"]);

            let s = c.sections("git", &LogoFilter::All, &[]);
            assert_eq!(s[0].title, "Results");

            let labels: Vec<String> = c.actions(582).into_iter().map(|(l, _)| l).collect();
            assert_eq!(
                labels,
                [
                    "Copy SVG",
                    "Copy Light Background Version",
                    "Copy Wordmark SVG",
                    "Save to Downloads",
                    "Copy SVG URL",
                    "Open Brand Website",
                    "Pin",
                ]
            );
            c.set_dark(false);
            assert_eq!(c.actions(582)[1].0, "Copy Dark Background Version");

            assert_eq!(
                c.run(582, LogoAction::TogglePin),
                Ok(Done::Message("“GitHub” pinned to top".into()))
            );
            assert_eq!(c.sections("", &LogoFilter::Pinned, &[])[0].title, "Pinned");
            assert_eq!(c.actions(582).last().unwrap().0, "Unpin");
            assert_eq!(
                c.run(582, LogoAction::TogglePin),
                Ok(Done::Message("“GitHub” unpinned".into()))
            );

            let mut p = SvglProvider::new(None);
            let mut fuzzy = Fuzzy::new();
            fuzzy.set_query("svg logos");
            let mut q = Query {
                text: "svg logos",
                raw: "svg logos",
                fuzzy: &mut fuzzy,
            };
            let mut out = Vec::new();
            p.query(&mut q, &mut out);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].title, "SVG Logos");
            assert_eq!(out[0].alt_title.as_deref(), Some("Logos SVG"));
            assert_eq!(out[0].subtitle, "Brand logos in SVG");
            assert!(out[0].is_command);
            assert_eq!(out[0].kind, "Command");
            assert_eq!(out[0].primary_label, Some("Open"));
            assert_eq!(out[0].primary_style, ActionStyle::icon("app"));
        });
    }

    #[test]
    fn clear_failed_limpia_solo_fallos() {
        let p = SvglProvider::new(None);
        let c = p.control();
        *p.inner.catalog.lock().unwrap() = Catalog::Failed("error".into());
        c.clear_failed();
        assert_eq!(*p.inner.catalog.lock().unwrap(), Catalog::Missing);

        *p.inner.catalog.lock().unwrap() = Catalog::Ready;
        c.clear_failed();
        assert_eq!(*p.inner.catalog.lock().unwrap(), Catalog::Ready);
    }
}
