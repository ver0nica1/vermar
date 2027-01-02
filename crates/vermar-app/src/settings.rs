//! Ventana de ajustes.
//!
//! - Se crea al abrirla ([`open`]) y se destruye al cerrarla: mientras no se
//!   usa no ocupa memoria.
//! - Muestra lo que dice `config.toml`; cada cambio se guarda en el archivo
//!   (con [`live::save`]) y se aplica al instante. Si editas el archivo a
//!   mano, [`refresh`] actualiza la ventana.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{
    CloseRequestResponse, ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker, SharedString,
    VecModel,
};
use vermar_core::{Icon, i18n, t};
use vermar_extensions::manifest::{Preference, PreferenceKind};
use vermar_extensions::{Extension, login, preferences::Saved};

use crate::config::{self, DEFAULT_HOTKEY, Theme, UiSize};
use crate::icons::{IconCache, shell_key};
use crate::{
    APP, EngineRow, ItemSetting, PreferenceGroup, PreferenceRow, SearchHit, Settings, SnippetRow, ThemeTile, actions, hotkey, live, theme, win,
};

thread_local! {
    static WINDOW: RefCell<Option<Settings>> = const { RefCell::new(None) };
    /// Mientras el usuario crea su app de Spotify, mira el portapapeles para
    /// tomar el Client ID en cuanto lo copie.
    static SPOTIFY_WATCH: slint::Timer = slint::Timer::default();
    /// Borra el aviso de error después de un momento.
    static STATUS_TIMER: slint::Timer = slint::Timer::default();
    /// Lista de apps de la ventana abierta (se va con ella al cerrarla).
    static APPS: RefCell<Option<Rc<ItemsModel>>> = const { RefCell::new(None) };
    static APPS_FILTER: RefCell<String> = const { RefCell::new(String::new()) };
    /// Lo escrito en el filtro de «Atajos y comandos».
    static COMMANDS_FILTER: RefCell<String> = const { RefCell::new(String::new()) };
    /// El prefijo del buscador web que se edita (vacío: es nuevo).
    static ENGINE_ORIGINAL: RefCell<String> = const { RefCell::new(String::new()) };
    /// Revisa cuándo termina de reescanear las apps.
    static APPS_POLL: slint::Timer = slint::Timer::default();
    /// Lista de comandos de la ventana abierta.
    static COMMANDS: RefCell<Option<Rc<ItemsModel>>> = const { RefCell::new(None) };
    /// Comandos de la herramienta abierta (su página).
    static TOOL_COMMANDS: RefCell<Option<Rc<ItemsModel>>> = const { RefCell::new(None) };
    /// La herramienta abierta (índice en `tools::TOOLS`).
    static CURRENT_TOOL: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// La extensión de Raycast abierta (el nombre de su carpeta).
    static CURRENT_EXT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Las extensiones del menú lateral, en orden: solo se vuelve a armar si cambian.
    static EXT_NAV: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Las opciones de la extensión abierta, por grupos (ver [`preference_groups`]).
    static PREFERENCES: RefCell<Vec<Rc<VecModel<PreferenceRow>>>> = const { RefCell::new(Vec::new()) };
    /// Revisa cuándo termina de indexar y actualiza la memoria en "Acerca de".
    static TICK: slint::Timer = slint::Timer::default();
    /// Palabra original del snippet que se está editando ("" = nuevo).
    static SNIPPET_ORIGINAL: RefCell<String> = const { RefCell::new(String::new()) };
    /// Los códigos de moneda en el orden en que se ven en "Moneda base".
    static CURRENCY_CODES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Última escala DPI aplicada al logo e ícono de la ventana de ajustes.
    static LAST_LOGO_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    // El parpadeo al cambiar el tamaño de la interfaz.
    static FLASH: slint::Timer = slint::Timer::default();
}

/// Un resultado configurable (app o comando) en una lista de ajustes.
#[derive(Clone)]
pub struct ItemEntry {
    pub key: String,
    pub name: String,
    pub detail: String,
    pub icon: Icon,
    pub visible: bool,
    pub alias: String,
    pub hotkey: String,
}

/// Lista de apps o comandos que arma cada fila al pedirla Slint: como está en
/// un `ListView`, los íconos se cargan solo para las filas que se ven.
pub struct ItemsModel {
    rows: RefCell<Vec<ItemEntry>>,
    notify: ModelNotify,
    icons: Rc<IconCache>,
}

impl ItemsModel {
    pub fn new(icons: Rc<IconCache>) -> Self {
        Self {
            rows: RefCell::new(Vec::new()),
            notify: ModelNotify::default(),
            icons,
        }
    }

    pub fn set(&self, rows: Vec<ItemEntry>) {
        *self.rows.borrow_mut() = rows;
        self.notify.reset();
    }

    /// Cuántos tienen el chulo puesto.
    fn on_count(&self) -> i32 {
        self.rows.borrow().iter().filter(|r| r.visible).count() as i32
    }

    /// Las claves de los que cambian al poner (o quitar) todos los chulos.
    fn not_yet(&self, on: bool) -> Vec<String> {
        let rows = self.rows.borrow();
        rows.iter().filter(|r| r.visible != on).map(|r| r.key.clone()).collect()
    }

    fn icon_ready(&self, key: &str) {
        if key.is_empty() {
            self.notify.reset();
            return;
        }
        let changed: Vec<usize> = self
            .rows
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, r)| shell_key(&r.icon).is_some_and(|(k, _)| k == key))
            .map(|(i, _)| i)
            .collect();
        for i in changed {
            self.notify.row_changed(i);
        }
    }
}

impl Model for ItemsModel {
    type Data = ItemSetting;

    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<ItemSetting> {
        let rows = self.rows.borrow();
        let entry = rows.get(row)?;
        let icon = self.icons.parts(&entry.icon);
        Some(ItemSetting {
            key: entry.key.as_str().into(),
            name: entry.name.as_str().into(),
            detail: entry.detail.as_str().into(),
            icon: icon.image,
            has_icon: icon.has_image,
            glyph: icon.glyph.into(),
            visible: entry.visible,
            alias: entry.alias.as_str().into(),
            hotkey_keys: keys_model(&entry.hotkey),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

/// Llegó un ícono nuevo: redibuja las filas de la ventana que lo usan.
pub fn icon_ready(key: &str) {
    for list in [&APPS, &COMMANDS, &TOOL_COMMANDS] {
        list.with(|m| {
            if let Some(model) = &*m.borrow() {
                model.icon_ready(key);
            }
        });
    }
}

/// Títulos del menú lateral (deben coincidir con settings.slint).
/// Página y nombre de sección de una clave del buscador.
fn page_of_key(key: &str) -> (i32, String) {
    match key {
        "general" => (0, "General".into()),
        "appearance" => (APPEARANCE_PAGE, t("Apariencia", "Appearance").into()),
        "shortcuts" => (1, t("Atajos y comandos", "Shortcuts & Commands").into()),
        "about" => (ABOUT_PAGE, t("Acerca de", "About").into()),
        id => (
            crate::tools::page_of(id),
            crate::tools::TOOLS
                .iter()
                .find(|t| t.id == id)
                .map_or("", crate::tools::Tool::title)
                .to_string(),
        ),
    }
}

/// Lo que encuentra el buscador: (título ES, título EN, palabras clave ES/EN,
/// página: "general", "appearance", "shortcuts", "about" o el id de una
/// herramienta).
const ENTRIES: &[(&str, &str, &str, &str)] = &[
    (
        "Abrir al iniciar sesión",
        "Launch at login",
        "inicio arranque windows login startup automatico autostart boot",
        "general",
    ),
    (
        "Mostrar ícono en la bandeja",
        "Show tray icon",
        "tray bandeja icono reloj notificaciones notification taskbar",
        "general",
    ),
    (
        "Idioma",
        "Language",
        "idioma language español english spanish sistema system locale",
        "general",
    ),
    (
        "Moneda base",
        "Base currency",
        "moneda divisa calculadora convertir dolar peso euro cop usd currency calculator convert dollar",
        "calc",
    ),
    (
        "Atajo global",
        "Global hotkey",
        "atajo vermar hotkey shortcut teclas combinacion abrir alt espacio space win windows",
        "general",
    ),
    (
        "Modo automático, claro u oscuro",
        "Automatic, light, or dark mode",
        "tema apariencia seguir sistema windows theme appearance follow system auto",
        "appearance",
    ),
    (
        "Tema de color",
        "Color theme",
        "tema claro oscuro colores apariencia light dark theme appearance",
        "appearance",
    ),
    (
        "Tamaño de la interfaz",
        "Interface size",
        "tamaño grande pequeño mediano zoom escala letra ui size font scale small medium large",
        "appearance",
    ),
    (
        "Modo de ventana",
        "Window mode",
        "ventana compacto expandido barra buscador window mode compact expanded launcher",
        "appearance",
    ),
    (
        "Buscadores web",
        "Web search engines",
        "buscador prefijo google youtube wikipedia github motor internet agregar search engine prefix web add",
        "web",
    ),
    (
        "Ocultar aplicaciones",
        "Hide applications",
        "apps ocultar esconder quitar hide applications",
        "apps",
    ),
    (
        "Alias de aplicaciones",
        "Application aliases",
        "alias apodo nombre corto apps applications nickname",
        "apps",
    ),
    (
        "Atajo por aplicación",
        "Per-app hotkey",
        "atajo hotkey shortcut apps teclas applications",
        "apps",
    ),
    (
        "Carpetas de apps portables",
        "Portable app folders",
        "portable exe carpetas apps folders",
        "apps",
    ),
    (
        "Actualizar aplicaciones",
        "Rescan applications",
        "reescanear actualizar apps nuevas rescan refresh scan",
        "apps",
    ),
    (
        "Carpetas indexadas",
        "Indexed folders",
        "archivos carpetas indice buscar files folders index search",
        "files",
    ),
    (
        "Patrones a ignorar",
        "Ignored folders",
        "ignorar node_modules target excluir patrones ignore exclude folders",
        "files",
    ),
    (
        "Reconstruir el índice",
        "Rebuild index",
        "indice reconstruir archivos estado rebuild index files status",
        "files",
    ),
    (
        "Espacio entre ventanas",
        "Gap between windows",
        "ventanas espacio gap tile snap layout windows",
        "windows",
    ),
    (
        "Margen de la pantalla",
        "Screen margin",
        "ventanas margen borde pantalla screen margin gap windows",
        "windows",
    ),
    (
        "Cambiar al repetir",
        "Cycle on repeat",
        "ventanas repetir mitad tercio cycle repeat half third windows",
        "windows",
    ),
    (
        "Formato de color al copiar",
        "Color copy format",
        "colores formato hex rgb hsl oklch lch p3 copiar picker color copy format",
        "colors",
    ),
    (
        "Acción principal de colores",
        "Colors primary action",
        "colores copiar pegar enter organizar extraer color copy paste primary action",
        "colors",
    ),
    (
        "Decir el nombre del color al elegir",
        "Show color name when picking",
        "colores nombre elegir gotero aviso color name pick picker toast",
        "colors",
    ),
    (
        "Nombres de colores por grupo",
        "Color names per group",
        "colores nombres grupo lista color names per group",
        "colors",
    ),
    (
        "Activar o desactivar comandos",
        "Enable or disable commands",
        "comandos desactivar sistema commands enable disable toggle",
        "shortcuts",
    ),
    (
        "Alias y atajos de comandos",
        "Command aliases and hotkeys",
        "alias atajo comandos scripts shortcuts hotkeys commands",
        "shortcuts",
    ),
    (
        "Carpeta de scripts",
        "Scripts folder",
        "scripts carpeta ps1 bat python folder",
        "scripts",
    ),
    (
        "Idiomas para traducir",
        "Translation languages",
        "traducir idioma principal secundario copiar pegar translate primary secondary language copy paste",
        "translate",
    ),
    (
        "Traducción rápida",
        "Quick Translate",
        "traducir rapida idiomas lista quick translate languages list",
        "translate",
    ),
    (
        "Elementos del historial",
        "Clipboard history limit",
        "portapapeles historial cantidad limite clipboard history items limit max",
        "clipboard",
    ),
    (
        "Apps a ignorar en el portapapeles",
        "Ignored clipboard apps",
        "contraseñas keepass bitwarden ignorar portapapeles passwords ignore clipboard apps",
        "clipboard",
    ),
    (
        "Snippets",
        "Snippets",
        "snippets textos plantillas crear editar text templates expand",
        "snippets",
    ),
    (
        "Conectar Spotify",
        "Connect Spotify",
        "spotify playlist api client id oauth conectar cuenta musica connect account music",
        "spotify",
    ),
    ("Versión", "Version", "version acerca about", "about"),
    (
        "Actualizaciones",
        "Updates",
        "actualizar actualizacion nueva version update upgrade new",
        "about",
    ),
    (
        "Actualizar Vermar automáticamente",
        "Update Vermar automatically",
        "actualizaciones automaticas nueva version auto update upgrade",
        "general",
    ),
    ("Uso de memoria", "Memory usage", "ram memoria memory usage", "about"),
];

/// Cuántos comandos muestra como mucho el buscador.
const MAX_COMMAND_HITS: usize = 30;

/// Lo escrito en un buscador: encuentra los textos que tienen todas las
/// palabras, en cualquier orden y sin importar tildes ni mayúsculas.
struct Words(Vec<String>);

impl Words {
    fn new(text: &str) -> Self {
        Self(i18n::fold(text).split_whitespace().map(str::to_string).collect())
    }

    /// `None`: no coincide. Si no, menos es mejor: primero lo que empieza así,
    /// luego las palabras que empiezan así y al final lo que está en medio.
    fn rank(&self, title: &str, more: &str) -> Option<u8> {
        let title = i18n::fold(title);
        let more = i18n::fold(more);
        if !self.0.iter().all(|w| title.contains(w.as_str()) || more.contains(w.as_str())) {
            return None;
        }
        let first = self.0.first().map_or("", String::as_str);
        Some(if title.starts_with(first) {
            0
        } else if title.split_whitespace().any(|t| t.starts_with(first)) {
            1
        } else {
            2
        })
    }
}

/// Lo que encuentra el buscador de Ajustes: primero las herramientas y las
/// opciones, y después los comandos (que se abren en «Atajos y comandos»).
fn search_hits(app: &crate::App, text: &str) -> Vec<SearchHit> {
    let words = Words::new(text);
    if words.0.is_empty() {
        return Vec::new();
    }
    let cfg = app.config.borrow();
    let mut pages: Vec<(u8, SearchHit)> = Vec::new();
    // Las de la Tienda que no están instaladas no tienen página.
    for (i, ext) in app.extensions.installed().iter().enumerate() {
        if let Some(rank) = words.rank(&ext.title, &ext.name) {
            pages.push((
                rank,
                SearchHit {
                    title: ext.title.as_str().into(),
                    section: t("Extensión", "Extension").into(),
                    page: EXT_PAGE + i as i32,
                    command: SharedString::new(),
                },
            ));
        }
    }
    let shown = |t: &crate::tools::Tool| {
        crate::tools::available(t.id)
            && (t.store.is_none() || crate::tools::is_active(&cfg, t.id))
    };
    for tool in crate::tools::TOOLS.iter().filter(|t| shown(t)) {
        let kw = tool.store.as_ref().map_or("", |s| s.keywords);
        let more = format!("{} {} {} {kw}", tool.id, tool.name, tool.name_en);
        if let Some(rank) = words.rank(tool.title(), &more) {
            pages.push((
                rank,
                SearchHit {
                    title: tool.title().into(),
                    section: t("Herramienta", "Tool").into(),
                    page: crate::tools::page_of(tool.id),
                    command: SharedString::new(),
                },
            ));
        }
    }
    for (title_es, title_en, more, key) in ENTRIES {
        if crate::tools::TOOLS.iter().any(|t| t.id == *key && !shown(t)) {
            continue;
        }
        let (title, other) = if i18n::is_en() {
            (*title_en, *title_es)
        } else {
            (*title_es, *title_en)
        };
        if let Some(rank) = words.rank(title, &format!("{other} {more}")) {
            let (page, section) = page_of_key(key);
            pages.push((
                rank,
                SearchHit {
                    title: title.into(),
                    section: section.into(),
                    page,
                    command: SharedString::new(),
                },
            ));
        }
    }
    let mut commands: Vec<(u8, (String, String), SearchHit)> = Vec::new();
    for (provider, item) in app.engine.borrow_mut().all_commands_tagged() {
        if let Some(rank) = words.rank(&item.title, "") {
            let section = section_of(provider, &item);
            commands.push((
                rank,
                command_order(provider, &section, &item.title),
                SearchHit {
                    title: item.title.as_str().into(),
                    section: section.into(),
                    page: 1,
                    command: item.title.as_str().into(),
                },
            ));
        }
    }
    pages.sort_by_key(|(rank, _)| *rank);
    commands.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let commands = commands.into_iter().take(MAX_COMMAND_HITS).map(|(_, _, hit)| hit);
    pages.into_iter().map(|(_, hit)| hit).chain(commands).collect()
}

/// El texto gris de un comando en Ajustes: la herramienta de la que es.
fn section_of(provider: &str, item: &vermar_core::ResultItem) -> String {
    // En las extensiones de Raycast, `alt_title` es el nombre de la extensión.
    if provider == "extensions"
        && let Some(ext) = &item.alt_title
    {
        return ext.to_string();
    }
    crate::tools::tool_name_of(provider, &item.key).map_or_else(|| item.subtitle.clone(), str::to_string)
}

/// El nombre de un resultado para un aviso: «Subir volumen» (Sistema).
fn label_of(app: &crate::App, key: &str) -> String {
    match app.engine.borrow_mut().owner_of(key) {
        Some((item, Some(tool))) => {
            if i18n::is_en() {
                format!("“{}” ({tool})", item.title)
            } else {
                format!("«{}» ({tool})", item.title)
            }
        }
        Some((item, None)) => {
            if i18n::is_en() {
                format!("“{}”", item.title)
            } else {
                format!("«{}»", item.title)
            }
        }
        None => t("un comando que ya no está", "a removed command").into(),
    }
}

/// Por qué no se puede poner un atajo.
#[derive(Debug, PartialEq)]
enum Refusal {
    /// Es de otro resultado (su clave): se puede reemplazar.
    Item(String),
    /// Es el que abre Vermar.
    Main,
    /// Lo que se le dice a la persona.
    Other(String),
    /// No sirve para un atajo: no se dice nada y, al soltar las teclas,
    /// vuelve el que había (la (i) explica qué sirve).
    Invalid,
}

impl From<String> for Refusal {
    fn from(text: String) -> Self {
        Refusal::Other(text)
    }
}

/// Muestra en el cuadro de grabar por qué no se puede usar `combo`.
fn show_refusal(window: &Settings, combo: &str, refusal: Refusal) {
    window.set_hotkey_modal_taken(keys_model(combo));
    window.set_hotkey_modal_combo(combo.into());
    window.set_hotkey_modal_bounce(refusal == Refusal::Invalid);
    let (kind, text) = match refusal {
        Refusal::Invalid => (0, String::new()),
        Refusal::Main => (
            2,
            t("Este atajo ya lo usa", "This hotkey is already used by").to_string(),
        ),
        Refusal::Other(text) => (0, text),
        Refusal::Item(key) => {
            let app = APP.with(|a| a.borrow().clone());
            let owner = app.as_ref().and_then(|app| {
                let (item, tool) = app.engine.borrow_mut().owner_of(&key)?;
                let icon = app.icons.parts(&item.icon);
                Some(ItemSetting {
                    key: key.as_str().into(),
                    name: item.title.into(),
                    detail: tool.unwrap_or_default().into(),
                    icon: icon.image,
                    has_icon: icon.has_image,
                    glyph: icon.glyph.into(),
                    ..Default::default()
                })
            });
            window.set_hotkey_modal_owner(owner.unwrap_or_else(|| ItemSetting {
                name: t("Un comando que ya no está", "A removed command").into(),
                glyph: "app".into(),
                ..Default::default()
            }));
            (
                1,
                t("Este atajo ya lo usa", "This hotkey is already used by").to_string(),
            )
        }
    };
    window.set_hotkey_modal_owner_kind(kind);
    window.set_hotkey_modal_error(text.into());
}

/// Avisa al cuadro que se guardó un atajo (arranca la cuenta atrás).
fn bump_saved(window: &Settings) {
    window.set_hotkey_modal_saved(window.get_hotkey_modal_saved().wrapping_add(1));
}

fn clear_refusal(window: &Settings) {
    window.set_hotkey_modal_error(SharedString::new());
    window.set_hotkey_modal_owner_kind(0);
    window.set_hotkey_modal_bounce(false);
    window.set_hotkey_modal_taken(keys_model(""));
    window.set_hotkey_modal_combo(SharedString::new());
}

/// Le pone `combo` a `key` (vacía: el atajo de Vermar) y se lo quita a quien lo
/// tenga. `false` si tampoco así se puede.
fn replace_hotkey(window: &Settings, key: &str, combo: &str) -> bool {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return false;
    };
    let Ok(h) = hotkey::validate(combo) else {
        return false;
    };
    // Los de Vermar están sueltos mientras se graba: si no está libre, es que
    // también lo tiene otra aplicación.
    if !hotkey::is_available(&h) {
        show_refusal(
            window,
            combo,
            Refusal::Other(
                t(
                    "Este atajo también lo usa otra aplicación",
                    "This hotkey is also used by another application",
                )
                .into(),
            ),
        );
        return false;
    }
    let owners: Vec<String> = {
        let cfg = app.config.borrow();
        cfg.items
            .iter()
            .filter(|(other, item)| *other != key && hotkey::Hotkey::parse(&item.hotkey).is_ok_and(|o| o == h))
            .map(|(other, _)| other.clone())
            .collect()
    };
    let name = owners.first().map(|owner| label_of(&app, owner));
    let saved = live::save(|doc| {
        for owner in &owners {
            config::set_item(doc, owner, "hotkey", None);
        }
        if key.is_empty() {
            config::set(doc, None, "hotkey", combo);
        } else {
            config::set_item(doc, key, "hotkey", Some(combo.into()));
        }
    });
    match saved {
        Ok(()) => {
            window.set_hotkey_modal_keys(keys_model(combo));
            clear_refusal(window);
            if let Some(name) = name {
                let msg = if i18n::is_en() {
                    format!("Hotkey updated: {name} no longer has a hotkey")
                } else {
                    format!("Atajo cambiado: {name} se quedó sin atajo")
                };
                show_status(&msg, false);
            }
            true
        }
        Err(e) => {
            show_status(
                &format!("{}: {e}", t("No se pudo guardar", "Could not save")),
                true,
            );
            false
        }
    }
}

/// Tamaño de la ventana (fijo: el de settings.slint), antes del tamaño de la
/// interfaz. Como la de Raycast en tamaño pequeño.
const SETTINGS_WIDTH: f32 = 800.0;
const SETTINGS_HEIGHT: f32 = 522.0;
/// Página "Acerca de" (las de Vermar son 0..3; las herramientas, 10 + i). El
/// orden del menú no es el de estos números: lo pone settings.slint.
pub const ABOUT_PAGE: i32 = 2;
/// Página "Apariencia".
const APPEARANCE_PAGE: i32 = 3;

/// La página de la herramienta Spotify.
pub fn spotify_page() -> i32 {
    crate::tools::page_of("spotify")
}

/// Las páginas de las extensiones de Raycast empiezan aquí (ver settings.slint).
const EXT_PAGE: i32 = 1000;

/// Abre la página de la extensión `slug`. `missing`: la opción que falta llenar.
pub fn open_extension(slug: &str, missing: Option<&str>) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let list = app.extensions.installed();
    let Some(i) = list.iter().position(|e| e.name == slug) else {
        return;
    };
    open_page(EXT_PAGE + i as i32);
    if let Some(missing) = missing {
        let title = &list[i].title;
        let msg = if i18n::is_en() {
            format!("To use {title}, first fill in “{missing}”.")
        } else {
            format!("Para usar {title}, primero llena «{missing}».")
        };
        show_status(&msg, true);
    }
}

/// Abre la ventana en una página (o la trae al frente en esa página).
pub fn open_page(page: i32) {
    open();
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow() {
            window.invoke_show_page(page);
        }
    });
}

