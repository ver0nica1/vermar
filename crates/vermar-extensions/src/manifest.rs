//! Las extensiones instaladas: cada una es una carpeta en
//! `%LOCALAPPDATA%\vermar\extensions\<nombre>` con su `package.json`.

use std::path::{Path, PathBuf};

use serde::Deserialize;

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
    let commands = raw
        .commands
        .into_iter()
        .map(|c| Command {
            title: c.title.unwrap_or_else(|| c.name.clone()),
            mode: match c.mode.as_str() {
                "no-view" => Mode::NoView,
                "menu-bar" => Mode::MenuBar,
                _ => Mode::View,
            },
            icon: asset(&c.icon).or_else(|| icon.clone()),
            subtitle: c.subtitle,
            description: c.description,
            name: c.name,
        })
        .collect();
    Some(Extension {
        name,
        title,
        description: raw.description,
        dir: dir.to_path_buf(),
        icon,
        commands,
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
            r#"{"name":"demo","title":"Demo","icon":"icon.png","commands":[
                {"name":"index","title":"Buscar","mode":"view"},
                {"name":"copy","title":"Copiar","mode":"no-view"},
                {"name":"bar","title":"Barra","mode":"menu-bar"}]}"#,
        )
        .unwrap();
        let ext = read(&dir).unwrap();
        assert_eq!(ext.title, "Demo");
        assert_eq!(ext.commands.len(), 3);
        assert_eq!(ext.commands[1].mode, Mode::NoView);
        assert_eq!(ext.commands[2].mode, Mode::MenuBar);
        assert!(ext.commands[0].icon.as_ref().unwrap().ends_with("icon.png"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
