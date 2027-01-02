//! Lo mismo que `watch.rs`, para Linux: avisa cuando cambia `config.toml`.
//!
//! Usa `inotify`: el hilo duerme hasta que el sistema avisa que algo cambió
//! en la carpeta, sin gastar CPU mientras espera.

use std::ffi::CString;
use std::fs::File;
use std::io::Read;
use std::os::fd::FromRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Duration;

/// Llama a `on_change` (en el hilo de la interfaz) cada vez que algo cambia
/// en `dir`. Quien recibe el aviso descarta los cambios de otros archivos.
pub fn spawn(dir: PathBuf, on_change: fn()) {
    let _ = std::thread::Builder::new()
        .name("config-watch".into())
        .spawn(move || {
            let Some(mut events) = watch(&dir) else {
                return;
            };
            let mut buffer = [0u8; 4096];
            while events.read(&mut buffer).is_ok_and(|n| n > 0) {
                // Los editores suelen escribir en varios pasos: esperamos un
                // momento a que terminen antes de leer.
                std::thread::sleep(Duration::from_millis(150));
                let _ = slint::invoke_from_event_loop(on_change);
            }
        });
}

/// Los avisos de la carpeta, que se leen como un archivo.
fn watch(dir: &std::path::Path) -> Option<File> {
    let path = CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mask = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE;
    // SAFETY: `path` termina en 0 y vive durante la llamada; el descriptor es
    // nuestro y `File` lo cierra.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let file = File::from_raw_fd(fd);
        (libc::inotify_add_watch(fd, path.as_ptr(), mask) >= 0).then_some(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avisa_cuando_cambia_un_archivo() {
        let dir = std::env::temp_dir().join(format!("vermar-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut events = watch(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "a").unwrap();
        assert!(events.read(&mut [0u8; 4096]).unwrap() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
