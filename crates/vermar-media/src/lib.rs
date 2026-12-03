//! Spotify en el launcher (como "Spotify Player" de Raycast), sin clave.
//!
//! `sp ` (o `spotify `) muestra una tarjeta con lo que suena (carátula,
//! canción, artista y progreso) y debajo los controles: siguiente, anterior,
//! aleatorio, repetir, copiar la canción y abrir Spotify. Enter sobre la
//! tarjeta pausa o sigue. `sp texto` busca ese texto en la app de Spotify.
//!
//! Todo pasa por el control multimedia de Windows dirigido solo a la sesión
//! de Spotify (no toca un video del navegador). Las órdenes y la lectura van
//! en un hilo propio: el launcher nunca espera a Spotify.
//!
//! Sin cuenta también: adelantar y atrasar 15 s, volver a empezar, y el
//! volumen de Spotify en el mezclador de Windows (`sp vol 40`).
//!
//! Con la cuenta conectada (Ajustes > Spotify, la API web): buscar dentro
//! del launcher (`sp texto`), tu biblioteca (`sp biblioteca`), la cola
//! (`sp cola`), elegir el dispositivo (`sp dispositivos`), me gusta, y
//! agregar o quitar la canción de una playlist (`sp agregar`, `sp quitar`).
//! Reproducir algo de una lista, la cola y los dispositivos son solo para
//! Premium (así lo pide Spotify). La letra (`sp letra`) viene de LRCLIB.

pub mod api;
mod session;
mod volume;
pub mod web;

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use vermar_core::{Action, Icon, Outcome, Provider, Query, ResultItem, score, strip_prefix};

pub use api::{Api, ApiError, Entry};
pub use session::{Command, NowPlaying, Repeat};
pub use web::{AuthStatus, DASHBOARD_URL, REDIRECT_URI, is_client_id};

pub const PREFIX: &str = "sp";
const LONG_PREFIX: &str = "spotify";
/// La vista "Buscar en Spotify" (como la de Raycast). En la barra solo se ve
/// lo que escribes: el launcher agrega este prefijo por dentro.
pub const SEARCH_PREFIX: &str = "spsearch";
/// La vista "Tu biblioteca", igual.
pub const LIBRARY_PREFIX: &str = "splibrary";

/// Filtro: (nombre, ícono del selector, tipo de Spotify).
type Filter = (&'static str, &'static str, Option<&'static str>);

/// Los filtros de la búsqueda, en el orden de Raycast.
const SEARCH_FILTERS: [Filter; 7] = [
    ("Todo", "all", None),
    ("Artistas", "media", Some("artist")),
    ("Canciones", "media", Some("track")),
    ("Álbumes", "media", Some("album")),
    ("Playlists", "media", Some("playlist")),
    ("Podcasts", "media", Some("show")),
    ("Episodios", "media", Some("episode")),
];
/// Los de tu biblioteca, en el orden de Raycast.
const LIBRARY_FILTERS: [Filter; 7] = [
    ("Todo", "all", None),
    ("Playlists", "media", Some("playlist")),
    ("Álbumes", "media", Some("album")),
    ("Artistas", "media", Some("artist")),
    ("Canciones", "media", Some("track")),
    ("Podcasts", "media", Some("show")),
    ("Episodios", "media", Some("episode")),
];
static SEARCH_FILTER: AtomicUsize = AtomicUsize::new(0);
static LIBRARY_FILTER: AtomicUsize = AtomicUsize::new(0);

/// Una vista propia de Spotify, con flecha para volver y selector arriba.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Search,
    Library,
}

impl View {
    /// El prefijo que el launcher agrega por dentro.
    pub fn prefix(self) -> &'static str {
        match self {
            View::Search => SEARCH_PREFIX,
            View::Library => LIBRARY_PREFIX,
        }
    }

    fn table(self) -> &'static [Filter] {
        match self {
            View::Search => &SEARCH_FILTERS,
            View::Library => &LIBRARY_FILTERS,
        }
    }

    fn slot(self) -> &'static AtomicUsize {
        match self {
            View::Search => &SEARCH_FILTER,
            View::Library => &LIBRARY_FILTER,
        }
    }

    /// Los filtros del selector: (nombre, ícono).
    pub fn filters(self) -> Vec<(&'static str, &'static str)> {
        self.table().iter().map(|(name, icon, _)| (*name, *icon)).collect()
    }

    /// El filtro elegido (índice en [`filters`](Self::filters)).
    pub fn filter(self) -> usize {
        self.slot().load(Ordering::Relaxed).min(self.table().len() - 1)
    }

    pub fn set_filter(self, index: usize) {
        self.slot()
            .store(index.min(self.table().len() - 1), Ordering::Relaxed);
    }

    /// El tipo de Spotify del filtro elegido (`None`: todo).
    fn kind(self) -> Option<&'static str> {
        self.table()[self.filter()].2
    }

    /// Texto de ayuda en la barra vacía.
    pub fn placeholder(self) -> &'static str {
        match self {
            View::Search => "Buscar canciones, artistas, álbumes…",
            View::Library => "Buscar en tu biblioteca…",
        }
    }

    /// Nombre de la vista (abajo a la izquierda).
    pub fn title(self) -> &'static str {
        match self {
            View::Search => "Buscar en Spotify",
            View::Library => "Tu biblioteca",
        }
    }
}

/// ¿Es una vista de Spotify? Devuelve cuál y lo que se busca.
pub fn view_of(raw: &str) -> Option<(View, &str)> {
    strip_prefix(raw, SEARCH_PREFIX)
        .map(|t| (View::Search, t))
        .or_else(|| strip_prefix(raw, LIBRARY_PREFIX).map(|t| (View::Library, t)))
}

/// La sección de cada tipo en la búsqueda, como en Raycast.
fn section_of(kind: &str) -> &'static str {
    match kind {
        "artist" => "Artistas",
        "track" => "Canciones",
        "album" => "Álbumes",
        "playlist" | "liked" => "Playlists",
        "show" => "Podcasts",
        "episode" => "Episodios",
        _ => "Resultados",
    }
}

/// La sección de cada tipo en tu biblioteca.
fn library_section_of(kind: &str) -> &'static str {
    match kind {
        "track" => "Tus me gusta",
        "episode" => "Episodios guardados",
        other => section_of(other),
    }
}

/// El tipo con el que se filtra ("Tus me gusta" cuenta como playlist).
fn filter_kind(kind: &str) -> &str {
    if kind == "liked" { "playlist" } else { kind }
}
/// Clave de la tarjeta "Ahora suena" (el launcher la dibuja grande).
pub const CARD_KEY: &str = "spotify:now";

const PLAY_PAUSE: u32 = 0;
const NEXT: u32 = 1;
const PREVIOUS: u32 = 2;
const SHUFFLE: u32 = 3;
const REPEAT: u32 = 4;
const OPEN_APP: u32 = 5;
const OPEN_MODE: u32 = 6;
const CONNECT_SETTINGS: u32 = 7;
const RESTART: u32 = 8;
const FORWARD: u32 = 9;
const BACK: u32 = 10;
const VOLUME_UP: u32 = 11;
const VOLUME_DOWN: u32 = 12;
const COPY_URL: u32 = 13;
const COPY_SONG: u32 = 14;
const LIKE: u32 = 15;
const UNLIKE: u32 = 16;
const RADIO: u32 = 17;
/// Abre un modo (`sp biblioteca`…); la clave del comando dice cuál.
const OPEN_SUB: u32 = 18;
/// Volumen exacto: `VOLUME_SET + porcentaje` (0 a 100).
const VOLUME_SET: u32 = 100;
/// Filas de las listas: el número de fila va en la clave.
const PLAY_ENTRY: u32 = 300;
/// Radio, cola y "me gusta" de una canción de la lista.
const RADIO_ENTRY: u32 = 304;
const QUEUE_ENTRY: u32 = 305;
const LIKE_ENTRY: u32 = 306;
/// Abrir las vistas (desde "Ahora suena").
const OPEN_LIBRARY: u32 = 310;
const OPEN_SEARCH: u32 = 311;
const OPEN_ADD: u32 = 312;
const OPEN_DEVICES: u32 = 313;
const REFRESH: u32 = 314;
const TRANSFER: u32 = 301;
const ADD_TO: u32 = 302;
const REMOVE_FROM: u32 = 303;

