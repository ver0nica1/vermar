//! En los sistemas donde Vermar todavía no maneja el volumen.

fn unavailable<T>() -> Result<T, String> {
    Err(vermar_core::t(
        "El volumen todavía no está disponible en este sistema",
        "Volume is not available on this system yet",
    )
    .into())
}

pub fn get() -> Result<(u32, bool), String> {
    unavailable()
}

pub fn set(_level: u32) -> Result<u32, String> {
    unavailable()
}

pub fn set_mute(_mute: bool) -> Result<(), String> {
    unavailable()
}
