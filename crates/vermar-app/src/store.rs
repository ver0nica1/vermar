//! La Tienda (como la Store de Raycast): las extensiones que se pueden
//! instalar aparte.
//!
//! Lo que viene con Vermar (Calculadora, Portapapeles…) no está aquí: se
//! prende o se apaga en Ajustes (ver [`crate::tools`]). Mientras el catálogo
//! de extensiones esté vacío, la Tienda no aparece: ni el comando «Tienda» ni
//! los prefijos `store ` / `tienda `.
//!
//! `store ` (o `tienda `) muestra la lista con un filtro de categorías arriba
//! a la derecha (como en Raycast). Enter abre la página de detalle.

use std::cell::Cell;
use std::time::Duration;

use slint::{ModelRc, SharedString, VecModel};
use vermar_core::{Action, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, score, strip_prefix};

use crate::{APP, CategoryRow, StoreDetail, StoreLine};

/// Una extensión del catálogo de la Tienda.
pub struct Extension {
    pub id: String,
    pub name: String,
    /// Una línea (debajo del nombre en la lista).
    pub summary: String,
    /// La descripción de la página de detalle.
    pub description: String,
    /// Índice en [`CATEGORIES`].
    pub category: usize,
    /// Ícono (ver `GlyphTile` en `ui/common.slint`).
    pub glyph: String,
    /// (comando, cómo se usa) para la página de detalle.
    pub commands: Vec<(String, String)>,
    /// Palabras extra para encontrarla en la Tienda.
    pub keywords: String,
    pub installed: bool,
}

/// Las extensiones de la Tienda. Todavía no hay ninguna: llegan cuando
/// Vermar pueda correr extensiones.
pub fn catalog() -> Vec<Extension> {
    Vec::new()
}

/// ¿Hay algo que mostrar en la Tienda?
fn available() -> bool {
    !catalog().is_empty()
}

/// Marcas de `kind` que la fila de la tienda dibuja como ícono en vez de
/// texto (deben coincidir con launcher.slint).
const STORE_INSTALLED: &str = "@installed";
const STORE_INSTALL: &str = "@install";

/// Categorías: (nombre, ícono del filtro).
pub const CATEGORIES: [(&str, &str); 6] = [
    ("Productividad", "productivity"),
    ("Sistema", "system"),
    ("Desarrollo", "development"),
    ("Diseño", "design"),
    ("Multimedia", "media"),
    ("Internet", "internet"),
];

/// Ícono de la categoría de una fila de la Tienda (`store:<id>`), o vacío.
pub fn category_icon_of(key: &str) -> &'static str {
    key.strip_prefix("store:")
        .and_then(|id| catalog().into_iter().find(|e| e.id == id))
        .and_then(|e| CATEGORIES.get(e.category))
        .map_or("", |(_, icon)| icon)
}

// ---------------------------------------------------------------------------
// Filtro de categorías
// ---------------------------------------------------------------------------

thread_local! {
    /// Filtro elegido: 0 = todas, 1 = instaladas, 2.. = cada categoría.
    static FILTER: Cell<usize> = const { Cell::new(0) };
}

/// Los filtros del selector: (texto, ícono).
pub fn filters() -> Vec<(String, &'static str)> {
    let mut list = vec![
        ("Todas las categorías".to_string(), "store-all"),
        ("Instaladas".to_string(), "installed"),
    ];
    // Sin contadores, como en Raycast: la lista queda más limpia.
    for (name, icon) in CATEGORIES.iter() {
        list.push((name.to_string(), *icon));
    }
    list
}

pub fn filter() -> usize {
    FILTER.with(Cell::get)
}

pub fn set_filter(index: usize) {
    FILTER.with(|f| f.set(index.min(CATEGORIES.len() + 1)));
}

/// El selector de filtros con los que coinciden con `text` (para la UI).
pub fn filter_rows(text: &str) -> ModelRc<CategoryRow> {
    let text = text.trim();
    let mut fuzzy = Fuzzy::new();
    fuzzy.set_query(text);
    let mut rows: Vec<CategoryRow> = filters()
        .into_iter()
        .enumerate()
        .filter(|(_, (label, _))| text.is_empty() || fuzzy.score(label).is_some())
        .map(|(i, (label, icon))| CategoryRow {
            label: label.into(),
            icon: icon.into(),
            index: i as i32,
        })
        .collect();
    // Como en Raycast: "Instaladas" va primero, sola, y luego "Todas" y las
    // categorías.
    rows.sort_by_key(|r| r.index != 1);
    ModelRc::new(VecModel::from(rows))
}