/// Cuánto adelantan o atrasan los comandos de 15 segundos.
const SKIP: Duration = Duration::from_secs(15);
/// Separador de los datos de la canción en el pedido de la letra.
const SEP: char = '\u{1f}';

/// Lo que muestra un modo con lista (`sp biblioteca`, `sp letra`…).
#[derive(Clone)]
enum ListState {
    Loading,
    Entries(Vec<Entry>),
    Lines(Vec<String>),
    Failed(String),
}

enum Job {
    Refresh,
    ForceRefresh,
    Send(Command),
}

struct Inner {
    art_dir: Option<PathBuf>,
    state: Mutex<NowPlaying>,
    /// Se leyó Spotify al menos una vez.
    loaded: Mutex<bool>,
    loaded_cv: Condvar,
    changed: AtomicBool,
    tx: Mutex<Sender<Job>>,
    /// Pedidos de listas (búsquedas, biblioteca, letra…). Van a su propio
    /// hilo: así una búsqueda no espera a que se lea lo que suena en Windows.
    lists_tx: Mutex<Sender<String>>,
    /// Listas cargadas, por pedido ("library", "search:hola"...).
    lists: Mutex<HashMap<String, ListState>>,
    /// El pedido que se está viendo ahora (los viejos se saltan).
    wanted: Mutex<String>,
}

/// Acceso a lo que suena desde el launcher (para dibujar la tarjeta).
#[derive(Clone)]
pub struct SpotifyControl {
    inner: Arc<Inner>,
}

impl SpotifyControl {
    fn start(art_dir: Option<PathBuf>) -> Self {
        let (tx, rx) = channel();
        let (lists_tx, lists_rx) = channel();
        let inner = Arc::new(Inner {
            art_dir: art_dir.clone(),
            state: Mutex::new(NowPlaying::default()),
            loaded: Mutex::new(false),
            loaded_cv: Condvar::new(),
            changed: AtomicBool::new(false),
            tx: Mutex::new(tx),
            lists_tx: Mutex::new(lists_tx),
            lists: Mutex::new(HashMap::new()),
            wanted: Mutex::new(String::new()),
        });
        let worker = inner.clone();
        let lists_dir = art_dir.clone();
        std::thread::Builder::new()
            .name("spotify".into())
            .spawn(move || work(rx, worker, art_dir))
            .ok();
        let lists_worker = inner.clone();
        std::thread::Builder::new()
            .name("spotify-lists".into())
            .spawn(move || {
                while let Ok(req) = lists_rx.recv() {
                    load(&req, &lists_worker, lists_dir.as_deref());
                }
            })
            .ok();
        Self { inner }
    }

    /// Lo último que se leyó.
    pub fn now(&self) -> NowPlaying {
        self.inner.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Pide volver a leer Spotify (en segundo plano).
    pub fn refresh(&self) {
        self.post(Job::Refresh);
    }

    /// Fuerza relectura inmediata (incluyendo la playlist vía Web API).
    pub fn force_refresh(&self) {
        self.post(Job::ForceRefresh);
    }

    /// ¿Cambió algo desde la última vez que se preguntó?
    pub fn take_changed(&self) -> bool {
        self.inner.changed.swap(false, Ordering::AcqRel)
    }

    pub fn send(&self, command: Command) {
        self.post(Job::Send(command));
    }

    /// Estado actual de la conexión opcional con Spotify Web API.
    pub fn auth_status(&self) -> AuthStatus {
        web::status(self.inner.art_dir.as_deref())
    }

    /// Inicia OAuth 2.0 PKCE y devuelve la URL de autorización para el navegador.
    pub fn begin_connect(
        &self,
        client_id: &str,
        on_done: impl FnOnce(Result<String, String>) + Send + 'static,
    ) -> Result<String, String> {
        let Some(dir) = self.inner.art_dir.clone() else {
            return Err("No se encontró la carpeta local de caché".into());
        };
        let control = self.clone();
        web::begin_connect(dir, client_id, move |res| {
            if res.is_ok() {
                control.clear_lists();
                control.force_refresh();
            }
            on_done(res);
        })
    }

    /// Desconecta la cuenta de Spotify y limpia la playlist activa.
    pub fn disconnect(&self) {
        web::disconnect(self.inner.art_dir.as_deref());
        self.clear_lists();
        self.force_refresh();
    }

    /// La lista del pedido `req`: si no está, la pide (y queda "Cargando").
    fn list(&self, req: &str) -> ListState {
        if let Ok(mut wanted) = self.inner.wanted.lock() {
            *wanted = req.to_string();
        }
        let Ok(mut lists) = self.inner.lists.lock() else {
            return ListState::Failed("Error interno".into());
        };
        if let Some(state) = lists.get(req) {
            return state.clone();
        }
        lists.insert(req.to_string(), ListState::Loading);
        drop(lists);
        if let Ok(tx) = self.inner.lists_tx.lock() {
            let _ = tx.send(req.to_string());
        }
        ListState::Loading
    }

    /// Deja abierta la conexión con Spotify (y el token al día) antes de que
    /// escribas, en un hilo aparte: la primera búsqueda ya no paga ese
    /// tiempo. Como mucho cada 10 s (la conexión abierta dura unos 15 s sin uso).
    fn warm_up(&self) {
        static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
        let Some(dir) = self.inner.art_dir.clone().filter(|d| Api::connected(d)) else {
            return;
        };
        let Ok(mut last) = LAST.lock() else {
            return;
        };
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
            return;
        }
        *last = Some(std::time::Instant::now());
        let _ = std::thread::Builder::new()
            .name("spotify-warm".into())
            .spawn(move || {
                let _ = Api::new(&dir).warm_up();
            });
    }

    /// Olvida las listas cargadas (al abrir el launcher se vuelven a pedir).
    fn clear_lists(&self) {
        if let Ok(mut lists) = self.inner.lists.lock() {
            lists.clear();
        }
    }

    fn post(&self, job: Job) {
        if let Ok(tx) = self.inner.tx.lock() {
            let _ = tx.send(job);
        }
    }

    /// La primera vez, espera un momento la lectura para no mostrar la
    /// tarjeta vacía.
    fn wait_loaded(&self, timeout: Duration) {
        let Ok(loaded) = self.inner.loaded.lock() else {
            return;
        };
        let _ = self
            .inner
            .loaded_cv
            .wait_timeout_while(loaded, timeout, |l| !*l);
    }
}

