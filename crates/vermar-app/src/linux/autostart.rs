//! Lo mismo que `autostart.rs`, para Linux: todavía no se puede prender.

fn unavailable() -> Result<(), String> {
    Err(vermar_core::t(
        "Iniciar con el sistema todavía no está disponible",
        "Launch at login is not available yet",
    )
    .into())
}

pub fn seed_cache(_wanted: Option<bool>) {}

pub fn cached_enabled() -> bool {
    false
}

pub fn is_enabled() -> bool {
    false
}

pub fn enable() -> Result<(), String> {
    unavailable()
}

pub fn disable() -> Result<(), String> {
    Ok(())
}

pub fn sync(_wanted: Option<bool>) {}
