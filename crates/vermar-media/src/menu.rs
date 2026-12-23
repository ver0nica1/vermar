//! El submenú "Spotify" del ícono junto al reloj (como "Menu Bar Player" de
//! Raycast): lo que suena y sus controles, sin abrir el launcher.
//!
//! Al hacer clic en el ícono se empieza a cargar ([`SpotifyControl::menu_open`])
//! y cada parte se arma cuando se despliega ([`SpotifyControl::menu_rows`]):
//! así el menú de Vermar sale al instante.

use std::time::{Duration, Instant};

use vermar_core::{Outcome, i18n, t};

use crate::{
    Api, ApiError, Command, Entry, Inner, NowPlaying, SKIP, SpotifyControl, View, api, copy_to_clipboard,
    open_spotify, open_uri, playlist_id,
};

/// Las partes que se despliegan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Main,
    Playlists,
    Devices,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// Una opción: su número, el texto y si lleva un visto.
    Item(u32, String, bool),
    /// Texto gris, sin acción.
    Note(String),
    Separator,
    Sub(Part, &'static str),
}

impl Row {
    /// El nombre de su ícono, o vacío si no lleva.
    pub fn icon(&self) -> &'static str {
        let id = match self {
            Row::Item(id, _, _) => *id,
            Row::Sub(Part::Playlists, _) => return "playlists",
            Row::Sub(..) => return "devices",
            Row::Note(_) | Row::Separator => return "",
        };
        match id {
            PAUSE => "pause",
            PLAY => "play",
            LIKE => "heart",
            UNLIKE => "heart-off",
            NEXT => "next",
            PREVIOUS => "previous",
            RADIO => "music",
            FORWARD => "forward15",
            BACK => "back15",
            NOW => "app",
            COPY_URL => "link",
            COPY_EMBED => "code",
            OPEN_SONG | OPEN_APP => "external",
            SETTINGS => "gear",
            LIBRARY => "library",
            SEARCH => "search",
            FIRST_DEVICE.. => "devices",
            _ => "list",
        }
    }
}

/// Lo que se carga al abrir el menú (`None`: todavía no llega).
#[derive(Default)]
pub struct Data {
    /// Cada vez que se abre: lo que llegue de la anterior no cuenta.
    round: u64,
    now: NowPlaying,
    song: Option<Option<Entry>>,
    liked: Option<bool>,
    playlists: Option<Vec<Entry>>,
    devices: Option<Vec<Entry>>,
}

const PLAY: u32 = 1;
const PAUSE: u32 = 17;
const LIKE: u32 = 2;
const UNLIKE: u32 = 3;
const NEXT: u32 = 4;
const PREVIOUS: u32 = 5;
const RADIO: u32 = 6;
const FORWARD: u32 = 7;
const BACK: u32 = 8;
const NOW: u32 = 9;
const COPY_URL: u32 = 10;
const COPY_EMBED: u32 = 11;
const OPEN_SONG: u32 = 12;
/// Abre Ajustes > Spotify (lo hace la app).
pub const SETTINGS: u32 = 13;
const LIBRARY: u32 = 14;
const SEARCH: u32 = 15;
const OPEN_APP: u32 = 16;
const FIRST_PLAYLIST: u32 = 100;
const FIRST_DEVICE: u32 = 300;

fn item(id: u32, label: &str) -> Row {
    Row::Item(id, label.to_string(), false)
}

/// Lo que carga cada hilo: lee la cuenta y devuelve cómo guardarlo.
type Put = Box<dyn FnOnce(&mut Data) + Send>;

fn load_song(control: &SpotifyControl, api: &Api) -> Put {
    let song = control.song(api).ok().flatten();
    let liked = song.as_ref().filter(|e| e.kind == "track").and_then(|e| api.saved(&e.uri).ok());
    Box::new(move |d| (d.song, d.liked) = (Some(song), liked))
}

fn load_playlists(_: &SpotifyControl, api: &Api) -> Put {
    let list = api.editable_playlists().ok();
    Box::new(move |d| d.playlists = list)
}

fn load_devices(_: &SpotifyControl, api: &Api) -> Put {
    let list = api.devices().ok();
    Box::new(move |d| d.devices = list)
}

