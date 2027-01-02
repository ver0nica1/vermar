//! Configuración en `%APPDATA%\vermar\config.toml`: la única fuente de verdad.
//!
//! - Si no existe, se crea con los valores por defecto (comentados).
//! - La ventana de ajustes lo modifica con [`update`], que cambia solo las
//!   claves necesarias y respeta tus comentarios y el orden del archivo.
//! - Si lo editas a mano, Vermar lo nota (ver `watch.rs`) y aplica los
//!   cambios al instante.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;
use toml_edit::DocumentMut;

/// La tecla Windows sola (presionar y soltar), como Raycast en Windows.
#[cfg(windows)]
pub const DEFAULT_HOTKEY: &str = "Win";
/// En Linux la tecla Súper sola la usa el escritorio.
#[cfg(not(windows))]
pub const DEFAULT_HOTKEY: &str = "Ctrl+Space";

const CONFIG_TEMPLATE: &str = r#"# Configuración de Vermar. Los cambios se aplican solos al guardar el archivo;
# también puedes cambiarla desde "Ajustes de Vermar".

# Atajo global para mostrar/ocultar. "Win" es la tecla Windows sola (en vez
# del menú Inicio, que sigue con Ctrl+Esc). Otros: "Alt+|", "Alt+Space", "Ctrl+Shift+Space".
hotkey = "Win"

# Arrancar Vermar al iniciar sesión en Windows.
start_at_login = true

# Ícono junto al reloj (clic: abrir; clic derecho: menú).
tray_icon = true

# Instalar solas las versiones nuevas de Vermar, cuando no lo estés usando.
auto_update = true

# Idioma: "system" (el de Windows), "es" (español) o "en" (inglés).
language = "system"

# Modo: "system" (el de Windows), "light" o "dark".
theme = "system"
# Tema de color para cada modo (la lista está en Ajustes > Apariencia). Puedes
# crear los tuyos en %APPDATA%\vermar\themes (ver themes.toml en el repositorio).
theme_dark = "raycast-dark"
theme_light = "raycast-light"

# Tamaño de la interfaz: "small", "medium" o "large".
ui_size = "medium"

# Moneda que se usa cuando escribes una conversión sin destino (p. ej. "100 usd").
# "system" es la del país que tiene Windows; también puede ser "COP", "MXN", "EUR"…
base_currency = "system"

# Opacidad de la ventana: 1.0 = opaca, 0.98 = ligeramente transparente.
opacity = 1.0

# Herramientas apagadas en Ajustes o desinstaladas de la Tienda (escribe "tienda").
# Ejemplo: disabled_tools = ["spotify", "svgl"]
disabled_tools = []

# Búsquedas web con prefijo: escribe "g gatos" para buscar "gatos" en Google.
# {q} se reemplaza por lo que escribas.
[web_search]
g = { name = "Google", url = "https://www.google.com/search?q={q}" }
yt = { name = "YouTube", url = "https://www.youtube.com/results?search_query={q}" }
gh = { name = "GitHub", url = "https://github.com/search?q={q}" }
w = { name = "Wikipedia", url = "https://es.wikipedia.org/w/index.php?search={q}" }
maps = { name = "Google Maps", url = "https://www.google.com/maps/search/{q}" }

# Aplicaciones: además del menú Inicio, busca .exe portables en estas carpetas.
[apps]
folders = []

# Historial del portapapeles: escribe "cb" para ver lo que has copiado.
# Se guarda en %LOCALAPPDATA%\vermar\clipboard. Lo que copian los gestores
# de contraseñas (y las apps de ignore_apps) no se guarda.
[clipboard]
enabled = true
max_items = 200
ignore_apps = ["KeePass.exe", "KeePassXC.exe", "1Password.exe", "Bitwarden.exe"]

