//! Acción genérica: abrir algo con su programa. (Copiar al portapapeles vive en
//! la crate `vermar-clipboard`.)

/// Abre una ruta, URL o destino `shell:` como si le dieras doble clic.
#[cfg(windows)]
pub fn open(target: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    // SAFETY: ShellExecuteW copia los textos que recibe.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // Por compatibilidad histórica, un valor <= 32 significa error.
    if result.0 as isize > 32 {
        Ok(())
    } else if vermar_core::i18n::is_en() {
        Err(format!("couldn't open {target}"))
    } else {
        Err(format!("no se pudo abrir {target}"))
    }
}

/// Abre una ruta o una URL con su programa.
#[cfg(not(windows))]
pub fn open(target: &str) -> Result<(), String> {
    vermar_apps::launch(target).unwrap_or_else(|| vermar_core::os::open(target))
}
