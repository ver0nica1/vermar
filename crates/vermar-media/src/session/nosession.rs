//! En los sistemas donde Vermar todavía no sabe hablar con Spotify: como si
//! estuviera cerrado.

use std::path::Path;

use super::{Command, NowPlaying};

pub fn read(_art_dir: Option<&Path>, _previous: &NowPlaying) -> NowPlaying {
    NowPlaying::default()
}

pub fn send(_command: Command) -> Result<(), String> {
    Err(vermar_core::t("Spotify no está abierto", "Spotify isn't open").into())
}