fn work(rx: Receiver<Job>, inner: Arc<Inner>, art_dir: Option<PathBuf>) {
    // WinRT necesita COM iniciado en el hilo.
    // SAFETY: se inicia una vez en este hilo, que vive lo que dura la app.
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
    }
    let mut web_client = web::WebClient::default();
    while let Ok(first) = rx.recv() {
        // Junta lo que se acumuló: varias lecturas pendientes cuentan como una.
        let mut jobs = vec![first];
        jobs.extend(rx.try_iter());
        let mut sent = false;
        let mut force_web = false;
        for job in &jobs {
            match job {
                Job::Send(command) => {
                    let ok = session::send(*command).is_ok();
                    // Si Windows no pudo moverse en la canción, se intenta con
                    // la cuenta (solo Premium).
                    if !ok
                        && let Command::SeekTo(at) = command
                        && let Some(dir) = art_dir.as_deref()
                        && Api::connected(dir)
                    {
                        let _ = Api::new(dir).seek(at.as_millis() as u64);
                    }
                    sent = true;
                }
                Job::ForceRefresh => force_web = true,
                Job::Refresh => {}
            }
        }
        if sent {
            // Spotify tarda un instante en informar el cambio.
            std::thread::sleep(Duration::from_millis(250));
        }
        if force_web {
            web_client.reset();
        }
        let previous = inner.state.lock().map(|s| s.clone()).unwrap_or_default();
        let mut now = session::read(art_dir.as_deref(), &previous);
        // Conservamos la playlist anterior mientras suena la misma canción
        // para publicar primero el estado local sin parpadeo ni latencia de red.
        if now.running
            && !force_web
            && now.title == previous.title
            && now.artist == previous.artist
        {
            now.playlist = previous.playlist.clone();
            now.playlist_art = previous.playlist_art.clone();
        }
        if now != previous {
            if let Ok(mut state) = inner.state.lock() {
                *state = now.clone();
            }
            inner.changed.store(true, Ordering::Release);
        }
        if let Ok(mut loaded) = inner.loaded.lock() {
            *loaded = true;
            inner.loaded_cv.notify_all();
        }

        // Enriquecimiento opcional con Spotify Web API: playlist activa + su foto.
        let (playlist, playlist_art) = if now.running && !now.title.is_empty() {
            if let Some(dir) = art_dir.as_deref() {
                match web_client.active_playlist(dir, &now.title, &now.artist, force_web || sent) {
                    Some((name, art)) => (Some(name), art),
                    None => (None, None),
                }
            } else {
                (None, None)
            }
        } else {
            web_client.reset();
            (None, None)
        };
        if now.playlist != playlist || now.playlist_art != playlist_art {
            now.playlist = playlist;
            now.playlist_art = playlist_art;
            if let Ok(mut state) = inner.state.lock() {
                *state = now;
            }
            inner.changed.store(true, Ordering::Release);
        }
    }
}

/// Carga la lista `req` (en el hilo de Spotify) y avisa que cambió. Un pedido
/// que ya no se está viendo (escribiste otra letra) se salta.
fn load(req: &str, inner: &Arc<Inner>, dir: Option<&Path>) {
    let stale = || inner.wanted.lock().map(|w| *w != req).unwrap_or(true);
    // Mientras escribes, cada letra pide una búsqueda: se espera un instante
    // y, si ya escribiste otra letra, esta se salta (no se gasta una vuelta
    // a Spotify en "f", "fe", "fei" antes de "feid").
    if req.starts_with("search:") && !stale() {
        std::thread::sleep(Duration::from_millis(90));
    }
    if stale() {
        if let Ok(mut lists) = inner.lists.lock() {
            lists.remove(req);
        }
        return;
    }
    let store = |state: ListState| {
        if let Ok(mut lists) = inner.lists.lock() {
            lists.insert(req.to_string(), state);
        }
        inner.changed.store(true, Ordering::Release);
    };
    if let Some(rest) = req.strip_prefix("lyrics:") {
        let mut parts = rest.split(SEP);
        let (title, artist, album) = (
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
        );
        let seconds = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        store(match api::lyrics(title, artist, album, seconds) {
            Ok(lines) => ListState::Lines(lines),
            Err(e) => ListState::Failed(e),
        });
        return;
    }
    let Some(dir) = dir else {
        store(ListState::Failed("No se encontró la carpeta de caché".into()));
        return;
    };
    let client = Api::new(dir);
    let result = match req {
        "library" => client.library(),
        "queue" => client.queue(),
        "devices" => client.devices(),
        "playlists" => client.editable_playlists(),
        "libraryview" => client.library_full(),
        _ => match req.strip_prefix("search:").and_then(|r| r.split_once(':')) {
            Some((kind, text)) => client.search(text, (kind != "all").then_some(kind)),
            None => return,
        },
    };
    match result {
        Ok(entries) => {
            let mut urls: Vec<String> = Vec::new();
            for url in entries.iter().filter_map(|e| e.image.as_ref()) {
                if !urls.contains(url) && cached_thumb(Some(dir), url).is_none() {
                    urls.push(url.clone());
                }
            }
            store(ListState::Entries(entries));
            // Las carátulas, después y en paralelo: la lista ya se ve, y cada
            // una aparece apenas llega (antes bajaban de a una y se mostraban
            // todas juntas al final).
            fetch_thumbs(urls, req, inner, dir);
        }
        Err(e) => store(ListState::Failed(e.message())),
    }
}

/// Descarga las carátulas `urls` con varios hilos a la vez (en el orden de
/// la lista: primero las de arriba) y avisa por cada una que llega. Si ya
/// se pidió otra lista, deja de bajar las que faltan.
fn fetch_thumbs(urls: Vec<String>, req: &str, inner: &Arc<Inner>, dir: &Path) {
    const THREADS: usize = 6;
    const MAX: usize = 60;
    if urls.is_empty() {
        return;
    }
    let queue = Arc::new(Mutex::new(
        urls.into_iter().take(MAX).collect::<std::collections::VecDeque<_>>(),
    ));
    let workers = THREADS.min(queue.lock().map(|q| q.len()).unwrap_or(0));
    for _ in 0..workers {
        let (queue, inner, dir, req) = (queue.clone(), inner.clone(), dir.to_path_buf(), req.to_string());
        let _ = std::thread::Builder::new()
            .name("spotify-thumbs".into())
            .spawn(move || {
                let client = Api::new(&dir);
                loop {
                    if inner.wanted.lock().map(|w| *w != req).unwrap_or(true) {
                        return;
                    }
                    let Some(url) = queue.lock().ok().and_then(|mut q| q.pop_front()) else {
                        return;
                    };
                    if client.thumbnail(&url).is_some() {
                        inner.changed.store(true, Ordering::Release);
                    }
                }
            });
    }
}

/// La miniatura ya descargada de `url` (o `None`). Mismo nombre que usa
/// `api::thumbnail`.
fn cached_thumb(dir: Option<&Path>, url: &str) -> Option<String> {
    let hash = url
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
        });
    let path = dir?.join("thumbs").join(format!("{hash:016x}.jpg"));
    path.is_file().then(|| path.to_string_lossy().into_owned())
}

/// "spotify:search:hola%20mundo" para abrir la búsqueda en la app.
fn search_uri(text: &str) -> String {
    let mut out = String::from("spotify:search:");
    for b in text.trim().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 75 s → "1:15".
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Abre la app de Spotify (o un `spotify:` en ella).
fn open_uri(uri: &str) -> Result<(), String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("explorer.exe")
        .arg(uri)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("No se pudo abrir Spotify: {e}"))
}

fn open_spotify() -> Result<(), String> {
    open_uri("spotify:")
}

fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

/// Los modos con lista que se escriben después de `sp `.
const SUBMODES: [(&str, &str); 6] = [
    ("biblioteca", "library"),
    ("cola", "queue"),
    ("dispositivos", "devices"),
    ("letra", "lyrics"),
    ("agregar", "add"),
    ("quitar", "remove"),
];

