//! En los sistemas donde todavía no hay dónde guardar secretos. Nunca se
//! guardan sin cifrar: es mejor decir que no se puede.

use vermar_core::t;

pub fn protect(_data: &[u8]) -> Result<Vec<u8>, String> {
    Err(t(
        "guardar claves todavía no está disponible en este sistema",
        "saving keys is not available on this system yet",
    )
    .into())
}

pub fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
    None
}