/// La ventana de ajustes, si está abierta (para no ocultar el launcher cuando
/// le haces clic).
pub fn hwnd() -> Option<crate::win::HWND> {
    WINDOW.with(|w| w.borrow().as_ref().and_then(|s| win::hwnd_of(s.window())))
}

/// Colores del tema en la ventana (si está abierta).
pub fn set_colors(colors: theme::Colors) {
    let colors = theme::for_settings(colors);
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow() {
            theme::set_colors!(window, colors);
            // La barra de título también, con el fondo y el texto del tema.
            if let Some(h) = win::hwnd_of(window.window()) {
                win::set_title_bar_colors(h, colors.background, colors.text);
            }
        }
    });
}

/// Tamaño de la interfaz para esta ventana (Pequeño, Mediano o Grande).
fn ui_factor() -> f32 {
    APP.with(|a| {
        a.borrow()
            .as_ref()
            .map(|app| app.config.borrow().ui_size.settings_factor())
    })
    .unwrap_or(1.0)
}

/// Cambió el tamaño de la interfaz: la ventana (si está abierta) crece o se
/// achica, centrada en el mismo lugar, con un parpadeo corto como Raycast.
pub fn apply_ui_size() {
    if let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) {
        apply_scale(&window, true);
    }
}

/// Pone la escala de la ventana en (pantalla × tamaño de la interfaz).
/// Con `flash`, la ventana se apaga un instante y vuelve a aparecer, para
/// que no se vea el redibujo a medias.
fn apply_scale(window: &Settings, flash: bool) {
    let Some(h) = win::hwnd_of(window.window()) else {
        return;
    };
    let target = win::monitor_scale(h) * ui_factor();
    let current = window.window().scale_factor();
    if (current - target).abs() < 0.001 {
        return;
    }
    if flash {
        win::set_layered(h, true);
        win::set_alpha(h, 0);
    }
    let rect = win::outer_rect(h);
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
            scale_factor: target,
        });
    // Slint pide su propio tamaño al cambiar la escala (un instante
    // después, y no queda bien), así que el tamaño final se pone después:
    // el mismo rectángulo × el cambio de escala, centrado en el mismo
    // lugar. Directo con Windows: set_size le sumaría una barra de título
    // que la ventana no tiene.
    if let Some((x, y, w, hh)) = rect {
        let k = target / current;
        let (nw, nh) = (
            (w as f32 * k).round() as i32,
            (hh as f32 * k).round() as i32,
        );
        let (nx, ny) = (x + (w - nw) / 2, y + (hh - nh) / 2);
        win::set_rect(h, nx, ny, nw, nh);
        slint::Timer::single_shot(Duration::from_millis(60), move || {
            if let Some(h) = hwnd() {
                win::set_rect(h, nx, ny, nw, nh);
            }
        });
    }
    theme::set_logos!(window, target);
    LAST_LOGO_SCALE.with(|s| s.set(target));
    // Los íconos de las extensiones, al tamaño nuevo.
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        EXT_NAV.with(|n| n.borrow_mut().clear());
        refresh_extensions(window, &app);
    }
    if flash {
        // Vuelve a aparecer en 220 ms, cuando ya tiene su tamaño y se redibujó.
        let start = std::time::Instant::now();
        FLASH.with(|t| {
            t.start(
                slint::TimerMode::Repeated,
                Duration::from_millis(16),
                move || {
                    let Some(h) = hwnd() else {
                        FLASH.with(|t| t.stop());
                        return;
                    };
                    let t = (start.elapsed().as_secs_f32() - 0.1).max(0.0) / 0.12;
                    if t >= 1.0 {
                        win::set_alpha(h, 255);
                        win::set_layered(h, false);
                        FLASH.with(|t| t.stop());
                    } else {
                        win::set_alpha(h, (t * 255.0) as u8);
                    }
                },
            )
        });
    }
}

/// Abre la ventana (o la trae al frente si ya está abierta).
pub fn open() {
    theme::invalidate_cache();
    let existing = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong()));
    if let Some(window) = existing {
        let _ = window.show();
        if let Some(h) = win::hwnd_of(window.window()) {
            win::focus(h);
        }
        return;
    }
    let Ok(window) = Settings::new() else {
        return;
    };
    crate::i18n::apply!(window);
    window.global::<crate::Picker>().on_filter(|options, query| {
        ModelRc::new(VecModel::from(matching(options.iter(), &query)))
    });
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        let model = Rc::new(ItemsModel::new(app.icons.clone()));
        window.set_apps(ModelRc::from(model.clone()));
        APPS.with(|m| *m.borrow_mut() = Some(model));
        let model = Rc::new(ItemsModel::new(app.icons.clone()));
        window.set_commands(ModelRc::from(model.clone()));
        COMMANDS.with(|m| *m.borrow_mut() = Some(model));
        let model = Rc::new(ItemsModel::new(app.icons.clone()));
        window.set_tool_commands(ModelRc::from(model.clone()));
        TOOL_COMMANDS.with(|m| *m.borrow_mut() = Some(model));
        CURRENT_TOOL.with(|c| c.set(None));
        CURRENT_EXT.with(|c| c.borrow_mut().take());
        EXT_NAV.with(|n| n.borrow_mut().clear());
        COMMANDS_FILTER.with(|f| f.borrow_mut().clear());
    }
    window.set_version(env!("CARGO_PKG_VERSION").into());
    // Los colores que se ven ahora en el launcher (el tema activo).
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        theme::set_colors!(window, theme::for_settings(app.colors.get()));
        window.invoke_set_dark(theme::active(&app.config.borrow()).dark);
    }
    let (_, _, init_scale) = win::placement_near_cursor(SETTINGS_WIDTH, SETTINGS_HEIGHT);
    theme::set_logos!(window, init_scale);
    // Cada segundo: memoria en "Acerca de" y estado del índice de archivos.
    TICK.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            if let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) {
                refresh_live(&window);
            }
        })
    });
    wire(&window);
    WINDOW.with(|w| *w.borrow_mut() = Some(window.clone_strong()));
    // Siempre del mismo tamaño y centrada en la pantalla donde está el mouse,
    // como Raycast.
    let (x, y, _) = win::placement_near_cursor(SETTINGS_WIDTH, SETTINGS_HEIGHT);
    window
        .window()
        .set_position(slint::PhysicalPosition::new(x, y));
    let _ = window.show();
    refresh();
    // Centrar con su marco real (barra de título incluida), darle el foco y
    // el color a la barra de título: el sistema de ventanas la crea un instante
    // después de `show`.
    finish_when_ready(0);
}

