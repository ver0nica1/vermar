//! En los sistemas donde Vermar todavía no tiene la lupa de colores.

use crate::Format;

pub fn toast(_format: Format, _show_name: bool, _rgb: u32) {}

pub fn pick(_format: Format, _show_name: bool, _on_pick: impl FnOnce(u32) + 'static) -> Option<u32> {
    None
}
