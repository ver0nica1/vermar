//! La Tienda (como la Store de Raycast): unificada en dos secciones:
//!
//! 1. **Vermar** (siempre arriba): herramientas nativas hechas en Rust que
//!    vienen dentro del `.exe` (Spotify, Colores, SVG Logos…; las que tienen
//!    [`StoreInfo`]). Instalar una la prende y desinstalarla la apaga.
//! 2. **Extensiones de Raycast** (debajo): catálogo compatible con Windows del
//!    fork `ver0nica1/raycast-extensions`. Al instalar una se descarga desde
//!    GitHub, pasa por el instalador del puente (`bridge/install.js`) y sus
//!    comandos aparecen al instante en la búsqueda de Vermar.
//!
//! `store ` (o `tienda `) muestra filas de dos líneas (título y descripción),
//! ícono, estado, categoría y avatar de GitHub del creador. Enter abre la
//! página de detalle al estilo Raycast (capturas, descripción, comandos con
//! explicación, README y colaboradores).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, VecModel};
use vermar_core::{
    Action, ActionStyle, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, i18n, score,
    strip_prefix, t,
};
use vermar_extensions::catalog::{self, CatalogEntry};
use vermar_extensions::metadata::{self, Info, Person};
use vermar_extensions::{Extension, Mode, downloads, login};

use crate::tools::{self, StoreInfo, TOOLS, Tool};
use crate::{APP, App, CategoryRow, StoreDetail, StoreLine, StorePerson, StoreShot, Toast};

/// Marcas de `kind` que la fila de la tienda dibuja como ícono en vez de
/// texto (deben coincidir con launcher.slint).
const STORE_INSTALLED: &str = "@installed";
const STORE_INSTALL: &str = "@install";

/// Índices de filtro especiales en la Tienda (4.. = cada categoría).
const FILTER_ALL: usize = 0;
const FILTER_INSTALLED: usize = 1;
const FILTER_VERMAR: usize = 2;
const FILTER_RAYCAST: usize = 3;
const FILTER_CATEGORY_OFFSET: usize = 4;

/// Desempate dentro de la misma puntuación (cabe en 14 bits).
const TIE_MAX: u32 = 16_383;
const RAYCAST_TIE_MAX: u32 = 16_000;

/// Categorías: (nombre ES, nombre EN, ícono del filtro).
pub const CATEGORIES: [(&str, &str, &str); 6] = [
    ("Productividad", "Productivity", "productivity"),
    ("Sistema", "System", "system"),
    ("Desarrollo", "Development", "development"),
    ("Diseño", "Design", "design"),
    ("Multimedia", "Media", "media"),
    ("Internet", "Internet", "internet"),
];

fn category_name(index: usize) -> &'static str {
    CATEGORIES
        .get(index)
        .map_or(t("Productividad", "Productivity"), |(es, en, _)| t(es, en))
}

fn category_icon(index: usize) -> &'static str {
    CATEGORIES.get(index).map_or("", |(_, _, icon)| icon)
}
pub const SYSTEM: usize = 1;
pub const DEVELOPMENT: usize = 2;
pub const DESIGN: usize = 3;
pub const MEDIA: usize = 4;
pub const INTERNET: usize = 5;

/// Lo que hay de Vermar en la Tienda: (índice en [`TOOLS`], herramienta, info).
fn catalog() -> impl Iterator<Item = (usize, &'static Tool, &'static StoreInfo)> {
    TOOLS
        .iter()
        .enumerate()
        .filter(|(_, t)| tools::available(t.id))
        .filter_map(|(i, t)| t.store.as_ref().map(|s| (i, t, s)))
}

/// La herramienta `index` de [`TOOLS`], si está en la Tienda.
fn store_tool(index: usize) -> Option<(&'static Tool, &'static StoreInfo)> {
    let tool = TOOLS.get(index)?;
    Some((tool, tool.store.as_ref()?))
}

/// Ícono de la categoría de una fila de la Tienda (`store:<id>` o
/// `store-ext:<slug>`), o vacío.
pub fn category_icon_of(key: &str) -> &'static str {
    if let Some(id) = key.strip_prefix("store:") {
        return catalog()
            .find(|(_, t, _)| t.id == id)
            .map_or("", |(_, _, info)| category_icon(info.category));
    }
    if let Some(slug) = key.strip_prefix("store-ext:") {
        let cat = catalog::find(slug).map_or(0, CatalogEntry::primary_category);
        return category_icon(cat);
    }
    ""
}

/// Descargas en Raycast de una fila de la Tienda («553,4 mil»), o vacío.
pub fn downloads_of(key: &str) -> String {
    key.strip_prefix("store-ext:")
        .and_then(catalog::find)
        .map(|e| downloads::ranking().of(e))
        .filter(|n| *n > 0)
        .map_or_else(String::new, i18n::format_compact)
}

/// Creador de una fila de la Tienda: `(nombre, url_avatar_github, es_vermar)`.
pub fn author_of(key: &str) -> Option<(String, Option<String>, bool)> {
    if key.starts_with("store:") {
        return Some(("Vermar".into(), None, true));
    }
    if let Some(slug) = key.strip_prefix("store-ext:") {
        let entry = catalog::find(slug)?;
        if entry.author.is_empty() {
            return None;
        }
        return Some((entry.author.clone(), entry.author_avatar_url(), false));
    }
    None
}

// ---------------------------------------------------------------------------
// Filtro de categorías
// ---------------------------------------------------------------------------

thread_local! {
    /// Filtro elegido: 0 = todas, 1 = instaladas, 2.. = cada categoría.
    static FILTER: Cell<usize> = const { Cell::new(0) };
    /// Extensiones de Raycast que se están descargando/instalando ahora.
    static INSTALLING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// Por qué no se puede instalar una extensión de Raycast.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Blocked {
    /// Vermar ya trae una que hace lo mismo (índice en [`TOOLS`]) y está instalada.
    InVermar(usize),
    /// Inicia sesión a través de Raycast.
    Unsupported,
}

impl Blocked {
    fn of(config: &crate::config::Config, slug: &str) -> Option<Blocked> {
        if let Some(index) = tools::replacement_of(config, slug) {
            return Some(Blocked::InVermar(index));
        }
        let oauth = catalog::find(slug).is_some_and(|e| e.needs_oauth);
        (oauth && login::find(slug).is_none()).then_some(Blocked::Unsupported)
    }

    fn label(self) -> &'static str {
        match self {
            Blocked::InVermar(_) => t("Ya la tienes en Vermar", "You have it in Vermar"),
            Blocked::Unsupported => t("Todavía no compatible", "Not supported yet"),
        }
    }
}

fn is_installing(slug: &str) -> bool {
    INSTALLING.with(|set| set.borrow().contains(slug))
}

/// Los filtros del selector: (texto, ícono). El índice aquí coincide con
/// [`FILTER_ALL`], [`FILTER_INSTALLED`], [`FILTER_VERMAR`], [`FILTER_RAYCAST`]
/// y `FILTER_CATEGORY_OFFSET + i`.
pub fn filters() -> Vec<(String, &'static str)> {
    let mut list = vec![
        (t("Todas las categorías", "All Categories").to_string(), "store-all"),
        (t("Instaladas", "Installed").to_string(), "installed"),
        ("Vermar".to_string(), "vermar"),
        ("Raycast".to_string(), "raycast"),
    ];
    // Sin contadores, como en Raycast: la lista queda más limpia.
    for (es, en, icon) in CATEGORIES.iter() {
        list.push((t(es, en).to_string(), *icon));
    }
    list
}