# Búsqueda de archivos: escribe "f" y el nombre. Siempre se indexan
# Escritorio, Documentos, Descargas, Imágenes, Música, Videos y OneDrive;
# agrega aquí otras carpetas, p. ej. ['D:\Proyectos'].
[files]
enabled = true
folders = []
# Carpetas que no se recorren (el nombre exacto, sin importar mayúsculas).
ignore = ["node_modules", "__pycache__", "target", "venv", "site-packages", "$recycle.bin"]

# Snippets: escribe la palabra (o "s" para verlos todos) y Enter pega el
# texto. {fecha} y {hora} se reemplazan al pegar. Para varios renglones usa
# \n, p. ej.: firma = "Saludos,\nAna".
[snippets]
gracias = "¡Muchas gracias por tu ayuda!"
hoy = "{fecha}"

# Ajustes por resultado (los escribe la ventana de ajustes). La clave es la
# del resultado, p. ej. "apps:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".
#   hidden = true          no aparece en la búsqueda
#   alias = "calc"         escribir exactamente esto lo pone primero
#   hotkey = "Ctrl+Alt+C"  atajo global que lo abre directamente
[items]
"#;

/// El config.toml de la primera vez, con lo que cambia en cada sistema.
fn default_config() -> String {
    if cfg!(windows) {
        return CONFIG_TEMPLATE.to_string();
    }
    CONFIG_TEMPLATE
        .replace(
            "\"Win\" es la tecla Windows sola (en vez\n# del menú Inicio, que sigue con Ctrl+Esc). Otros: \"Alt+|\", \"Alt+Space\", \"Ctrl+Shift+Space\".",
            "Otros:\n# \"Alt+|\", \"Super+K\", \"Ctrl+Shift+Space\".",
        )
        .replace("hotkey = \"Win\"", &format!("hotkey = \"{DEFAULT_HOTKEY}\""))
        .replace("al iniciar sesión en Windows", "al iniciar sesión")
        .replace("el de Windows", "el del sistema")
        .replace("que tiene Windows", "que tiene el sistema")
        .replace("además del menú Inicio, busca .exe portables", "además del menú, busca .AppImage")
        .replace(r"%LOCALAPPDATA%\vermar\clipboard", "~/.local/share/vermar/clipboard")
        .replace(r"D:\Proyectos", "/home/ana/Proyectos")
        .replace(".exe\"", "\"")
        .replace(r"%APPDATA%\vermar\themes", "~/.config/vermar/themes")
}

/// Idioma de la interfaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Es,
    En,
}

impl Language {
    pub fn as_str(self) -> &'static str {
        match self {
            Language::System => "system",
            Language::Es => "es",
            Language::En => "en",
        }
    }

    /// Idioma efectivo que usará la app (en `System` pregunta a Windows).
    pub fn resolve(self) -> vermar_core::Lang {
        match self {
            Language::System => crate::win::system_language(),
            Language::Es => vermar_core::Lang::Es,
            Language::En => vermar_core::Lang::En,
        }
    }
}

/// Tema de la interfaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }
}

/// Tamaño de la interfaz del launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl UiSize {
    /// Factor del launcher: se multiplica por la escala de la pantalla.
    /// Como en Raycast: el pequeño es el diseño base (750×475, con las
    /// medidas de Raycast) y el mediano y el grande son ×1.1 y ×1.2. Factores
    /// "redondos": el logo y los íconos caen en píxeles exactos.
    pub fn factor(self) -> f32 {
        self.settings_factor()
    }

    /// Factor de la ventana de Ajustes: como en Raycast, también cambia de
    /// tamaño (el pequeño es el diseño base).
    pub fn settings_factor(self) -> f32 {
        match self {
            UiSize::Small => 1.0,
            UiSize::Medium => 1.1,
            UiSize::Large => 1.2,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            UiSize::Small => "small",
            UiSize::Medium => "medium",
            UiSize::Large => "large",
        }
    }
}

/// Modo de la ventana, como en Raycast: compacta (solo la barra hasta que
/// escribes) o expandida (con la lista siempre a la vista).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowMode {
    Compact,
    #[default]
    Expanded,
}