/// Los comandos de Spotify en la búsqueda normal (se les puede dar atajo).
/// `(clave, título, subtítulo, id, ícono, botón, palabras)`.
const COMMAND_DEFS: &[(&str, &str, &str, u32, &str, &str, &str)] = &[
    ("spotify:open", "Spotify: ahora suena", "Lo que suena y sus controles", OPEN_MODE, "music", "Abrir", "spotify musica cancion ahora suena reproductor player now playing"),
    ("spotify:playpause", "Spotify: reproducir o pausar", "Spotify", PLAY_PAUSE, "sp-play", "Ejecutar", "spotify play pause pausar reproducir musica toggle"),
    ("spotify:next", "Spotify: siguiente canción", "Spotify", NEXT, "sp-next", "Ejecutar", "spotify next siguiente saltar cancion"),
    ("spotify:previous", "Spotify: canción anterior", "Spotify", PREVIOUS, "sp-previous", "Ejecutar", "spotify previous anterior atras cancion"),
    ("spotify:shuffle", "Spotify: aleatorio", "Activa o desactiva el orden aleatorio", SHUFFLE, "sp-shuffle", "Ejecutar", "spotify shuffle aleatorio mezclar"),
    ("spotify:repeat", "Spotify: repetir", "No, la lista o la canción", REPEAT, "sp-repeat", "Ejecutar", "spotify repeat repetir cycle"),
    ("spotify:restart", "Spotify: volver a empezar la canción", "Spotify", RESTART, "sp-restart", "Ejecutar", "spotify replay reiniciar volver empezar inicio"),
    ("spotify:forward", "Spotify: adelantar 15 segundos", "Spotify", FORWARD, "sp-forward", "Ejecutar", "spotify skip adelantar 15 segundos avanzar"),
    ("spotify:back", "Spotify: atrasar 15 segundos", "Spotify", BACK, "sp-back", "Ejecutar", "spotify back atrasar retroceder 15 segundos"),
    ("spotify:volume-up", "Spotify: subir volumen", "10 % más en el mezclador de Windows", VOLUME_UP, "sp-volume-up", "Ejecutar", "spotify volume up subir volumen"),
    ("spotify:volume-down", "Spotify: bajar volumen", "10 % menos en el mezclador de Windows", VOLUME_DOWN, "sp-volume-down", "Ejecutar", "spotify volume down bajar volumen"),
    ("spotify:volume-0", "Spotify: silenciar (volumen 0 %)", "Mezclador de Windows", VOLUME_SET, "sp-mute", "Ejecutar", "spotify volumen 0 mute silenciar"),
    ("spotify:volume-25", "Spotify: volumen al 25 %", "Mezclador de Windows", VOLUME_SET + 25, "sp-volume", "Ejecutar", "spotify volumen 25"),
    ("spotify:volume-50", "Spotify: volumen al 50 %", "Mezclador de Windows", VOLUME_SET + 50, "sp-volume", "Ejecutar", "spotify volumen 50"),
    ("spotify:volume-75", "Spotify: volumen al 75 %", "Mezclador de Windows", VOLUME_SET + 75, "sp-volume", "Ejecutar", "spotify volumen 75"),
    ("spotify:volume-100", "Spotify: volumen al 100 %", "Mezclador de Windows", VOLUME_SET + 100, "sp-volume", "Ejecutar", "spotify volumen 100 maximo"),
    ("spotify:volume", "Spotify: poner volumen…", "Escribe el porcentaje", OPEN_SUB, "sp-volume", "Abrir", "spotify set volume volumen poner"),
    ("spotify:copy-url", "Spotify: copiar enlace de la canción", "Con tu cuenta conectada", COPY_URL, "sp-link", "Copiar", "spotify copy url copiar enlace link compartir"),
    ("spotify:copy-song", "Spotify: copiar artista y título", "Spotify", COPY_SONG, "sp-copy", "Copiar", "spotify copy artist title copiar artista titulo cancion"),
    ("spotify:like", "Spotify: me gusta", "Guarda la canción en Tus me gusta", LIKE, "sp-like", "Ejecutar", "spotify like me gusta guardar corazon favorito"),
    ("spotify:unlike", "Spotify: ya no me gusta", "La quita de Tus me gusta", UNLIKE, "sp-unlike", "Ejecutar", "spotify dislike ya no me gusta quitar"),
    ("spotify:add", "Spotify: agregar la canción a una playlist", "Elige la playlist", OPEN_SUB, "sp-add", "Abrir", "spotify add playlist agregar anadir lista"),
    ("spotify:remove", "Spotify: quitar la canción de una playlist", "Elige la playlist", OPEN_SUB, "sp-remove", "Abrir", "spotify remove playlist quitar lista"),
    ("spotify:radio", "Spotify: iniciar radio de la canción", "Música parecida a la que suena", RADIO, "sp-radio", "Ejecutar", "spotify radio start iniciar parecida"),
    ("spotify:search", "Spotify: buscar", "Canciones, artistas, álbumes y playlists", OPEN_SUB, "sp-search", "Abrir", "spotify search buscar cancion artista album"),
    ("spotify:library", "Spotify: tu biblioteca", "Playlists, álbumes, artistas y Tus me gusta", OPEN_SUB, "sp-library", "Abrir", "spotify library biblioteca playlists albumes"),
    ("spotify:queue", "Spotify: cola de reproducción", "Lo que viene", OPEN_SUB, "sp-queue", "Abrir", "spotify queue cola siguiente lista"),
    ("spotify:devices", "Spotify: elegir dispositivo", "Dónde suena la música", OPEN_SUB, "sp-devices", "Abrir", "spotify devices dispositivo parlante celular"),
    ("spotify:lyrics", "Spotify: letra de la canción", "De lo que suena ahora", OPEN_SUB, "sp-lyrics", "Abrir", "spotify lyrics letra cancion"),
];

/// El texto que escribe un comando que abre un modo.
fn sub_query(key: &str) -> String {
    let mode = match key {
        "spotify:volume" => "vol ",
        "spotify:add" => "agregar",
        "spotify:remove" => "quitar",
        "spotify:library" => return format!("{LIBRARY_PREFIX} "),
        "spotify:queue" => "cola",
        "spotify:devices" => "dispositivos",
        "spotify:lyrics" => "letra",
        "spotify:search" => return format!("{SEARCH_PREFIX} "),
        _ => "",
    };
    format!("{PREFIX} {mode}")
}

fn command(key: &str) -> Option<(ResultItem, &'static str)> {
    let &(key, title, subtitle, id, glyph, label, words) =
        COMMAND_DEFS.iter().find(|d| d.0 == key)?;
    Some((
        ResultItem::new(key, title, Action::Custom(id))
            .subtitle(subtitle)
            .kind("Comando")
            .primary_label(label)
            .icon(Icon::Builtin(glyph)),
        words,
    ))
}

/// "vol 40" → `Some(Some(40))`; "vol" → `Some(None)`.
fn volume_query(filter: &str) -> Option<Option<u32>> {
    let rest = filter.strip_prefix("vol")?;
    let rest = rest.strip_prefix("umen").unwrap_or(rest).trim();
    if rest.is_empty() {
        return Some(None);
    }
    rest.trim_end_matches('%').trim().parse::<u32>().ok().map(|v| Some(v.min(100)))
}

pub struct SpotifyProvider {
    control: SpotifyControl,
    on_settings: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Las filas de la última lista mostrada (por número de fila).
    shown: Vec<Entry>,
}

impl SpotifyProvider {
    /// `art_dir`: dónde guardar las carátulas (`%LOCALAPPDATA%\vermar\spotify`).
    pub fn new(art_dir: Option<PathBuf>) -> Self {
        Self {
            control: SpotifyControl::start(art_dir),
            on_settings: None,
            shown: Vec::new(),
        }
    }

    /// Callback opcional para abrir Ajustes > Spotify desde el menú de acciones.
    pub fn with_settings(mut self, open: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_settings = Some(Arc::new(open));
        self
    }

    pub fn control(&self) -> SpotifyControl {
        self.control.clone()
    }

    fn dir(&self) -> Option<&Path> {
        self.control.inner.art_dir.as_deref()
    }

    fn connected(&self) -> bool {
        self.dir().is_some_and(Api::connected)
    }

    fn api(&self) -> Result<Api, String> {
        let dir = self.dir().ok_or("No se encontró la carpeta de caché")?;
        if !Api::connected(dir) {
            return Err(ApiError::NotConnected.message());
        }
        Ok(Api::new(dir))
    }