impl SpotifyControl {
    /// Se abrió el menú: se empieza a leer todo, sin esperar.
    pub fn menu_open(&self) {
        let Ok(mut data) = self.inner.menu.lock() else {
            return;
        };
        let round = data.round + 1;
        *data = Data { round, now: self.now(), ..Data::default() };
        drop(data);
        let Some(dir) = self.inner.art_dir.clone().filter(|d| Api::connected(d)) else {
            return;
        };
        for load in [load_song, load_playlists, load_devices] {
            let (control, dir) = (self.clone(), dir.clone());
            let _ = std::thread::Builder::new().name("spotify-menu".into()).spawn(move || {
                let put = load(&control, &Api::new(&dir));
                if let Ok(mut data) = control.inner.menu.lock()
                    && data.round == round
                {
                    put(&mut data);
                    control.inner.menu_cv.notify_all();
                }
            });
        }
    }

    /// Las filas de una parte del menú. Espera un momento lo que falte.
    pub fn menu_rows(&self, part: Part) -> Vec<Row> {
        let connected = self.inner.art_dir.as_deref().is_some_and(Api::connected);
        if part == Part::Main {
            // Lo que suena en este computador, recién leído.
            let now = self.now_fresh();
            if let Ok(mut data) = self.inner.menu.lock()
            {
                data.now = now;
            }
        }
        let ready = |d: &Data| match part {
            Part::Main => !d.now.running || d.song.is_some(),
            Part::Playlists => d.playlists.is_some() && d.song.is_some(),
            Part::Devices => d.devices.is_some(),
        };
        let wait = if part == Part::Main { 2000 } else { 3000 };
        let Ok(mut data) = self.inner.menu.lock() else {
            return Vec::new();
        };
        let until = Instant::now() + Duration::from_millis(wait);
        while connected && !ready(&data) {
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                break;
            };
            let Ok((again, _)) = self.inner.menu_cv.wait_timeout(data, left) else {
                return Vec::new();
            };
            data = again;
        }
        match part {
            Part::Main => main_rows(&data, connected),
            Part::Playlists => playlist_rows(&data, &self.inner),
            Part::Devices => device_rows(&data),
        }
    }

    /// Ejecuta la opción `id`. Un `SetQuery` abre el launcher en esa vista.
    pub fn menu_run(&self, id: u32) -> Result<Outcome, String> {
        let (now, song, playlist, device) = {
            let data = self
                .inner
                .menu
                .lock()
                .map_err(|_| t("Error interno", "Internal error"))?;
            let pick = |list: &Option<Vec<Entry>>, first: u32| {
                list.as_ref()?.get(id.checked_sub(first)? as usize).cloned()
            };
            let playlist = pick(&data.playlists, FIRST_PLAYLIST).filter(|_| id < FIRST_DEVICE);
            (data.now.clone(), data.song.clone().flatten(), playlist, pick(&data.devices, FIRST_DEVICE))
        };
        let view = |view: View| Ok(Outcome::SetQuery(format!("{} ", view.prefix())));
        if let Some(device) = device {
            let en = i18n::is_en();
            self.menu_do(move |api| {
                api.transfer(&device.uri)?;
                Ok(if en {
                    format!("Now playing on “{}”", device.title)
                } else {
                    format!("Ahora suena en «{}»", device.title)
                })
            });
            return Ok(Outcome::Hide);
        }
        let song = song.ok_or_else(|| {
            t(
                "No se encontró en tu cuenta lo que suena",
                "Couldn't find the currently playing track in your account",
            )
            .to_string()
        });
        if let Some(playlist) = playlist {
            let song = song?;
            let control = self.clone();
            self.menu_do(move |api| {
                Ok(match control.add_to(api, &(song.uri, song.title), &playlist, None)? {
                    Outcome::Message(text) | Outcome::Warn(text) => text,
                    _ => String::new(),
                })
            });
            return Ok(Outcome::Hide);
        }
        match id {
            PLAY | PAUSE => self.send(Command::PlayPause),
            NEXT => self.send(Command::Next),
            PREVIOUS => self.send(Command::Previous),
            FORWARD => self.send(Command::SeekTo((now.position_now() + SKIP).min(now.duration))),
            BACK => self.send(Command::SeekTo(now.position_now().saturating_sub(SKIP))),
            LIKE | UNLIKE => {
                let song = song?;
                let (control, on) = (self.clone(), id == LIKE);
                self.menu_do(move |api| {
                    api.set_saved(&song.uri, on)?;
                    control.mark_liked(on);
                    Ok(String::new())
                });
            }
            RADIO => open_uri(&format!("spotify:radio:track:{}", playlist_id(&song?.uri)))?,
            NOW => return view(View::Now),
            LIBRARY => return view(View::Library),
            SEARCH => return view(View::Search),
            COPY_URL => copy_to_clipboard(&song?.url)?,
            COPY_EMBED => {
                let code = api::embed_code(&song?.url)
                    .ok_or(t("No se pudo copiar el código", "Couldn't copy embed code"))?;
                copy_to_clipboard(&code)?;
            }
            OPEN_SONG => match song {
                Ok(song) => open_uri(&song.uri)?,
                Err(_) => open_spotify()?,
            },
            OPEN_APP => open_spotify()?,
            _ => {}
        }
        Ok(Outcome::Hide)
    }

    /// Algo de la cuenta en otro hilo; al final avisa con el texto que devuelve.
    fn menu_do(&self, run: impl FnOnce(&Api) -> Result<String, ApiError> + Send + 'static) {
        let control = self.clone();
        let Some(dir) = self.inner.art_dir.clone() else {
            return;
        };
        let _ = std::thread::Builder::new().name("spotify-menu".into()).spawn(move || {
            control.notify(&run(&Api::new(&dir)).unwrap_or_else(|e| e.message()));
        });
    }
}

