//! Abrir la app de Zoom (o sus páginas) en Windows.

use vermar_core::t;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

/// ¿Hay un programa que abra los enlaces `zoommtg://`?
pub fn app_installed() -> bool {
    let mut key = HKEY::default();
    // SAFETY: solo se abre para saber si existe, y se cierra enseguida.
    unsafe {
        let found = RegOpenKeyExW(
            HKEY_CLASSES_ROOT,
            w!(r"zoommtg\shell\open\command"),
            None,
            KEY_READ,
            &mut key,
        ) == ERROR_SUCCESS;
        if found {
            let _ = RegCloseKey(key);
        }
        found
    }
}

pub fn open(url: &str) -> Result<(), String> {
    // SAFETY: ShellExecuteW copia los textos que recibe.
    let result = unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL)
    };
    // Por compatibilidad histórica, un valor <= 32 significa error.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(t("no se pudo abrir Zoom", "couldn't open Zoom").to_string())
    }
}
