//! Dónde están de verdad las carpetas personales.
//!
//! No siempre es `C:\Users\tú\Documents`: con OneDrive, Windows suele moverlas
//! a `OneDrive\Documentos`, `OneDrive\Escritorio`, etc. Se lo preguntamos a
//! Windows en vez de adivinar.

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

/// Escritorio, Documentos, Descargas, Imágenes, Música y Videos (las que existan).
pub fn personal() -> Vec<PathBuf> {
    [
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Music,
        &FOLDERID_Videos,
    ]
    .into_iter()
    .filter_map(path)
    .filter(|p| p.is_dir())
    .collect()
}

fn path(id: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows devuelve un texto que hay que liberar con CoTaskMemFree.
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as *const _));
        path
    }
}
