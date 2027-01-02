//! Lo mismo que `autostart.rs`, para Linux: un acceso en
//! `~/.config/autostart`, que es lo que abren los escritorios al iniciar
//! sesión.

use std::path::PathBuf;

use crate::win::single;

fn file() -> Option<PathBuf> {
    let config = vermar_core::os::config_dir()?;
    Some(config.parent()?.join("autostart/vermar.desktop"))
}

fn entry(program: &str) -> String {
    // Entre comillas, como pide el formato: `\\`, `"`, `$` y `` ` `` se escapan,
    // y `%` se duplica.
    let mut exec = String::new();
    for c in program.chars() {
        match c {
            '\\' | '"' | '$' | '`' => exec.extend(['\\', '\\', c]),
            '%' => exec.push_str("%%"),
            _ => exec.push(c),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Vermar\nExec=\"{exec}\" --autostart\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

pub fn seed_cache(_wanted: Option<bool>) {}

pub fn cached_enabled() -> bool {
    is_enabled()
}

/// También se puede apagar desde el escritorio, que deja el archivo con una marca.
pub fn is_enabled() -> bool {
    let text = file().and_then(|f| std::fs::read_to_string(f).ok());
    text.is_some_and(|t| {
        !t.lines().any(|l| matches!(l.trim(), "X-GNOME-Autostart-enabled=false" | "Hidden=true"))
    })
}

pub fn enable() -> Result<(), String> {
    let file = file().ok_or("sin carpeta de configuración")?;
    let program = single::program().ok_or("no se encontró el programa")?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, entry(&program.to_string_lossy())).map_err(|e| e.to_string())
}

pub fn disable() -> Result<(), String> {
    match file().map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Deja el archivo como dice config.toml, y al día si Vermar cambió de lugar.
pub fn sync(wanted: Option<bool>) {
    let current = is_enabled();
    let result = match wanted {
        Some(false) => disable(),
        Some(true) => enable(),
        None if current => enable(),
        None => Ok(()),
    };
    if let Err(e) = result {
        crate::boottrace::mark(&format!("inicio con la sesión: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_acceso_sirve_con_rutas_raras() {
        assert!(entry("/opt/mi app/Vermar.AppImage").contains("Exec=\"/opt/mi app/Vermar.AppImage\" --autostart\n"));
        assert!(entry("/a$b%c").contains(r#"Exec="/a\\$b%%c""#));
    }
}