fn main_rows(data: &Data, connected: bool) -> Vec<Row> {
    let np = &data.now;
    let mut rows = Vec::new();
    if !np.running || np.title.is_empty() {
        let note = if np.running {
            t("No suena nada", "Nothing playing")
        } else {
            t("Spotify no está abierto", "Spotify isn't open")
        };
        rows.extend([Row::Note(note.into()), Row::Separator]);
        if connected {
            rows.extend([
                item(LIBRARY, t("Tu biblioteca", "Your Library")),
                item(SEARCH, t("Buscar", "Search")),
                Row::Separator,
            ]);
        }
        rows.extend([
            item(OPEN_APP, t("Abrir Spotify", "Open Spotify")),
            Row::Separator,
            item(SETTINGS, t("Configurar…", "Settings…")),
        ]);
        return rows;
    }
    // Si la cuenta dice otra cosa (suena en el celular), no se mezclan.
    let song = data.song.as_ref().and_then(|s| s.as_ref()).filter(|s| s.title == np.title);
    let title = if np.artist.is_empty() { np.title.clone() } else { format!("{} · {}", np.title, np.artist) };
    rows.extend([Row::Note(shorten(&title)), Row::Separator]);
    rows.push(if np.playing {
        item(PAUSE, t("Pausar", "Pause"))
    } else {
        item(PLAY, t("Reproducir", "Play"))
    });
    if song.is_some_and(|s| s.kind == "episode") {
        rows.extend([
            item(FORWARD, t("Adelantar 15 segundos", "Skip Forward 15 Seconds")),
            item(BACK, t("Atrasar 15 segundos", "Skip Back 15 Seconds")),
        ]);
    } else {
        match (song, data.liked) {
            (Some(_), Some(true)) => rows.push(item(UNLIKE, t("Ya no me gusta", "Dislike"))),
            (Some(_), _) => rows.push(item(LIKE, t("Me gusta", "Like"))),
            _ => {}
        }
        rows.extend([
            item(NEXT, t("Siguiente", "Next")),
            item(PREVIOUS, t("Anterior", "Previous")),
        ]);
        if song.is_some() {
            rows.push(item(RADIO, t("Iniciar radio", "Start Radio")));
        }
    }
    if song.is_some() {
        rows.push(Row::Sub(
            Part::Playlists,
            t("Agregar a una playlist", "Add to Playlist"),
        ));
    }
    if connected {
        rows.push(Row::Sub(
            Part::Devices,
            t("Elegir dispositivo", "Choose Device"),
        ));
    }
    rows.extend([
        Row::Separator,
        item(NOW, t("Ahora suena", "Now Playing")),
        Row::Separator,
    ]);
    if song.is_some() {
        rows.extend([
            item(COPY_URL, t("Copiar enlace", "Copy Link")),
            item(
                COPY_EMBED,
                t("Copiar código para insertar", "Copy Embed Code"),
            ),
        ]);
    }
    rows.extend([
        item(OPEN_SONG, t("Abrir en Spotify", "Open in Spotify")),
        Row::Separator,
        item(SETTINGS, t("Configurar…", "Settings…")),
    ]);
    rows
}