    /// La tarjeta "Ahora suena" (Enter: pausar o seguir).
    fn card(&self, np: &NowPlaying) -> ResultItem {
        let (title, subtitle, label, id) = if !np.running {
            (
                "Spotify no está abierto".to_string(),
                "Enter lo abre".to_string(),
                "Abrir Spotify",
                OPEN_APP,
            )
        } else if np.title.is_empty() {
            (
                "Nada sonando".to_string(),
                "Elige algo en Spotify".to_string(),
                "Reproducir",
                PLAY_PAUSE,
            )
        } else {
            let detail = [np.artist.as_str(), np.album.as_str()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" · ");
            (
                np.title.clone(),
                detail,
                if np.playing { "Pausar" } else { "Reproducir" },
                PLAY_PAUSE,
            )
        };
        let mut item = ResultItem::new(CARD_KEY, title, Action::Custom(id))
            .subtitle(subtitle)
            .kind("Spotify")
            .primary_label(label)
            .no_usage()
            .icon(Icon::Builtin("music"))
            .score(score::TOP * 2);
        let connected = self.connected();
        if np.running {
            if connected {
                item = item
                    .extra_key("Me gusta", Action::Custom(LIKE), "Ctrl+L")
                    .extra_key("Ya no me gusta", Action::Custom(UNLIKE), "Ctrl+D");
            }
            item = item
                .extra_key("Siguiente canción", Action::Custom(NEXT), "Ctrl+Right")
                .extra_key("Canción anterior", Action::Custom(PREVIOUS), "Ctrl+Left")
                .extra_key("Iniciar radio de la canción", Action::Custom(RADIO), "Ctrl+Shift+R");
            if connected {
                item = item
                    .extra_key("Agregar a una playlist", Action::Custom(OPEN_ADD), "Ctrl+Shift+P")
                    .extra_key("Elegir dispositivo", Action::Custom(OPEN_DEVICES), "Ctrl+Shift+K");
            }
            if let Some(on) = np.shuffle {
                item = item.extra(
                    if on { "Desactivar aleatorio" } else { "Activar aleatorio" },
                    Action::Custom(SHUFFLE),
                );
            }
            if let Some(r) = np.repeat {
                item = item.extra(
                    format!("Repetir: {}", r.next().label()),
                    Action::Custom(REPEAT),
                );
            }
            item = item
                .extra("Volver a empezar", Action::Custom(RESTART))
                .extra("Adelantar 15 segundos", Action::Custom(FORWARD))
                .extra("Atrasar 15 segundos", Action::Custom(BACK))
                .extra("Subir volumen", Action::Custom(VOLUME_UP))
                .extra("Bajar volumen", Action::Custom(VOLUME_DOWN));
            let song = np.song();
            if !song.is_empty() {
                item = item.extra("Copiar artista y título", Action::Copy(song));
            }
            if connected {
                item = item.extra("Copiar enlace de la canción", Action::Custom(COPY_URL));
            }
        }
        item = item
            .extra_key("Tu biblioteca", Action::Custom(OPEN_LIBRARY), "Ctrl+Shift+L")
            .extra_key("Buscar", Action::Custom(OPEN_SEARCH), "Ctrl+Shift+F")
            .extra_key("Actualizar", Action::Custom(REFRESH), "Ctrl+R");
        if np.running {
            item = item.extra("Abrir Spotify", Action::Custom(OPEN_APP));
        }
        if self.on_settings.is_some() {
            let label = match self.control.auth_status() {
                AuthStatus::Connected(_) => "Cuenta de Spotify…",
                _ => "Conectar Spotify (buscar, biblioteca, me gusta…)…",
            };
            item = item.extra(label, Action::Custom(CONNECT_SETTINGS));
        }
        item
    }

    /// Una fila de aviso (cargando, error, vacío): Enter no hace nada.
    fn notice(title: &str, subtitle: &str, glyph: &'static str) -> ResultItem {
        ResultItem::new("spotify:notice", title, Action::Custom(u32::MAX))
            .subtitle(subtitle)
            .kind("Spotify")
            .no_usage()
            .icon(Icon::Builtin(glyph))
            .score(score::TOP + 500)
    }

    /// Las filas de una lista de la cuenta. `mode`: "play", "device", "add" o
    /// "remove" (qué hace Enter).
    fn entry_rows(&mut self, state: ListState, mode: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        match state {
            ListState::Loading => out.push(Self::notice("Cargando…", "Spotify", "music")),
            ListState::Failed(e) => out.push(Self::notice(&e, "No se pudo", "info")),
            ListState::Lines(_) => {}
            ListState::Entries(entries) => {
                if entries.is_empty() {
                    let msg = match mode {
                        "device" => "No hay ningún Spotify abierto con tu cuenta",
                        "add" | "remove" => "No tienes playlists que puedas editar",
                        _ => "Nada por aquí",
                    };
                    out.push(Self::notice(msg, "Spotify", "music"));
                }
                let n = entries.len() as u32;
                for (i, e) in entries.into_iter().enumerate() {
                    let (id, label, kind) = match mode {
                        "device" => (
                            TRANSFER,
                            "Pasar la música aquí",
                            if e.flag { "Sonando aquí" } else { "" },
                        ),
                        "add" => (ADD_TO, "Agregar aquí", ""),
                        "remove" => (REMOVE_FROM, "Quitar de aquí", ""),
                        _ => (
                            PLAY_ENTRY,
                            "Reproducir",
                            match e.kind.as_str() {
                                "track" if e.flag => "Sonando",
                                "track" => "Canción",
                                "artist" => "Artista",
                                "album" => "Álbum",
                                "playlist" => "Playlist",
                                "show" => "Podcast",
                                "episode" => "Episodio",
                                "liked" => "Playlist",
                                _ => "",
                            },
                        ),
                    };
                    let icon = e
                        .image
                        .as_deref()
                        .and_then(|url| cached_thumb(self.dir(), url))
                        .map(Icon::Image)
                        .unwrap_or(Icon::Builtin(if mode == "device" { "sp-devices" } else { "music" }));
                    let mut item = ResultItem::new(
                        format!("spotify:row:{i}:{}", e.uri),
                        e.title.clone(),
                        Action::Custom(id),
                    )
                    .subtitle(e.subtitle.clone())
                    .kind(kind)
                    .primary_label(label)
                    .no_usage()
                    .icon(icon)
                    .score(score::TOP + 400 + (n - i as u32));
                    if e.uri.starts_with("spotify:") {
                        item = item.extra("Abrir en Spotify", Action::Open(e.uri.clone()));
                    }
                    if !e.url.is_empty() {
                        item = item.extra("Copiar enlace", Action::Copy(e.url.clone()));
                    }
                    out.push(item);
                    self.shown.push(e);
                }
            }
        }
    }

    /// La fila que se tocó (por el número en su clave).
    fn shown_entry(&self, item: &ResultItem) -> Option<Entry> {
        let rest = item.key.strip_prefix("spotify:row:")?;
        let index: usize = rest.split(':').next()?.parse().ok()?;
        self.shown.get(index).cloned()
    }

    /// `sp vol` y `sp vol 40`.
    fn volume_rows(&self, wanted: Option<u32>, out: &mut Vec<ResultItem>) {
        let now = volume::get().map(|v| (v * 100.0).round() as u32);
        let current = match now {
            Some(v) => format!("Ahora: {v} %"),
            None => "Spotify no está sonando".to_string(),
        };
        // De mayor a menor: un Enter sin escribir el número no silencia.
        let mut levels: Vec<u32> = vec![100, 75, 50, 25, 0];
        if let Some(v) = wanted {
            levels.retain(|l| *l != v);
            levels.insert(0, v);
        }
        let n = levels.len() as u32;
        for (i, level) in levels.into_iter().enumerate() {
            out.push(
                ResultItem::new(
                    format!("spotify:row:vol:{level}"),
                    format!("Volumen al {level} %"),
                    Action::Custom(VOLUME_SET + level),
                )
                .subtitle(current.clone())
                .kind("Mezclador de Windows")
                .primary_label("Poner")
                .no_usage()
                .icon(Icon::Builtin("sp-volume"))
                .score(score::TOP + 400 + (n - i as u32)),
            );
        }
    }