/// Termina de preparar la ventana de ajustes en cuanto Windows la creó (lo
/// intenta unas veces, cada pocos milisegundos).
fn finish_when_ready(attempt: u32) {
    let hwnd = hwnd();
    match hwnd {
        Some(h) => {
            // La barra de título oscura y el ícono multi-resolución necesitan que la ventana exista.
            if let Some(app) = APP.with(|a| a.borrow().clone()) {
                win::set_dark_title_bar(h, theme::active(&app.config.borrow()).dark);
                let colors = app.colors.get();
                win::set_title_bar_colors(h, colors.background, colors.text);
            }
            win::set_window_icon(h);
            // La barra de título la dibuja la ventana (como Raycast).
            win::remove_title_bar(h);
            if let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) {
                let scale = win::monitor_scale(h);
                theme::set_logos!(window, scale);
                LAST_LOGO_SCALE.with(|s| s.set(scale));
                // El de Raycast en pequeño (winit le sumó una barra de
                // título que la ventana ya no tiene).
                if let Some((x, y, _, _)) = win::outer_rect(h) {
                    win::set_rect(
                        h,
                        x,
                        y,
                        (SETTINGS_WIDTH * scale).round() as i32,
                        (SETTINGS_HEIGHT * scale).round() as i32,
                    );
                }
                // Con el tamaño de la interfaz (antes de centrarla).
                apply_scale(&window, false);
            }
            win::center_visible(h);
            win::focus(h);
        }
        None if attempt < 20 => {
            slint::Timer::single_shot(Duration::from_millis(5), move || {
                finish_when_ready(attempt + 1)
            });
        }
        None => {}
    }
}

/// Los temas del selector (oscuros o claros) y la posición del elegido. Si el
/// elegido no existe, se marca el que se usa en su lugar.
pub fn theme_tiles(
    themes: &[theme::ThemeDef],
    dark: bool,
    cfg: &config::Config,
) -> (Vec<ThemeTile>, i32) {
    let (wanted, fallback) = if dark {
        (cfg.theme_dark.as_str(), theme::DEFAULT_DARK)
    } else {
        (cfg.theme_light.as_str(), theme::DEFAULT_LIGHT)
    };
    let themes: Vec<_> = themes.iter().filter(|t| t.dark == dark).collect();
    let find = |id: &str| themes.iter().position(|t| t.id == id);
    let index = find(wanted).or_else(|| find(fallback));
    let tiles: Vec<ThemeTile> = themes
        .iter()
        .map(|t| ThemeTile {
            id: t.id.as_str().into(),
            name: t.name.as_str().into(),
            vivid: theme::slint_color(theme::vivid(t.colors.background, dark)),
            vivid_secondary: theme::slint_color(theme::vivid(t.colors.background_secondary, dark)),
            background: theme::slint_color(t.colors.background),
            background_secondary: theme::slint_color(t.colors.background_secondary),
            selection: theme::slint_color(t.colors.selection),
            text: theme::slint_color(t.colors.text),
        })
        .collect();
    (tiles, index.map_or(-1, |i| i as i32))
}

/// Actualiza el idioma en la ventana de ajustes si está abierta.
pub fn set_lang() {
    let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) else {
        return;
    };
    crate::i18n::apply!(window);
    refresh();
    let search = window.get_search();
    if !search.is_empty()
        && let Some(app) = APP.with(|a| a.borrow().clone())
    {
        let hits = search_hits(&app, &search);
        window.set_hits(ModelRc::new(VecModel::from(hits)));
    }
}

/// Vuelve a llenar la ventana con la configuración actual (si está abierta).
pub fn refresh() {
    let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) else {
        return;
    };
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let cfg = app.config.borrow().clone();
    window.set_start_at_login(
        cfg.start_at_login
            .unwrap_or_else(crate::autostart::cached_enabled),
    );
    window.set_tray_icon(cfg.tray_icon);
    window.set_auto_update(cfg.auto_update);
    window.set_language(match cfg.language {
        config::Language::System => 0,
        config::Language::Es => 1,
        config::Language::En => 2,
    });
    // El atajo que de verdad está activo (no solo lo que dice el archivo).
    let active = app.main_hotkey.borrow().clone();
    window.set_hotkey_keys(keys_model(&active));
    window.set_hotkey_error(if active != cfg.hotkey {
        t(
            "Atajo de prueba activo (VERMAR_HOTKEY); elegir otro lo reemplaza.",
            "Test hotkey active (VERMAR_HOTKEY); choosing another replaces it.",
        )
        .into()
    } else {
        SharedString::new()
    });
    window.set_follow_system(cfg.theme == Theme::System);
    window.set_theme(live::dark_mode(cfg.theme) as i32);
    // Temas: los de fábrica y los propios.
    let (themes, errors) = theme::all();
    let (tiles, current) = theme_tiles(&themes, true, &cfg);
    window.set_dark_themes(ModelRc::new(VecModel::from(tiles)));
    window.set_dark_theme(current);
    let (tiles, current) = theme_tiles(&themes, false, &cfg);
    window.set_light_themes(ModelRc::new(VecModel::from(tiles)));
    window.set_light_theme(current);
    window.set_themes_error(
        errors
            .first()
            .map(|e| format!("{}: {e}", t("No se pudo leer un tema", "Could not read a theme")))
            .unwrap_or_default()
            .into(),
    );
    window.set_window_compact(cfg.window_mode == config::WindowMode::Compact);
    window.set_ui_size(match cfg.ui_size {
        UiSize::Small => 0,
        UiSize::Medium => 1,
        UiSize::Large => 2,
    });
    window.set_wm_gap(wm_gap_index(cfg.windows.gap));
    window.set_wm_screen_gap(wm_gap_index(cfg.windows.screen_gap));
    window.set_wm_cycle(cfg.windows.cycle);
    set_colors_format(&window, cfg.colors.format);
    set_spotify_options(&window, cfg.spotify.options);
    set_translate_options(&window, &cfg.translate);
    window.set_colors_paste(cfg.colors.paste_first as i32);
    window.set_colors_show_name(cfg.colors.show_name);
    window.set_colors_names(
        COLOR_NAMES
            .iter()
            .position(|n| *n == cfg.colors.names_per_group)
            .unwrap_or(0) as i32,
    );
    set_dark(theme::active(&cfg).dark);
    window.set_apps_folders(ModelRc::new(VecModel::from(
        cfg.apps
            .folders
            .iter()
            .map(|f| SharedString::from(f.to_string_lossy().as_ref()))
            .collect::<Vec<_>>(),
    )));
    refresh_apps(&window);
    // La de Raycast usa la misma app de Spotify.
    app.extensions.set_known_client("spotify-player", &cfg.spotify.client_id);
    refresh_extensions(&window, &app);
    refresh_commands(&window, &app, &cfg);
    refresh_tools(&window, &cfg);
    refresh_files(&window, &cfg);
    refresh_clipboard(&window, &cfg);
    refresh_engines(&window, &cfg);
    if window.get_spotify_client_id().trim() != cfg.spotify.client_id.as_str() {
        window.set_spotify_client_id(cfg.spotify.client_id.as_str().into());
    }
    window.set_spotify_id_ok(vermar_media::is_client_id(&window.get_spotify_client_id()));
    window.set_scripts_folder(
        crate::scripts_dir()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    set_currencies(&window, &cfg.base_currency);
    refresh_live(&window);
}

/// Lo que cambia solo (cada segundo): memoria y estado del índice.
fn refresh_live(window: &Settings) {
    if let Some(h) = win::hwnd_of(window.window()) {
        // Si pasó a otra pantalla, Windows le puso la escala de esa pantalla:
        // se le vuelve a sumar el tamaño de la interfaz.
        apply_scale(window, false);
        let scale = win::monitor_scale(h) * ui_factor();
        if (LAST_LOGO_SCALE.with(|s| s.get()) - scale).abs() > 0.01 {
            LAST_LOGO_SCALE.with(|s| s.set(scale));
            theme::set_logos!(window, scale);
            win::set_window_icon(h);
        }
    }
    if let Some(bytes) = win::private_memory() {
        let mb = i18n::format_decimal(bytes as f64 / 1_048_576.0, 1);
        window.set_memory(format!("{mb} MB").into());
    }
    let (status, button, enabled) = crate::update::status();
    window.set_update_status(status.into());
    window.set_update_button(button.into());
    window.set_update_enabled(enabled);
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let status = app.files.status();
    window.set_files_building(status.building);
    window.set_files_summary(
        if status.building {
            let n = i18n::format_int(status.count as u64);
            if i18n::is_en() {
                format!("Indexing… ({n} items so far)")
            } else {
                format!("Indexando… ({n} elementos hasta ahora)")
            }
        } else if !app.config.borrow().files.enabled {
            t("Desactivada", "Disabled").to_string()
        } else {
            let n = i18n::format_int(status.count as u64);
            if i18n::is_en() {
                let age = status
                    .age
                    .map(|d| match d.as_secs() / 60 {
                        0 => "just now".to_string(),
                        m => format!("{m} min ago"),
                    })
                    .unwrap_or_else(|| "never".into());
                format!("{n} items · updated {age}")
            } else {
                let age = status
                    .age
                    .map(|d| match d.as_secs() / 60 {
                        0 => "hace un momento".to_string(),
                        m => format!("hace {m} min"),
                    })
                    .unwrap_or_else(|| "nunca".into());
                format!("{n} elementos · actualizado {age}")
            }
        }
        .into(),
    );
    let clip_count = app.clipboard.count();
    let clip_n = i18n::format_int(clip_count as u64);
    window.set_clip_summary(
        if i18n::is_en() {
            format!("Type “cb” to open it · {clip_n} saved")
        } else if clip_count == 1 {
            format!("Escribe «cb» para verlo · {clip_n} guardado")
        } else {
            format!("Escribe «cb» para verlo · {clip_n} guardados")
        }
        .into(),
    );
    refresh_spotify(window, &app);
}

fn refresh_spotify(window: &Settings, app: &crate::App) {
    match app.spotify.auth_status() {
        vermar_media::AuthStatus::Connected(account) => {
            window.set_spotify_connected(true);
            window.set_spotify_connecting(false);
            window.set_spotify_account(account.into());
        }
        vermar_media::AuthStatus::Connecting => {
            window.set_spotify_connected(false);
            window.set_spotify_connecting(true);
            window.set_spotify_account(SharedString::new());
        }
        vermar_media::AuthStatus::Disconnected => {
            window.set_spotify_connected(false);
            window.set_spotify_connecting(false);
            window.set_spotify_account(SharedString::new());
        }
    }
}

fn strings(items: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// Los primeros `max` nombres sin repetir, y cuántos más hay: "Escritorio,
/// Documentos, Imágenes y 4 más".
fn short_list(names: &[String], max: usize) -> String {
    let mut unique: Vec<&str> = Vec::new();
    for name in names {
        if !unique.contains(&name.as_str()) {
            unique.push(name);
        }
    }
    let rest = unique.len().saturating_sub(max);
    let shown = unique[..unique.len().min(max)].join(", ");
    match rest {
        0 => shown,
        n => format!("{shown} {} {n} {}", t("y", "and"), t("más", "more")),
    }
}

fn refresh_files(window: &Settings, cfg: &config::Config) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    window.set_files_enabled(cfg.files.enabled);
    let defaults: Vec<String> = app
        .files
        .default_roots()
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    window.set_files_defaults(short_list(&defaults, 3).into());
    window.set_files_folders(strings(
        cfg.files
            .folders
            .iter()
            .map(|f| f.to_string_lossy().into_owned()),
    ));
    window.set_files_ignore(strings(cfg.files.ignore.iter().cloned()));
}

fn refresh_clipboard(window: &Settings, cfg: &config::Config) {
    window.set_clip_enabled(cfg.clipboard.enabled);
    window.set_clip_max(cfg.clipboard.max_items as i32);
    window.set_clip_ignore(strings(cfg.clipboard.ignore_apps.iter().cloned()));
    let rows: Vec<SnippetRow> = cfg
        .snippets
        .iter()
        .map(|(keyword, text)| SnippetRow {
            keyword: keyword.as_str().into(),
            preview: text.replace('\n', " ⏎ ").into(),
        })
        .collect();
    window.set_snippets(ModelRc::new(VecModel::from(rows)));
}

/// Los buscadores de Búsqueda web, de la A a la Z por su nombre.
fn refresh_engines(window: &Settings, cfg: &config::Config) {
    let mut rows: Vec<EngineRow> = cfg
        .web_search
        .iter()
        .map(|(prefix, engine)| EngineRow {
            prefix: prefix.as_str().into(),
            name: engine.name.as_str().into(),
            site: site_of(&engine.url).into(),
        })
        .collect();
    rows.sort_by_cached_key(|r| i18n::fold(&r.name));
    window.set_engines(ModelRc::new(VecModel::from(rows)));
}

/// El sitio de una dirección, sin lo que sobra: «youtube.com».
fn site_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

/// Dónde va un comando en las listas: agrupados por herramienta (`section`),
/// de la A a la Z, y dentro de cada una también. Solo los del sistema
/// conservan su propio orden, para que los del volumen queden juntos.
fn command_order(provider: &str, section: &str, title: &str) -> (String, String) {
    let title = if provider == "system" { String::new() } else { title_order(title) };
    (title_order(section), title)
}

/// El título sin tildes ni mayúsculas, y con los números por su valor: el
/// 25 % va antes que el 100 %.
fn title_order(title: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for c in i18n::fold(title).chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            out.push_str(&format!("{digits:0>6}"));
            digits.clear();
        }
        out.push(c);
    }
    out
}

/// Comandos de todos los proveedores, con sus ajustes de config.toml.
fn refresh_commands(window: &Settings, app: &crate::App, cfg: &config::Config) {
    let mut tagged = app.engine.borrow_mut().all_commands_tagged();
    for (provider, item) in &mut tagged {
        item.subtitle = section_of(provider, item);
    }
    // Es estable: los del sistema empatan y conservan su orden.
    tagged.sort_by_cached_key(|(provider, item)| command_order(provider, &item.subtitle, &item.title));
    // Los de la herramienta abierta, para su página.
    let current = CURRENT_TOOL.with(|c| c.get());
    let current_ext = CURRENT_EXT.with(|c| c.borrow().as_ref().map(|slug| format!("ext:{slug}/")));
    let mut mine: Vec<vermar_core::ResultItem> = Vec::new();
    let words = Words::new(&COMMANDS_FILTER.with(|f| f.borrow().clone()));
    let alias = |key: &str| cfg.items.get(key).map(|i| i.alias.as_str()).unwrap_or_default();
    let mut commands = Vec::with_capacity(tagged.len());
    for (provider, item) in tagged {
        if current.is_some() && crate::tools::tool_of(provider, &item.key) == current
            || current_ext.as_ref().is_some_and(|ext| item.key.starts_with(ext))
        {
            mine.push(item.clone());
        }
        // También por la herramienta («spotify») y por el alias.
        if words.rank(&item.title, &format!("{} {}", item.subtitle, alias(&item.key))).is_some() {
            commands.push(item);
        }
    }
    let entry = |c: vermar_core::ResultItem| {
        let item = cfg.items.get(&c.key).cloned().unwrap_or_default();
        ItemEntry {
            name: c.title,
            detail: c.subtitle,
            icon: c.icon,
            visible: !item.hidden,
            alias: item.alias,
            hotkey: item.hotkey,
            key: c.key,
        }
    };
    let tool_entries: Vec<ItemEntry> = mine.into_iter().map(entry).collect();
    TOOL_COMMANDS.with(|m| {
        if let Some(model) = &*m.borrow() {
            model.set(tool_entries);
            window.set_tool_commands_on(model.on_count());
        }
    });
    let entries: Vec<ItemEntry> = commands.into_iter().map(entry).collect();
    COMMANDS.with(|m| {
        if let Some(model) = &*m.borrow() {
            model.set(entries);
            window.set_commands_on(model.on_count());
        }
    });
}