pub fn filter() -> usize {
    FILTER.with(Cell::get)
}

pub fn set_filter(index: usize) {
    FILTER.with(|f| f.set(index.min(CATEGORIES.len() + FILTER_CATEGORY_OFFSET - 1)));
}

/// El selector de filtros con los que coinciden con `text` (para la UI):
/// Todas las categorías, Instaladas — (línea) — Vermar, Raycast — (línea) — categorías.
pub fn filter_rows(text: &str) -> ModelRc<CategoryRow> {
    let text = text.trim();
    let mut fuzzy = Fuzzy::new();
    fuzzy.set_query(text);
    let rows: Vec<CategoryRow> = filters()
        .into_iter()
        .enumerate()
        .filter(|(_, (label, _))| text.is_empty() || fuzzy.score(label).is_some())
        .map(|(i, (label, icon))| CategoryRow {
            label: label.into(),
            icon: icon.into(),
            index: i as i32,
            ..Default::default()
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn section_heading(filter: usize, searching: bool) -> &'static str {
    if searching {
        return t("Resultados", "Results");
    }
    match filter {
        FILTER_ALL => t("Todas las extensiones", "All Extensions"),
        FILTER_INSTALLED => t("Instaladas", "Installed"),
        FILTER_VERMAR => "Vermar",
        FILTER_RAYCAST => "Raycast",
        f => CATEGORIES
            .get(f - FILTER_CATEGORY_OFFSET)
            .map_or(t("Todas las extensiones", "All Extensions"), |(es, en, _)| t(es, en)),
    }
}

// ---------------------------------------------------------------------------
// El proveedor (la lista)
// ---------------------------------------------------------------------------

pub const PREFIX: &str = "store";
const LONG_PREFIX: &str = "tienda";
/// Acciones de herramientas de Vermar: `DETAILS + i` y `TOGGLE + i`.
const DETAILS: u32 = 0;
const TOGGLE: u32 = 1000;
const OPEN: u32 = 9999;
/// Acciones de extensiones de Raycast (usan el slug de `item.key`).
const EXT_DETAILS: u32 = 20_000;
const EXT_TOGGLE: u32 = 20_001;
const EXT_OPEN: u32 = 20_002;

pub fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

fn open_item() -> ResultItem {
    ResultItem::new("store:open", t("Tienda", "Store"), Action::Custom(OPEN))
        .alt_title(t("Store", "Tienda"))
        .subtitle(t("Instala o quita extensiones", "Install or remove extensions"))
        .command()
        .primary_label(t("Abrir", "Open"))
        .primary_icon("store")
        .icon(Icon::Builtin("store"))
}

pub struct StoreProvider;

impl Provider for StoreProvider {
    fn name(&self) -> &'static str {
        "store"
    }

    fn claims(&self, raw: &str) -> bool {
        filter_of(raw).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let Some(text) = filter_of(query.raw) else {
            if !query.text.is_empty()
                && let Some(s) = query
                    .fuzzy
                    .best_score(["Tienda", "Store", "store tienda extensiones extensions instalar install uninstall"])
            {
                out.push(open_item().score(score::FUZZY_BASE + s));
            }
            return;
        };
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        let config = app.config.borrow().clone();
        let filter = filter();
        let text_lower = text.to_lowercase();
        let section = section_heading(filter, !text.is_empty());
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(text);

        // 1. Extensiones nativas de Vermar.
        if filter != FILTER_RAYCAST {
            for (n, (i, tool, info)) in catalog().enumerate() {
                let installed = tools::is_active(&config, tool.id);
                let shown = match filter {
                    FILTER_ALL | FILTER_VERMAR => true,
                    FILTER_INSTALLED => installed,
                    f => info.category == f - FILTER_CATEGORY_OFFSET,
                };
                if !shown {
                    continue;
                }
                let s = if text.is_empty() {
                    0
                } else {
                    match score_store_match(
                        &mut fuzzy,
                        &text_lower,
                        &[tool.title(), tool.name, tool.name_en, tool.id],
                        &[tool.desc(), tool.description, tool.description_en, info.keywords],
                    ) {
                        Some(s) => s,
                        None => continue,
                    }
                };
                let tie = TIE_MAX.saturating_sub(n as u32);
                out.push(
                    ResultItem::new(
                        format!("store:{}", tool.id),
                        tool.title(),
                        Action::Custom(DETAILS + i as u32),
                    )
                    .subtitle(tool.desc())
                    .section(section)
                    .kind(if installed {
                        STORE_INSTALLED
                    } else {
                        STORE_INSTALL
                    })
                    .primary_label(t("Ver detalles", "View Details"))
                    .primary_icon("info")
                    .no_usage()
                    .icon(Icon::Builtin(tool.glyph))
                    .score(score::TOP + (s.min(65_535) << 14) + tie)
                    .extra_styled(
                        if installed {
                            t("Desinstalar", "Uninstall")
                        } else {
                            t("Instalar", "Install")
                        },
                        Action::Custom(TOGGLE + i as u32),
                        if installed {
                            ActionStyle::danger("trash", 3)
                        } else {
                            ActionStyle::new("store", 1)
                        },
                    ),
                );
            }
        }

        // 2. Extensiones de Raycast del fork.
        if filter == FILTER_VERMAR {
            return;
        }
        let installed_exts = app.extensions.installed();
        let installed_map: HashMap<&str, &Extension> = installed_exts
            .iter()
            .map(|e| (e.name.as_str(), e))
            .collect();
        let mut seen_slugs: HashSet<&str> = HashSet::new();

        for (n, entry) in downloads::ranking().entries.iter().copied().enumerate() {
            seen_slugs.insert(entry.slug.as_str());
            let local = installed_map.get(entry.slug.as_str()).copied();
            let installed = local.is_some();
            let shown = match filter {
                FILTER_ALL | FILTER_RAYCAST => true,
                FILTER_INSTALLED => installed,
                f => entry.in_category(f - FILTER_CATEGORY_OFFSET),
            };
            if !shown {
                continue;
            }
            let s = if text.is_empty() {
                0
            } else {
                match score_raycast_entry(&mut fuzzy, entry, &text_lower) {
                    Some(s) => s,
                    None => continue,
                }
            };
            let busy = is_installing(&entry.slug);
            let blocked = if installed { None } else { Blocked::of(&config, &entry.slug) };
            let icon = local
                .and_then(|e| e.icon.as_ref())
                .map(|p| Icon::Image(p.to_string_lossy().into_owned()))
                .or_else(|| entry.icon_url().map(Icon::Image))
                .unwrap_or(Icon::Builtin("store"));
            let tie = RAYCAST_TIE_MAX.saturating_sub(n as u32);
            let mut item = ResultItem::new(
                format!("store-ext:{}", entry.slug),
                &entry.title,
                Action::Custom(EXT_DETAILS),
            )
            .subtitle(&entry.description)
            .section(section)
            .kind(if busy {
                t("Instalando…", "Installing…")
            } else if installed {
                STORE_INSTALLED
            } else if let Some(blocked) = blocked {
                blocked.label()
            } else {
                STORE_INSTALL
            })
            .primary_label(t("Ver detalles", "View Details"))
            .primary_icon("info")
            .no_usage()
            .icon(icon)
            .score(score::TOP + (s.min(65_535) << 14) + tie);

            if !busy {
                if let Some(ext) = local
                    && let Some(cmd) = ext.commands.iter().find(|c| c.mode != Mode::MenuBar)
                {
                    let label = if i18n::is_en() {
                        format!("Open “{}”", cmd.title)
                    } else {
                        format!("Abrir «{}»", cmd.title)
                    };
                    item = item.extra_styled(label, Action::Custom(EXT_OPEN), ActionStyle::new("app", 1));
                }
                let toggle = match blocked {
                    _ if installed => {
                        Some((t("Desinstalar", "Uninstall"), ActionStyle::danger("trash", 3)))
                    }
                    None => Some((t("Instalar", "Install"), ActionStyle::new("store", 1))),
                    Some(Blocked::InVermar(_)) => {
                        Some((t("Ver la de Vermar", "View Vermar's"), ActionStyle::new("store", 1)))
                    }
                    Some(Blocked::Unsupported) => None,
                };
                if let Some((label, style)) = toggle {
                    item = item.extra_styled(label, Action::Custom(EXT_TOGGLE), style);
                }
            }
            item = item.extra_styled(
                t("Ver en GitHub", "View on GitHub"),
                Action::Open(entry.github_url()),
                ActionStyle::new("web", 2),
            );
            out.push(item);
        }

        // Extensiones instaladas a mano que no están en el catálogo.
        let extra_base = catalog::entries().len();
        for (k, ext) in installed_exts
            .iter()
            .filter(|e| !seen_slugs.contains(e.name.as_str()))
            .enumerate()
        {
            let shown = matches!(
                filter,
                FILTER_ALL | FILTER_INSTALLED | FILTER_RAYCAST | FILTER_CATEGORY_OFFSET
            );
            if !shown {
                continue;
            }
            let s = if text.is_empty() {
                0
            } else {
                match score_store_match(
                    &mut fuzzy,
                    &text_lower,
                    &[ext.title.as_str(), ext.name.as_str()],
                    &[ext.description.as_str()],
                ) {
                    Some(s) => s,
                    None => continue,
                }
            };
            let icon = ext
                .icon
                .as_ref()
                .map(|p| Icon::Image(p.to_string_lossy().into_owned()))
                .unwrap_or(Icon::Builtin("store"));
            let tie = RAYCAST_TIE_MAX.saturating_sub((extra_base + k) as u32);
            let mut item = ResultItem::new(
                format!("store-ext:{}", ext.name),
                &ext.title,
                Action::Custom(EXT_DETAILS),
            )
            .subtitle(&ext.description)
            .section(section)
            .kind(STORE_INSTALLED)
            .primary_label(t("Ver detalles", "View Details"))
            .primary_icon("info")
            .no_usage()
            .icon(icon)
            .score(score::TOP + (s.min(65_535) << 14) + tie);
            if let Some(cmd) = ext.commands.iter().find(|c| c.mode != Mode::MenuBar) {
                let label = if i18n::is_en() {
                    format!("Open “{}”", cmd.title)
                } else {
                    format!("Abrir «{}»", cmd.title)
                };
                item = item.extra_styled(label, Action::Custom(EXT_OPEN), ActionStyle::new("app", 1));
            }
            item = item.extra_styled(
                t("Desinstalar", "Uninstall"),
                Action::Custom(EXT_TOGGLE),
                ActionStyle::danger("trash", 3),
            );
            out.push(item);
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(open_item().subtitle("Vermar"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "store:open").then(|| open_item().subtitle("Vermar"))
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        if id == OPEN {
            return Ok(Outcome::SetQuery(format!("{PREFIX} ")));
        }
        if id == EXT_DETAILS || id == EXT_TOGGLE || id == EXT_OPEN {
            let Some(slug) = item.key.strip_prefix("store-ext:").map(str::to_string) else {
                return Ok(Outcome::Message(String::new()));
            };
            slint::Timer::single_shot(Duration::ZERO, move || match id {
                EXT_DETAILS => show_ext_details(&slug),
                EXT_TOGGLE => toggle_extension(&slug),
                EXT_OPEN => open_ext_first_command(&slug),
                _ => {}
            });
            return Ok(Outcome::Message(String::new()));
        }
        // Lo demás toca la interfaz y config.toml: después de soltar el motor
        // (que está ejecutando esta acción).
        let (toggle, index) = if id >= TOGGLE {
            (true, (id - TOGGLE) as usize)
        } else {
            (false, (id - DETAILS) as usize)
        };
        slint::Timer::single_shot(Duration::ZERO, move || {
            if toggle {
                toggle_tool(index);
            } else {
                show_details(index);
            }
        });
        Ok(Outcome::Message(String::new()))
    }
}

/// Puntaje justo y unificado para buscar tanto en Vermar como en Raycast:
/// coincidencia exacta en el título > empieza por el texto > aparece en el
/// título > coincidencia difusa en el título > solo descripción/palabras clave.
fn score_store_match(
    fuzzy: &mut Fuzzy,
    query_lower: &str,
    titles: &[&str],
    others: &[&str],
) -> Option<u32> {
    if let Some(s) = fuzzy.best_score(titles.iter().copied()) {
        let mut best_bonus = 20_000u32;
        for t in titles {
            let lower = t.to_lowercase();
            if lower == query_lower {
                best_bonus = best_bonus.max(55_000);
            } else if lower.starts_with(query_lower) {
                best_bonus = best_bonus.max(40_000);
            } else if lower.contains(query_lower) {
                best_bonus = best_bonus.max(30_000);
            }
        }
        return Some((best_bonus + s.min(9_999)).min(65_535));
    }
    fuzzy
        .best_score(others.iter().copied())
        .map(|s| s.min(19_999))
}

fn score_raycast_entry(fuzzy: &mut Fuzzy, entry: &CatalogEntry, query_lower: &str) -> Option<u32> {
    if let Some(s) = score_store_match(
        fuzzy,
        query_lower,
        &[entry.title.as_str(), entry.slug.as_str()],
        &[entry.description.as_str(), entry.author.as_str()],
    ) {
        return Some(s);
    }
    let mut best: Option<u32> = None;
    for cmd in &entry.commands {
        if let Some(cs) = fuzzy.score(&cmd.title) {
            best = Some(best.map_or(cs, |b| b.max(cs)));
        }
    }
    best.map(|s| s.min(19_999))
}

// ---------------------------------------------------------------------------
// Página de detalle e instalar
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq)]
enum DetailTarget {
    Tool(usize),
    Extension(String),
}

thread_local! {
    /// Elemento de la página de detalle abierta (herramienta de Vermar o extensión de Raycast).
    static DETAIL: RefCell<Option<DetailTarget>> = const { RefCell::new(None) };
    /// Cuándo se pasó de una extensión repetida a la de Vermar: un doble Enter
    /// (o doble clic) no debe desinstalarla.
    static SWITCHED: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
}

fn rgb_color(rgb: u32) -> Color {
    Color::from_rgb_u8(
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
    )
}

/// Prefijo directo para abrir un comando nativo desde la barra principal
/// (solo los que de verdad entran al escribir `<prefijo> `). Vacío para
/// comandos normales que se buscan por su nombre.
fn native_command_how(key: &str) -> &'static str {
    match key {
        "processes:open" => "k",
        "translate:open" => "tr",
        "projects:open" => "code",
        "colors:organize" => "color",
        "svgl:open" => "svgl",
        "gfonts:open" => "gf",
        "spotify:open" => "sp",
        "zoom:open" => "zoom",
        _ => "",
    }
}

