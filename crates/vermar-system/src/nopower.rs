//! En los sistemas donde Vermar todavía no maneja el equipo.

pub fn run(_id: u32) -> Result<(), String> {
    Err(vermar_core::t(
        "todavía no está disponible en este sistema",
        "not available on this system yet",
    )
    .into())
}
