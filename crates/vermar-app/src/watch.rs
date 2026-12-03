//! Vigila `config.toml`: cuando cambia (desde la ventana de ajustes o
//! editado a mano), avisa al hilo de la interfaz para aplicar los cambios.
//!
//! Usa `FindFirstChangeNotificationW`: el hilo duerme hasta que Windows
//! avisa que algo cambió en la carpeta, sin gastar CPU mientras espera.

use std::path::PathBuf;
use std::time::Duration;

use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::core::HSTRING;

/// Llama a `on_change` (en el hilo de la interfaz) cada vez que algo cambia
/// en `dir`. Quien recibe el aviso compara el contenido y descarta los
/// cambios de otros archivos de la carpeta (p. ej. usage.toml).
pub fn spawn(dir: PathBuf, on_change: fn()) {
    let _ = std::thread::Builder::new()
        .name("config-watch".into())
        .spawn(move || {
            // SAFETY: el handle de notificación se usa solo en este hilo, que
            // vive hasta que termina el proceso.
            unsafe {
                let Ok(handle) = FindFirstChangeNotificationW(
                    &HSTRING::from(dir.as_os_str()),
                    false,
                    FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
                ) else {
                    return;
                };
                loop {
                    if WaitForSingleObject(handle, INFINITE) != WAIT_OBJECT_0 {
                        return;
                    }
                    // Los editores suelen escribir en varios pasos: esperamos
                    // un momento a que terminen antes de leer.
                    std::thread::sleep(Duration::from_millis(150));
                    let _ = slint::invoke_from_event_loop(on_change);
                    if FindNextChangeNotification(handle).is_err() {
                        return;
                    }
                }
            }
        });
}