/// Descripción clara de cada comando nativo de Vermar (para la página de
/// detalle de la Tienda, al estilo de Raycast).
fn native_command_description(key: &str) -> &'static str {
    match key {
        // Cerrar procesos
        "processes:open" => t(
            "Muestra las aplicaciones y procesos abiertos con su uso de memoria y CPU para cerrarlos rápido.",
            "Lists running apps and processes with memory and CPU usage so you can close them quickly.",
        ),
        // Traducir
        "translate:open" => t(
            "Traduce palabras o frases en vivo mientras escribes, con pronunciación y audio.",
            "Translate words or phrases live as you type, with pronunciation and audio playback.",
        ),
        "translate:form" => t(
            "Abre un formulario amplio para escribir o pegar textos largos y traducirlos entre idiomas.",
            "Opens a larger form to write or paste longer text and translate between languages.",
        ),
        "translate:quick" => t(
            "Traduce lo que escribas o tengas seleccionado a varios idiomas al mismo tiempo.",
            "Translate what you type or have selected into multiple languages at once.",
        ),
        "translate:instant-copy" => t(
            "Traduce al instante el texto que tengas seleccionado y copia el resultado al portapapeles.",
            "Instantly translate selected text and copy the result to the clipboard.",
        ),
        "translate:instant-paste" => t(
            "Traduce el texto seleccionado y lo reemplaza pegando la traducción directamente.",
            "Translate selected text and replace it by pasting the translation directly.",
        ),
        "translate:instant-view" => t(
            "Traduce el texto seleccionado y muestra el resultado en pantalla sin salir de tu ventana.",
            "Translate selected text and display the result on screen without leaving your window.",
        ),
        // Proyectos
        "projects:open" => t(
            "Busca y abre tus proyectos recientes de VS Code, Cursor, Antigravity y otros editores.",
            "Search and open your recent projects from VS Code, Cursor, Antigravity, and other editors.",
        ),
        // Colores
        "colors:pick" => t(
            "Activa el gotero para tomar el color de cualquier píxel en la pantalla y copiar su código.",
            "Opens the eyedropper to pick any pixel color from your screen and copy its code.",
        ),
        "colors:extract" => t(
            "Saca la paleta de colores principales de una imagen desde el portapapeles o un archivo.",
            "Extract the main color palette from an image in your clipboard or a file.",
        ),
        "colors:organize" => t(
            "Explora, agrupa y copia todos los colores que has guardado con sus formatos.",
            "Browse, group, and copy all your saved colors in any supported format.",
        ),
        "colors:favorites" => t(
            "Accede rápidamente a los colores que marcaste como favoritos.",
            "Quickly access colors you've marked as favorites.",
        ),
        "colors:convert" => t(
            "Escribe un color y conviértelo al instante entre HEX, RGB, HSL, OKLCH, LCH y Display P3.",
            "Type a color and convert it instantly between HEX, RGB, HSL, OKLCH, LCH, and Display P3.",
        ),
        "colors:names" => t(
            "Busca colores por su nombre en español o inglés y copia su código.",
            "Search colors by name in Spanish or English and copy their code.",
        ),
        "colors:wheel" => t(
            "Explora tonos y combinaciones visuales en una rueda de colores interactiva.",
            "Explore hues and visual palettes on an interactive color wheel.",
        ),
        // SVG Logos
        "svgl:open" => t(
            "Busca logos oficiales de marcas en svgl.app y copia su código SVG en versión clara u oscura.",
            "Search official brand logos on svgl.app and copy their light or dark SVG code.",
        ),
        // Google Fonts
        "gfonts:open" => t(
            "Explora el catálogo de Google Fonts con vista previa real y copia su enlace o CSS.",
            "Browse the Google Fonts catalog with live previews and copy its HTML link or CSS.",
        ),
        // Spotify
        "spotify:open" => t(
            "Mira la canción que suena ahora, su portada, progreso, playlists y controles rápidos.",
            "View the currently playing track, cover art, progress, playlists, and quick controls.",
        ),
        "spotify:current" => t(
            "Muestra el título y artista de la canción actual y abre la vista de Ahora suena.",
            "Shows the current track title and artist and opens the Now Playing view.",
        ),
        "spotify:just-play" => t(
            "Escribe una canción, artista o álbum y empieza a reproducir el primer resultado al instante.",
            "Type a song, artist, or album and immediately start playing the top match.",
        ),
        "spotify:dj" => t(
            "Inicia tu sesión de Spotify DJ personalizada con un solo comando.",
            "Start your personalized Spotify DJ session with a single command.",
        ),
        "spotify:playpause" => t(
            "Reproduce o pausa la canción o episodio actual.",
            "Play or pause the current song or episode.",
        ),
        "spotify:next" => t(
            "Salta a la siguiente canción o episodio.",
            "Skip to the next song or episode.",
        ),
        "spotify:previous" => t(
            "Vuelve a la canción o episodio anterior.",
            "Go back to the previous song or episode.",
        ),
        "spotify:shuffle" => t(
            "Activa o desactiva la reproducción aleatoria.",
            "Toggle shuffle playback on or off.",
        ),
        "spotify:repeat" => t(
            "Cambia el modo de repetición (desactivado, lista o canción).",
            "Cycle repeat mode (off, playlist, or track).",
        ),
        "spotify:restart" => t(
            "Reinicia la canción actual desde el principio.",
            "Restart the current song from the beginning.",
        ),
        "spotify:forward" => t(
            "Adelanta la reproducción 15 segundos.",
            "Skip playback forward by 15 seconds.",
        ),
        "spotify:back" => t(
            "Retrocede la reproducción 15 segundos.",
            "Skip playback backward by 15 seconds.",
        ),
        "spotify:volume-up" => t(
            "Sube el volumen de reproducción de Spotify.",
            "Turn Spotify playback volume up.",
        ),
        "spotify:volume-down" => t(
            "Baja el volumen de reproducción de Spotify.",
            "Turn Spotify playback volume down.",
        ),
        "spotify:volume-0" => t(
            "Silencia el volumen de Spotify (0 %).",
            "Mute Spotify playback volume (0%).",
        ),
        "spotify:volume-25" => t(
            "Ajusta el volumen de Spotify al 25 %.",
            "Set Spotify volume to 25%.",
        ),
        "spotify:volume-50" => t(
            "Ajusta el volumen de Spotify al 50 %.",
            "Set Spotify volume to 50%.",
        ),
        "spotify:volume-75" => t(
            "Ajusta el volumen de Spotify al 75 %.",
            "Set Spotify volume to 75%.",
        ),
        "spotify:volume-100" => t(
            "Ajusta el volumen de Spotify al máximo (100 %).",
            "Set Spotify volume to maximum (100%).",
        ),
        "spotify:volume" => t(
            "Escribe un porcentaje del 0 al 100 para fijar el volumen exacto de Spotify.",
            "Enter a percentage from 0 to 100 to set the exact Spotify volume.",
        ),
        "spotify:copy-url" => t(
            "Copia al portapapeles el enlace de Spotify de la canción que suena.",
            "Copy the Spotify link for the currently playing track.",
        ),
        "spotify:copy-embed" => t(
            "Copia el código HTML listo para incrustar la canción actual en una web.",
            "Copy the ready-to-use HTML embed code for the current track.",
        ),
        "spotify:copy-song" => t(
            "Copia el nombre del artista y título de la canción actual.",
            "Copy the artist and title of the current track.",
        ),
        "spotify:like" => t(
            "Guarda la canción actual en tus Me gusta de Spotify.",
            "Save the current track to your Spotify Liked Songs.",
        ),
        "spotify:unlike" => t(
            "Quita la canción actual de tus Me gusta de Spotify.",
            "Remove the current track from your Spotify Liked Songs.",
        ),
        "spotify:add" => t(
            "Elige una de tus playlists para agregar la canción que suena.",
            "Choose one of your playlists to add the currently playing track.",
        ),
        "spotify:remove" => t(
            "Quita la canción actual de cualquiera de tus playlists donde esté guardada.",
            "Remove the current track from any of your playlists containing it.",
        ),
        "spotify:radio" => t(
            "Crea e inicia una radio con música parecida a la canción actual.",
            "Start a radio station with music similar to the current track.",
        ),
        "spotify:search" => t(
            "Busca canciones, artistas, álbumes, playlists y podcasts directamente en Spotify.",
            "Search songs, artists, albums, playlists, and podcasts directly in Spotify.",
        ),
        "spotify:library" => t(
            "Explora tus canciones guardadas, playlists, álbumes, artistas y podcasts.",
            "Browse your liked songs, playlists, albums, artists, and podcasts.",
        ),
        "spotify:queue" => t(
            "Mira las próximas canciones en la cola y salta directo a cualquiera.",
            "View upcoming tracks in your queue and jump directly to any of them.",
        ),
        "spotify:devices" => t(
            "Elige en qué dispositivo activo (PC, celular, parlante) quieres reproducir.",
            "Choose which active device (PC, phone, speaker) to play on.",
        ),
        "spotify:lyrics" => t(
            "Muestra la letra sincronizada de la canción actual y permite saltar a cualquier verso.",
            "Display synced lyrics for the current track and jump to any line.",
        ),
        // Zoom
        "zoom:join" => t(
            "Pega el enlace, la invitación completa o el número y entra a la reunión.",
            "Paste the link, the full invitation, or the number and join the meeting.",
        ),
        "zoom:start" => t(
            "Empieza una reunión nueva con la sesión de Zoom de tu navegador.",
            "Start a new meeting with your browser's Zoom account.",
        ),
        "zoom:schedule" => t(
            "Abre la página de Zoom para programar una reunión.",
            "Open Zoom's page to schedule a meeting.",
        ),
        "zoom:upcoming" => t(
            "Abre en Zoom la lista de tus próximas reuniones.",
            "Open your list of upcoming meetings in Zoom.",
        ),
        "zoom:open" => t(
            "Busca entre las reuniones que guardaste con un nombre y entra.",
            "Search the meetings you saved with a name and join.",
        ),
        "zoom:save" => t(
            "Ponle nombre a una reunión que se repite para entrar escribiéndolo.",
            "Name a recurring meeting so you can join by typing it.",
        ),
        _ => "",
    }
}