/// Tus playlists, con un visto en las que ya se sabe que tienen la canción.
fn playlist_rows(data: &Data, inner: &Inner) -> Vec<Row> {
    let song = data.song.as_ref().and_then(|s| s.as_ref()).map_or("", |s| s.uri.as_str());
    let song = crate::hash(song);
    let known = inner.songs_in.lock().ok();
    let has = |e: &Entry| {
        known.as_ref().and_then(|songs| songs.get(&e.uri)).is_some_and(|(_, set)| set.contains(&song))
    };
    let list = data.playlists.iter().flatten().take((FIRST_DEVICE - FIRST_PLAYLIST) as usize);
    let rows = (FIRST_PLAYLIST..).zip(list).map(|(id, e)| Row::Item(id, shorten(&e.title), has(e))).collect();
    or_note(
        rows,
        t(
            "No tienes playlists que puedas editar",
            "You have no editable playlists",
        ),
        data.playlists.is_some(),
    )
}

fn device_rows(data: &Data) -> Vec<Row> {
    let list = data.devices.iter().flatten();
    let rows = (FIRST_DEVICE..).zip(list).map(|(id, e)| Row::Item(id, shorten(&e.title), e.flag)).collect();
    or_note(
        rows,
        t("No hay dispositivos", "No devices available"),
        data.devices.is_some(),
    )
}

fn or_note(rows: Vec<Row>, empty: &str, loaded: bool) -> Vec<Row> {
    if !rows.is_empty() {
        return rows;
    }
    vec![Row::Note(
        if loaded {
            empty
        } else {
            t("Spotify no respondió", "Spotify didn't respond")
        }
        .into(),
    )]
}

/// Los textos muy largos harían el menú enorme.
fn shorten(text: &str) -> String {
    const MAX: usize = 48;
    if text.chars().count() <= MAX {
        return text.to_string();
    }
    let start: String = text.chars().take(MAX - 1).collect();
    format!("{}…", start.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter()
            .map(|r| match r {
                Row::Item(_, text, _) | Row::Note(text) => text.as_str(),
                Row::Sub(_, text) => text,
                Row::Separator => "-",
            })
            .collect()
    }

    #[test]
    fn filas_del_menu() {
        i18n::with_lang(vermar_core::Lang::Es, || {
            let closed = main_rows(&Data::default(), true);
            assert_eq!(
                labels(&closed),
                ["Spotify no está abierto", "-", "Tu biblioteca", "Buscar", "-", "Abrir Spotify", "-", "Configurar…"]
            );
            let now = NowPlaying { running: true, playing: true, title: "Luna".into(), ..NowPlaying::default() };
            let song = Entry { kind: "track".into(), title: "Luna".into(), ..Entry::default() };
            let data = Data { now: now.clone(), song: Some(Some(song)), liked: Some(true), ..Data::default() };
            let rows = main_rows(&data, true);
            let seen = labels(&rows);
            assert!(seen.contains(&"Pausar") && seen.contains(&"Ya no me gusta") && !seen.contains(&"Me gusta"));
            assert!(rows.iter().any(|r| matches!(r, Row::Item(PAUSE, _, _)) && r.icon() == "pause"));
            // Sin cuenta, solo lo que se puede hacer con Windows.
            let rows = main_rows(&Data { now, ..Data::default() }, false);
            let plain = labels(&rows);
            assert!(plain.contains(&"Siguiente") && !plain.contains(&"Agregar a una playlist"));
        });
        i18n::with_lang(vermar_core::Lang::En, || {
            let now = NowPlaying { running: true, playing: true, title: "Luna".into(), ..NowPlaying::default() };
            let song = Entry { kind: "track".into(), title: "Luna".into(), ..Entry::default() };
            let data = Data { now, song: Some(Some(song)), liked: Some(true), ..Data::default() };
            let rows = main_rows(&data, true);
            let seen = labels(&rows);
            assert!(seen.contains(&"Pause") && seen.contains(&"Dislike") && seen.contains(&"Add to Playlist"));
            assert!(rows.iter().any(|r| matches!(r, Row::Item(PAUSE, _, _)) && r.icon() == "pause"));
        });
    }

    #[test]
    fn textos_largos() {
        assert_eq!(shorten("Luna"), "Luna");
        assert_eq!(shorten(&"a".repeat(80)).chars().count(), 48);
    }
}
