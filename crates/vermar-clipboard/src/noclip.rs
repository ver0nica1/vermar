//! El portapapeles en los sistemas donde Vermar todavía no lo maneja: las
//! mismas funciones que `winclip.rs`, que no encuentran nada.

/// Lo que hay en el portapapeles, si nos interesa guardarlo.
#[allow(dead_code)]
pub enum Content {
    Text(String),
    Image(Vec<u8>),
}

/// Lo que se puede pegar en una nota además del texto.
pub enum Pasted {
    Image(Vec<u8>),
    Files(Vec<String>),
}

fn unavailable() -> Result<(), String> {
    Err(vermar_core::t(
        "copiar todavía no está disponible en este sistema",
        "copying is not available on this system yet",
    )
    .into())
}

pub fn sequence_number() -> u32 {
    0
}

pub fn set_text(_text: &str) -> Result<(), String> {
    unavailable()
}

pub fn set_file(_path: &str) -> Result<(), String> {
    unavailable()
}

pub fn set_image(_dib: &[u8]) -> Result<(), String> {
    unavailable()
}

pub fn read(_max_text_bytes: usize, _max_image_bytes: usize) -> Option<Content> {
    None
}

pub fn read_for_paste(_max_image_bytes: usize) -> Option<Pasted> {
    None
}

pub fn owner_exe() -> Option<String> {
    None
}

pub fn spawn_monitor(_on_change: impl Fn() + Send + 'static) {}
