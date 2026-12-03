//! Claves de servicios (p. ej. la de DeepL) guardadas cifradas con
//! [`vermar_secret`] en `%APPDATA%\vermar\<nombre>.key`. No van en
//! config.toml para que no terminen en un respaldo o una captura de pantalla.

use std::path::PathBuf;

fn path(name: &str) -> Option<PathBuf> {
    crate::config::config_dir().map(|d| d.join(format!("{name}.key")))
}

/// Guarda (cifrada) la clave `name`. Vacía la borra.
pub fn save(name: &str, value: &str) -> Result<(), String> {
    let path = path(name).ok_or("no se encontró la carpeta %APPDATA%")?;
    let value = value.trim();
    if value.is_empty() {
        remove(name);
        return Ok(());
    }
    vermar_secret::write(&path, value)
}

/// La clave `name`, si hay una guardada (y se puede descifrar).
pub fn load(name: &str) -> Option<String> {
    vermar_secret::read(&path(name)?)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn remove(name: &str) {
    if let Some(path) = path(name) {
        let _ = std::fs::remove_file(path);
    }
}