impl WindowMode {
    pub fn as_str(self) -> &'static str {
        match self {
            WindowMode::Compact => "compact",
            WindowMode::Expanded => "expanded",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub hotkey: String,
    /// `None` si el archivo no lo dice: entonces no se toca el registro.
    pub start_at_login: Option<bool>,
    pub tray_icon: bool,
    /// Bajar e instalar solas las versiones nuevas (ver `update`).
    pub auto_update: bool,
    pub language: Language,
    pub theme: Theme,
    /// Tema de color (su `id`) para el modo oscuro y para el claro.
    pub theme_dark: String,
    pub theme_light: String,
    pub ui_size: UiSize,
    pub window_mode: WindowMode,
    pub base_currency: String,
    /// Entre 0.5 y 1.0.
    pub opacity: f32,
    /// (prefijo, motor), ordenado por prefijo.
    pub web_search: Vec<(String, WebEngine)>,
    pub apps: AppsConfig,
    pub clipboard: ClipboardConfig,
    pub files: FilesConfig,
    /// (palabra clave, texto), ordenado por palabra clave.
    pub snippets: Vec<(String, String)>,
    /// Ajustes por resultado, por su clave (`apps:…`, `system:0`…).
    pub items: BTreeMap<String, ItemConfig>,
    /// Herramientas apagadas o desinstaladas (ids de `tools.rs`).
    pub disabled_tools: Vec<String>,
    /// Conexión opcional a la API web de Spotify (para detectar la playlist activa).
    pub spotify: SpotifyConfig,
    /// Ventanas: espacios y "cambiar al repetir".
    pub windows: WindowsConfig,
    /// Colores (`[colors]`): el formato en que se copian, qué hace Enter…
    pub colors: vermar_colors::Options,
    /// Traducir (`[translate]`): idiomas, conjuntos, qué hace Enter…
    pub translate: vermar_translate::Options,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct WindowsConfig {
    /// Espacio entre ventanas, en píxeles al 100 %.
    pub gap: u32,
    /// Espacio contra el borde de la pantalla, en píxeles al 100 %.
    pub screen_gap: u32,
    /// Al repetir una mitad, pasa a ⅔ y a ⅓.
    pub cycle: bool,
}

impl Default for WindowsConfig {
    fn default() -> Self {
        Self {
            gap: 0,
            screen_gap: 0,
            cycle: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct SpotifyConfig {
    /// Client ID de Spotify Developer (flujo OAuth 2.0 PKCE, sin secreto).
    pub client_id: String,
    /// Las opciones de Ajustes > Spotify (en el archivo, escritas como en
    /// [`RawSpotify`]).
    #[serde(skip)]
    pub options: vermar_media::Options,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct AppsConfig {
    /// Carpetas con apps portables (.exe).
    pub folders: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct ClipboardConfig {
    pub enabled: bool,
    pub max_items: usize,
    /// Ejecutables cuyas copias no se guardan (gestores de contraseñas…).
    pub ignore_apps: Vec<String>,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: 200,
            ignore_apps: [
                "KeePass.exe",
                "KeePassXC.exe",
                "1Password.exe",
                "Bitwarden.exe",
            ]
            .map(String::from)
            .to_vec(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct FilesConfig {
    pub enabled: bool,
    /// Carpetas extra para indexar.
    pub folders: Vec<PathBuf>,
    /// Nombres de carpetas que no se recorren.
    pub ignore: Vec<String>,
    /// Tope de elementos en el índice (cuida la RAM).
    pub max_files: usize,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            folders: Vec::new(),
            ignore: [
                "node_modules",
                "__pycache__",
                "target",
                "venv",
                "site-packages",
                "$recycle.bin",
            ]
            .map(String::from)
            .to_vec(),
            max_files: 300_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WebEngine {
    pub name: String,
    pub url: String,
}

/// Ajustes de un resultado concreto.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ItemConfig {
    pub hidden: bool,
    pub alias: String,
    pub hotkey: String,
}

fn default_hotkey() -> String {
    DEFAULT_HOTKEY.into()
}

fn default_true() -> bool {
    true
}

fn default_opacity() -> f32 {
    1.0
}

fn default_currency() -> String {
    SYSTEM_CURRENCY.into()
}

/// En `base_currency`: la moneda del país que tiene Windows.
const SYSTEM_CURRENCY: &str = "system";

fn resolve_currency(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case(SYSTEM_CURRENCY) {
        crate::win::region_currency().unwrap_or_else(|| "USD".into())
    } else {
        value.to_uppercase()
    }
}

/// La configuración y los datos pequeños que conviene respaldar.
pub use vermar_core::os::config_dir;

/// `%APPDATA%\vermar\config.toml`.
pub fn path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config.toml"))
}

/// Las cachés que se pueden regenerar.
pub use vermar_core::os::data_dir as cache_dir;

/// Carga la configuración. Si el archivo tiene errores, usa los valores por
/// defecto y devuelve el mensaje de error para mostrarlo.
pub fn load() -> (Config, Option<String>) {
    let default: Config = parse(&default_config()).expect("la configuración por defecto es válida");
    let Some(path) = path() else {
        return (default, None);
    };
    match std::fs::read_to_string(&path) {
        // Un archivo vacío (p. ej. si se creó con el disco lleno) se trata
        // como si no existiera y se regenera.
        Ok(text) if !text.trim().is_empty() => match parse(&text) {
            Ok(cfg) => (cfg, None),
            Err(e) => (default, Some(format!("config.toml inválido: {e}"))),
        },
        _ => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, default_config());
            (default, None)
        }
    }
}

/// Modifica `config.toml` con `edit` y lo guarda, solo si el resultado es
/// una configuración válida. Devuelve la configuración nueva.
pub fn update(edit: impl FnOnce(&mut DocumentMut)) -> Result<Config, String> {
    let path = path().ok_or("no se encontró la carpeta %APPDATA%")?;
    update_at(&path, edit)
}

/// Como [`update`], pero con el archivo en `path` (las pruebas usan uno temporal).
pub fn update_at(
    path: &std::path::Path,
    edit: impl FnOnce(&mut DocumentMut),
) -> Result<Config, String> {
    let text = std::fs::read_to_string(path)
        .ok()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(default_config);
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| format!("config.toml tiene un error; corrígelo a mano primero: {e}"))?;
    edit(&mut doc);
    let text = doc.to_string();
    let config = parse(&text).map_err(|e| format!("el valor no es válido: {e}"))?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Archivo temporal + renombrar: nunca queda un config.toml a medias.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("no se pudo guardar: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("no se pudo guardar: {e}"))?;
    Ok(config)
}

/// Cambia una clave de la raíz o de una tabla (`table = Some("files")`).
pub fn set(
    doc: &mut DocumentMut,
    table: Option<&str>,
    key: &str,
    value: impl Into<toml_edit::Value>,
) {
    let value = toml_edit::value(value);
    match table {
        None => doc[key] = value,
        Some(t) => {
            if !doc.contains_table(t) {
                doc[t] = toml_edit::table();
            }
            doc[t][key] = value;
        }
    }
}

/// Arreglo de textos para `set` (p. ej. una lista de carpetas).
pub fn string_array<'a>(items: impl IntoIterator<Item = &'a str>) -> toml_edit::Array {
    items.into_iter().collect()
}

/// Cambia (o borra, con `None`) un campo de `[items]` para el resultado `key`.
/// Si el resultado se queda sin campos, se borra su línea.
pub fn set_item(doc: &mut DocumentMut, key: &str, field: &str, value: Option<toml_edit::Value>) {
    if !doc.contains_table("items") {
        doc["items"] = toml_edit::table();
    }
    let Some(items) = doc["items"].as_table_mut() else {
        return;
    };
    if !items.contains_key(key) {
        items.insert(key, toml_edit::value(toml_edit::InlineTable::new()));
    }
    let Some(entry) = items[key].as_inline_table_mut() else {
        return;
    };
    match value {
        Some(v) => {
            entry.insert(field, v);
        }
        None => {
            entry.remove(field);
        }
    }
    if entry.is_empty() {
        items.remove(key);
    }
}

fn default_theme_dark() -> String {
    crate::theme::DEFAULT_DARK.to_string()
}

fn default_theme_light() -> String {
    crate::theme::DEFAULT_LIGHT.to_string()
}

/// Ids de herramientas: en minúsculas, sin vacíos ni repetidos, ordenados.
fn tool_ids(list: &[String]) -> Vec<String> {
    let mut tools: Vec<String> = list
        .iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    tools.sort();
    tools.dedup();
    tools
}

/// Valida y convierte el texto del archivo.
pub fn parse(text: &str) -> Result<Config, toml::de::Error> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default = "default_hotkey")]
        hotkey: String,
        #[serde(default)]
        start_at_login: Option<bool>,
        #[serde(default = "default_true")]
        tray_icon: bool,
        #[serde(default = "default_true")]
        auto_update: bool,
        #[serde(default)]
        language: Language,
        #[serde(default)]
        theme: Theme,
        #[serde(default = "default_theme_dark")]
        theme_dark: String,
        #[serde(default = "default_theme_light")]
        theme_light: String,
        #[serde(default)]
        ui_size: UiSize,
        #[serde(default)]
        window_mode: WindowMode,
        #[serde(default = "default_currency")]
        base_currency: String,
        #[serde(default = "default_opacity")]
        opacity: f32,
        /// `None` si el archivo no tiene la sección; entonces van los de fábrica.
        web_search: Option<BTreeMap<String, WebEngine>>,
        #[serde(default)]
        apps: AppsConfig,
        #[serde(default)]
        clipboard: ClipboardConfig,
        #[serde(default)]
        files: FilesConfig,
        #[serde(default)]
        snippets: BTreeMap<String, String>,
        #[serde(default)]
        items: BTreeMap<String, ItemConfig>,
        #[serde(default)]
        disabled_tools: Vec<String>,
        /// La lista vieja de desactivadas (antes se podían desinstalar o
        /// solo desactivar): se junta con `disabled_tools`.
        #[serde(default)]
        paused_tools: Vec<String>,
        #[serde(default)]
        spotify: RawSpotify,
        #[serde(default)]
        windows: WindowsConfig,
        #[serde(default)]
        colors: RawColors,
        #[serde(default)]
        translate: RawTranslate,
    }
    /// `[translate]` tal como está escrito (un idioma desconocido: el de fábrica).
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct RawTranslate {
        from: String,
        lang1: String,
        lang2: String,
        /// "copy" (por defecto) o "paste".
        primary_action: String,
        autofill: Option<bool>,
        cross_last: bool,
        proxy: String,
        /// `["auto>en", "es>fr,de"]`.
        sets: Vec<String>,
        selected: String,
        quick_from: String,
        quick_to: Vec<String>,
    }
    /// `[colors]` tal como está escrito (un formato desconocido es HEX).
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct RawColors {
        format: String,
        /// "copy" (por defecto) o "paste".
        primary_action: String,
        show_name: bool,
        /// 0: todos.
        names_per_group: Option<usize>,
    }
    /// `[spotify]` tal como está escrito (algo desconocido: lo de fábrica).
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct RawSpotify {
        client_id: String,
        close_on_action: bool,
        music_only: bool,
        /// "artist", "track", "album", "playlist", "show" o "episode".
        top_view: String,
        /// Lo mismo, "liked" o "all".
        library_view: String,
    }
    let raw: Raw = toml::from_str(text)?;
    let one_of = |list: Vec<(&'static str, &'static str)>, id: &str, default: &'static str| {
        let id = id.trim().to_lowercase();
        list.into_iter()
            .find(|(known, _)| *known == id)
            .map_or(default, |(known, _)| known)
    };
    let spotify = vermar_media::Options::default();
    let translate = vermar_translate::Options::default();
    // Un idioma de los de Google (o "auto" si se permite); si no, `default`.
    let language = |code: &str, auto: bool, default: &str| -> String {
        let code = code.trim();
        if auto && code == vermar_translate::AUTO {
            return code.to_string();
        }
        vermar_translate::resolve_language(code).map_or(default.to_string(), str::to_string)
    };
    let quick_to: Vec<String> = raw
        .translate
        .quick_to
        .iter()
        .filter_map(|c| vermar_translate::resolve_language(c).map(str::to_string))
        .collect();
    let web_search = match raw.web_search {
        Some(engines) => engines,
        None if text != default_config() => parse(&default_config())?.web_search.into_iter().collect(),
        None => Default::default(),
    };
    Ok(Config {
        hotkey: raw.hotkey,
        start_at_login: raw.start_at_login,
        tray_icon: raw.tray_icon,
        auto_update: raw.auto_update,
        language: raw.language,
        theme: raw.theme,
        theme_dark: raw.theme_dark.trim().to_string(),
        theme_light: raw.theme_light.trim().to_string(),
        ui_size: raw.ui_size,
        window_mode: raw.window_mode,
        base_currency: resolve_currency(&raw.base_currency),
        opacity: raw.opacity.clamp(0.5, 1.0),
        web_search: web_search.into_iter().collect(),
        apps: raw.apps,
        clipboard: raw.clipboard,
        files: raw.files,
        snippets: raw.snippets.into_iter().collect(),
        items: raw.items,
        disabled_tools: tool_ids(&[raw.disabled_tools, raw.paused_tools].concat()),
        spotify: SpotifyConfig {
            client_id: raw.spotify.client_id.trim().to_string(),
            options: vermar_media::Options {
                close_on_action: raw.spotify.close_on_action,
                music_only: raw.spotify.music_only,
                top_view: one_of(
                    vermar_media::Options::top_views(),
                    &raw.spotify.top_view,
                    spotify.top_view,
                ),
                library_view: one_of(
                    vermar_media::Options::library_views(),
                    &raw.spotify.library_view,
                    spotify.library_view,
                ),
            },
        },
        windows: WindowsConfig {
            gap: raw.windows.gap.min(64),
            screen_gap: raw.windows.screen_gap.min(64),
            cycle: raw.windows.cycle,
        },
        colors: vermar_colors::Options {
            format: vermar_colors::Format::from_id(&raw.colors.format).unwrap_or_default(),
            paste_first: raw
                .colors
                .primary_action
                .trim()
                .eq_ignore_ascii_case("paste"),
            show_name: raw.colors.show_name,
            names_per_group: raw
                .colors
                .names_per_group
                .unwrap_or(vermar_colors::Options::default().names_per_group),
        },
        translate: vermar_translate::Options {
            from: language(&raw.translate.from, true, &translate.from),
            lang1: language(&raw.translate.lang1, false, &translate.lang1),
            lang2: language(&raw.translate.lang2, false, &translate.lang2),
            paste_first: raw
                .translate
                .primary_action
                .trim()
                .eq_ignore_ascii_case("paste"),
            autofill: raw.translate.autofill.unwrap_or(translate.autofill),
            cross_last: raw.translate.cross_last,
            proxy: raw.translate.proxy.trim().to_string(),
            sets: raw
                .translate
                .sets
                .iter()
                .filter_map(|s| vermar_translate::LangSet::from_config(s))
                .collect(),
            selected: vermar_translate::LangSet::from_config(&raw.translate.selected),
            quick_from: language(&raw.translate.quick_from, true, &translate.quick_from),
            quick_to: if quick_to.is_empty() {
                translate.quick_to.clone()
            } else {
                quick_to
            },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_config_por_defecto_se_lee() {
        let cfg = parse(&default_config()).unwrap();
        assert_eq!(cfg.hotkey, DEFAULT_HOTKEY);
        assert!(cfg.web_search.iter().any(|(k, _)| k == "yt"));
        assert!(cfg.clipboard.enabled);
        assert!(cfg.snippets.iter().any(|(k, _)| k == "gracias"));
        assert_eq!(cfg.theme, Theme::System);
        assert_eq!(cfg.ui_size, UiSize::Medium);
        assert!(cfg.files.ignore.iter().any(|i| i == "node_modules"));
    }

    #[test]
    fn opciones_del_traductor() {
        assert_eq!(parse("").unwrap().translate, vermar_translate::Options::default());
        let text = "[translate]\nfrom = \"es\"\nlang1 = \"francés\"\nlang2 = \"zz\"\n\
                    primary_action = \"paste\"\nautofill = false\n\
                    sets = [\"auto>en,es\", \"es>xx\"]\nselected = \"es>de\"\n\
                    quick_to = [\"ja\", \"nada\"]";
        let t = parse(text).unwrap().translate;
        assert_eq!((t.from.as_str(), t.lang1.as_str(), t.lang2.as_str()), ("es", "fr", "es"));
        assert!(t.paste_first && !t.autofill);
        assert_eq!(t.sets.len(), 1, "el conjunto con un idioma que no existe se salta");
        assert_eq!(t.selected.unwrap().to, ["de"]);
        assert_eq!(t.quick_to, ["ja"]);
    }

    #[test]
    fn opciones_de_spotify() {
        let options = parse("").unwrap().spotify.options;
        assert_eq!(options, vermar_media::Options::default());
        let text = "[spotify]\nmusic_only = true\ntop_view = \"album\"\nlibrary_view = \"nada\"";
        let options = parse(text).unwrap().spotify.options;
        assert!(options.music_only && !options.close_on_action);
        assert_eq!((options.top_view, options.library_view), ("album", ""));
    }

    #[test]
    fn un_archivo_viejo_sigue_valiendo() {
        // Sin las claves nuevas: se usan los valores por defecto.
        let cfg = parse("hotkey = \"Alt+Space\"\n[files]\nfolders = ['D:\\P']").unwrap();
        assert_eq!(cfg.hotkey, "Alt+Space");
        assert_eq!(cfg.start_at_login, None);
        assert!(cfg.tray_icon && cfg.auto_update);
        assert_eq!(cfg.files.folders, [PathBuf::from(r"D:\P")]);
        assert!(cfg.web_search.iter().any(|(k, _)| k == "g"));
        assert!(cfg.items.is_empty());
        assert_eq!(cfg.colors.format, vermar_colors::Format::Hex);
    }

    #[test]
    fn formato_de_colores() {
        let cfg = parse("[colors]\nformat = \"oklch\"").unwrap();
        assert_eq!(cfg.colors.format, vermar_colors::Format::Oklch);
        // Uno que no existe: HEX.
        let cfg = parse("[colors]\nformat = \"cmyk\"").unwrap();
        assert_eq!(cfg.colors, vermar_colors::Options::default());
        let cfg =
            parse("[colors]\nprimary_action = \"paste\"\nshow_name = true\nnames_per_group = 0");
        let colors = cfg.unwrap().colors;
        assert!(colors.paste_first && colors.show_name);
        assert_eq!(colors.names_per_group, 0);
    }

    /// El atajo guardado desde los ajustes se lee igual al volver a abrir
    /// Vermar (que vuelve a leer el archivo desde el disco).
    #[test]
    fn guarda_y_vuelve_a_leer_el_atajo() {
        let path = std::env::temp_dir().join(format!("vermar-config-{}.toml", std::process::id()));
        std::fs::write(&path, default_config()).unwrap();

        let saved = update_at(&path, |doc| set(doc, None, "hotkey", "Ctrl+Alt+K")).unwrap();
        assert_eq!(saved.hotkey, "Ctrl+Alt+K");

        // "Reiniciar": leer el archivo de nuevo, desde cero.
        let text = std::fs::read_to_string(&path).unwrap();
        let reloaded = parse(&text).unwrap();
        assert_eq!(reloaded.hotkey, "Ctrl+Alt+K");
        assert!(crate::hotkey::validate(&reloaded.hotkey).is_ok());
        // Solo cambió esa línea: comentarios y demás claves siguen igual.
        assert!(text.contains("# Atajo global para mostrar/ocultar."));
        assert_eq!(text.lines().filter(|l| l.starts_with("hotkey")).count(), 1);
        // De fábrica, la moneda es la del país de Windows y no una fija.
        assert!(text.contains("base_currency = \"system\""));
        assert_eq!(reloaded.base_currency, resolve_currency("system"));

        // Un valor inválido no se guarda: el archivo conserva el anterior.
        assert!(update_at(&path, |doc| set(doc, None, "theme", "violeta")).is_err());
        let after = parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after.hotkey, "Ctrl+Alt+K");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn moneda_de_windows_o_la_elegida() {
        let system = resolve_currency("system");
        assert!(system.len() == 3 && system.chars().all(|c| c.is_ascii_uppercase()));
        assert_eq!(resolve_currency("System"), system);
        assert_eq!(resolve_currency(""), system);
        // La que ya estaba elegida se respeta.
        assert_eq!(resolve_currency("cop"), "COP");
        assert_eq!(parse("base_currency = \"MXN\"").unwrap().base_currency, "MXN");
        assert_eq!(parse("").unwrap().base_currency, system);
    }

    #[test]
    fn editar_respeta_comentarios_y_valida() {
        let mut doc: DocumentMut = default_config().parse().unwrap();
        set(&mut doc, None, "hotkey", "Ctrl+Space");
        set(&mut doc, Some("files"), "ignore", string_array(["dist"]));
        set_item(&mut doc, "apps:code", "alias", Some("code".into()));
        set_item(&mut doc, "apps:code", "hidden", Some(true.into()));
        let text = doc.to_string();
        // Los comentarios siguen ahí.
        assert!(text.contains("# Atajo global para mostrar/ocultar."));
        let cfg = parse(&text).unwrap();
        assert_eq!(cfg.hotkey, "Ctrl+Space");
        assert_eq!(cfg.files.ignore, ["dist"]);
        assert_eq!(cfg.items["apps:code"].alias, "code");
        assert!(cfg.items["apps:code"].hidden);

        // Al quitar los dos campos, la línea del resultado desaparece.
        set_item(&mut doc, "apps:code", "alias", None);
        set_item(&mut doc, "apps:code", "hidden", None);
        assert!(parse(&doc.to_string()).unwrap().items.is_empty());

        // Un valor inválido no pasa la validación.
        set(&mut doc, None, "theme", "violeta");
        assert!(parse(&doc.to_string()).is_err());
    }

    #[test]
    fn idioma_en_configuracion() {
        assert_eq!(parse("").unwrap().language, Language::System);
        assert_eq!(parse("language = \"system\"").unwrap().language, Language::System);
        assert_eq!(parse("language = \"es\"").unwrap().language, Language::Es);
        assert_eq!(parse("language = \"en\"").unwrap().language, Language::En);
        assert!(parse("language = \"fr\"").is_err());
        assert_eq!(Language::Es.resolve(), vermar_core::Lang::Es);
        assert_eq!(Language::En.resolve(), vermar_core::Lang::En);
        assert_eq!(Language::Es.as_str(), "es");
        assert_eq!(Language::En.as_str(), "en");
        assert_eq!(Language::System.as_str(), "system");
    }
}
