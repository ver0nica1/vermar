//! La sesión de Spotify en el control multimedia de Windows (GSMTC).
//!
//! Las funciones de Windows son asíncronas; aquí se esperan con `join()` en
//! un hilo propio, así nunca traban la interfaz.

#[cfg_attr(not(windows), path = "session/nosession.rs")]
mod gsmtc;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

pub use gsmtc::{read, send};

/// Cómo repite Spotify.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    List,
    Track,
}

impl Repeat {
    /// El que sigue al tocar "Repetir" (como el botón de Spotify).
    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::List,
            Repeat::List => Repeat::Track,
            Repeat::Track => Repeat::Off,
        }
    }

    pub fn label(self) -> &'static str {
        use vermar_core::t;
        match self {
            Repeat::Off => t("no", "off"),
            Repeat::List => t("la lista", "playlist"),
            Repeat::Track => t("la canción", "track"),
        }
    }
}

/// Lo que suena ahora.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    /// ¿Hay una sesión de Spotify? (Spotify abierto.)
    pub running: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Posición cuando se leyó, y cuándo fue (para seguir contando).
    pub position: Duration,
    pub duration: Duration,
    pub sampled: Option<SystemTime>,
    /// `None` si Spotify no lo informa.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub can_next: bool,
    pub can_previous: bool,
    /// La carátula guardada en disco.
    pub art: Option<PathBuf>,
    /// Playlist activa y su foto (solo si se reproduce desde una playlist y la fuente lo informa).
    pub playlist: Option<String>,
    pub playlist_art: Option<PathBuf>,
}

impl NowPlaying {
    /// La posición ahora mismo (si está sonando, sigue avanzando).
    pub fn position_now(&self) -> Duration {
        let mut pos = self.position;
        if self.playing
            && let Some(at) = self.sampled
        {
            pos += SystemTime::now().duration_since(at).unwrap_or_default();
        }
        if self.duration > Duration::ZERO {
            pos = pos.min(self.duration);
        }
        pos
    }

    /// "Artista – Canción".
    pub fn song(&self) -> String {
        match (self.artist.is_empty(), self.title.is_empty()) {
            (false, false) => format!("{} – {}", self.artist, self.title),
            (true, false) => self.title.clone(),
            _ => String::new(),
        }
    }
}

/// Una orden para Spotify.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    Shuffle(bool),
    Repeat(Repeat),
    /// Ir a una posición de la canción (adelantar, atrasar, volver a empezar).
    SeekTo(Duration),
}