/// Agrega o quita un texto de una lista de config.toml (`[tabla] clave = [...]`).
fn edit_list(table: &str, key: &str, current: Vec<String>, change: impl FnOnce(&mut Vec<String>)) {
    let mut list = current;
    change(&mut list);
    save(|doc| {
        config::set(
            doc,
            Some(table),
            key,
            config::string_array(list.iter().map(String::as_str)),
        )
    });
}

fn current_config() -> Option<config::Config> {
    APP.with(|a| a.borrow().as_ref().map(|app| app.config.borrow().clone()))
}

/// Valida y guarda el snippet del editor.
fn save_snippet(window: &Settings) {
    let key = window.get_snippet_key().trim().to_string();
    let text = window.get_snippet_text().to_string();
    let original = SNIPPET_ORIGINAL.with(|o| o.borrow().clone());
    let error = if key.is_empty() {
        Some(t(
            "Escribe la palabra que lo activa.",
            "Enter the keyword that triggers it.",
        ))
    } else if key.contains(char::is_whitespace) {
        Some(t(
            "La palabra no puede tener espacios.",
            "The keyword cannot contain spaces.",
        ))
    } else if text.trim().is_empty() {
        Some(t(
            "Escribe el texto del snippet.",
            "Enter the snippet text.",
        ))
    } else if key != original
        && current_config().is_some_and(|c| c.snippets.iter().any(|(k, _)| *k == key))
    {
        Some(t(
            "Ya hay un snippet con esa palabra.",
            "A snippet with that keyword already exists.",
        ))
    } else {
        None
    };
    if let Some(error) = error {
        window.set_snippet_error(error.into());
        return;
    }
    window.set_snippet_error(SharedString::new());
    match live::save(|doc| put_snippet(doc, &original, &key, &text)) {
        Ok(()) => {
            window.set_snippet_editing(false);
            show_status("", false);
        }
        Err(e) => window.set_snippet_error(e.into()),
    }
}

/// Guarda el snippet `key` con `text` en `[snippets]`. Si se renombró
/// (`original` distinto de `key`), borra el anterior.
fn put_snippet(doc: &mut toml_edit::DocumentMut, original: &str, key: &str, text: &str) {
    if !original.is_empty()
        && original != key
        && let Some(table) = doc.get_mut("snippets").and_then(|t| t.as_table_mut())
    {
        table.remove(original);
    }
    config::set(doc, Some("snippets"), key, text);
}

/// Por qué no se puede guardar un buscador; `None` si está bien. `original`:
/// el prefijo que tenía (vacío si es nuevo). `mode`: a quién pertenece ese
/// prefijo si ya abre otra cosa, como «f» con los archivos.
fn engine_error(
    engines: &[(String, config::WebEngine)],
    original: &str,
    prefix: &str,
    name: &str,
    url: &str,
    mode: Option<&str>,
) -> Option<String> {
    let site = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    let same = |other: &str| other.eq_ignore_ascii_case(prefix);
    if prefix.is_empty() {
        Some(t("Escribe el prefijo.", "Enter the prefix.").into())
    } else if prefix.contains(char::is_whitespace) {
        Some(t("El prefijo no puede tener espacios.", "The prefix cannot contain spaces.").into())
    } else if let Some((_, engine)) = engines.iter().find(|(p, _)| same(p) && p != original) {
        Some(if i18n::is_en() {
            format!("{} already uses that prefix.", engine.name)
        } else {
            format!("Ese prefijo ya es de {}.", engine.name)
        })
    } else if let Some(mode) = mode.filter(|_| !same(original)) {
        Some(if i18n::is_en() {
            format!("That prefix already opens {mode}.")
        } else {
            format!("Ese prefijo ya abre {mode}.")
        })
    } else if name.is_empty() {
        Some(t("Escribe el nombre.", "Enter the name.").into())
    } else if site.is_none_or(|s| s.is_empty() || s.starts_with('/')) {
        Some(t("La dirección debe empezar por https://", "The address must start with https://").into())
    } else if !url.contains("{q}") {
        Some(
            t(
                "Falta {q} en la dirección: ahí va lo que buscas.",
                "The address needs {q} where your search goes.",
            )
            .into(),
        )
    } else {
        None
    }
}

/// Guarda el buscador del editor.
fn save_engine(window: &Settings) {
    let (Some(app), Some(cfg)) = (APP.with(|a| a.borrow().clone()), current_config()) else {
        return;
    };
    let prefix = window.get_engine_prefix().trim().to_string();
    let engine = config::WebEngine {
        name: window.get_engine_name().trim().to_string(),
        url: window.get_engine_url().trim().to_string(),
    };
    let original = ENGINE_ORIGINAL.with(|o| o.borrow().clone());
    let mode = app.engine.borrow().mode_of(&prefix);
    let error = engine_error(&cfg.web_search, &original, &prefix, &engine.name, &engine.url, mode);
    if let Some(error) = error {
        window.set_engine_error(error.into());
        return;
    }
    let mut engines = cfg.web_search;
    engines.retain(|(p, _)| *p != original);
    engines.push((prefix, engine));
    match live::save(|doc| put_engines(doc, &engines)) {
        Ok(()) => {
            window.set_engine_error(SharedString::new());
            window.set_engine_editing(false);
        }
        Err(e) => window.set_engine_error(e.into()),
    }
}

/// Deja `[web_search]` con estos buscadores: agrega o cambia los que falten y
/// quita los demás, sin tocar los que siguen igual (ni sus comentarios). Si la
/// sección no existía (se usaban los de fábrica), quedan escritos todos.
fn put_engines(doc: &mut toml_edit::DocumentMut, engines: &[(String, config::WebEngine)]) {
    if doc.get("web_search").and_then(|t| t.as_table_like()).is_none() {
        doc["web_search"] = toml_edit::table();
    }
    let Some(table) = doc["web_search"].as_table_like_mut() else {
        return;
    };
    let gone: Vec<String> = table
        .iter()
        .map(|(key, _)| key.to_string())
        .filter(|key| !engines.iter().any(|(p, _)| p == key))
        .collect();
    for key in &gone {
        table.remove(key);
    }
    for (prefix, engine) in engines {
        let same = table.get(prefix).and_then(|e| e.as_table_like()).is_some_and(|e| {
            let is = |field: &str, value: &str| e.get(field).and_then(|v| v.as_str()) == Some(value);
            is("name", &engine.name) && is("url", &engine.url)
        });
        if !same {
            let mut entry = toml_edit::InlineTable::new();
            entry.insert("name", engine.name.as_str().into());
            entry.insert("url", engine.url.as_str().into());
            table.insert(prefix, toml_edit::value(entry));
        }
    }
}

/// Llena la lista de apps (con el filtro escrito) y el resumen de arriba.
fn refresh_apps(window: &Settings) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let cfg = app.config.borrow().clone();
    let filter = APPS_FILTER.with(|f| f.borrow().clone());
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter.trim());
    let apps = app.apps.apps();
    let total = apps.len();
    let entries: Vec<ItemEntry> = apps
        .into_iter()
        .filter(|a| filter.trim().is_empty() || fuzzy.score(&a.name).is_some())
        .map(|a| {
            let key = a.key();
            let item = cfg.items.get(&key).cloned().unwrap_or_default();
            ItemEntry {
                name: a.name.clone(),
                detail: a.detail().into(),
                icon: a.icon(),
                visible: !item.hidden,
                alias: item.alias,
                hotkey: item.hotkey,
                key,
            }
        })
        .collect();
    let hidden = cfg
        .items
        .iter()
        .filter(|(k, i)| k.starts_with("apps:") && i.hidden)
        .count();
    let loading = app.apps.is_loading();
    window.set_apps_loading(loading);
    window.set_apps_summary(
        if loading && total == 0 {
            t("Buscando apps…", "Scanning apps…").to_string()
        } else if i18n::is_en() {
            let age = app
                .apps
                .age()
                .map(|d| match d.as_secs() / 60 {
                    0 => " · updated just now".to_string(),
                    m => format!(" · updated {m} min ago"),
                })
                .unwrap_or_default();
            format!("{total} apps · {hidden} hidden{age}")
        } else {
            let age = app
                .apps
                .age()
                .map(|d| match d.as_secs() / 60 {
                    0 => " · actualizado hace un momento".to_string(),
                    m => format!(" · actualizado hace {m} min"),
                })
                .unwrap_or_default();
            format!("{total} apps · {hidden} ocultas{age}")
        }
        .into(),
    );
    APPS.with(|m| {
        if let Some(model) = &*m.borrow() {
            model.set(entries);
            window.set_apps_on(model.on_count());
        }
    });
}

/// Mientras se reescanea, revisa cada 300 ms si ya terminó.
fn watch_rescan() {
    APPS_POLL.with(|t| {
        t.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(300),
            || {
                let loading = APP
                    .with(|a| a.borrow().as_ref().map(|app| app.apps.is_loading()))
                    .unwrap_or(false);
                if let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong()))
                {
                    refresh_apps(&window);
                }
                if !loading {
                    APPS_POLL.with(|t| t.stop());
                }
            },
        )
    });
}

/// Cambia el tema de la ventana (si está abierta).
pub fn set_dark(dark: bool) {
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow() {
            window.invoke_set_dark(dark);
            if let Some(h) = win::hwnd_of(window.window()) {
                win::set_dark_title_bar(h, dark);
            }
        }
    });
}

/// Muestra un error junto al campo del atajo (si la ventana está abierta).
pub fn show_hotkey_error(message: &str) {
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow() {
            window.set_hotkey_error(message.into());
        }
    });
}

/// Aviso flotante. Solo se usa para errores (los cambios se guardan en
/// silencio); se borra solo a los pocos segundos o con el siguiente cambio
/// que sí se guarde.
pub fn show_status(message: &str, error: bool) {
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow() {
            window.set_status(message.into());
            window.set_status_error(error);
        }
    });
    STATUS_TIMER.with(|t| {
        if message.is_empty() {
            t.stop();
        } else {
            t.start(slint::TimerMode::SingleShot, Duration::from_secs(8), || {
                show_status("", false)
            })
        }
    });
}

fn show_uninstalled(title: &str) {
    let msg = if i18n::is_en() {
        format!("{title} was uninstalled. You can reinstall it from the Store.")
    } else {
        format!("{title} se desinstaló. Puedes volver a instalarla desde la Tienda.")
    };
    show_status(&msg, false);
}