// ---------------------------------------------------------------------------
// El proveedor (la lista)
// ---------------------------------------------------------------------------

pub const PREFIX: &str = "store";
const LONG_PREFIX: &str = "tienda";
/// Acciones: `DETAILS + i` para la extensión `i` del catálogo.
const DETAILS: u32 = 0;
const OPEN: u32 = 9999;

/// Lo que se busca dentro de la Tienda, si `raw` entra a ella.
pub fn filter_of(raw: &str) -> Option<&str> {
    if !available() {
        return None;
    }
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

fn open_item() -> ResultItem {
    ResultItem::new("store:open", "Tienda", Action::Custom(OPEN))
        .subtitle("Instala extensiones")
        .kind("Comando")
        .primary_label("Abrir")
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
            if available()
                && !query.text.is_empty()
                && let Some(s) = query
                    .fuzzy
                    .best_score(["Tienda", "store tienda extensiones instalar desinstalar"])
            {
                out.push(open_item().score(score::FUZZY_BASE + s));
            }
            return;
        };
        let filter = filter();
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(text);
        for (i, ext) in catalog().iter().enumerate() {
            let shown = match filter {
                0 => true,
                1 => ext.installed,
                f => ext.category == f - 2,
            };
            if !shown {
                continue;
            }
            let s = if text.is_empty() {
                0
            } else {
                match fuzzy.best_score([ext.name.as_str(), ext.summary.as_str(), ext.keywords.as_str()]) {
                    Some(s) => s,
                    None => continue,
                }
            };
            out.push(
                ResultItem::new(
                    format!("store:{}", ext.id),
                    ext.name.clone(),
                    Action::Custom(DETAILS + i as u32),
                )
                .subtitle(ext.summary.clone())
                // Sin texto: la fila muestra un ícono (launcher.slint): un
                // chulo en un círculo verde si está instalada y una flecha gris
                // hacia abajo si se puede instalar.
                .kind(if ext.installed {
                    STORE_INSTALLED
                } else {
                    STORE_INSTALL
                })
                .primary_label("Ver detalles")
                .no_usage()
                .icon(Icon::Builtin("store"))
                // El orden del catálogo (o el de la búsqueda, si escribiste algo).
                .score(score::TOP + s * 100 + (100 - i as u32)),
            );
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        if available() {
            out.push(open_item().subtitle("Vermar"));
        }
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "store:open" && available()).then(|| open_item().subtitle("Vermar"))
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        if id == OPEN {
            return Ok(Outcome::SetQuery(format!("{PREFIX} ")));
        }
        // Toca la interfaz: después de soltar el motor (que está ejecutando
        // esta acción).
        let index = (id - DETAILS) as usize;
        slint::Timer::single_shot(Duration::ZERO, move || show_details(index));
        Ok(Outcome::Message(String::new()))
    }
}

// ---------------------------------------------------------------------------
// Página de detalle
// ---------------------------------------------------------------------------

fn detail_of(ext: &Extension) -> StoreDetail {
    let rows: Vec<StoreLine> = ext
        .commands
        .iter()
        .map(|(title, how)| StoreLine {
            title: title.into(),
            how: how.into(),
        })
        .collect();
    StoreDetail {
        name: ext.name.as_str().into(),
        summary: ext.summary.as_str().into(),
        description: ext.description.as_str().into(),
        category: CATEGORIES[ext.category].0.into(),
        glyph: ext.glyph.as_str().into(),
        installed: ext.installed,
        core: false,
        commands: ModelRc::new(VecModel::from(rows)),
        // Instalar y desinstalar llegan con las extensiones.
        action: SharedString::new(),
    }
}

/// Abre la página de detalle de la extensión `index` del catálogo.
pub fn show_details(index: usize) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(ext) = catalog().into_iter().nth(index) else {
        return;
    };
    app.ui.set_detail(detail_of(&ext));
    app.ui.set_detail_open(true);
    app.ui.set_hint(SharedString::new());
}
