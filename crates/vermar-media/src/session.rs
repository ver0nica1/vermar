//! La sesión de Spotify en el control multimedia de Windows (GSMTC).
//!
//! Las funciones de Windows son asíncronas; aquí se esperan con `join()` en
//! un hilo propio, así nunca traban la interfaz.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackAutoRepeatMode;
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};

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

fn manager() -> windows::core::Result<Manager> {
    Manager::RequestAsync()?.join()
}

/// La sesión de Spotify (la de escritorio o la de la Tienda).
///
/// `VERMAR_MEDIA_APP` (solo para pruebas) elige otra app por su nombre, p.
/// ej. `brave`, para ver la tarjeta sin abrir Spotify.
pub fn spotify() -> Option<Session> {
    let wanted = std::env::var("VERMAR_MEDIA_APP")
        .map(|v| v.to_lowercase())
        .unwrap_or_else(|_| "spotify".into());
    let sessions = manager().ok()?.GetSessions().ok()?;
    (0..sessions.Size().ok()?)
        .filter_map(|i| sessions.GetAt(i).ok())
        .find(|s| {
            s.SourceAppUserModelId()
                .is_ok_and(|id| id.to_string().to_lowercase().contains(&wanted))
        })
}

/// TimeSpan / DateTime de WinRT: unidades de 100 ns.
fn ticks(duration: i64) -> Duration {
    Duration::from_nanos(duration.max(0) as u64 * 100)
}

/// Un DateTime de WinRT (100 ns desde 1601) como hora del sistema.
fn system_time(universal: i64) -> Option<SystemTime> {
    const FROM_1601: u64 = 11_644_473_600;
    let secs = (universal.max(0) as u64) / 10_000_000;
    let nanos = ((universal.max(0) as u64) % 10_000_000) * 100;
    let unix = secs.checked_sub(FROM_1601)?;
    UNIX_EPOCH.checked_add(Duration::new(unix, nanos as u32))
}

/// Lee todo de la sesión. La carátula se guarda en `art_dir` (una por canción).
pub fn read(art_dir: Option<&Path>, previous: &NowPlaying) -> NowPlaying {
    match spotify() {
        Some(session) => read_session(&session, art_dir, previous),
        None => NowPlaying::default(),
    }
}

fn read_session(session: &Session, art_dir: Option<&Path>, previous: &NowPlaying) -> NowPlaying {
    let mut now = NowPlaying {
        running: true,
        ..Default::default()
    };
    if let Ok(info) = session.GetPlaybackInfo() {
        now.playing = info.PlaybackStatus().is_ok_and(|s| s == Status::Playing);
        now.shuffle = info.IsShuffleActive().and_then(|v| v.Value()).ok();
        now.repeat = info
            .AutoRepeatMode()
            .and_then(|v| v.Value())
            .ok()
            .map(|m| match m {
                MediaPlaybackAutoRepeatMode::Track => Repeat::Track,
                MediaPlaybackAutoRepeatMode::List => Repeat::List,
                _ => Repeat::Off,
            });
        if let Ok(controls) = info.Controls() {
            now.can_next = controls.IsNextEnabled().unwrap_or(true);
            now.can_previous = controls.IsPreviousEnabled().unwrap_or(true);
        }
    }
    if let Ok(timeline) = session.GetTimelineProperties() {
        now.position = timeline.Position().map(|t| ticks(t.Duration)).unwrap_or_default();
        let start = timeline.StartTime().map(|t| t.Duration).unwrap_or(0);
        let end = timeline.EndTime().map(|t| t.Duration).unwrap_or(0);
        now.duration = ticks(end - start);
        now.sampled = timeline
            .LastUpdatedTime()
            .ok()
            .and_then(|t| system_time(t.UniversalTime));
    }
    if let Ok(props) = session.TryGetMediaPropertiesAsync().and_then(|op| op.join()) {
        now.title = props.Title().map(|s| s.to_string()).unwrap_or_default();
        now.artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
        now.album = props.AlbumTitle().map(|s| s.to_string()).unwrap_or_default();
        // Misma canción: la carátula ya está.
        if previous.title == now.title && previous.artist == now.artist && previous.art.is_some()
        {
            now.art = previous.art.clone();
        } else if let Some(dir) = art_dir {
            now.art = props
                .Thumbnail()
                .ok()
                .and_then(|thumb| save_art(&thumb, dir, &now.song()));
        }
    }
    now
}

