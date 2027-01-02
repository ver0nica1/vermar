//! DPAPI, la protección de datos de Windows.

use vermar_core::i18n;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::w;

/// Copia el resultado de DPAPI y libera su memoria.
///
/// SAFETY: `blob` debe venir de CryptProtectData/CryptUnprotectData.
unsafe fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: Windows reservó `cbData` bytes en `pbData`.
    let bytes = unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec() };
    // SAFETY: la memoria la reservó Windows con LocalAlloc.
    unsafe {
        LocalFree(Some(HLOCAL(blob.pbData as *mut _)));
    }
    bytes
}

pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: entrada válida durante la llamada; la salida se libera en `take`.
    unsafe {
        CryptProtectData(
            &input,
            w!("Vermar"),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|e| {
            if i18n::is_en() {
                format!("could not encrypt secret: {e}")
            } else {
                format!("no se pudo cifrar la clave: {e}")
            }
        })?;
        Ok(take(output))
    }
}

pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: entrada válida durante la llamada; la salida se libera en `take`.
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .ok()?;
        Some(take(output))
    }
}