    /// `sp letra`: la letra de lo que suena, renglón por renglón.
    fn lyrics_rows(&mut self, np: &NowPlaying, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        if !np.running || np.title.is_empty() {
            out.push(Self::notice("No suena nada", "Pon una canción en Spotify", "music"));
            return;
        }
        let req = format!(
            "lyrics:{}{SEP}{}{SEP}{}{SEP}{}",
            np.title,
            np.artist,
            np.album,
            np.duration.as_secs()
        );
        match self.control.list(&req) {
            ListState::Loading => out.push(Self::notice("Buscando la letra…", "LRCLIB", "text")),
            ListState::Failed(e) => out.push(Self::notice(&e, "No se pudo", "info")),
            ListState::Lines(lines) if lines.iter().all(|l| l.is_empty()) => out.push(
                Self::notice("No se encontró la letra", "LRCLIB no la tiene", "text"),
            ),
            ListState::Lines(lines) => {
                let all = lines.join("\n");
                let lines: Vec<&String> = lines.iter().filter(|l| !l.is_empty()).collect();
                let n = lines.len() as u32;
                for (i, line) in lines.into_iter().enumerate() {
                    out.push(
                        ResultItem::new(
                            format!("spotify:row:lyric:{i}"),
                            line.clone(),
                            Action::Copy(line.clone()),
                        )
                        .primary_label("Copiar renglón")
                        .no_usage()
                        .icon(Icon::Builtin("sp-lyrics"))
                        .extra("Copiar toda la letra", Action::Copy(all.clone()))
                        .score(score::TOP + 400 + (n - i as u32)),
                    );
                }
            }
            ListState::Entries(_) => {}
        }
    }

    /// La vista "Buscar en Spotify": secciones (artistas, canciones,
    /// álbumes…) con carátula, como en Raycast. Enter reproduce.
    fn search_rows(&mut self, text: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        let text = text.trim();
        if text.is_empty() {
            // Recién entraste a la vista: la conexión queda lista mientras escribes.
            self.control.warm_up();
            return;
        }
        let in_app = ResultItem::new(
            "spotify:row:app-search",
            format!("Buscar «{text}» en la app de Spotify"),
            Action::Open(search_uri(text)),
        )
        .primary_label("Buscar")
        .no_usage()
        .icon(Icon::Builtin("sp-search"));
        if !self.connected() {
            let mut notice = Self::notice(
                "Conecta tu cuenta para ver los resultados aquí",
                "Ajustes > Spotify",
                "info",
            );
            notice.action = Action::Custom(CONNECT_SETTINGS);
            notice.primary_label = Some("Conectar");
            out.push(notice);
            out.push(in_app.score(score::TOP));
            return;
        }
        let kind = View::Search.kind().unwrap_or("all");
        match self.control.list(&format!("search:{kind}:{text}")) {
            ListState::Loading => out.push(Self::notice("Buscando…", "Spotify", "sp-search")),
            ListState::Failed(e) => out.push(Self::notice(&e, "No se pudo", "info")),
            ListState::Lines(_) => {}
            ListState::Entries(entries) if entries.is_empty() => {
                out.push(Self::notice("No se encontró nada", "Prueba con otras palabras", "sp-search"));
                out.push(in_app.score(score::TOP));
            }
            ListState::Entries(entries) => {
                let n = entries.len() as u32;
                for (i, e) in entries.into_iter().enumerate() {
                    out.push(self.entry_row(&e, i, n, section_of(&e.kind), Some(text)));
                    self.shown.push(e);
                }
            }
        }
    }

    /// La vista "Tu biblioteca": playlists, álbumes, artistas, canciones que
    /// te gustan, podcasts y episodios, como en Raycast. Sin texto, en "Todo"
    /// van 6 de cada uno; al escribir, todo lo que coincide.
    fn library_rows(&mut self, text: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        if !self.connected() {
            let mut notice = Self::notice(
                "Conecta tu cuenta para ver tu biblioteca",
                "Ajustes > Spotify",
                "info",
            );
            notice.action = Action::Custom(CONNECT_SETTINGS);
            notice.primary_label = Some("Conectar");
            out.push(notice);
            return;
        }
        let entries = match self.control.list("libraryview") {
            ListState::Entries(entries) => entries,
            ListState::Failed(e) => {
                out.push(Self::notice(&e, "No se pudo", "info"));
                return;
            }
            _ => {
                out.push(Self::notice("Cargando tu biblioteca…", "Spotify", "sp-library"));
                return;
            }
        };
        let only = View::Library.kind();
        let text = text.trim();
        let mut fuzzy = vermar_core::Fuzzy::new();
        fuzzy.set_query(text);
        let mut per_kind: HashMap<String, usize> = HashMap::new();
        let picked: Vec<Entry> = entries
            .into_iter()
            .filter(|e| only.is_none_or(|o| o == filter_kind(&e.kind)))
            .filter(|e| {
                text.is_empty()
                    || fuzzy.score(&e.title).is_some()
                    || fuzzy.score(&e.subtitle).is_some()
            })
            .filter(|e| {
                if only.is_some() || !text.is_empty() {
                    return true;
                }
                let n = per_kind.entry(e.kind.clone()).or_default();
                *n += 1;
                // "Tus me gusta" no le quita lugar a las playlists.
                e.kind == "liked" || *n <= 6
            })
            .collect();
        if picked.is_empty() {
            out.push(Self::notice("Nada por aquí", "Prueba con otras palabras", "sp-library"));
            return;
        }
        let n = picked.len() as u32;
        for (i, e) in picked.into_iter().enumerate() {
            out.push(self.entry_row(&e, i, n, library_section_of(&e.kind), None));
            self.shown.push(e);
        }
    }

    /// Una fila de las vistas (búsqueda o biblioteca), con las acciones de
    /// Raycast: Enter reproduce; las canciones también tienen radio, cola y
    /// "me gusta" con sus atajos.
    fn entry_row(
        &self,
        e: &Entry,
        i: usize,
        n: u32,
        section: &'static str,
        searched: Option<&str>,
    ) -> ResultItem {
        let icon = e
            .image
            .as_deref()
            .and_then(|url| cached_thumb(self.dir(), url))
            .map(Icon::Image)
            .unwrap_or(Icon::Builtin(if e.kind == "liked" { "sp-like" } else { "music" }));
        // Canciones: solo los artistas (el álbum sobra aquí).
        let subtitle = match e.kind.as_str() {
            "track" => e.subtitle.split(" · ").next().unwrap_or("").to_string(),
            "artist" => String::new(),
            _ => e.subtitle.clone(),
        };
        let mut item = ResultItem::new(
            format!("spotify:row:{i}:{}", e.uri),
            e.title.clone(),
            Action::Custom(PLAY_ENTRY),
        )
        .subtitle(subtitle)
        .section(section)
        .accessory(e.detail.clone())
        .round_icon(e.kind == "artist")
        .primary_label("Reproducir")
        .no_usage()
        .icon(icon)
        .score(score::TOP + 400 + (n - i as u32));
        if e.kind == "track" {
            item = item
                .extra_key("Agregar a Tus me gusta", Action::Custom(LIKE_ENTRY), "Ctrl+L")
                .extra_key("Iniciar radio", Action::Custom(RADIO_ENTRY), "Ctrl+Shift+R")
                .extra_key("Agregar a la cola", Action::Custom(QUEUE_ENTRY), "Ctrl+Shift+Q");
        }
        if e.uri.starts_with("spotify:") {
            item = item.extra_key("Abrir en Spotify", Action::Open(e.uri.clone()), "Ctrl+O");
        } else if !e.url.is_empty() {
            item = item.extra_key("Abrir en Spotify", Action::Open(e.url.clone()), "Ctrl+O");
        }
        if !e.url.is_empty() {
            item = item.extra_key("Copiar enlace", Action::Copy(e.url.clone()), "Ctrl+Shift+C");
        }
        if let Some(text) = searched {
            item = item.extra("Buscar en la app de Spotify", Action::Open(search_uri(text)));
        }
        item
    }