/// Carpetas de apps portables de la configuración, como texto.
fn current_folders() -> Vec<String> {
    APP.with(|a| {
        a.borrow()
            .as_ref()
            .map(|app| {
                app.config
                    .borrow()
                    .apps
                    .folders
                    .iter()
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// `"Ctrl+Alt+K"` → `["Ctrl", "Alt", "K"]` (para dibujar las teclas).
fn keys_model(hotkey: &str) -> ModelRc<SharedString> {
    if hotkey.trim().is_empty() {
        return ModelRc::new(VecModel::<SharedString>::default());
    }
    let keys: Vec<SharedString> = match hotkey.strip_suffix("++") {
        Some(rest) => rest.split('+').chain(["+"]).map(Into::into).collect(),
        None => hotkey.split('+').map(Into::into).collect(),
    };
    ModelRc::new(VecModel::from(keys))
}

/// Guarda con `live::save`, en silencio. Si falla, muestra el error.
fn save(edit: impl FnOnce(&mut toml_edit::DocumentMut)) {
    match live::save(edit) {
        Ok(()) => show_status("", false),
        Err(e) => show_status(
            &format!("{}: {e}", t("No se pudo guardar", "Could not save")),
            true,
        ),
    }
}

/// Elige el tema de un modo (también desde la configuración inicial).
pub fn pick_theme(id: &str, dark: bool) {
    let key = if dark { "theme_dark" } else { "theme_light" };
    let follow = current_config().is_some_and(|c| c.theme == Theme::System);
    save(|doc| {
        config::set(doc, None, key, id);
        // Sin seguir al sistema, elegir un tema también cambia al modo de
        // ese tema: así se ve al instante.
        if !follow {
            let mode = if dark { Theme::Dark } else { Theme::Light };
            config::set(doc, None, "theme", mode.as_str());
        }
    });
}

/// Texto de un atajo a partir de la tecla que dio Slint y los modificadores.
fn hotkey_text(key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> Option<String> {
    use slint::platform::Key;
    let named: &[(Key, &str)] = &[
        (Key::Space, "Space"),
        (Key::Return, "Enter"),
        (Key::Tab, "Tab"),
        (Key::Backspace, "Backspace"),
        (Key::Delete, "Delete"),
        (Key::Insert, "Insert"),
        (Key::Home, "Home"),
        (Key::End, "End"),
        (Key::PageUp, "PageUp"),
        (Key::PageDown, "PageDown"),
        (Key::UpArrow, "Up"),
        (Key::DownArrow, "Down"),
        (Key::LeftArrow, "Left"),
        (Key::RightArrow, "Right"),
        (Key::F1, "F1"),
        (Key::F2, "F2"),
        (Key::F3, "F3"),
        (Key::F4, "F4"),
        (Key::F5, "F5"),
        (Key::F6, "F6"),
        (Key::F7, "F7"),
        (Key::F8, "F8"),
        (Key::F9, "F9"),
        (Key::F10, "F10"),
        (Key::F11, "F11"),
        (Key::F12, "F12"),
    ];
    // La tecla Windows sola (el botón "Usar la tecla Windows").
    if key == SharedString::from(Key::Meta).as_str() {
        return (meta && !ctrl && !alt && !shift).then(|| "Win".to_string());
    }
    let name = if key == " " {
        "Space".to_string()
    } else if let Some((_, n)) = named
        .iter()
        .find(|(k, _)| SharedString::from(*k).as_str() == key)
    {
        n.to_string()
    } else {
        let mut chars = key.chars();
        let c = chars.next()?;
        if chars.next().is_some() || c.is_control() {
            return None;
        }
        c.to_uppercase().collect()
    };
    let mut parts = Vec::new();
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    if meta {
        parts.push("Win");
    }
    let mut text = parts.join("+");
    if !text.is_empty() {
        text.push('+');
    }
    text.push_str(&name);
    Some(text)
}

/// Valida un atajo principal nuevo: formato, que esté libre y que no lo use
/// ya un resultado.
fn check_main_hotkey(text: &str) -> Result<(), Refusal> {
    let h = hotkey::validate(text).map_err(|_| Refusal::Invalid)?;
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return Ok(());
    };
    let cfg = app.config.borrow();
    for (key, item) in &cfg.items {
        if hotkey::Hotkey::parse(&item.hotkey).is_ok_and(|other| other == h) {
            return Err(Refusal::Item(key.clone()));
        }
    }
    // El atajo actual cuenta como ocupado (lo tiene Vermar): está bien.
    let current = hotkey::Hotkey::parse(&app.main_hotkey.borrow()).ok();
    if current != Some(h) && !hotkey::is_available(&h) {
        return Err(Refusal::Other(
            t(
                "Este atajo ya lo usa otra aplicación",
                "This hotkey is already used by another application",
            )
            .into(),
        ));
    }
    Ok(())
}

fn set_hotkey(window: &Settings, text: String) -> bool {
    match check_main_hotkey(&text) {
        Ok(()) => {
            window.set_hotkey_error(SharedString::new());
            save(|doc| config::set(doc, None, "hotkey", text.as_str()));
            true
        }
        Err(e) => {
            let why = match e {
                Refusal::Other(text) => text,
                Refusal::Invalid => t("Ese atajo no sirve", "That hotkey isn't valid").into(),
                Refusal::Main => t(
                    "Este atajo ya es el de Vermar",
                    "This hotkey is already used by Vermar",
                )
                .into(),
                Refusal::Item(key) => {
                    let app = APP.with(|a| a.borrow().clone());
                    let name = app.map(|app| label_of(&app, &key)).unwrap_or_default();
                    if i18n::is_en() {
                        format!("{text} is already used by {name}")
                    } else {
                        format!("{text} ya lo usa {name}")
                    }
                }
            };
            window.set_hotkey_error(format!("{}. {why}.", t("No se guardó", "Not saved")).into());
            false
        }
    }
}

/// Vuelve a registrar los atajos de Vermar (el principal y los de resultados).
fn resume_hotkeys() {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let cfg = app.config.borrow();
    let main = app.main_hotkey.borrow().clone();
    if let Ok(h) = hotkey::Hotkey::parse(&main) {
        hotkey::send(hotkey::Command::SetMain(Some(h)));
    }
    hotkey::send(hotkey::Command::SetItems(live::item_hotkeys(&cfg.items)));
}

/// Suelta todos los atajos de Vermar mientras se graba uno: si no, Windows
/// los atraparía antes de que la combinación llegue a la ventana.
fn suspend_hotkeys() {
    hotkey::send(hotkey::Command::SetMain(None));
    hotkey::send(hotkey::Command::SetItems(Vec::new()));
}

/// Valida el atajo de un resultado: formato, que no lo use Vermar para otra
/// cosa y que esté libre.
fn check_item_hotkey(key: &str, text: &str) -> Result<(), Refusal> {
    let h = hotkey::validate(text).map_err(|_| Refusal::Invalid)?;
    if h.is_win_alone() {
        return Err(Refusal::Invalid);
    }
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return Ok(());
    };
    let cfg = app.config.borrow();
    if hotkey::Hotkey::parse(&cfg.hotkey).is_ok_and(|main| main == h) {
        return Err(Refusal::Main);
    }
    for (other, item) in &cfg.items {
        if other != key && hotkey::Hotkey::parse(&item.hotkey).is_ok_and(|o| o == h) {
            return Err(Refusal::Item(other.clone()));
        }
    }
    // Mientras se graba, los atajos de Vermar están sueltos: si no está
    // libre, lo tiene otra aplicación.
    if !hotkey::is_available(&h) {
        return Err(Refusal::Other(
            t(
                "Este atajo ya lo usa otra aplicación",
                "This hotkey is already used by another application",
            )
            .into(),
        ));
    }
    Ok(())
}

/// Valida un alias: que no lo tenga otro resultado.
fn check_alias(key: &str, alias: &str) -> Result<(), String> {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return Ok(());
    };
    let cfg = app.config.borrow();
    let wanted = alias.to_lowercase();
    for (other, item) in &cfg.items {
        if other != key && item.alias.trim().to_lowercase() == wanted {
            let owner = label_of(&app, other);
            return Err(if i18n::is_en() {
                format!("The alias “{alias}” is already used by {owner}")
            } else {
                format!("El alias «{alias}» ya lo usa {owner}")
            });
        }
    }
    Ok(())
}

/// Mueve la ventana al arrastrar su barra de título propia (también la de la
/// configuración inicial).
pub fn drag_window<T: ComponentHandle + 'static>(weak: &slint::Weak<T>) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    if let Some(h) = win::hwnd_of(window.window()) {
        // Mientras Windows mueve la ventana se queda con el mouse, y la
        // interfaz no se entera de que se soltó el botón: la barra se
        // quedaba "apretada" y se tragaba los clics siguientes. Se le
        // avisa que se soltó en cuanto termina este evento.
        #[cfg(not(windows))]
        let dragged = weak.upgrade();
        let weak = weak.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(window) = weak.upgrade() {
                let w = window.window();
                w.dispatch_event(slint::platform::WindowEvent::PointerReleased {
                    position: slint::LogicalPosition::new(-1.0, -1.0),
                    button: slint::platform::PointerEventButton::Left,
                });
                w.dispatch_event(slint::platform::WindowEvent::PointerExited);
            }
        });
        #[cfg(windows)]
        win::start_window_drag(h, None);
        #[cfg(not(windows))]
        if let Some(window) = dragged {
            let _ = h;
            win::start_window_drag(window.window(), None);
        }
    }
}