fn glyph_of(icon: &Icon, fallback: &str) -> String {
    match icon {
        Icon::Builtin(name) => (*name).to_string(),
        _ => fallback.to_string(),
    }
}

/// Del catálogo solo se sabe el usuario; se toma como si fuera el de GitHub.
fn person_from_github(handle: &str, avatar_px: u32) -> StorePerson {
    let avatar = catalog::github_avatar_url(handle);
    store_person(handle, catalog::github_profile_url(handle), avatar.as_slice(), avatar_px)
}

fn person_from_info(p: &Person, avatar_px: u32) -> StorePerson {
    store_person(&p.name, p.profile_url(), &p.avatar_urls(), avatar_px)
}

fn store_person(name: &str, url: String, avatar_urls: &[String], avatar_px: u32) -> StorePerson {
    let (initial, color) = crate::icons::initial_avatar(name);
    let avatar = vermar_extensions::images::first_remote(avatar_urls)
        .and_then(|p| crate::icons::load_icon_image(&p, avatar_px, true, false));
    let (avatar, has_avatar) = match avatar {
        Some(img) => (img, true),
        None => (Image::default(), false),
    };
    StorePerson {
        name: name.into(),
        url: url.into(),
        avatar,
        has_avatar,
        initial: initial.into(),
        color: rgb_color(color),
        vermar: false,
    }
}