    /// Abre Spotify en `entry` y lo reproduce cuando Spotify ya está listo
    /// (hasta 30 s, en otro hilo: el launcher se cierra enseguida).
    fn open_and_play(&self, entry: Entry) -> Result<(), String> {
        let dir = self.dir().ok_or("No se encontró la carpeta de caché")?.to_path_buf();
        if entry.uri.starts_with("spotify:") {
            open_uri(&entry.uri)?;
        } else {
            open_spotify()?;
        }
        let control = self.control.clone();
        std::thread::Builder::new()
            .name("spotify-play".into())
            .spawn(move || {
                let api = Api::new(&dir);
                let started = std::time::Instant::now();
                while started.elapsed() < Duration::from_secs(30) {
                    std::thread::sleep(Duration::from_millis(800));
                    let Ok(devices) = api.devices() else {
                        continue;
                    };
                    // Este computador primero (es el Spotify que se acaba de abrir).
                    let pc = std::env::var("COMPUTERNAME").unwrap_or_default().to_lowercase();
                    let Some(device) = devices
                        .iter()
                        .find(|d| !pc.is_empty() && d.title.to_lowercase() == pc)
                        .or_else(|| devices.iter().find(|d| d.subtitle == "Computador"))
                        .or_else(|| devices.iter().find(|d| d.flag))
                        .or_else(|| devices.first())
                    else {
                        continue;
                    };
                    match api.play_on(&entry, Some(&device.uri)) {
                        Ok(()) => {
                            control.force_refresh();
                            return;
                        }
                        // Sin Premium no se puede: ya quedó abierto en lo elegido.
                        Err(ApiError::Premium | ApiError::NotConnected | ApiError::NeedsReconnect) => return,
                        Err(_) => continue,
                    }
                }
            })
            .map_err(|e| format!("No se pudo reproducir: {e}"))?;
        Ok(())
    }

    /// Ejecuta una orden de la cuenta y dice cómo salió.
    fn account<T>(&self, run: impl FnOnce(&Api) -> Result<T, ApiError>, ok: impl FnOnce(T) -> String) -> Result<Outcome, String> {
        let api = self.api()?;
        match run(&api) {
            Ok(v) => Ok(Outcome::Message(ok(v))),
            Err(e) => Ok(Outcome::Message(e.message())),
        }
    }
}

impl Provider for SpotifyProvider {
    fn name(&self) -> &'static str {
        "spotify"
    }

    fn claims(&self, raw: &str) -> bool {
        filter_of(raw).is_some() || view_of(raw).is_some()
    }

    fn on_show(&mut self) {
        // Al abrir el launcher ya se pide: si luego escribes «sp», está listo.
        self.control.refresh();
        // Las listas (cola, dispositivos…) cambian: se vuelven a pedir.
        self.control.clear_lists();
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if let Some((view, text)) = view_of(query.raw) {
            match view {
                View::Search => self.search_rows(text, out),
                View::Library => self.library_rows(text, out),
            }
            return;
        }
        let Some(filter) = filter_of(query.raw) else {
            if query.text.is_empty() {
                return;
            }
            for &(key, ..) in COMMAND_DEFS {
                if let Some((item, words)) = command(key)
                    && let Some(s) = query.fuzzy.best_score([item.title.as_str(), words])
                {
                    out.push(item.score(score::FUZZY_BASE + s));
                }
            }
            return;
        };
        self.control.refresh();
        self.control.wait_loaded(Duration::from_millis(400));
        let np = self.control.now();
        out.push(self.card(&np));
        let lower = filter.trim().to_lowercase();
        if lower.is_empty() {
            return;
        }
        if let Some(wanted) = volume_query(&lower) {
            self.volume_rows(wanted, out);
            return;
        }
        if let Some(&(_, mode)) = SUBMODES.iter().find(|(word, _)| *word == lower) {
            if mode == "lyrics" {
                self.lyrics_rows(&np, out);
                return;
            }
            if !self.connected() {
                out.push(Self::notice(
                    "Conecta tu cuenta de Spotify",
                    "Ajustes > Spotify (Enter los abre)",
                    "info",
                ));
                if let Some(last) = out.last_mut() {
                    last.action = Action::Custom(CONNECT_SETTINGS);
                }
                return;
            }
            let (req, how) = match mode {
                "add" => ("playlists", "add"),
                "remove" => ("playlists", "remove"),
                other => (other, if other == "devices" { "device" } else { "play" }),
            };
            let state = self.control.list(req);
            self.entry_rows(state, how, out);
            return;
        }
        // Buscar: con la cuenta, los resultados aquí mismo; siempre, la
        // búsqueda en la app.
        out.push(
            ResultItem::new(
                "spotify:search",
                format!("Buscar «{}» en la app de Spotify", filter.trim()),
                Action::Open(search_uri(filter)),
            )
            .subtitle("Abre la búsqueda en Spotify")
            .kind("Spotify")
            .primary_label("Buscar")
            .no_usage()
            .icon(Icon::Builtin("sp-search"))
            .score(if self.connected() { score::TOP + 100 } else { score::TOP + 900 }),
        );
        if self.connected() {
            let state = self.control.list(&format!("search:all:{}", filter.trim()));
            self.entry_rows(state, "play", out);
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(COMMAND_DEFS.iter().filter_map(|d| command(d.0)).map(|(item, _)| item));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        command(key).map(|(item, _)| item)
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        // Desde la tarjeta o los controles el launcher queda abierto (se ve el
        // cambio); desde un comando suelto (o su atajo) se cierra.
        let in_mode = item.key.starts_with("spotify:row:") || item.key == CARD_KEY;
        let done = |message: &str| {
            Ok(if in_mode {
                Outcome::Message(message.to_string())
            } else if message.is_empty() {
                Outcome::Hide
            } else {
                Outcome::Message(message.to_string())
            })
        };
        if id == u32::MAX {
            return Ok(Outcome::Message(String::new()));
        }
        if id == OPEN_MODE {
            return Ok(Outcome::SetQuery(format!("{PREFIX} ")));
        }
        if id == OPEN_SUB {
            return Ok(Outcome::SetQuery(sub_query(&item.key)));
        }
        match id {
            OPEN_LIBRARY => return Ok(Outcome::SetQuery(format!("{LIBRARY_PREFIX} "))),
            OPEN_SEARCH => return Ok(Outcome::SetQuery(format!("{SEARCH_PREFIX} "))),
            OPEN_ADD => return Ok(Outcome::SetQuery(format!("{PREFIX} agregar"))),
            OPEN_DEVICES => return Ok(Outcome::SetQuery(format!("{PREFIX} dispositivos"))),
            REFRESH => {
                self.control.clear_lists();
                self.control.force_refresh();
                return Ok(Outcome::Refresh(String::new()));
            }
            _ => {}
        }
        // Radio, cola y "me gusta" de una canción de la lista.
        if matches!(id, RADIO_ENTRY | QUEUE_ENTRY | LIKE_ENTRY) {
            let entry = self.shown_entry(item).ok_or("Esa fila ya no está")?;
            let track_id = entry.uri.rsplit(':').next().unwrap_or("").to_string();
            return match id {
                RADIO_ENTRY => {
                    open_uri(&format!("spotify:radio:track:{track_id}"))?;
                    Ok(Outcome::Hide)
                }
                QUEUE_ENTRY => self.account(
                    |a| a.queue_uri(&entry.uri),
                    |_| format!("«{}» va después en la cola", entry.title),
                ),
                _ => self.account(
                    |a| a.save_track(&track_id),
                    |_| format!("«{}» está en Tus me gusta", entry.title),
                ),
            };
        }
        if id == CONNECT_SETTINGS {
            if let Some(open) = &self.on_settings {
                open();
            }
            return Ok(Outcome::Hide);
        }
        if id == OPEN_APP {
            open_spotify()?;
            return Ok(Outcome::Hide);
        }
        // Volumen (mezclador de Windows).
        if (VOLUME_SET..=VOLUME_SET + 100).contains(&id) {
            let level = id - VOLUME_SET;
            volume::set(level as f32 / 100.0)?;
            return done(&format!("Volumen de Spotify: {level} %"));
        }
        if id == VOLUME_UP || id == VOLUME_DOWN {
            let now = volume::get().ok_or("Spotify no está sonando")?;
            let step = if id == VOLUME_UP { 0.1 } else { -0.1 };
            let level = (now + step).clamp(0.0, 1.0);
            volume::set(level)?;
            return done(&format!("Volumen de Spotify: {} %", (level * 100.0).round()));
        }
        // Filas de las listas de la cuenta.
        if matches!(id, PLAY_ENTRY | TRANSFER | ADD_TO | REMOVE_FROM) {
            let entry = self.shown_entry(item).ok_or("Esa fila ya no está")?;
            let api = self.api()?;
            // Spotify cerrado: se abre en lo elegido y, en cuanto aparece
            // como dispositivo de la cuenta, empieza a sonar.
            if id == PLAY_ENTRY && !self.control.now().running {
                self.open_and_play(entry)?;
                return Ok(Outcome::Hide);
            }
            let result = match id {
                PLAY_ENTRY => api.play(&entry).map(|_| format!("Reproduciendo «{}»", entry.title)),
                TRANSFER => api
                    .transfer(&entry.uri)
                    .map(|_| format!("Ahora suena en «{}»", entry.title)),
                ADD_TO => api
                    .add_current_to_playlist(playlist_id(&entry.uri))
                    .map(|song| format!("«{song}» agregada a «{}»", entry.title)),
                _ => api
                    .remove_current_from_playlist(playlist_id(&entry.uri))
                    .map(|song| format!("«{song}» quitada de «{}»", entry.title)),
            };
            return match result {
                Ok(msg) => {
                    self.control.clear_lists();
                    self.control.force_refresh();
                    Ok(Outcome::Message(msg))
                }
                // Sin Premium, reproducir abre lo elegido en la app.
                Err(ApiError::Premium) if id == PLAY_ENTRY && entry.uri.starts_with("spotify:") => {
                    open_uri(&entry.uri)?;
                    Ok(Outcome::Hide)
                }
                // Spotify abierto pero sin sonar en ningún lado: igual que
                // si estuviera cerrado.
                Err(ApiError::NoDevice) if id == PLAY_ENTRY => {
                    self.open_and_play(entry)?;
                    Ok(Outcome::Hide)
                }
                Err(e) => Ok(Outcome::Message(e.message())),
            };
        }
        match id {
            LIKE => return self.account(|a| a.like(), |t| format!("«{t}» está en Tus me gusta")),
            UNLIKE => return self.account(|a| a.unlike(), |t| format!("«{t}» ya no está en Tus me gusta")),
            COPY_URL => {
                let api = self.api()?;
                return match api.current_track() {
                    Ok(Some(t)) if !t.url.is_empty() => Ok(Outcome::Message(copy_message(&t.url, item))),
                    Ok(_) => Ok(Outcome::Message("No suena ninguna canción en tu cuenta".into())),
                    Err(e) => Ok(Outcome::Message(e.message())),
                };
            }
            _ => {}
        }
        let np = self.control.now();
        if !np.running {
            // Un atajo de "reproducir" con Spotify cerrado: lo abre.
            if id == PLAY_PAUSE {
                open_spotify()?;
                return Ok(Outcome::Hide);
            }
            return Ok(Outcome::Message("Spotify no está abierto".into()));
        }
        match id {
            PLAY_PAUSE => {
                self.control.send(Command::PlayPause);
                done("")
            }
            NEXT => {
                self.control.send(Command::Next);
                done("")
            }
            PREVIOUS => {
                self.control.send(Command::Previous);
                done("")
            }
            SHUFFLE => {
                let on = !np.shuffle.unwrap_or(false);
                self.control.send(Command::Shuffle(on));
                done(if on { "Aleatorio activado" } else { "Aleatorio desactivado" })
            }
            REPEAT => {
                let next = np.repeat.unwrap_or_default().next();
                self.control.send(Command::Repeat(next));
                done(&format!("Repetir: {}", next.label()))
            }
            RESTART => {
                self.control.send(Command::SeekTo(Duration::ZERO));
                done("")
            }
            FORWARD => {
                let mut at = np.position_now() + SKIP;
                if np.duration > Duration::ZERO {
                    at = at.min(np.duration.saturating_sub(Duration::from_secs(1)));
                }
                self.control.send(Command::SeekTo(at));
                done("")
            }
            BACK => {
                self.control.send(Command::SeekTo(np.position_now().saturating_sub(SKIP)));
                done("")
            }
            COPY_SONG => {
                let song = np.song();
                if song.is_empty() {
                    return Ok(Outcome::Message("No suena nada".into()));
                }
                Ok(Outcome::Message(copy_message(&song, item)))
            }
            RADIO => {
                // La radio de la canción: con la cuenta se sabe su id exacto;
                // sin ella, se busca en la app.
                let uri = self
                    .api()
                    .ok()
                    .and_then(|a| a.current_track().ok().flatten())
                    .map(|t| format!("spotify:radio:track:{}", t.id))
                    .unwrap_or_else(|| search_uri(&np.song()));
                open_uri(&uri)?;
                Ok(Outcome::Hide)
            }
            _ => Ok(Outcome::Hide),
        }
    }
}

