//! Las extensiones instaladas: cada una es una carpeta en
//! `%LOCALAPPDATA%\vermar\extensions\<nombre>` con su `package.json`.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

/// Una extensión instalada.
#[derive(Debug, Clone)]
pub struct Extension {
    /// El nombre de la carpeta (y de la extensión): `http-status-codes`.
    pub name: String,
    pub title: String,
    pub description: String,
    pub dir: PathBuf,
    /// El ícono (PNG en `assets`), si lo encuentra.
    pub icon: Option<PathBuf>,
    pub commands: Vec<Command>,
    /// Sus opciones: las de toda la extensión y después las de cada comando.
    pub preferences: Vec<Preference>,
}

/// Una opción de una extensión, que se elige en Ajustes.
#[derive(Debug, Clone, PartialEq)]
pub struct Preference {
    /// Con qué nombre se guarda: `<nombre>` o `<comando>/<nombre>`.
    pub key: String,
    /// El comando del que es (`None`: de toda la extensión).
    pub command: Option<String>,
    pub title: String,
    pub description: String,
    pub placeholder: String,
    pub kind: PreferenceKind,
    pub required: bool,
    /// El valor de fábrica (`Null` si no trae).
    pub default: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PreferenceKind {
    Text,
    Password,
    Checkbox,
    /// Las opciones: (título, valor).
    Dropdown(Vec<(String, String)>),
    File,
    Directory,
    /// Un programa (su `.exe`).
    App,
}

/// Un comando de una extensión.
#[derive(Debug, Clone)]
pub struct Command {
    pub name: String,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub mode: Mode,
    /// Su propio ícono, si tiene; si no, el de la extensión.
    pub icon: Option<PathBuf>,
    /// Lo que pide antes de abrirse (hasta tres datos).
    pub arguments: Vec<Argument>,
}

/// Un dato que pide un comando antes de abrirse.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Argument {
    pub name: String,
    pub placeholder: String,
    pub required: bool,
    pub secret: bool,
    /// Si es una lista, sus opciones: (título, valor).
    pub options: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Muestra una vista (lista, cuadrícula, detalle o formulario).
    View,
    /// Hace algo y se va (copiar, avisar…), sin abrir vista.
    NoView,
    /// Vive en la barra de menú de Mac: en Windows no se ofrece.
    MenuBar,
}

#[derive(Deserialize)]
struct RawManifest {
    name: Option<String>,
    title: Option<String>,
    #[serde(default)]
    description: String,
    icon: Option<String>,
    #[serde(default)]
    commands: Vec<RawCommand>,
    #[serde(default)]
    preferences: Vec<RawPreference>,
}

#[derive(Deserialize)]
struct RawPreference {
    name: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    placeholder: String,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    default: Value,
    #[serde(default)]
    data: Vec<RawOption>,
}

#[derive(Deserialize)]
struct RawOption {
    #[serde(default)]
    title: String,
    #[serde(default)]
    value: String,
}

impl RawPreference {
    fn read(self, command: Option<&str>) -> Preference {
        // El título puede faltar: en las casillas va en `label`.
        let title = [&self.title, &self.label, &self.name]
            .into_iter()
            .find(|t| !t.trim().is_empty())
            .cloned()
            .unwrap_or_default();
        let description = if self.description.is_empty() && self.label != title {
            self.label
        } else {
            self.description
        };
        Preference {
            key: command.map_or_else(|| self.name.clone(), |c| format!("{c}/{}", self.name)),
            command: command.map(str::to_string),
            title,
            description,
            placeholder: self.placeholder,
            kind: match self.kind.as_str() {
                "password" => PreferenceKind::Password,
                "checkbox" => PreferenceKind::Checkbox,
                "dropdown" => PreferenceKind::Dropdown(
                    self.data.into_iter().map(|o| (o.title, o.value)).collect(),
                ),
                "file" => PreferenceKind::File,
                "directory" => PreferenceKind::Directory,
                "appPicker" => PreferenceKind::App,
                _ => PreferenceKind::Text,
            },
            required: self.required,
            // Algunas traen un valor distinto para Mac y para Windows.
            default: match self.default {
                Value::Object(mut by_platform) => by_platform.remove("Windows").unwrap_or_default(),
                other => other,
            },
        }
    }
}

#[derive(Deserialize)]
struct RawCommand {
    name: String,
    title: Option<String>,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    mode: String,
    icon: Option<String>,
    #[serde(default)]
    preferences: Vec<RawPreference>,
    #[serde(default)]
    arguments: Vec<RawPreference>,
}

/// `%LOCALAPPDATA%\vermar\extensions`.
pub fn extensions_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("vermar").join("extensions"))
}

/// Donde cada extensión guarda sus datos, su caché y lo empaquetado:
/// `%LOCALAPPDATA%\vermar\extensions-data\<nombre>`.
pub fn data_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| {
        PathBuf::from(p)
            .join("vermar")
            .join("extensions-data")
            .join(name)
    })
}