fn wire(window: &Settings) {
    // Barra de título propia: arrastrar, minimizar, cerrar (no se maximiza:
    // la ventana tiene un tamaño fijo).
    let weak = window.as_weak();
    window.on_window_drag(move || drag_window(&weak));
    let weak = window.as_weak();
    window.on_window_minimize(move || {
        if let Some(window) = weak.upgrade() {
            window.window().set_minimized(true);
        }
    });
    let weak = window.as_weak();
    window.on_window_close(move || {
        if let Some(h) = weak.upgrade().and_then(|w| win::hwnd_of(w.window())) {
            win::request_close(h);
        }
    });

    // Cerrar: se oculta y se destruye un instante después (no se puede
    // destruir dentro de su propio evento).
    window.window().on_close_requested(move || {
        resume_hotkeys();
        slint::Timer::single_shot(Duration::ZERO, || {
            WINDOW.with(|w| w.borrow_mut().take());
            APPS.with(|m| m.borrow_mut().take());
            COMMANDS.with(|m| m.borrow_mut().take());
            APPS_FILTER.with(|f| f.borrow_mut().clear());
            TICK.with(|t| t.stop());
            APPS_POLL.with(|t| t.stop());
        });
        CloseRequestResponse::HideWindow
    });

    let weak = window.as_weak();
    window.on_search_edited(move |text| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        let hits = search_hits(&app, &text);
        window.set_hits(ModelRc::new(VecModel::from(hits)));
    });

    window.on_set_start_at_login(|on| save(|doc| config::set(doc, None, "start_at_login", on)));
    window.on_set_tray_icon(|on| save(|doc| config::set(doc, None, "tray_icon", on)));
    window.on_set_auto_update(|on| save(|doc| config::set(doc, None, "auto_update", on)));
    let weak = window.as_weak();
    window.on_update_clicked(move || {
        crate::update::button_clicked();
        if let Some(window) = weak.upgrade() {
            refresh_live(&window);
        }
    });

    // Mientras se graba un atajo, el actual se suelta: si no, Windows lo
    // atraparía antes de que llegue a la ventana.
    let weak = window.as_weak();
    window.on_hotkey_recording(move |on| {
        if on {
            if let Some(window) = weak.upgrade() {
                window.set_hotkey_error(SharedString::new());
            }
            suspend_hotkeys();
        } else {
            if let Some(window) = weak.upgrade() {
                window.set_hotkey_error(SharedString::new());
            }
            resume_hotkeys();
        }
    });

    // --- Aplicaciones ---
    let weak = window.as_weak();
    window.on_apps_filter_edited(move |text| {
        APPS_FILTER.with(|f| *f.borrow_mut() = text.to_string());
        if let Some(window) = weak.upgrade() {
            refresh_apps(&window);
        }
    });
    window.on_apps_rescan(|| {
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            app.apps.rescan();
        }
        watch_rescan();
    });
    let weak = window.as_weak();
    window.on_apps_add_folder(move || {
        let owner = weak.upgrade().and_then(|w| win::hwnd_of(w.window()));
        win::pick_folder_then(owner, |folder| {
            let mut folders = current_folders();
            if !folders.iter().any(|f| f.eq_ignore_ascii_case(&folder)) {
                folders.push(folder);
            }
            save(|doc| {
                config::set(
                    doc,
                    Some("apps"),
                    "folders",
                    config::string_array(folders.iter().map(String::as_str)),
                )
            });
            watch_rescan();
        });
    });
    window.on_apps_remove_folder(|i| {
        let mut folders = current_folders();
        if (i as usize) < folders.len() {
            folders.remove(i as usize);
        }
        save(|doc| {
            config::set(
                doc,
                Some("apps"),
                "folders",
                config::string_array(folders.iter().map(String::as_str)),
            )
        });
        watch_rescan();
    });

    // --- Búsqueda de archivos ---
    window.on_files_set_enabled(|on| save(|doc| config::set(doc, Some("files"), "enabled", on)));
    let weak = window.as_weak();
    window.on_files_add_folder(move || {
        let owner = weak.upgrade().and_then(|w| win::hwnd_of(w.window()));
        win::pick_folder_then(owner, |folder| {
            let Some(cfg) = current_config() else { return };
            let current = cfg
                .files
                .folders
                .iter()
                .map(|f| f.to_string_lossy().into_owned())
                .collect();
            edit_list("files", "folders", current, |list| {
                if !list.iter().any(|f| f.eq_ignore_ascii_case(&folder)) {
                    list.push(folder);
                }
            });
        });
    });
    window.on_files_remove_folder(|i| {
        let Some(cfg) = current_config() else { return };
        let current = cfg
            .files
            .folders
            .iter()
            .map(|f| f.to_string_lossy().into_owned())
            .collect();
        edit_list("files", "folders", current, |list| {
            if (i as usize) < list.len() {
                list.remove(i as usize);
            }
        });
    });
    window.on_files_add_ignore(|text| {
        let name = text.trim().trim_matches(['\\', '/']).to_string();
        if name.is_empty() || name.contains(['\\', '/', '*', '?']) {
            show_status(
                t(
                    "Escribe solo el nombre de la carpeta, sin rutas ni comodines.",
                    "Enter only the folder name, without paths or wildcards.",
                ),
                true,
            );
            return;
        }
        let Some(cfg) = current_config() else { return };
        edit_list("files", "ignore", cfg.files.ignore, |list| {
            if !list.iter().any(|p| p.eq_ignore_ascii_case(&name)) {
                list.push(name);
            }
        });
    });
    window.on_files_remove_ignore(|i| {
        let Some(cfg) = current_config() else { return };
        edit_list("files", "ignore", cfg.files.ignore, |list| {
            if (i as usize) < list.len() {
                list.remove(i as usize);
            }
        });
    });
    window.on_files_rebuild(|| {
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            app.files.rebuild();
        }
    });

    // --- Comandos y scripts ---
    let weak = window.as_weak();
    window.on_commands_filter_edited(move |text| {
        let before = COMMANDS_FILTER.with(|f| f.replace(text.to_string()));
        if before != text.as_str()
            && let Some(window) = weak.upgrade()
            && let Some(app) = APP.with(|a| a.borrow().clone())
        {
            let cfg = app.config.borrow().clone();
            refresh_commands(&window, &app, &cfg);
        }
    });
    window.on_open_scripts_folder(|| {
        if let Some(dir) = crate::scripts_dir() {
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = actions::open(&dir.to_string_lossy()) {
                show_status(&e, true);
            }
        }
    });

    // --- Portapapeles y snippets ---
    window.on_open_tool(|i| {
        CURRENT_EXT.with(|c| c.borrow_mut().take());
        CURRENT_TOOL.with(|c| c.set(Some(i.max(0) as usize)));
        refresh();
    });
    wire_extensions(window);
    window.on_tool_set_active(|on| {
        if let Some(i) = CURRENT_TOOL.with(|c| c.get())
            && let Err(e) = crate::tools::set_active(i, on)
        {
            show_status(
                &format!("{}: {e}", t("No se pudo guardar", "Could not save")),
                true,
            );
        }
    });
    let weak = window.as_weak();
    window.on_tool_uninstall(move || {
        if let Some(slug) = CURRENT_EXT.with(|c| c.borrow().clone()) {
            let title = current_extension().map(|e| e.title).unwrap_or_default();
            if let Some(app) = APP.with(|a| a.borrow().clone()) {
                // Al desinstalarla, `refresh` la saca del menú y vuelve a General.
                crate::store::uninstall_extension(&app, &slug);
            }
            if CURRENT_EXT.with(|c| c.borrow().is_none()) {
                show_uninstalled(&title);
            }
            return;
        }
        let Some(i) = CURRENT_TOOL.with(|c| c.get()) else {
            return;
        };
        crate::store::set_installed(i, false);
        // Ya no está en el menú: se vuelve a General.
        if let Some(window) = weak.upgrade() {
            window.invoke_go(0);
        }
        if let Some(tool) = crate::tools::TOOLS.get(i) {
            show_uninstalled(tool.title());
        }
    });
    window.on_tool_open_store(|| {
        if let Some(slug) = CURRENT_EXT.with(|c| c.borrow().clone()) {
            return crate::open_store_extension(&slug);
        }
        if let Some(i) = CURRENT_TOOL.with(|c| c.get()) {
            crate::open_store_page(i);
        }
    });
    // Traducir: cada cambio se guarda en `[translate]`.
    window.on_tr_set_lang1(|i| {
        let code = language_code(i);
        save(|doc| config::set(doc, Some("translate"), "lang1", code));
    });
    window.on_tr_set_lang2(|i| {
        let code = language_code(i);
        save(|doc| config::set(doc, Some("translate"), "lang2", code));
    });
    window.on_tr_set_paste(|i| {
        let action = if i == 1 { "paste" } else { "copy" };
        save(|doc| config::set(doc, Some("translate"), "primary_action", action));
    });
    window.on_tr_quick_add(|i| {
        let mut list = translate_options().quick_to;
        let code = language_code(i).to_string();
        if list.contains(&code) {
            return show_status(
                t(
                    "Ese idioma ya está en la lista",
                    "That language is already in the list",
                ),
                false,
            );
        }
        list.push(code);
        save_quick(&list);
    });
    window.on_tr_quick_remove(|i| {
        let mut list = translate_options().quick_to;
        if list.len() > 1 && (i as usize) < list.len() {
            list.remove(i as usize);
            save_quick(&list);
        }
    });
    window.on_clip_set_enabled(|on| save(|doc| config::set(doc, Some("clipboard"), "enabled", on)));
    window.on_clip_set_max(|n| {
        let n = n.clamp(10, 2000) as i64;
        save(|doc| config::set(doc, Some("clipboard"), "max_items", n));
    });
    window.on_clip_add_ignore(|text| {
        let exe = text.trim().to_string();
        if exe.is_empty() || exe.contains(['\\', '/']) {
            show_status(
                t(
                    "Escribe solo el nombre del ejecutable, p. ej. KeePassXC.exe.",
                    "Enter only the executable name, e.g. KeePassXC.exe.",
                ),
                true,
            );
            return;
        }
        let exe = if exe.to_lowercase().ends_with(".exe") {
            exe
        } else {
            format!("{exe}.exe")
        };
        let Some(cfg) = current_config() else { return };
        edit_list(
            "clipboard",
            "ignore_apps",
            cfg.clipboard.ignore_apps,
            |list| {
                if !list.iter().any(|a| a.eq_ignore_ascii_case(&exe)) {
                    list.push(exe);
                }
            },
        );
    });
    window.on_clip_remove_ignore(|i| {
        let Some(cfg) = current_config() else { return };
        edit_list(
            "clipboard",
            "ignore_apps",
            cfg.clipboard.ignore_apps,
            |list| {
                if (i as usize) < list.len() {
                    list.remove(i as usize);
                }
            },
        );
    });
    let weak = window.as_weak();
    window.on_snippet_new(move || {
        if let Some(window) = weak.upgrade() {
            SNIPPET_ORIGINAL.with(|o| o.borrow_mut().clear());
            window.set_snippet_key(SharedString::new());
            window.set_snippet_text(SharedString::new());
            window.set_snippet_error(SharedString::new());
            window.set_snippet_editing(true);
        }
    });
    let weak = window.as_weak();
    window.on_snippet_edit(move |keyword| {
        let (Some(window), Some(cfg)) = (weak.upgrade(), current_config()) else {
            return;
        };
        let text = cfg
            .snippets
            .iter()
            .find(|(k, _)| *k == keyword.as_str())
            .map(|(_, t)| t.clone())
            .unwrap_or_default();
        SNIPPET_ORIGINAL.with(|o| *o.borrow_mut() = keyword.to_string());
        window.set_snippet_key(keyword);
        window.set_snippet_text(text.into());
        window.set_snippet_error(SharedString::new());
        window.set_snippet_editing(true);
    });
    window.on_snippet_delete(|keyword| {
        save(|doc| {
            if let Some(table) = doc.get_mut("snippets").and_then(|t| t.as_table_mut()) {
                table.remove(&keyword);
            }
        });
    });
    let weak = window.as_weak();
    window.on_snippet_save(move || {
        if let Some(window) = weak.upgrade() {
            save_snippet(&window);
        }
    });

    // --- Buscadores de Búsqueda web ---
    let weak = window.as_weak();
    window.on_engine_new(move || {
        if let Some(window) = weak.upgrade() {
            ENGINE_ORIGINAL.with(|o| o.borrow_mut().clear());
            window.set_engine_prefix(SharedString::new());
            window.set_engine_name(SharedString::new());
            window.set_engine_url(SharedString::new());
            window.set_engine_error(SharedString::new());
            window.set_engine_editing(true);
        }
    });
    let weak = window.as_weak();
    window.on_engine_edit(move |prefix| {
        let (Some(window), Some(cfg)) = (weak.upgrade(), current_config()) else {
            return;
        };
        let Some((_, engine)) = cfg.web_search.iter().find(|(p, _)| *p == prefix.as_str()) else {
            return;
        };
        ENGINE_ORIGINAL.with(|o| *o.borrow_mut() = prefix.to_string());
        window.set_engine_prefix(prefix);
        window.set_engine_name(engine.name.as_str().into());
        window.set_engine_url(engine.url.as_str().into());
        window.set_engine_error(SharedString::new());
        window.set_engine_editing(true);
    });
    let weak = window.as_weak();
    window.on_engine_delete(move |prefix| {
        let Some(mut cfg) = current_config() else { return };
        cfg.web_search.retain(|(p, _)| *p != prefix.as_str());
        save(|doc| put_engines(doc, &cfg.web_search));
        // Si era el que se estaba editando, ya no hay qué editar.
        if ENGINE_ORIGINAL.with(|o| *o.borrow() == prefix.as_str())
            && let Some(window) = weak.upgrade()
        {
            window.set_engine_editing(false);
        }
    });
    let weak = window.as_weak();
    window.on_engine_save(move || {
        if let Some(window) = weak.upgrade() {
            save_engine(&window);
        }
    });

    // --- Ajustes por resultado (apps y comandos) ---
    window.on_item_set_visible(|key, on| {
        let value = (!on).then(|| toml_edit::Value::from(true));
        save(|doc| config::set_item(doc, &key, "hidden", value));
    });
    window.on_items_set_all(|list, on| {
        let list = match list.as_str() {
            "apps" => &APPS,
            "commands" => &COMMANDS,
            _ => &TOOL_COMMANDS,
        };
        let keys = list.with(|m| m.borrow().as_ref().map(|model| model.not_yet(on)).unwrap_or_default());
        save(|doc| {
            for key in &keys {
                let value = (!on).then(|| toml_edit::Value::from(true));
                config::set_item(doc, key, "hidden", value);
            }
        });
    });
    window.on_item_set_alias(|key, alias| {
        let alias = alias.trim().to_string();
        if let Err(e) = check_alias(&key, &alias) {
            show_status(&e, true);
            refresh();
            return;
        }
        let value = (!alias.is_empty()).then(|| toml_edit::Value::from(alias.as_str()));
        save(|doc| config::set_item(doc, &key, "alias", value));
    });
    let weak = window.as_weak();
    window.on_item_hotkey_recorded(move |key, text, ctrl, alt, shift, meta| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        // Retroceso o Supr sin modificadores: quitar el atajo.
        if !ctrl && !alt && !shift && !meta {
            let k = hotkey_text(&text, false, false, false, false);
            if matches!(k.as_deref(), Some("Backspace") | Some("Delete")) {
                save(|doc| config::set_item(doc, &key, "hotkey", None));
                window.set_hotkey_modal_keys(keys_model(""));
                clear_refusal(&window);
                bump_saved(&window);
                if window.get_hotkey_modal_open() {
                    suspend_hotkeys();
                }
                return;
            }
        }
        let Some(combo) = hotkey_text(&text, ctrl, alt, shift, meta) else {
            show_refusal(&window, "", Refusal::Invalid);
            return;
        };
        match check_item_hotkey(&key, &combo) {
            Ok(()) => {
                save(|doc| config::set_item(doc, &key, "hotkey", Some(combo.as_str().into())));
                window.set_hotkey_modal_keys(keys_model(&combo));
                clear_refusal(&window);
                bump_saved(&window);
                if window.get_hotkey_modal_open() {
                    suspend_hotkeys();
                }
            }
            Err(e) => show_refusal(&window, &combo, e),
        }
    });
    let weak = window.as_weak();
    window.on_replace_hotkey(move |key, combo| weak.upgrade().is_some_and(|window| replace_hotkey(&window, &key, &combo)));
    window.on_item_clear_hotkey(|key| save(|doc| config::set_item(doc, &key, "hotkey", None)));
    let weak = window.as_weak();
    window.on_hotkey_recorded(move |key, ctrl, alt, shift, meta| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let Some(text) = hotkey_text(&key, ctrl, alt, shift, meta) else {
            show_refusal(&window, "", Refusal::Invalid);
            return;
        };
        match check_main_hotkey(&text) {
            Ok(()) => {
                window.set_hotkey_error(SharedString::new());
                clear_refusal(&window);
                save(|doc| config::set(doc, None, "hotkey", text.as_str()));
                window.set_hotkey_modal_keys(keys_model(&text));
                bump_saved(&window);
                if window.get_hotkey_modal_open() {
                    suspend_hotkeys();
                }
            }
            Err(e) => show_refusal(&window, &text, e),
        }
    });
    let weak = window.as_weak();
    window.on_reset_hotkey(move || {
        if let Some(window) = weak.upgrade()
            && set_hotkey(&window, DEFAULT_HOTKEY.to_string())
            && window.get_hotkey_modal_open()
            && window.get_hotkey_modal_key().is_empty()
        {
            window.set_hotkey_modal_keys(keys_model(DEFAULT_HOTKEY));
            clear_refusal(&window);
            suspend_hotkeys();
        }
    });

    window.on_set_mode(|i| {
        let theme = match i {
            1 => Theme::Light,
            2 => Theme::Dark,
            _ => Theme::System,
        };
        save(|doc| config::set(doc, None, "theme", theme.as_str()));
    });
    window.on_set_language(|i| {
        let lang = match i {
            1 => config::Language::Es,
            2 => config::Language::En,
            _ => config::Language::System,
        };
        save(|doc| config::set(doc, None, "language", lang.as_str()));
    });
    window.on_set_currency(|i| {
        let code = CURRENCY_CODES.with(|c| c.borrow().get(i.max(0) as usize).cloned());
        if let Some(code) = code {
            save(|doc| config::set(doc, None, "base_currency", code.as_str()));
        }
    });
    window.on_pick_theme(|id, dark| pick_theme(&id, dark));
    window.on_wm_set_gap(|i| {
        let px = WM_GAPS.get(i as usize).copied().unwrap_or(0) as i64;
        save(|doc| config::set(doc, Some("windows"), "gap", px));
    });
    window.on_wm_set_screen_gap(|i| {
        let px = WM_GAPS.get(i as usize).copied().unwrap_or(0) as i64;
        save(|doc| config::set(doc, Some("windows"), "screen_gap", px));
    });
    window.on_wm_set_cycle(|on| save(|doc| config::set(doc, Some("windows"), "cycle", on)));
    let weak = window.as_weak();
    window.on_colors_set_format(move |i| {
        let format = vermar_colors::Format::ALL
            [(i.max(0) as usize).min(vermar_colors::Format::ALL.len() - 1)];
        // Al momento (sin esperar a que se relea config.toml).
        if let Some(window) = weak.upgrade() {
            set_colors_format(&window, format);
        }
        save(|doc| config::set(doc, Some("colors"), "format", format.id()));
    });
    // Lo que se elige se guarda por su id ("artist", "album"…).
    let pick = |list: Vec<(&'static str, &'static str)>, i: i32| {
        let id = list.get(i.max(0) as usize).map_or("", |(id, _)| *id);
        if id.is_empty() { "all" } else { id }
    };
    window.on_spotify_set_close(|on| {
        save(|doc| config::set(doc, Some("spotify"), "close_on_action", on));
    });
    window.on_spotify_set_music_only(|on| {
        save(|doc| config::set(doc, Some("spotify"), "music_only", on));
    });
    window.on_spotify_set_top(move |i| {
        let id = pick(vermar_media::Options::top_views(), i);
        save(|doc| config::set(doc, Some("spotify"), "top_view", id));
    });
    window.on_spotify_set_library(move |i| {
        let id = pick(vermar_media::Options::library_views(), i);
        save(|doc| config::set(doc, Some("spotify"), "library_view", id));
    });
    window.on_colors_set_paste(|i| {
        let action = if i == 1 { "paste" } else { "copy" };
        save(|doc| config::set(doc, Some("colors"), "primary_action", action));
    });
    window.on_colors_set_show_name(|on| {
        save(|doc| config::set(doc, Some("colors"), "show_name", on));
    });
    window.on_colors_set_names(|i| {
        let n = COLOR_NAMES.get(i as usize).copied().unwrap_or(5) as i64;
        save(|doc| config::set(doc, Some("colors"), "names_per_group", n));
    });
    window.on_set_window_compact(|compact| {
        let mode = if compact {
            config::WindowMode::Compact
        } else {
            config::WindowMode::Expanded
        };
        save(|doc| config::set(doc, None, "window_mode", mode.as_str()));
    });
    window.on_set_ui_size(|i| {
        let size = match i {
            0 => UiSize::Small,
            2 => UiSize::Large,
            _ => UiSize::Medium,
        };
        save(|doc| config::set(doc, None, "ui_size", size.as_str()));
    });

    // --- Spotify ---
    let weak = window.as_weak();
    window.on_spotify_set_client_id(move |text| {
        let trimmed = text.trim().to_string();
        if let Some(window) = weak.upgrade() {
            window.set_spotify_id_ok(vermar_media::is_client_id(&trimmed));
        }
        save(|doc| config::set(doc, Some("spotify"), "client_id", trimmed.as_str()));
    });
    window.on_spotify_copy_redirect(|| {
        match vermar_clipboard::set_text(vermar_media::REDIRECT_URI) {
            Ok(()) => show_status(
                t(
                    "Dirección copiada: pégala en «Redirect URIs»",
                    "URI copied: paste it in “Redirect URIs”",
                ),
                false,
            ),
            Err(e) => show_status(
                &format!("{}: {e}", t("No se pudo copiar", "Could not copy")),
                true,
            ),
        }
    });
    let weak = window.as_weak();
    window.on_spotify_open_dashboard(move || {
        // La dirección queda lista para pegar en el formulario de Spotify.
        let _ = vermar_clipboard::set_text(vermar_media::REDIRECT_URI);
        if let Err(e) = actions::open(vermar_media::DASHBOARD_URL) {
            show_status(&e, true);
            return;
        }
        show_status(
            t(
                "Dirección copiada. Crea la app y copia su Client ID",
                "URI copied. Create the app and copy its Client ID",
            ),
            false,
        );
        watch_spotify_client_id(weak.clone());
    });
    let weak = window.as_weak();
    window.on_spotify_connect(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        let client_id = window.get_spotify_client_id().trim().to_string();
        if client_id != app.config.borrow().spotify.client_id {
            save(|doc| config::set(doc, Some("spotify"), "client_id", client_id.as_str()));
        }
        match app.spotify.begin_connect(&client_id, |result| {
            let _ = slint::invoke_from_event_loop(move || {
                refresh();
                match result {
                    Ok(account) => {
                        let msg = if i18n::is_en() {
                            format!("Connected to Spotify as {account}")
                        } else {
                            format!("Spotify conectado como {account}")
                        };
                        show_status(&msg, false);
                    }
                    Err(e) => show_status(&e, true),
                }
            });
        }) {
            Ok(auth_url) => {
                refresh_spotify(&window, &app);
                if let Err(e) = actions::open(&auth_url) {
                    show_status(
                        &format!(
                            "{}: {e}",
                            t("No se pudo abrir el navegador", "Could not open browser")
                        ),
                        true,
                    );
                } else {
                    show_status(
                        t(
                            "Autoriza Vermar en tu navegador para completar la conexión",
                            "Authorize Vermar in your browser to finish connecting",
                        ),
                        false,
                    );
                }
            }
            Err(e) => show_status(&e, true),
        }
    });
    let weak = window.as_weak();
    window.on_spotify_disconnect(move || {
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        app.spotify.disconnect();
        if let Some(window) = weak.upgrade() {
            refresh_spotify(&window, &app);
        }
        show_status(t("Spotify desconectado", "Spotify disconnected"), false);
    });
}

/// Los espacios de Ventanas que se pueden elegir (en píxeles al 100 %).
const WM_GAPS: [u32; 4] = [0, 4, 8, 16];

/// Cuántos nombres por grupo se pueden elegir en Colores (0: todos).
const COLOR_NAMES: [usize; 4] = [5, 10, 25, 0];

/// Las opciones de Spotify, con los nombres de sus filtros.
fn set_spotify_options(window: &Settings, options: vermar_media::Options) {
    use vermar_media::Options;
    let labels = |list: &[(&str, &str)]| {
        let labels: Vec<SharedString> = list.iter().map(|(_, name)| (*name).into()).collect();
        ModelRc::new(VecModel::from(labels))
    };
    let place =
        |list: &[(&str, &str)], id: &str| list.iter().position(|o| o.0 == id).unwrap_or(0) as i32;
    let (top, library) = (Options::top_views(), Options::library_views());
    window.set_spotify_close(options.close_on_action);
    window.set_spotify_music_only(options.music_only);
    window.set_spotify_tops(labels(&top));
    window.set_spotify_top(place(&top, options.top_view));
    window.set_spotify_libraries(labels(&library));
    window.set_spotify_library(place(&library, options.library_view));
}

