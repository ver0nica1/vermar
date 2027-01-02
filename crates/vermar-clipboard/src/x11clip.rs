//! Lo mismo que `winclip.rs`, para Linux: por X11 (en Wayland, el escritorio
//! le pasa lo copiado a los dos lados).

use std::path::PathBuf;
use std::sync::Mutex;

use arboard::{Clipboard, GetExtLinux, ImageData, LinuxClipboardKind};

/// Lo que hay en el portapapeles, si nos interesa guardarlo.
#[allow(dead_code)]
pub enum Content {
    Text(String),
    Image(Vec<u8>),
}

/// Lo que se puede pegar en una nota además del texto.
pub enum Pasted {
    /// Una imagen DIB, como en Windows.
    Image(Vec<u8>),
    Files(Vec<String>),
}

/// En Linux, el programa que copió es el que entrega el texto al pegar: esto
/// tiene que seguir vivo mientras viva Vermar.
static CLIPBOARD: Mutex<Option<Clipboard>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Clipboard) -> Result<T, arboard::Error>) -> Result<T, String> {
    let mut shared = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
    if shared.is_none() {
        *shared = Some(Clipboard::new().map_err(|e| e.to_string())?);
    }
    let clipboard = shared.as_mut().ok_or("sin portapapeles")?;
    f(clipboard).map_err(|e| e.to_string())
}

pub fn set_text(text: &str) -> Result<(), String> {
    with(|c| c.set_text(text))
}

pub fn set_file(path: &str) -> Result<(), String> {
    with(|c| c.set().file_list(&[PathBuf::from(path)]))
}

/// Solo la usa el historial, que en Linux todavía no está.
pub fn set_image(_dib: &[u8]) -> Result<(), String> {
    Err(vermar_core::t(
        "copiar imágenes todavía no está disponible",
        "copying images is not available yet",
    )
    .into())
}

pub fn read(max_text_bytes: usize, _max_image_bytes: usize) -> Option<Content> {
    with(|c| c.get_text())
        .ok()
        .filter(|t| t.len() <= max_text_bytes)
        .map(Content::Text)
}

/// El texto seleccionado en la ventana de antes: en Linux, seleccionar ya es
/// una forma de copiar, así que no hace falta mandar Ctrl+C.
pub fn read_selection(max_text_bytes: usize) -> Option<String> {
    with(|c| c.get().clipboard(LinuxClipboardKind::Primary).text())
        .ok()
        .filter(|t| t.len() <= max_text_bytes)
}

pub fn read_for_paste(max_image_bytes: usize) -> Option<Pasted> {
    // Al copiar archivos también se copian sus rutas como texto.
    if let Ok(files) = with(|c| c.get().file_list())
        && !files.is_empty()
    {
        let files = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
        return Some(Pasted::Files(files));
    }
    if with(|c| c.get_text()).is_ok_and(|t| !t.is_empty()) {
        return None;
    }
    let image = with(|c| c.get_image()).ok()?;
    (image.bytes.len() <= max_image_bytes).then(|| Pasted::Image(to_dib(&image)))
}

/// De RGBA al formato que usan las notas: cabecera BITMAPINFOHEADER y BGRA de
/// arriba abajo (con la altura en negativo).
fn to_dib(image: &ImageData) -> Vec<u8> {
    let mut dib = Vec::with_capacity(40 + image.bytes.len());
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(image.width as i32).to_le_bytes());
    dib.extend_from_slice(&(-(image.height as i32)).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&[0; 24]);
    for px in image.bytes.as_chunks::<4>().0 {
        dib.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    dib
}

pub fn owner_exe() -> Option<String> {
    None
}

/// El historial todavía no está en Linux: nadie necesita los cambios.
pub fn spawn_monitor(_on_change: impl Fn() + Send + 'static) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_imagen_queda_como_la_esperan_las_notas() {
        let bytes = vec![1, 2, 3, 255, 4, 5, 6, 255];
        let dib = to_dib(&ImageData { width: 2, height: 1, bytes: bytes.into() });
        assert_eq!(dib.len(), 48);
        assert_eq!(i32::from_le_bytes(dib[8..12].try_into().unwrap()), -1);
        assert_eq!(u16::from_le_bytes(dib[14..16].try_into().unwrap()), 32);
        assert_eq!(dib[40..], [3, 2, 1, 255, 6, 5, 4, 255]);
    }
}
