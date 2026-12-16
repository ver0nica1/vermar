//! La Tienda (como la Store de Raycast): lo que se instala aparte.
//!
//! Hoy son las herramientas de Vermar que en Raycast serían extensiones
//! (Spotify, Colores, SVG Logos…; las que tienen [`StoreInfo`]). Vienen
//! dentro del `.exe`: instalar una la prende y desinstalarla la apaga (ver
//! [`crate::tools`]). Lo que es parte de la app (Calculadora, Portapapeles…)
//! no está aquí: se prende o se apaga en Ajustes.
//!
//! `store ` (o `tienda `) muestra la lista con un filtro de categorías arriba
//! a la derecha (como en Raycast). Enter abre la página de detalle; ahí
//! Enter instala o desinstala.

use std::cell::Cell;
use std::time::Duration;

use slint::{ModelRc, SharedString, VecModel};
use vermar_core::{Action, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, score, strip_prefix};

use crate::config::Config;
use crate::tools::{self, StoreInfo, TOOLS, Tool};
use crate::{APP, CategoryRow, StoreDetail, StoreLine};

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
pub const SYSTEM: usize = 1;
pub const DEVELOPMENT: usize = 2;
pub const DESIGN: usize = 3;
pub const MEDIA: usize = 4;
pub const INTERNET: usize = 5;

/// Lo que hay en la Tienda: (índice en [`TOOLS`], herramienta, lo de la Tienda).
fn catalog() -> impl Iterator<Item = (usize, &'static Tool, &'static StoreInfo)> {
    TOOLS
        .iter()
        .enumerate()
        .filter_map(|(i, t)| t.store.as_ref().map(|s| (i, t, s)))
}

/// La herramienta `index` de [`TOOLS`], si está en la Tienda.
fn store_tool(index: usize) -> Option<(&'static Tool, &'static StoreInfo)> {
    let tool = TOOLS.get(index)?;
    Some((tool, tool.store.as_ref()?))
}

/// Ícono de la categoría de una fila de la Tienda (`store:<id>`), o vacío.
pub fn category_icon_of(key: &str) -> &'static str {
    key.strip_prefix("store:")
        .and_then(|id| catalog().find(|(_, t, _)| t.id == id))
        .and_then(|(_, _, info)| CATEGORIES.get(info.category))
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
/// Acciones: `DETAILS + i` y `TOGGLE + i` para la herramienta `i` de [`TOOLS`].
const DETAILS: u32 = 0;
const TOGGLE: u32 = 1000;
const OPEN: u32 = 9999;

pub fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

fn open_item() -> ResultItem {
    ResultItem::new("store:open", "Tienda", Action::Custom(OPEN))
        .subtitle("Instala o quita extensiones")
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
            if !query.text.is_empty()
                && let Some(s) = query
                    .fuzzy
                    .best_score(["Tienda", "store tienda extensiones instalar desinstalar"])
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
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(text);
        for (n, (i, tool, info)) in catalog().enumerate() {
            let installed = tools::is_active(&config, tool.id);
            let shown = match filter {
                0 => true,
                1 => installed,
                f => info.category == f - 2,
            };
            if !shown {
                continue;
            }
            let s = if text.is_empty() {
                0
            } else {
                match fuzzy.best_score([tool.name, info.summary, info.keywords]) {
                    Some(s) => s,
                    None => continue,
                }
            };
            out.push(
                ResultItem::new(
                    format!("store:{}", tool.id),
                    tool.name,
                    Action::Custom(DETAILS + i as u32),
                )
                .subtitle(info.summary)
                // Sin texto: la fila muestra un ícono (launcher.slint): un
                // chulo en un círculo verde si está instalada y una flecha gris
                // hacia abajo si se puede instalar.
                .kind(if installed {
                    STORE_INSTALLED
                } else {
                    STORE_INSTALL
                })
                .primary_label("Ver detalles")
                .no_usage()
                .icon(Icon::Builtin(tool.glyph))
                // El orden del catálogo (o el de la búsqueda, si escribiste algo).
                .score(score::TOP + s * 100 + (100 - n as u32))
                .extra(
                    if installed { "Desinstalar" } else { "Instalar" },
                    Action::Custom(TOGGLE + i as u32),
                ),
            );
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(open_item().subtitle("Vermar"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "store:open").then(|| open_item().subtitle("Vermar"))
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        if id == OPEN {
            return Ok(Outcome::SetQuery(format!("{PREFIX} ")));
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

// ---------------------------------------------------------------------------
// Página de detalle e instalar
// ---------------------------------------------------------------------------

thread_local! {
    /// Herramienta de la página de detalle abierta (índice en [`TOOLS`]).
    static DETAIL: Cell<Option<usize>> = const { Cell::new(None) };
}

fn detail_of(config: &Config, index: usize) -> Option<StoreDetail> {
    let (tool, info) = store_tool(index)?;
    let installed = tools::is_active(config, tool.id);
    let rows: Vec<StoreLine> = info
        .commands
        .iter()
        .map(|(title, how)| StoreLine {
            title: (*title).into(),
            how: (*how).into(),
        })
        .collect();
    Some(StoreDetail {
        name: tool.name.into(),
        summary: info.summary.into(),
        description: tool.description.into(),
        category: CATEGORIES[info.category].0.into(),
        glyph: tool.glyph.into(),
        installed,
        core: false,
        commands: ModelRc::new(VecModel::from(rows)),
        action: if installed { "Desinstalar" } else { "Instalar" }.into(),
    })
}

/// Abre la página de detalle de la herramienta `index` de [`TOOLS`].
pub fn show_details(index: usize) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(detail) = detail_of(&app.config.borrow(), index) else {
        return;
    };
    DETAIL.with(|d| d.set(Some(index)));
    app.ui.set_detail(detail);
    app.ui.set_detail_open(true);
    app.ui.set_hint(SharedString::new());
}

/// Se cerró la página de detalle (Esc o la flecha).
pub fn detail_closed() {
    DETAIL.with(|d| d.set(None));
}

/// Enter en la página de detalle: instalar o desinstalar.
pub fn detail_activate() {
    if let Some(index) = DETAIL.with(Cell::get) {
        toggle_tool(index);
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
    let message = match tools::set_active(index, on) {
        Ok(()) if on => Ok(format!("{} instalada", tool.name)),
        Ok(()) => Ok(format!("{} desinstalada", tool.name)),
        Err(e) => Err(format!("No se pudo guardar: {e}")),
    };
    // La página de detalle (si está abierta) muestra el estado nuevo.
    if DETAIL.with(Cell::get) == Some(index)
        && let Some(detail) = detail_of(&app.config.borrow(), index)
    {
        app.ui.set_detail(detail);
    }
    let rows = slint::Model::row_count(&app.ui.get_results()) as i32;
    app.ui.set_selected(selected.min(rows - 1).max(0));
    crate::toast_result(&app, message);
}
