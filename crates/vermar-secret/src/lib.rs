//! Secretos (claves de servicios, sesiones de cuentas) guardados cifrados.
//!
//! Se cifran con DPAPI, la protección de datos de Windows: solo tu usuario de
//! Windows, en este equipo, puede descifrarlos. Copiado a otro equipo o a otro
//! usuario, el archivo no sirve.

#[cfg_attr(windows, path = "dpapi.rs")]
#[cfg_attr(not(windows), path = "unavailable.rs")]
mod cipher;

use std::path::Path;

pub use cipher::{protect, unprotect};
use vermar_core::i18n;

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

#[cfg(all(test, windows))]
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
