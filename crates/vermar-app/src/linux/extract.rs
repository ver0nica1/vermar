//! Lo mismo que `icons/extract.rs`, para Linux: todavía no se leen los íconos
//! de las apps (la lista muestra el genérico).

use super::pixels::Rgba;

pub fn shell_icon(_source: &str, _target_px: u32) -> Option<Rgba> {
    None
}
