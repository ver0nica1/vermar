//! Lo mismo que el aviso de `hud.rs`, para Linux: un aviso del sistema.

use std::time::Duration;

pub(super) fn show(text: String, _duration: Duration) {
    crate::tray::notify(&text, "");
}