fn detail_of_tool(app: &App, index: usize) -> Option<StoreDetail> {
    let (tool, info) = store_tool(index)?;
    let installed = tools::is_active(&app.config.borrow(), tool.id);
    let real_commands = app.engine.borrow_mut().tool_commands(index);
    let rows: Vec<StoreLine> = real_commands
        .iter()
        .map(|c| StoreLine {
            title: c.title.as_str().into(),
            description: native_command_description(&c.key).into(),
            how: native_command_how(&c.key).into(),
            glyph: glyph_of(&c.icon, tool.glyph).into(),
            icon: Image::default(),
            has_icon: false,
        })
        .collect();
    let cat_name = category_name(info.category);
    let cat_icon = category_icon(info.category);
    Some(StoreDetail {
        name: tool.title().into(),
        author: "Vermar".into(),
        author_url: SharedString::new(),
        author_avatar: Image::default(),
        author_has_avatar: false,
        author_initial: SharedString::new(),
        author_color: Color::default(),
        author_vermar: true,
        description: tool.desc().into(),
        category: cat_name.into(),
        category_icon: cat_icon.into(),
        downloads: SharedString::new(),
        readme_url: SharedString::new(),
        repo_url: SharedString::new(),
        glyph: tool.glyph.into(),
        icon: Image::default(),
        small_icon: Image::default(),
        has_icon: false,
        installed,
        core: false,
        busy: false,
        blocked: SharedString::new(),
        screenshots: ModelRc::default(),
        commands: ModelRc::new(VecModel::from(rows)),
        updated: info.updated().map(crate::ext_form::short_date).unwrap_or_default().into(),
        contributors: ModelRc::new(VecModel::from(vec![StorePerson {
            name: "Vermar".into(),
            url: SharedString::new(),
            avatar: Image::default(),
            has_avatar: false,
            initial: SharedString::new(),
            color: Color::default(),
            vermar: true,
        }])),
        action: if installed {
            t("Desinstalar", "Uninstall")
        } else {
            t("Instalar", "Install")
        }
        .into(),
    })
}

fn load_detail_icons(path: &Path, scale: f32) -> Option<(Image, Image)> {
    let scale = scale.clamp(0.5, 4.0);
    let big_px = (64.0 * scale).round().max(16.0) as u32;
    let small_px = (20.0 * scale).round().max(12.0) as u32;
    let big = crate::icons::load_icon_image(path, big_px, false, true)?;
    let small = crate::icons::load_icon_image(path, small_px, false, true)?;
    Some((big, small))
}