/// La lista de formatos de Colores, el elegido y cómo se ve.
fn set_colors_format(window: &Settings, format: vermar_colors::Format) {
    use vermar_colors::Format;
    let labels: Vec<SharedString> = Format::ALL.iter().map(|f| f.label().into()).collect();
    window.set_colors_formats(ModelRc::new(VecModel::from(labels)));
    window.set_colors_format(Format::ALL.iter().position(|f| *f == format).unwrap_or(0) as i32);
    // Un naranja de ejemplo, para ver la forma del formato.
    window.set_colors_example(format.apply(0xFF8800).into());
}

/// La opción más cercana a `px` (config.toml puede tener otro número).
fn wm_gap_index(px: u32) -> i32 {
    WM_GAPS
        .iter()
        .enumerate()
        .min_by_key(|(_, g)| g.abs_diff(px))
        .map_or(0, |(i, _)| i as i32)
}

// ---------------------------------------------------------------------------
// Herramientas (abajo en el menú lateral)
// ---------------------------------------------------------------------------

/// La lista de herramientas del menú y la página de la abierta.
fn refresh_tools(window: &Settings, cfg: &config::Config) {
    use crate::tools::{TOOLS, available, is_active};
    let nav: Vec<crate::ToolNav> = TOOLS
        .iter()
        .map(|t| crate::ToolNav {
            id: t.id.into(),
            name: t.title().into(),
            glyph: t.glyph.into(),
            installed: available(t.id) && (t.store.is_none() || is_active(cfg, t.id)),
            active: is_active(cfg, t.id),
        })
        .collect();
    window.set_tools(ModelRc::new(VecModel::from(nav)));
    let Some(tool) = CURRENT_TOOL.with(|c| c.get()).and_then(|i| TOOLS.get(i)) else {
        return;
    };
    window.set_tool(crate::ToolPage {
        icon: Default::default(),
        small_icon: Default::default(),
        has_icon: false,
        name: tool.title().into(),
        description: tool.desc().into(),
        glyph: tool.glyph.into(),
        active: is_active(cfg, tool.id),
        core: tool.core,
        store: tool.store.is_some(),
    });
}

// ---------------------------------------------------------------------------
// Extensiones de Raycast (debajo de las herramientas)
// ---------------------------------------------------------------------------

/// La escala con la que se ve la ventana. No la de Slint: al abrirla todavía
/// dice 1.0, y los íconos saldrían dentados.
fn icon_scale() -> f32 {
    let screen = match hwnd() {
        Some(h) => win::monitor_scale(h),
        None => win::placement_near_cursor(SETTINGS_WIDTH, SETTINGS_HEIGHT).2,
    };
    screen * ui_factor()
}

/// El ícono de una extensión, de `size` px lógicos.
fn extension_icon(ext: &Extension, size: f32) -> Option<slint::Image> {
    let px = (size * icon_scale()).round().max(1.0) as u32;
    crate::icons::load_icon_image(ext.icon.as_ref()?, px, false, true)
}

/// Las extensiones instaladas en el menú. Si la abierta se desinstaló, se
/// vuelve a General; si cambió de lugar, la página la sigue.
fn refresh_extensions(window: &Settings, app: &crate::App) {
    let list = app.extensions.installed();
    let names: Vec<String> = list.iter().map(|e| e.name.clone()).collect();
    if EXT_NAV.with(|n| *n.borrow() == names) {
        return;
    }
    EXT_NAV.with(|n| *n.borrow_mut() = names);
    let nav: Vec<crate::ExtensionNav> = list
        .iter()
        .map(|ext| {
            let icon = extension_icon(ext, 22.0);
            crate::ExtensionNav {
                name: ext.title.as_str().into(),
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
            }
        })
        .collect();
    window.set_extensions(ModelRc::new(VecModel::from(nav)));
    if window.get_page() < EXT_PAGE {
        return;
    }
    let current = CURRENT_EXT.with(|c| c.borrow().clone());
    match list.iter().position(|e| Some(&e.name) == current.as_ref()) {
        Some(i) => window.set_page(EXT_PAGE + i as i32),
        None => {
            CURRENT_EXT.with(|c| c.borrow_mut().take());
            window.invoke_go(0);
        }
    }
}

/// La extensión abierta.
fn current_extension() -> Option<Extension> {
    let slug = CURRENT_EXT.with(|c| c.borrow().clone())?;
    let app = APP.with(|a| a.borrow().clone())?;
    app.extensions.installed().into_iter().find(|e| e.name == slug)
}

/// Entra a la página de la extensión número `index` del menú.
fn open_extension_page(window: &Settings, index: usize) {
    let Some(slug) = EXT_NAV.with(|n| n.borrow().get(index).cloned()) else {
        return;
    };
    CURRENT_TOOL.with(|c| c.set(None));
    CURRENT_EXT.with(|c| *c.borrow_mut() = Some(slug));
    let Some(ext) = current_extension() else {
        return;
    };
    let icon = extension_icon(&ext, 40.0);
    window.set_tool(crate::ToolPage {
        name: ext.title.as_str().into(),
        description: ext.description.as_str().into(),
        glyph: "store".into(),
        active: true,
        core: false,
        store: true,
        has_icon: icon.is_some(),
        icon: icon.unwrap_or_default(),
        small_icon: extension_icon(&ext, 20.0).unwrap_or_default(),
    });
    // Una lista nueva cada vez: los campos de la página anterior no se reusan.
    let mut models = Vec::new();
    let groups: Vec<PreferenceGroup> = preference_groups(&ext)
        .into_iter()
        .map(|(heading, rows)| {
            let rows = Rc::new(VecModel::from(rows));
            models.push(rows.clone());
            PreferenceGroup {
                heading: heading.into(),
                rows: ModelRc::from(rows),
            }
        })
        .collect();
    window.set_preferences(ModelRc::new(VecModel::from(groups)));
    PREFERENCES.with(|p| *p.borrow_mut() = models);
}

/// Las opciones de `ext` por grupos: primero las de toda la extensión (sin
/// título) y después las de cada comando, con su nombre.
fn preference_groups(ext: &Extension) -> Vec<(String, Vec<PreferenceRow>)> {
    let mut groups: Vec<(Option<&str>, Vec<PreferenceRow>)> = Vec::new();
    for (pref, row) in ext.preferences.iter().zip(preference_rows(ext)) {
        let command = pref.command.as_deref();
        match groups.last_mut() {
            Some((last, rows)) if *last == command => rows.push(row),
            _ => groups.push((command, vec![row])),
        }
    }
    // Lo de iniciar sesión va arriba, con las opciones de toda la extensión.
    if let Some(login) = login::find(&ext.name) {
        if groups.first().is_none_or(|(command, _)| command.is_some()) {
            groups.insert(0, (None, Vec::new()));
        }
        add_login_rows(ext, login, &mut groups[0].1);
    }
    let title = |name: &str| {
        let command = ext.commands.iter().find(|c| c.name == name);
        command.map_or(name, |c| c.title.as_str()).to_string()
    };
    groups
        .into_iter()
        .map(|(command, rows)| (command.map(title).unwrap_or_default(), rows))
        .collect()
}

// Los botones de iniciar sesión (no son opciones que se guarden).
const LOGIN_SITE: &str = "vermar:site";
const LOGIN_ADDRESS: &str = "vermar:address";
const LOGIN_IN: &str = "vermar:sign-in";
const LOGIN_OUT: &str = "vermar:sign-out";

/// Cómo crear la app en cada servicio, si tiene algo particular.
fn login_hint(app: &str) -> &'static str {
    match app {
        "Google" => t(
            "Elige el tipo «Aplicación de escritorio» y activa la API que usa la extensión.",
            "Choose the “Desktop app” type and enable the API the extension uses.",
        ),
        "Microsoft" => t(
            "Elige «Aplicaciones móviles y de escritorio».",
            "Choose “Mobile and desktop applications”.",
        ),
        "Strava" => t(
            "En «Authorization Callback Domain» pon 127.0.0.1.",
            "Set “Authorization Callback Domain” to 127.0.0.1.",
        ),
        "Reddit" => t("Elige el tipo «installed app».", "Choose the “installed app” type."),
        _ => t("Solo se hace una vez.", "You only do this once."),
    }
}

/// Agrega a las opciones de `ext` los renglones para iniciar sesión: la guía
/// para crear la app propia arriba y, después de sus datos, el de conectar.
fn add_login_rows(ext: &Extension, login: &login::Login, rows: &mut Vec<PreferenceRow>) {
    let button = |key: &str, title: String, description: &str, label: &str| PreferenceRow {
        key: key.into(),
        title: title.into(),
        description: description.into(),
        kind: "action".into(),
        placeholder: label.into(),
        ..Default::default()
    };
    let signed_in = login::is_signed_in(&ext.name);
    let shared = login::uses_known_client(ext);
    if shared && let Some(row) = rows.iter_mut().find(|r| r.key == login::CLIENT_ID) {
        row.description = t(
            "El mismo que usas en el Spotify de Vermar.",
            "The same one you use in Vermar's Spotify.",
        )
        .into();
    }
    let after = rows.iter().rposition(|r| login.is_field(&r.key)).map_or(0, |i| i + 1);
    if signed_in {
        let title = t("Sesión iniciada", "Signed in").into();
        rows.insert(after, button(LOGIN_OUT, title, "", t("Cerrar sesión", "Sign Out")));
    } else if login::command(ext).is_some() {
        let hint = t(
            "Se abre el navegador para que aceptes.",
            "Your browser opens so you can accept.",
        );
        let title = t("Iniciar sesión", "Sign in").into();
        rows.insert(after, button(LOGIN_IN, title, hint, t("Conectar", "Connect")));
    }
    // Con la app ya creada, la guía sobra.
    let Some(app) = login.app.as_deref().filter(|_| !signed_in && !shared) else {
        return;
    };
    let title = if i18n::is_en() {
        format!("Create your {app} app")
    } else {
        format!("Crea tu app en {app}")
    };
    let mut guide = vec![button(LOGIN_SITE, title, login_hint(app), t("Abrir", "Open"))];
    // Google no la pide en las de escritorio, y Strava solo el dominio.
    if !matches!(app, "Google" | "Strava") {
        guide.push(button(
            LOGIN_ADDRESS,
            t("Pega esta dirección en tu app", "Paste this address in your app").into(),
            &login.redirect_uri(),
            t("Copiar", "Copy"),
        ));
    }
    rows.splice(0..0, guide);
}

/// Se inició o se cerró la sesión de `slug`: si su página está abierta, se
/// vuelve a dibujar.
pub fn login_changed(slug: &str) {
    if current_extension().is_none_or(|e| e.name != slug) {
        return;
    }
    let index = EXT_NAV.with(|n| n.borrow().iter().position(|s| s == slug));
    WINDOW.with(|w| {
        if let (Some(window), Some(index)) = (&*w.borrow(), index) {
            open_extension_page(window, index);
        }
    });
}

/// Un botón de [`add_login_rows`]. `false` si `key` no es uno.
fn login_action(key: &str) -> bool {
    let Some(ext) = current_extension() else {
        return false;
    };
    let login = login::find(&ext.name);
    let result = match key {
        LOGIN_SITE => match login.and_then(|l| l.site.as_deref()) {
            Some(site) => crate::actions::open(site),
            None => Ok(()),
        },
        LOGIN_ADDRESS => {
            let address = login.map(|l| l.redirect_uri()).unwrap_or_default();
            vermar_clipboard::set_text(&address).map(|()| {
                show_status(t("Dirección copiada.", "Address copied."), false);
            })
        }
        LOGIN_IN => match APP.with(|a| a.borrow().clone()) {
            Some(app) => crate::extensions_ui::sign_in(&app, &ext),
            None => Ok(()),
        },
        LOGIN_OUT => login::sign_out(&ext.name).map(|()| {
            show_status(t("Sesión cerrada.", "Signed out."), false);
            login_changed(&ext.name);
        }),
        _ => return false,
    };
    if let Err(e) = result {
        show_status(&e.to_string(), true);
    }
    true
}

/// Las opciones de `ext` con lo que está guardado.
fn preference_rows(ext: &Extension) -> Vec<PreferenceRow> {
    let saved = Saved::read(&ext.name);
    ext.preferences
        .iter()
        .map(|pref| {
            let value = saved.value(pref);
            let text = match value {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Null => String::new(),
                other => other.to_string(),
            };
            let (kind, options) = match &pref.kind {
                PreferenceKind::Text => ("text", Vec::new()),
                PreferenceKind::Password => ("password", Vec::new()),
                PreferenceKind::Checkbox => ("checkbox", Vec::new()),
                PreferenceKind::Dropdown(options) => ("dropdown", options.clone()),
                PreferenceKind::File | PreferenceKind::Directory | PreferenceKind::App => {
                    ("path", Vec::new())
                }
            };
            PreferenceRow {
                key: pref.key.as_str().into(),
                title: pref.title.as_str().into(),
                description: pref.description.as_str().into(),
                kind: kind.into(),
                placeholder: if pref.placeholder.is_empty() && pref.required {
                    t("Obligatorio", "Required").into()
                } else {
                    pref.placeholder.as_str().into()
                },
                checked: value.as_bool().unwrap_or(false),
                current: options.iter().position(|(_, v)| *v == text).unwrap_or(0) as i32,
                options: strings(options.into_iter().map(|(title, _)| title)),
                text: text.into(),
            }
        })
        .collect()
}

/// Guarda una opción de la extensión abierta. `value` recibe la opción y dice
/// qué guardar (`None`: nada).
fn save_preference(
    key: &str,
    value: impl FnOnce(&Preference) -> Option<serde_json::Value>,
) {
    let Some(ext) = current_extension() else {
        return;
    };
    let Some(pref) = ext.preferences.iter().find(|p| p.key == key) else {
        return;
    };
    let Some(value) = value(pref) else {
        return;
    };
    if let Err(e) = vermar_extensions::preferences::save(&ext.name, pref, value) {
        show_status(&format!("{}: {e}", t("No se pudo guardar", "Could not save")), true);
        return;
    }
    show_status("", false);
    // Los campos de texto y las casillas ya muestran lo nuevo (y se puede
    // estar escribiendo en ellos): solo se redibujan las listas y las rutas.
    let own = matches!(
        pref.kind,
        PreferenceKind::Text | PreferenceKind::Password | PreferenceKind::Checkbox
    );
    if !own && let Some(row) = preference_rows(&ext).into_iter().find(|r| r.key == key) {
        PREFERENCES.with(|p| {
            for model in p.borrow().iter() {
                if let Some(i) = model.iter().position(|r| r.key == key) {
                    model.set_row_data(i, row.clone());
                }
            }
        });
    }
}

fn wire_extensions(window: &Settings) {
    let weak = window.as_weak();
    window.on_open_extension(move |i| {
        if let Some(window) = weak.upgrade() {
            open_extension_page(&window, i.max(0) as usize);
            refresh();
        }
    });
    window.on_preference_text(|key, text| {
        save_preference(&key, |_| Some(text.as_str().into()));
    });
    window.on_preference_checked(|key, on| save_preference(&key, |_| Some(on.into())));
    window.on_preference_picked(|key, i| {
        save_preference(&key, |pref| match &pref.kind {
            PreferenceKind::Dropdown(options) => {
                options.get(i.max(0) as usize).map(|(_, v)| v.as_str().into())
            }
            _ => None,
        });
    });
    let weak = window.as_weak();
    window.on_preference_browse(move |key| {
        if login_action(&key) {
            return;
        }
        let owner = weak.upgrade().and_then(|w| win::hwnd_of(w.window()));
        save_preference(&key, |pref| {
            let path = match pref.kind {
                PreferenceKind::Directory => win::pick_folder(owner),
                _ => win::pick_file(owner),
            };
            path.map(Into::into)
        });
    });
}

