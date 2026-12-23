//! Secretos (claves de servicios, sesiones de cuentas) guardados cifrados.
//!
//! Se cifran con DPAPI, la protección de datos de Windows: solo tu usuario de
//! Windows, en este equipo, puede descifrarlos. Copiado a otro equipo o a otro
//! usuario, el archivo no sirve.

use std::path::Path;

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

/// Escribe `text` cifrado en `path` (con un archivo temporal: nunca queda a medias).
pub fn write(path: &Path, text: &str) -> Result<(), String> {
    let encrypted = protect(text.as_bytes())?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    let save_err = |e| {
        if i18n::is_en() {
            format!("could not save: {e}")
        } else {
            format!("no se pudo guardar: {e}")
        }
    };
    std::fs::write(&tmp, encrypted).map_err(save_err)?;
    std::fs::rename(&tmp, path).map_err(save_err)
}

/// Lee y descifra `path`. `None` si no existe o no se puede descifrar.
pub fn read(path: &Path) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    String::from_utf8(unprotect(&data)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cifra_y_descifra() {
        let secret = b"clave-de-prueba:fx";
        let encrypted = protect(secret).unwrap();
        assert_ne!(&encrypted[..], &secret[..]);
        assert_eq!(unprotect(&encrypted).unwrap(), secret);
        assert!(unprotect(b"basura").is_none());
    }

    #[test]
    fn errores_de_guardado_en_ambos_idiomas() {
        let dir = std::env::temp_dir().join(format!("vermar-secret-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let blocker = dir.join("archivo");
        std::fs::write(&blocker, b"x").unwrap();
        let bad = blocker.join("secreto");

        i18n::with_lang(vermar_core::Lang::Es, || {
            let err = write(&bad, "hola").unwrap_err();
            assert!(err.starts_with("no se pudo guardar: "), "{err}");
        });
        i18n::with_lang(vermar_core::Lang::En, || {
            let err = write(&bad, "hello").unwrap_err();
            assert!(err.starts_with("could not save: "), "{err}");
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}