fn detail_of_ext(app: &App, slug: &str) -> Option<StoreDetail> {
    let entry = catalog::find(slug);
    let local = app.extensions.installed().into_iter().find(|e| e.name == slug);
    if entry.is_none() && local.is_none() {
        return None;
    }
    let installed = local.is_some();
    let busy = is_installing(slug);
    let blocked = if installed || busy {
        None
    } else {
        Blocked::of(&app.config.borrow(), slug)
    };

    let name = entry
        .map(|e| e.title.as_str())
        .or_else(|| local.as_ref().map(|e| e.title.as_str()))
        .unwrap_or(slug);
    let author = entry.map(|e| e.author.as_str()).unwrap_or("");
    let mut description = entry
        .map(|e| e.description.as_str())
        .or_else(|| local.as_ref().map(|e| e.description.as_str()))
        .unwrap_or("")
        .to_string();
    let note = match blocked {
        Some(Blocked::InVermar(index)) => Some(if i18n::is_en() {
            format!("You already have {} from Vermar, which does the same.", TOOLS[index].title())
        } else {
            format!("Ya tienes {} de Vermar, que hace lo mismo.", TOOLS[index].title())
        }),
        Some(Blocked::Unsupported) => Some(
            t(
                "Inicia sesión a través de Raycast, y Vermar todavía no puede hacerlo.",
                "It signs in through Raycast, which Vermar can't do yet.",
            )
            .to_string(),
        ),
        None if let Some(app) = login::find(slug).and_then(|l| l.app.as_deref()) => {
            Some(if i18n::is_en() {
                format!("It uses your own {app} app to sign in: Settings shows how to create it.")
            } else {
                format!("Inicia sesión con tu propia app de {app}: en Ajustes te digo cómo crearla.")
            })
        }
        None => entry.is_some_and(|e| e.needs_prefs).then(|| {
            t(
                "Antes de usarla hay que llenar sus opciones en Ajustes (por ejemplo, una clave).",
                "Before using it, fill in its options in Settings (for example, an API key).",
            )
            .to_string()
        }),
    };
    if let Some(note) = note {
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        description.push_str(&note);
    }
    let downloads = entry.map(|e| downloads::ranking().of(e)).filter(|n| *n > 0);
    let downloads = downloads.map_or_else(String::new, |n| {
        let n = i18n::format_int(n);
        if i18n::is_en() {
            format!("{n} downloads on Raycast")
        } else {
            format!("{n} descargas en Raycast")
        }
    });
    let cat_idx = entry.map_or(0, CatalogEntry::primary_category);
    let cat_name = category_name(cat_idx);
    let cat_icon = category_icon(cat_idx);

    let scale = app.ui.window().scale_factor().clamp(0.5, 4.0);
    let small_px = (20.0 * scale).round().max(12.0) as u32;
    let icon_path = local
        .as_ref()
        .and_then(|e| e.icon.clone())
        .or_else(|| {
            entry
                .and_then(CatalogEntry::icon_url)
                .and_then(|u| vermar_extensions::images::remote(&u))
        });
    let (icon, small_icon, has_icon) = icon_path
        .as_deref()
        .and_then(|p| load_detail_icons(p, scale))
        .map_or((Image::default(), Image::default(), false), |(b, s)| (b, s, true));

    // La ficha de la tienda de Raycast: última actualización y nombres.
    let info = entry.map_or(Info::Missing, |e| metadata::info(&e.slug, &e.author));
    let owner = match &info {
        Info::Ready(info) => person_from_info(&info.owner, small_px),
        _ if author.is_empty() => StorePerson::default(),
        _ => person_from_github(author, small_px),
    };

    // Capturas de pantalla (`extensions/<slug>/metadata/*.png`), bajo demanda.
    let shot_w = (226.0 * scale).round().max(64.0) as u32;
    let shot_h = (142.0 * scale).round().max(40.0) as u32;
    let shot_radius = (10.0 * scale).round();
    let shots: Vec<StoreShot> = metadata::screenshots(slug)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|url| {
            let path = vermar_extensions::images::remote(&url)?;
            let img = crate::icons::load_screenshot_image(&path, shot_w, shot_h, shot_radius)?;
            Some(StoreShot {
                image: img,
                url: url.into(),
            })
        })
        .collect();

    // Comandos con título y descripción (como en Raycast).
    let rows: Vec<StoreLine> = if let Some(ext) = local.as_ref() {
        ext.commands
            .iter()
            .filter(|c| c.mode != Mode::MenuBar)
            .map(|c| {
                let own = c
                    .icon
                    .as_ref()
                    .filter(|p| Some(*p) != ext.icon.as_ref())
                    .and_then(|p| crate::icons::load_icon_image(p, small_px, false, true));
                let (cmd_icon, has_cmd_icon) = match own {
                    Some(img) => (img, true),
                    None => (Image::default(), false),
                };
                let desc = if !c.description.is_empty() {
                    c.description.as_str()
                } else {
                    entry
                        .and_then(|e| e.commands.iter().find(|ec| ec.name == c.name))
                        .map(|ec| ec.description.as_str())
                        .unwrap_or("")
                };
                StoreLine {
                    title: c.title.as_str().into(),
                    description: desc.into(),
                    how: SharedString::new(),
                    glyph: "store".into(),
                    icon: cmd_icon,
                    has_icon: has_cmd_icon,
                }
            })
            .collect()
    } else if let Some(entry) = entry {
        entry
            .commands
            .iter()
            .map(|c| StoreLine {
                title: c.title.as_str().into(),
                description: c.description.as_str().into(),
                how: SharedString::new(),
                glyph: "store".into(),
                icon: Image::default(),
                has_icon: false,
            })
            .collect()
    } else {
        Vec::new()
    };

    // Colaboradores en la barra lateral (o el creador si no tiene lista aparte).
    let contributors: Vec<StorePerson> = match (&info, entry) {
        (Info::Ready(info), _) => info.people.iter().map(|p| person_from_info(p, small_px)).collect(),
        (Info::Missing, Some(entry)) if !entry.contributors.is_empty() => {
            entry.contributors.iter().map(|c| person_from_github(c, small_px)).collect()
        }
        (Info::Missing, Some(entry)) if !entry.author.is_empty() => {
            vec![person_from_github(&entry.author, small_px)]
        }
        // Mientras llega la ficha, nada: así los nombres no cambian a la vista.
        _ => Vec::new(),
    };
    let updated = match &info {
        Info::Ready(info) => crate::ext_form::short_date(info.updated),
        Info::Loading => "…".into(),
        Info::Missing => String::new(),
    };

    let action = match blocked {
        _ if busy => t("Instalando…", "Installing…"),
        _ if installed => t("Desinstalar", "Uninstall"),
        None => t("Instalar", "Install"),
        Some(Blocked::InVermar(_)) => t("Ver la de Vermar", "View Vermar's"),
        Some(Blocked::Unsupported) => "",
    };

    Some(StoreDetail {
        name: name.into(),
        author: owner.name,
        author_url: owner.url,
        author_avatar: owner.avatar,
        author_has_avatar: owner.has_avatar,
        author_initial: owner.initial,
        author_color: owner.color,
        author_vermar: false,
        description: description.into(),
        category: cat_name.into(),
        category_icon: cat_icon.into(),
        downloads: downloads.into(),
        readme_url: entry.map(CatalogEntry::readme_url).unwrap_or_default().into(),
        repo_url: entry.map(CatalogEntry::github_url).unwrap_or_default().into(),
        glyph: "store".into(),
        icon,
        small_icon,
        has_icon,
        installed,
        core: false,
        busy,
        blocked: blocked.map_or("", Blocked::label).into(),
        screenshots: ModelRc::new(VecModel::from(shots)),
        commands: ModelRc::new(VecModel::from(rows)),
        updated: updated.into(),
        contributors: ModelRc::new(VecModel::from(contributors)),
        action: action.into(),
    })
}

/// Abre la página de detalle de la herramienta `index` de [`TOOLS`].
pub fn show_details(index: usize) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(detail) = detail_of_tool(&app, index) else {
        return;
    };
    DETAIL.with(|d| *d.borrow_mut() = Some(DetailTarget::Tool(index)));
    app.ui.set_detail(detail);
    app.ui.invoke_reset_detail_scroll();
    app.ui.set_detail_open(true);
    app.ui.set_hint(SharedString::new());
}

/// Abre la página de detalle de la extensión de Raycast `slug`.
pub fn show_ext_details(slug: &str) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(detail) = detail_of_ext(&app, slug) else {
        return;
    };
    DETAIL.with(|d| *d.borrow_mut() = Some(DetailTarget::Extension(slug.to_string())));
    app.ui.set_detail(detail);
    app.ui.invoke_reset_detail_scroll();
    app.ui.set_detail_open(true);
    app.ui.set_hint(SharedString::new());
}