/// `spotify:playlist:ID` → `ID`.
fn playlist_id(uri: &str) -> &str {
    uri.rsplit(':').next().unwrap_or(uri)
}

/// Copia `text` al portapapeles (con el mismo mecanismo que usa la app para
/// `Action::Copy`) y devuelve el mensaje. Aquí no hay acceso al portapapeles
/// del launcher, así que se usa el de Windows directamente.
fn copy_message(text: &str, _item: &ResultItem) -> String {
    match copy_to_clipboard(text) {
        Ok(()) => "Copiado".into(),
        Err(e) => e,
    }
}

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    use std::io::Write;
    // `clip.exe` espera UTF-16 con BOM para no dañar las tildes.
    let mut child = std::process::Command::new("clip.exe")
        .stdin(std::process::Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("No se pudo copiar: {e}"))?;
    let mut bytes = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(&bytes)
            .map_err(|e| format!("No se pudo copiar: {e}"))?;
    }
    drop(child.stdin.take());
    let _ = child.wait();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busqueda_en_la_app() {
        assert_eq!(search_uri("bad bunny"), "spotify:search:bad%20bunny");
        assert_eq!(search_uri("canción"), "spotify:search:canci%C3%B3n");
    }

    #[test]
    fn vistas() {
        assert_eq!(view_of("spsearch feid"), Some((View::Search, "feid")));
        assert_eq!(view_of("splibrary "), Some((View::Library, "")));
        assert_eq!(view_of("sp feid"), None);
        assert_eq!(sub_query("spotify:search"), "spsearch ");
        assert_eq!(sub_query("spotify:library"), "splibrary ");
        assert_eq!(View::Library.filters()[1].0, "Playlists");
        View::Search.set_filter(99);
        assert_eq!(View::Search.filter(), SEARCH_FILTERS.len() - 1);
        View::Search.set_filter(0);
        assert_eq!(library_section_of("track"), "Tus me gusta");
        assert_eq!(filter_kind("liked"), "playlist");
    }

    #[test]
    fn reloj() {
        assert_eq!(clock(Duration::from_secs(75)), "1:15");
        assert_eq!(clock(Duration::from_secs(3725)), "1:02:05");
    }

    #[test]
    fn prefijos() {
        assert_eq!(filter_of("sp "), Some(""));
        assert_eq!(filter_of("spotify bad"), Some("bad"));
        assert_eq!(filter_of("spo"), None);
    }

    #[test]
    fn volumen_escrito() {
        assert_eq!(volume_query("vol"), Some(None));
        assert_eq!(volume_query("vol 40"), Some(Some(40)));
        assert_eq!(volume_query("volumen 70%"), Some(Some(70)));
        assert_eq!(volume_query("vol 250"), Some(Some(100)));
        assert_eq!(volume_query("volcan"), None);
    }

    #[test]
    fn comandos_que_abren_un_modo() {
        assert_eq!(sub_query("spotify:library"), "splibrary ");
        assert_eq!(sub_query("spotify:volume"), "sp vol ");
        assert!(COMMAND_DEFS.iter().all(|d| command(d.0).is_some()));
    }

    #[test]
    fn id_de_playlist() {
        assert_eq!(playlist_id("spotify:playlist:abc"), "abc");
    }
}
