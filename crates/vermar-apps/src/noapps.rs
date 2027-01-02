//! En los sistemas donde Vermar todavía no sabe leer las apps instaladas.

use crate::App;

pub fn lower_priority() {}

pub fn run_as_admin(_target: &str) -> bool {
    false
}

pub fn enumerate_apps() -> Result<Vec<App>, String> {
    Ok(Vec::new())
}