/// Guarda la carátula (`art-<hash>.jpg`) y borra las viejas (deja 8).
fn save_art(
    thumb: &windows::Storage::Streams::IRandomAccessStreamReference,
    dir: &Path,
    song: &str,
) -> Option<PathBuf> {
    let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
    let ext = match stream.ContentType().map(|c| c.to_string()).unwrap_or_default().as_str() {
        "image/png" => "png",
        "image/bmp" => "bmp",
        _ => "jpg",
    };
    let hash = song.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    });
    let path = dir.join(format!("art-{hash:016x}.{ext}"));
    if path.is_file() {
        return Some(path);
    }
    let size = stream.Size().ok()?.min(16 * 1024 * 1024) as u32;
    if size == 0 {
        return None;
    }
    let buffer = Buffer::Create(size).ok()?;
    let filled = stream
        .ReadAsync(&buffer, size, InputStreamOptions::None)
        .ok()?
        .join()
        .ok()?;
    let len = filled.Length().ok()? as usize;
    let reader = DataReader::FromBuffer(&filled).ok()?;
    let mut bytes = vec![0u8; len];
    reader.ReadBytes(&mut bytes).ok()?;
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&path, &bytes).ok()?;
    prune(dir, 8);
    Some(path)
}

/// Deja solo las `keep` carátulas más nuevas.
fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("art-"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, path) in files.into_iter().skip(keep) {
        let _ = std::fs::remove_file(path);
    }
}

/// Le da la orden a Spotify. `Err` con un mensaje para mostrar.
pub fn send(command: Command) -> Result<(), String> {
    let session = spotify().ok_or(vermar_core::t(
        "Spotify no está abierto",
        "Spotify isn't open",
    ))?;
    let op = match command {
        Command::PlayPause => session.TryTogglePlayPauseAsync(),
        Command::Next => session.TrySkipNextAsync(),
        Command::Previous => session.TrySkipPreviousAsync(),
        Command::Shuffle(on) => session.TryChangeShuffleActiveAsync(on),
        Command::Repeat(r) => session.TryChangeAutoRepeatModeAsync(match r {
            Repeat::Off => MediaPlaybackAutoRepeatMode::None,
            Repeat::List => MediaPlaybackAutoRepeatMode::List,
            Repeat::Track => MediaPlaybackAutoRepeatMode::Track,
        }),
        // En unidades de 100 ns, como las da Windows.
        Command::SeekTo(at) => session.TryChangePlaybackPositionAsync(at.as_nanos() as i64 / 100),
    };
    let ok = op.and_then(|op| op.join()).unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err(vermar_core::t(
            "Spotify no aceptó la orden",
            "Spotify didn't accept the command",
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fechas_de_windows() {
        // 2024-01-01 00:00:00 UTC en unidades de 100 ns desde 1601.
        let t = system_time(133_485_408_000_000_000).unwrap();
        assert_eq!(t.duration_since(UNIX_EPOCH).unwrap().as_secs(), 1_704_067_200);
        assert_eq!(ticks(30_000_000), Duration::from_secs(3));
    }

    #[test]
    fn posicion_avanza_solo_si_suena() {
        let mut np = NowPlaying {
            playing: false,
            position: Duration::from_secs(10),
            duration: Duration::from_secs(100),
            sampled: Some(SystemTime::now() - Duration::from_secs(5)),
            ..Default::default()
        };
        assert_eq!(np.position_now(), Duration::from_secs(10));
        np.playing = true;
        assert!(np.position_now() >= Duration::from_secs(15));
        np.sampled = Some(SystemTime::now() - Duration::from_secs(500));
        assert_eq!(np.position_now(), Duration::from_secs(100));
    }
}

#[cfg(test)]
mod probe {
    /// `cargo test -p vermar-media -- --ignored --nocapture`: muestra lo que
    /// lee de Spotify (solo lee, no le da órdenes).
    #[test]
    #[ignore]
    fn leer_spotify() {
        // SAFETY: prueba en su propio hilo.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let dir = std::env::temp_dir().join("vermar-media-probe");
        let sessions = super::manager().unwrap().GetSessions().unwrap();
        for i in 0..sessions.Size().unwrap() {
            let session = sessions.GetAt(i).unwrap();
            println!("sesión: {}", session.SourceAppUserModelId().unwrap());
            let np = super::read_session(&session, Some(&dir), &super::NowPlaying::default());
            println!("{np:#?}");
        }
    }
}