/// Llegaron los metadatos (capturas) de la extensión `slug`: si su detalle
/// está abierto, empieza a bajar las capturas y actualiza la vista.
pub fn metadata_ready(app: &App, slug: &str) {
    if !app.ui.get_detail_open() {
        return;
    }
    let same = DETAIL.with(|d| matches!(d.borrow().as_ref(), Some(DetailTarget::Extension(s)) if s == slug));
    if same && let Some(detail) = detail_of_ext(app, slug) {
        app.ui.set_detail(detail);
    }
}

/// Terminó de bajar una imagen remota (ícono, avatar o captura): si pertenece
/// a la página de detalle abierta, la actualiza en vivo.
pub fn image_ready(app: &App, url: &str) {
    if !app.ui.get_detail_open() {
        return;
    }
    let slug = DETAIL.with(|d| match d.borrow().as_ref() {
        Some(DetailTarget::Extension(s)) => Some(s.clone()),
        _ => None,
    });
    let Some(slug) = slug else {
        return;
    };
    let matches_entry = catalog::find(&slug).is_some_and(|e| {
        if let Info::Ready(info) = metadata::info(&e.slug, &e.author)
            && info.people.iter().chain([&info.owner]).any(|p| p.avatar_urls().iter().any(|u| u == url))
        {
            return true;
        }
        e.icon_url().as_deref() == Some(url)
            || e.author_avatar_url().as_deref() == Some(url)
            || e.contributors
                .iter()
                .any(|c| catalog::github_avatar_url(c).as_deref() == Some(url))
    });
    let matches_shot = !matches_entry
        && metadata::screenshots(&slug)
            .is_some_and(|shots| shots.iter().any(|s| s == url));
    if matches_entry || matches_shot {
        // Las fotos llegan seguidas (algunas extensiones tienen 40 personas):
        // la página se arma una vez para todas las que lleguen juntas.
        thread_local!(static SOON: slint::Timer = slint::Timer::default());
        SOON.with(|timer| {
            if !timer.running() {
                timer.start(slint::TimerMode::SingleShot, Duration::from_millis(100), || {
                    if let Some(app) = APP.with(|a| a.borrow().clone()) {
                        refresh_detail(&app);
                    }
                });
            }
        });
    }
}

/// Recarga la página de detalle abierta (p. ej. al cambiar de idioma en vivo).
pub fn refresh_detail(app: &App) {
    if !app.ui.get_detail_open() {
        return;
    }
    let target = DETAIL.with(|d| d.borrow().clone());
    let detail = match target {
        Some(DetailTarget::Tool(index)) => detail_of_tool(app, index),
        Some(DetailTarget::Extension(slug)) => detail_of_ext(app, &slug),
        None => None,
    };
    if let Some(detail) = detail {
        app.ui.set_detail(detail);
    }
}

/// Se cerró la página de detalle (Esc o la flecha).
pub fn detail_closed() {
    DETAIL.with(|d| *d.borrow_mut() = None);
}

/// Enter en la página de detalle: instalar o desinstalar.
pub fn detail_activate() {
    if SWITCHED.take().is_some_and(|t| t.elapsed() < Duration::from_millis(800)) {
        return;
    }
    let target = DETAIL.with(|d| d.borrow().clone());
    match target {
        Some(DetailTarget::Tool(index)) => toggle_tool(index),
        Some(DetailTarget::Extension(slug)) => toggle_extension(&slug),
        None => {}
    }
}

/// Instala o desinstala la herramienta `index` de [`TOOLS`].
fn toggle_tool(index: usize) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some((tool, _)) = store_tool(index) else {
        return;
    };
    let installed = tools::is_active(&app.config.borrow(), tool.id);
    set_installed(index, !installed);
}

/// Deja la herramienta `index` de [`TOOLS`] instalada (`on`) o no. Muestra el
/// resultado abajo en el launcher (y en Ajustes, si están abiertos, se ve el
/// cambio).
pub fn set_installed(index: usize, on: bool) {
    let Some((tool, _)) = store_tool(index) else {
        return;
    };
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    if tools::is_active(&app.config.borrow(), tool.id) == on {
        return;
    }
    // La lista se vuelve a armar: que quede elegida la misma fila.
    let selected = app.ui.get_selected();
    // Si ya estaba la de Raycast que hace lo mismo, se avisa.
    let repeated = tool.store.as_ref().and_then(|s| {
        let list = app.extensions.installed();
        list.into_iter().find(|e| e.name == s.raycast).map(|e| e.title)
    });
    let message = match tools::set_active(index, on) {
        Ok(()) if on && let Some(other) = repeated => Ok(if i18n::is_en() {
            format!("{} installed. Uninstall Raycast's “{other}”: it does the same", tool.title())
        } else {
            format!("{} instalada. Quita «{other}» de Raycast: hace lo mismo", tool.title())
        }),
        Ok(()) if on => Ok(if i18n::is_en() {
            format!("{} installed", tool.title())
        } else {
            format!("{} instalada", tool.title())
        }),
        Ok(()) => Ok(if i18n::is_en() {
            format!("{} uninstalled", tool.title())
        } else {
            format!("{} desinstalada", tool.title())
        }),
        Err(e) => Err(if i18n::is_en() {
            format!("Couldn't save: {e}")
        } else {
            format!("No se pudo guardar: {e}")
        }),
    };
    // La página de detalle (si está abierta) muestra el estado nuevo.
    let same_detail = DETAIL.with(|d| *d.borrow() == Some(DetailTarget::Tool(index)));
    if same_detail && let Some(detail) = detail_of_tool(&app, index) {
        app.ui.set_detail(detail);
    }
    let rows = slint::Model::row_count(&app.ui.get_results()) as i32;
    app.ui.set_selected(selected.min(rows - 1).max(0));
    crate::toast_result(&app, message);
}

// ---------------------------------------------------------------------------
// Instalar, desinstalar y abrir extensiones de Raycast
// ---------------------------------------------------------------------------

fn ext_title(app: &App, slug: &str) -> String {
    catalog::find(slug)
        .map(|e| e.title.clone())
        .or_else(|| {
            app.extensions
                .installed()
                .into_iter()
                .find(|e| e.name == slug)
                .map(|e| e.title)
        })
        .unwrap_or_else(|| slug.to_string())
}

fn toggle_extension(slug: &str) {
    if is_installing(slug) {
        return;
    }
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let installed = app.extensions.installed().iter().any(|e| e.name == slug);
    if installed {
        return uninstall_extension(&app, slug);
    }
    let blocked = Blocked::of(&app.config.borrow(), slug);
    match blocked {
        Some(Blocked::InVermar(index)) => {
            show_details(index);
            SWITCHED.set(Some(std::time::Instant::now()));
        }
        Some(Blocked::Unsupported) => {
            crate::toast(&app, Toast::Warning, Blocked::Unsupported.label().to_string())
        }
        None => install_extension(&app, slug),
    }
}

pub fn uninstall_extension(app: &App, slug: &str) {
    let title = ext_title(app, slug);
    if app.extensions.is_open_extension(slug) {
        crate::extensions_ui::set_view(app, false);
    }
    let message = match vermar_extensions::installer::uninstall(slug) {
        Ok(()) => {
            app.extensions.reload();
            Ok(if i18n::is_en() {
                format!("{title} uninstalled")
            } else {
                format!("{title} desinstalada")
            })
        }
        Err(e) => Err(e),
    };
    refresh_store_and_detail(app, slug);
    crate::toast_result(app, message);
}