/// Lee una extensión de su carpeta.
pub fn read(dir: &Path) -> Option<Extension> {
    let text = std::fs::read_to_string(dir.join("package.json")).ok()?;
    let raw: RawManifest = serde_json::from_str(&text).ok()?;
    let name = dir.file_name()?.to_string_lossy().into_owned();
    let asset = |file: &Option<String>| {
        file.as_ref()
            .map(|f| dir.join("assets").join(f))
            .filter(|p| p.is_file())
    };
    let icon = asset(&raw.icon);
    let title = raw.title.unwrap_or_else(|| raw.name.unwrap_or_else(|| name.clone()));
    let mut preferences: Vec<Preference> =
        raw.preferences.into_iter().map(|p| p.read(None)).collect();
    let commands = raw
        .commands
        .into_iter()
        .map(|mut c| {
            if !matches!(c.mode.as_str(), "menu-bar" | "widget") {
                let own = std::mem::take(&mut c.preferences);
                preferences.extend(own.into_iter().map(|p| p.read(Some(&c.name))));
            }
            c
        })
        .map(|c| Command {
            title: c.title.unwrap_or_else(|| c.name.clone()),
            mode: match c.mode.as_str() {
                "no-view" => Mode::NoView,
                // Los widgets tampoco: son de la pantalla de Mac.
                "menu-bar" | "widget" => Mode::MenuBar,
                _ => Mode::View,
            },
            icon: asset(&c.icon).or_else(|| icon.clone()),
            subtitle: c.subtitle,
            arguments: c
                .arguments
                .into_iter()
                .map(|a| Argument {
                    placeholder: if a.placeholder.is_empty() { a.name.clone() } else { a.placeholder },
                    name: a.name,
                    required: a.required,
                    secret: a.kind == "password",
                    options: a.data.into_iter().map(|o| (o.title, o.value)).collect(),
                })
                .collect(),
            description: c.description,
            name: c.name,
        })
        .collect();
    crate::login::add_preferences(&name, &mut preferences);
    Some(Extension {
        name,
        title,
        description: raw.description,
        dir: dir.to_path_buf(),
        icon,
        commands,
        preferences,
    })
}

/// Todas las extensiones instaladas, por nombre.
pub fn installed() -> Vec<Extension> {
    let Some(dir) = extensions_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Extension> = entries
        .flatten()
        .filter(|e| {
            e.path().is_dir()
                && !e
                    .file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with('.'))
        })
        .filter_map(|e| read(&e.path()))
        .collect();
    out.sort_by_key(|e| e.title.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_el_manifiesto() {
        let dir = std::env::temp_dir().join(format!("vermar-ext-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("assets").join("icon.png"), b"png").unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"demo","title":"Demo","icon":"icon.png","preferences":[
                {"name":"token","title":"Clave","type":"password","required":true},
                {"name":"close","label":"Cerrar al copiar","type":"checkbox","default":false},
                {"name":"dir","title":"Carpeta","type":"directory","default":{"macOS":"~","Windows":"C:/"}}],
              "commands":[
                {"name":"index","title":"Buscar","mode":"view","preferences":[
                    {"name":"sort","title":"Orden","type":"dropdown","data":[{"title":"Nombre","value":"name"}]}]},
                {"name":"copy","title":"Copiar","mode":"no-view","arguments":[
                    {"name":"text","placeholder":"Texto","type":"text","required":true},
                    {"name":"as","type":"dropdown","data":[{"title":"Mayúsculas","value":"up"}]}]},
                {"name":"bar","title":"Barra","mode":"menu-bar"}]}"#,
        )
        .unwrap();
        let ext = read(&dir).unwrap();
        assert_eq!(ext.title, "Demo");
        assert_eq!(ext.commands.len(), 3);
        assert_eq!(ext.commands[1].mode, Mode::NoView);
        assert_eq!(ext.commands[2].mode, Mode::MenuBar);
        let args = &ext.commands[1].arguments;
        assert!(args[0].required && args[0].placeholder == "Texto");
        assert_eq!((args[1].placeholder.as_str(), args[1].options[0].1.as_str()), ("as", "up"));
        assert!(ext.commands[0].icon.as_ref().unwrap().ends_with("icon.png"));
        let prefs = &ext.preferences;
        assert_eq!(prefs.len(), 4);
        assert!(prefs[0].required && prefs[0].kind == PreferenceKind::Password);
        assert_eq!(prefs[1].title, "Cerrar al copiar");
        assert_eq!(prefs[1].description, "");
        assert_eq!(prefs[2].default, Value::from("C:/"));
        assert_eq!(prefs[3].key, "index/sort");
        assert_eq!(prefs[3].command.as_deref(), Some("index"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