// ---------------------------------------------------------------------------
// Traducir
// ---------------------------------------------------------------------------

/// Los ajustes de Traducir que están en uso.
fn translate_options() -> vermar_translate::Options {
    APP.with(|a| a.borrow().clone())
        .map(|app| app.config.borrow().translate.clone())
        .unwrap_or_default()
}

/// Monedas de "Moneda base": código, nombre en español y en inglés (por código).
const CURRENCIES: &[(&str, &str, &str)] = &[
    ("ARS", "Peso argentino", "Argentine peso"),
    ("AUD", "Dólar australiano", "Australian dollar"),
    ("BOB", "Boliviano", "Bolivian boliviano"),
    ("BRL", "Real brasileño", "Brazilian real"),
    ("CAD", "Dólar canadiense", "Canadian dollar"),
    ("CHF", "Franco suizo", "Swiss franc"),
    ("CLP", "Peso chileno", "Chilean peso"),
    ("CNY", "Yuan chino", "Chinese yuan"),
    ("COP", "Peso colombiano", "Colombian peso"),
    ("CRC", "Colón costarricense", "Costa Rican colón"),
    ("DOP", "Peso dominicano", "Dominican peso"),
    ("EUR", "Euro", "Euro"),
    ("GBP", "Libra esterlina", "British pound"),
    ("GTQ", "Quetzal guatemalteco", "Guatemalan quetzal"),
    ("HNL", "Lempira hondureño", "Honduran lempira"),
    ("JPY", "Yen japonés", "Japanese yen"),
    ("MXN", "Peso mexicano", "Mexican peso"),
    ("NIO", "Córdoba nicaragüense", "Nicaraguan córdoba"),
    ("PAB", "Balboa panameño", "Panamanian balboa"),
    ("PEN", "Sol peruano", "Peruvian sol"),
    ("PYG", "Guaraní paraguayo", "Paraguayan guaraní"),
    ("USD", "Dólar estadounidense", "US dollar"),
    ("UYU", "Peso uruguayo", "Uruguayan peso"),
];

/// Las posiciones de las opciones que contienen lo escrito en el buscador de
/// una lista desplegable, sin importar tildes ni mayúsculas.
fn matching(options: impl Iterator<Item = SharedString>, query: &str) -> Vec<i32> {
    let query = i18n::fold(query.trim());
    (0..)
        .zip(options)
        .filter(|(_, option)| i18n::fold(option).contains(&query))
        .map(|(i, _)| i)
        .collect()
}

/// La lista de "Moneda base" con la actual marcada. Si config.toml tiene una
/// moneda que no está en la lista, se agrega al final para no perderla.
fn set_currencies(window: &Settings, current: &str) {
    let mut codes: Vec<String> = CURRENCIES.iter().map(|(c, _, _)| (*c).to_string()).collect();
    let mut labels: Vec<SharedString> = CURRENCIES
        .iter()
        .map(|(code, es, en)| format!("{code} · {}", t(es, en)).into())
        .collect();
    if !current.is_empty() && !codes.iter().any(|c| c == current) {
        codes.push(current.to_string());
        labels.push(current.into());
    }
    let index = codes.iter().position(|c| c == current).unwrap_or(0);
    window.set_currencies(ModelRc::new(VecModel::from(labels)));
    window.set_currency(index as i32);
    window.set_currency_code(current.into());
    CURRENCY_CODES.with(|c| *c.borrow_mut() = codes);
}

/// El idioma `i` de la lista (sin "Detectar idioma").
fn language_code(i: i32) -> &'static str {
    let languages = vermar_translate::languages();
    languages[(i.max(0) as usize).min(languages.len() - 1)].0
}

fn save_quick(list: &[String]) {
    let array: toml_edit::Array = list.iter().map(String::as_str).collect();
    save(|doc| config::set(doc, Some("translate"), "quick_to", array));
}

/// Ajustes > Traducir según la configuración.
fn set_translate_options(window: &Settings, t: &vermar_translate::Options) {
    let languages = vermar_translate::languages();
    let names: Vec<SharedString> = languages.iter().map(|(_, n)| (*n).into()).collect();
    let index = |code: &str| languages.iter().position(|(c, _)| *c == code).unwrap_or(0) as i32;
    window.set_tr_languages(ModelRc::new(VecModel::from(names)));
    window.set_tr_lang1(index(&t.lang1));
    window.set_tr_lang2(index(&t.lang2));
    window.set_tr_paste(t.paste_first as i32);
    let quick: Vec<SharedString> = t
        .quick_to
        .iter()
        .map(|c| vermar_translate::language_name(c).into())
        .collect();
    window.set_tr_quick(ModelRc::new(VecModel::from(quick)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_lista_corta_no_repite_y_cuenta_los_demas() {
        let names = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        i18n::with_lang(i18n::Lang::Es, || {
            assert_eq!(short_list(&names(&["A", "B", "A"]), 3), "A, B");
            assert_eq!(short_list(&names(&["A", "B", "C", "B", "D", "E"]), 3), "A, B, C y 2 más");
        });
        assert_eq!(short_list(&[], 3), "");
    }

    #[test]
    fn el_buscador_de_las_listas_ignora_tildes_y_mayusculas() {
        let find = |query| {
            let options = ["HEX", "HEX en minúsculas", "RGB"];
            matching(options.into_iter().map(SharedString::from), query)
        };
        assert_eq!(find(""), [0, 1, 2]);
        assert_eq!(find(" MINUS "), [1]);
        assert_eq!(find("hex"), [0, 1]);
        assert!(find("xyz").is_empty());
    }

    fn engine(name: &str, url: &str) -> config::WebEngine {
        config::WebEngine { name: name.into(), url: url.into() }
    }

    #[test]
    fn revisa_los_buscadores_antes_de_guardarlos() {
        let list = vec![("yt".to_string(), engine("YouTube", "https://youtube.com/?q={q}"))];
        let url = "https://sitio.com/?q={q}";
        let check = |original: &str, prefix: &str, name: &str, url: &str, mode: Option<&str>| {
            engine_error(&list, original, prefix, name, url, mode)
        };
        assert_eq!(check("", "ml", "Mercado Libre", url, None), None);
        assert!(check("", "", "A", url, None).is_some());
        assert!(check("", "a b", "A", url, None).is_some());
        // Repetido, aunque cambie la mayúscula; pero el propio sí se puede guardar.
        assert!(check("", "YT", "Otro", url, None).is_some());
        assert_eq!(check("yt", "yt", "YouTube", url, None), None);
        assert_eq!(check("yt", "YT", "YouTube", url, None), None);
        // El de otra herramienta («f» son los archivos).
        assert!(check("", "f", "A", url, Some("Buscar archivos")).is_some());
        assert!(check("", "ml", "", url, None).is_some());
        assert!(check("", "ml", "A", "sitio.com/?q={q}", None).is_some());
        assert!(check("", "ml", "A", "https://", None).is_some());
        assert!(check("", "ml", "A", "https://sitio.com/", None).is_some());
    }

    #[test]
    fn guarda_los_buscadores_sin_tocar_los_demas() {
        let text = "[web_search]\n# El de siempre\ng = { name = \"Google\", url = \"https://g.co/{q}\" } # nota\nyt = { name = \"YouTube\", url = \"https://yt.co/{q}\" }\n";
        let mut doc: toml_edit::DocumentMut = text.parse().unwrap();
        let list = [
            ("g".to_string(), engine("Google", "https://g.co/{q}")),
            ("ml".to_string(), engine("Mercado Libre", "https://ml.co/{q}")),
        ];
        put_engines(&mut doc, &list);
        let out = doc.to_string();
        assert!(out.contains("# El de siempre\ng = { name = \"Google\", url = \"https://g.co/{q}\" } # nota"));
        assert!(!out.contains("yt ="));
        let mut saved = config::parse(&out).unwrap().web_search;
        saved.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(saved, list);
        // Sin la sección (se usaban los de fábrica) se escriben todos; y si se
        // borran todos, no vuelven.
        let mut doc = toml_edit::DocumentMut::new();
        put_engines(&mut doc, &list);
        assert_eq!(config::parse(&doc.to_string()).unwrap().web_search.len(), 2);
        put_engines(&mut doc, &[]);
        assert!(config::parse(&doc.to_string()).unwrap().web_search.is_empty());
    }

    #[test]
    fn el_sitio_de_un_buscador() {
        assert_eq!(site_of("https://www.google.com/search?q={q}"), "google.com");
        assert_eq!(site_of("https://docs.rs?q={q}"), "docs.rs");
        assert_eq!(site_of("sitio"), "sitio");
    }

    #[test]
    fn cada_entrada_del_buscador_tiene_su_pagina() {
        for (title, _, _, key) in ENTRIES {
            let (page, section) = page_of_key(key);
            assert!(page >= 0 && !section.is_empty(), "{title}: {key}");
        }
    }

    #[test]
    fn busca_por_palabras() {
        let rank = |text: &str, title: &str, more: &str| Words::new(text).rank(title, more);
        assert_eq!(rank("cola", "Cola de reproducción", ""), Some(0));
        assert_eq!(rank("REPRODUCCION", "Cola de reproducción", ""), Some(1));
        assert_eq!(rank("imizar", "Maximizar", ""), Some(2));
        assert_eq!(rank("spotify volumen 25", "Volumen al 25 %", "Spotify"), Some(2));
        assert_eq!(rank("volumen centrar", "Volumen al 25 %", "Spotify"), None);
        // Sin nada escrito, sale todo.
        assert!(rank("  ", "Centrar", "").is_some());
    }

    #[test]
    fn comandos_en_orden() {
        let mut list = vec![
            ("wm", "Ventanas", "Centrar"),
            ("system", "Sistema", "Subir volumen"),
            ("spotify", "Spotify", "Volumen al 100 %"),
            ("system", "Sistema", "Bajar volumen"),
            ("spotify", "Spotify", "Volumen al 25 %"),
            ("colors", "Colores", "Ícono"),
            ("spotify", "Spotify", "Ir al álbum"),
            ("web", "Búsqueda web", "Ver mi IP"),
        ];
        list.sort_by_cached_key(|(provider, section, title)| command_order(provider, section, title));
        let titles: Vec<&str> = list.iter().map(|(_, _, title)| *title).collect();
        assert_eq!(
            titles,
            ["Ver mi IP", "Ícono", "Subir volumen", "Bajar volumen", "Ir al álbum", "Volumen al 25 %", "Volumen al 100 %", "Centrar"]
        );
    }

    #[test]
    fn arma_el_texto_del_atajo() {
        assert_eq!(
            hotkey_text("k", true, true, false, false).as_deref(),
            Some("Ctrl+Alt+K")
        );
        assert_eq!(
            hotkey_text(" ", false, true, false, false).as_deref(),
            Some("Alt+Space")
        );
        assert_eq!(
            hotkey_text("|", false, true, false, false).as_deref(),
            Some("Alt+|")
        );
        let f9: SharedString = slint::platform::Key::F9.into();
        assert_eq!(
            hotkey_text(&f9, false, false, false, false).as_deref(),
            Some("F9")
        );
        assert_eq!(hotkey_text("\u{1}", true, false, false, false), None);
        let meta: SharedString = slint::platform::Key::Meta.into();
        assert_eq!(
            hotkey_text(&meta, false, false, false, true).as_deref(),
            Some("Win")
        );
    }

    #[test]
    fn crea_renombra_y_borra_snippets() {
        let mut doc: toml_edit::DocumentMut = "hotkey = \"Alt+|\"\n".parse().unwrap();
        put_snippet(&mut doc, "", "firma", "Saludos,\nAna");
        put_snippet(&mut doc, "", "hola", "¡Hola!");
        put_snippet(&mut doc, "firma", "despedida", "Saludos,\nAna");
        let cfg = config::parse(&doc.to_string()).unwrap();
        let keys: Vec<&str> = cfg.snippets.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["despedida", "hola"]);
        assert_eq!(cfg.snippets[0].1, "Saludos,\nAna");
    }

    #[test]
    fn separa_las_teclas() {
        let keys = |t| {
            keys_model(t)
                .iter()
                .map(|k| k.to_string())
                .collect::<Vec<_>>()
        };
        use slint::Model;
        assert_eq!(keys("Alt+|"), ["Alt", "|"]);
        assert_eq!(keys("Ctrl++"), ["Ctrl", "+"]);
        assert!(keys("").is_empty());
    }

    #[test]
    fn traduce_secciones_y_busca_entradas_en_ambos_idiomas() {
        i18n::with_lang(vermar_core::Lang::Es, || {
            assert_eq!(page_of_key("shortcuts").1, "Atajos y comandos");
            assert_eq!(page_of_key("about").1, "Acerca de");
        });
        i18n::with_lang(vermar_core::Lang::En, || {
            assert_eq!(page_of_key("shortcuts").1, "Shortcuts & Commands");
            assert_eq!(page_of_key("about").1, "About");
        });
        let matches = |query: &str, page: &str| {
            let words = Words::new(query);
            ENTRIES.iter().any(|(es, en, more, key)| {
                *key == page && words.rank(es, &format!("{en} {more}")).is_some()
            })
        };
        assert!(matches("idioma", "general"));
        assert!(matches("language", "general"));
        assert!(matches("window mode", "appearance"));
        assert!(matches("modo de ventana", "appearance"));
        assert!(matches("moneda", "calc"));
        assert!(matches("tema oscuro", "appearance"));
        assert!(matches("youtube", "web"));
        assert!(matches("gap", "windows"));
        assert!(matches("margen", "windows"));
        assert!(matches("copy format", "colors"));
        assert!(matches("formato al copiar", "colors"));
    }
}

/// Mira el portapapeles cada segundo (hasta 20 minutos) mientras el usuario
/// crea su app en Spotify. Cuando copia algo con forma de Client ID, lo pone
/// en Ajustes, lo guarda y abre la página para aceptar la conexión.
fn watch_spotify_client_id(weak: slint::Weak<Settings>) {
    let started = std::time::Instant::now();
    SPOTIFY_WATCH.with(|timer| {
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_secs(1),
            move || {
                let stop = || SPOTIFY_WATCH.with(|t| t.stop());
                let Some(window) = weak.upgrade() else {
                    return stop();
                };
                if started.elapsed() > std::time::Duration::from_secs(20 * 60)
                    || window.get_spotify_connected()
                    || window.get_spotify_connecting()
                {
                    return stop();
                }
                let Some(text) = vermar_clipboard::read_text() else {
                    return;
                };
                let id = text.trim();
                if !vermar_media::is_client_id(id) {
                    return;
                }
                stop();
                window.set_spotify_client_id(id.into());
                window.set_spotify_id_ok(true);
                let id = id.to_string();
                save(|doc| config::set(doc, Some("spotify"), "client_id", id.as_str()));
                window.invoke_spotify_connect();
            },
        );
    });
}
