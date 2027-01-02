//! Lo que cambia de un sistema operativo a otro y usan varias herramientas:
//! dónde están las carpetas, la hora local y abrir algo con su programa.

use std::path::PathBuf;

#[cfg(unix)]
pub use unix::{local_time, open};

/// La carpeta personal.
pub fn home() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map(PathBuf::from)
}

/// La configuración y los datos pequeños que conviene respaldar:
/// `%APPDATA%\vermar`, o `~/.config/vermar` en Linux.
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = unix::xdg("XDG_CONFIG_HOME", ".config");
    base.map(|p| p.join("vermar"))
}

/// Las cachés y lo que va creciendo: `%LOCALAPPDATA%\vermar`, o
/// `~/.local/share/vermar` en Linux (no en `~/.cache`: los limpiadores del
/// sistema lo vacían, y aquí también hay cosas que no se pueden regenerar).
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = unix::xdg("XDG_DATA_HOME", ".local/share");
    base.map(|p| p.join("vermar"))
}

/// La carpeta Descargas.
pub fn downloads() -> Option<PathBuf> {
    #[cfg(not(windows))]
    if let Some(dir) = unix::user_dir("XDG_DOWNLOAD_DIR") {
        return Some(dir);
    }
    home().map(|h| h.join("Downloads"))
}

/// Muestra un archivo en su carpeta (en Windows, ya elegido).
#[cfg(windows)]
pub fn reveal(path: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // Explorer necesita las comillas exactamente así: /select,"ruta".
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(unix)]
pub fn reveal(path: &str) -> Result<(), String> {
    let folder = std::path::Path::new(path).parent().unwrap_or("/".as_ref());
    open(&folder.to_string_lossy())
}

#[cfg(unix)]
mod unix {
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    use crate::i18n;

    /// Una carpeta base del estándar XDG. Solo valen rutas completas.
    pub fn xdg(var: &str, default: &str) -> Option<PathBuf> {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| super::home().map(|h| h.join(default)))
    }

    /// Una carpeta personal (`XDG_DOWNLOAD_DIR`…): su nombre depende del
    /// idioma ("Descargas") y está escrito en `user-dirs.dirs`.
    pub fn user_dir(name: &str) -> Option<PathBuf> {
        let file = xdg("XDG_CONFIG_HOME", ".config")?.join("user-dirs.dirs");
        parse_user_dir(&std::fs::read_to_string(file).ok()?, name, super::home()?)
    }

    pub(super) fn parse_user_dir(text: &str, name: &str, home: PathBuf) -> Option<PathBuf> {
        let value = text
            .lines()
            .filter_map(|l| l.trim().split_once('='))
            .find(|(key, _)| *key == name)?
            .1
            .trim_matches('"');
        match value.strip_prefix("$HOME") {
            Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
            None => Some(PathBuf::from(value)).filter(|p| p.is_absolute()),
        }
    }

    /// Una hora (segundos desde 1970; `None`: ahora) en hora local: año, mes,
    /// día, hora y minuto.
    pub fn local_time(unix: Option<i64>) -> (i64, i64, i64, i64, i64) {
        let secs = unix.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64)
        }) as libc::time_t;
        // SAFETY: `tm` es una estructura de números: en cero es válida, y
        // localtime_r solo escribe en ella.
        let tm = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&secs, &mut tm);
            tm
        };
        (
            i64::from(tm.tm_year) + 1900,
            i64::from(tm.tm_mon) + 1,
            i64::from(tm.tm_mday),
            i64::from(tm.tm_hour),
            i64::from(tm.tm_min),
        )
    }

    /// Abre un archivo, una carpeta o un enlace con su programa.
    pub fn open(target: &str) -> Result<(), String> {
        let mut child = Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                if i18n::is_en() {
                    format!("Couldn't open: {e}")
                } else {
                    format!("No se pudo abrir: {e}")
                }
            })?;
        // Alguien tiene que esperarlo, o queda como proceso "zombi".
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::{Path, PathBuf};

    use super::unix::parse_user_dir;

    #[test]
    fn carpetas_personales_en_el_idioma_del_sistema() {
        let text = "# comentario\nXDG_DOWNLOAD_DIR=\"$HOME/Descargas\"\nXDG_MUSIC_DIR=\"/datos/m\"\nXDG_X=\"y\"\n";
        let get = |name| parse_user_dir(text, name, PathBuf::from("/home/ana"));
        assert_eq!(get("XDG_DOWNLOAD_DIR").as_deref(), Some(Path::new("/home/ana/Descargas")));
        assert_eq!(get("XDG_MUSIC_DIR").as_deref(), Some(Path::new("/datos/m")));
        assert_eq!(get("XDG_X"), None);
        assert_eq!(get("XDG_OTRA"), None);
    }

    #[test]
    fn hora_local() {
        let (year, month, day, hour, minute) = super::local_time(Some(1_700_000_000));
        // 14 de noviembre de 2023, 22:13 UTC: según la zona, el 14 o el 15.
        assert_eq!((year, month), (2023, 11));
        assert!(day == 14 || day == 15);
        assert!((0..24).contains(&hour) && (0..60).contains(&minute));
    }
}