fn install_extension(app: &App, slug: &str) {
    let title = ext_title(app, slug);
    INSTALLING.with(|set| {
        set.borrow_mut().insert(slug.to_string());
    });
    refresh_store_and_detail(app, slug);
    let working = if i18n::is_en() {
        format!("Installing {title}…")
    } else {
        format!("Instalando {title}…")
    };
    crate::toast(app, Toast::Working, working);

    let slug_bg = slug.to_string();
    let title_bg = title;
    let _ = std::thread::Builder::new()
        .name(format!("ext-install-{slug}"))
        .spawn(move || {
            let result = vermar_extensions::installer::install(&slug_bg);
            let _ = slint::invoke_from_event_loop(move || {
                finish_install(slug_bg, title_bg, result);
            });
        });
}

fn finish_install(slug: String, title: String, result: Result<(), String>) {
    INSTALLING.with(|set| {
        set.borrow_mut().remove(&slug);
    });
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let message = match result {
        Ok(()) => {
            app.extensions.reload();
            Ok(if i18n::is_en() {
                format!("{title} installed")
            } else {
                format!("{title} instalada")
            })
        }
        Err(e) => Err(e),
    };
    refresh_store_and_detail(&app, &slug);
    crate::toast_result(&app, message);
}

fn refresh_store_and_detail(app: &App, slug: &str) {
    crate::settings::refresh();
    if app.store_view.get() {
        crate::refresh_keeping_selection(app);
    }
    let same_detail =
        DETAIL.with(|d| matches!(d.borrow().as_ref(), Some(DetailTarget::Extension(s)) if s == slug));
    if same_detail {
        match detail_of_ext(app, slug) {
            Some(detail) => app.ui.set_detail(detail),
            None => {
                app.ui.set_detail_open(false);
                detail_closed();
            }
        }
    }
}

fn open_ext_first_command(slug: &str) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let cmd = app
        .extensions
        .installed()
        .into_iter()
        .find(|e| e.name == slug)
        .and_then(|e| e.commands.into_iter().find(|c| c.mode != Mode::MenuBar));
    let Some(cmd) = cmd else {
        return;
    };
    app.ui.set_detail_open(false);
    detail_closed();
    if app.extensions.needs_setup(slug, &cmd.name) {
        return crate::extensions_ui::run(&app, vermar_extensions::app::SETUP);
    }
    match app.extensions.open(slug, &cmd.name) {
        Ok(Mode::View) => crate::extensions_ui::run(&app, vermar_extensions::app::OPEN),
        Ok(_) => crate::extensions_ui::run(&app, vermar_extensions::app::RUN),
        Err(e) => crate::toast(&app, Toast::Failure, e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busqueda_unificada_prioriza_mejor_coincidencia() {
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query("notion");
        let notion = catalog::find("notion").unwrap();
        let s_notion = score_raycast_entry(&mut fuzzy, notion, "notion").unwrap();
        let s_vermar = score_store_match(
            &mut fuzzy,
            "notion",
            &["Proyectos", "projects"],
            &["Abre tus proyectos recientes de VS Code", "proyectos"],
        )
        .unwrap_or(0);
        assert!(s_notion > s_vermar);

        // Con barra vacía, Vermar desempata por encima de Raycast.
        assert!(TIE_MAX > RAYCAST_TIE_MAX);
        // Orden del selector: Todas las categorías (0), Instaladas (1), Vermar (2), Raycast (3), categorías (4..).
        let labels: Vec<String> = filters().into_iter().map(|(l, _)| l).collect();
        assert_eq!(labels[0], "Todas las categorías");
        assert_eq!(labels[1], "Instaladas");
        assert_eq!(labels[2], "Vermar");
        assert_eq!(labels[3], "Raycast");
        vermar_core::i18n::with_lang(vermar_core::Lang::En, || {
            let labels: Vec<String> = filters().into_iter().map(|(l, _)| l).collect();
            assert_eq!(labels[0], "All Categories");
            assert_eq!(labels[1], "Installed");
        });
        // Todos los comandos de Spotify y Colores tienen descripción.
        assert!(!native_command_description("spotify:previous").is_empty());
        assert!(!native_command_description("spotify:devices").is_empty());
        assert!(!native_command_description("colors:wheel").is_empty());
        assert!(!native_command_description("translate:form").is_empty());
        assert!(!native_command_description("zoom:join").is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn no_deja_instalar_repetidas_ni_las_que_piden_oauth() {
        let mut config = crate::config::parse("").unwrap();
        assert!(matches!(
            Blocked::of(&config, "spotify-player"),
            Some(Blocked::InVermar(i)) if TOOLS[i].id == "spotify"
        ));
        assert!(matches!(Blocked::of(&config, "svgl"), Some(Blocked::InVermar(_))));
        assert_eq!(Blocked::of(&config, "ruler"), None);
        // Sin las de Vermar, se pueden instalar las de Raycast.
        config.disabled_tools = vec!["spotify".into(), "svgl".into()];
        assert_eq!(Blocked::of(&config, "spotify-player"), None);
        // Con inicio de sesión: las que Vermar sabe hacer y las que no.
        assert_eq!(Blocked::of(&config, "google-calendar"), None);
        assert_eq!(Blocked::of(&config, "asana"), Some(Blocked::Unsupported));
        // La de Vermar reemplaza a una que no se puede usar; sin ella, tampoco.
        assert!(matches!(Blocked::of(&config, "zoom"), Some(Blocked::InVermar(_))));
        config.disabled_tools.push("zoom".into());
        assert_eq!(Blocked::of(&config, "zoom"), Some(Blocked::Unsupported));
        assert_eq!(Blocked::of(&config, "svgl"), None);
    }

    #[cfg(windows)]
    #[test]
    fn iconos_de_categoria_en_la_tienda() {
        assert_eq!(category_icon_of("store:spotify"), "media");
        assert_eq!(category_icon_of("store:projects"), "development");
        assert!(!category_icon_of("store-ext:http-status-codes").is_empty());
        assert!(!category_icon_of("store-ext:hacker-news").is_empty());
        assert_eq!(category_icon_of("store-ext:manual-ext"), "productivity");
        assert_eq!(category_icon_of("otro:clave"), "");
    }

    #[test]
    fn buscar_prioriza_titulo_sobre_descripcion() {
        let http = catalog::find("http-status-codes").unwrap();
        let hn = catalog::find("hacker-news").unwrap();
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query("http");
        let s_http = score_raycast_entry(&mut fuzzy, http, "http").unwrap();
        let s_hn = score_raycast_entry(&mut fuzzy, hn, "http").unwrap_or(0);
        assert!(s_http > s_hn);
    }

    #[test]
    fn prefijos_de_comandos_nativos() {
        assert_eq!(native_command_how("spotify:open"), "sp");
        assert_eq!(native_command_how("spotify:devices"), "");
        assert_eq!(native_command_how("spotify:lyrics"), "");
        assert_eq!(native_command_how("colors:organize"), "color");
        assert_eq!(native_command_how("colors:wheel"), "");
    }

    #[test]
    fn autor_de_cada_fila_de_la_tienda() {
        assert_eq!(author_of("store:spotify"), Some(("Vermar".into(), None, true)));
        let (name, url, vermar) = author_of("store-ext:http-status-codes").unwrap();
        assert!(!name.is_empty());
        assert!(url.unwrap().contains("github.com/"));
        assert!(!vermar);
    }
}
