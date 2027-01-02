//! Abrir las páginas de Zoom donde todavía no se usa su app.

pub fn app_installed() -> bool {
    false
}

pub fn open(url: &str) -> Result<(), String> {
    vermar_core::os::open(url)
}
