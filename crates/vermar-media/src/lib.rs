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
//! Sin cuenta también: adelantar y atrasar 15 s y volver a empezar.
//!
//! Con la cuenta conectada (Ajustes > Spotify, la API web): buscar dentro
//! del launcher, el volumen de Spotify (`sp vol 40`), tu biblioteca, la cola, elegir el dispositivo, me gusta, y
//! agregar o quitar una canción de tus playlists. Cada una es una vista
//! ([`View`]) con flecha para volver, como en Raycast; `sp cola` y Enter la
//! abren. Reproducir algo de una lista, la cola y los dispositivos son solo
//! para Premium (así lo pide Spotify). La letra viene de LRCLIB. Los
//! artistas, álbumes y podcasts se ven en cuadrícula, y el submenú "Spotify"
//! del ícono junto al reloj ([`menu`]) tiene lo de "Menu Bar Player".

pub mod api;
mod lyrics;
pub mod menu;
mod session;
pub mod web;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, SystemTime};

use vermar_core::{
    Action, ActionStyle, Confirm, Icon, Outcome, Provider, Query, ResultItem, i18n, score,
    strip_prefix, t,
};

pub use api::{Api, ApiError, Entry};
use api::Start;
use lyrics::Line;
pub use session::{Command, NowPlaying, Repeat};
pub use web::{AuthStatus, DASHBOARD_URL, REDIRECT_URI, is_client_id};

pub const PREFIX: &str = "sp";
const LONG_PREFIX: &str = "spotify";
/// La vista "Buscar en Spotify" (como la de Raycast). En la barra solo se ve
/// lo que escribes: el launcher agrega este prefijo por dentro.
pub const SEARCH_PREFIX: &str = "spsearch";
/// La vista "Tu biblioteca", igual.
pub const LIBRARY_PREFIX: &str = "splibrary";

/// Filtro: (nombre ES, nombre EN, ícono del selector, tipo de Spotify).
type Filter = (&'static str, &'static str, &'static str, Option<&'static str>);

/// Los filtros de la búsqueda, en el orden de Raycast.
const SEARCH_FILTERS: [Filter; 7] = [
    ("Todo", "All", "all", None),
    ("Artistas", "Artists", "artist", Some("artist")),
    ("Canciones", "Songs", "song", Some("track")),
    ("Álbumes", "Albums", "album", Some("album")),
    ("Playlists", "Playlists", "playlist", Some("playlist")),
    ("Podcasts", "Podcasts", "podcast", Some("show")),
    ("Episodios", "Episodes", "episode", Some("episode")),
];
/// Los de tu biblioteca, en el orden de Raycast.
const LIBRARY_FILTERS: [Filter; 7] = [
    ("Todo", "All", "all", None),
    ("Playlists", "Playlists", "playlist", Some("playlist")),
    ("Álbumes", "Albums", "album", Some("album")),
    ("Artistas", "Artists", "artist", Some("artist")),
    ("Canciones", "Songs", "song", Some("track")),
    ("Podcasts", "Podcasts", "podcast", Some("show")),
    ("Episodios", "Episodes", "episode", Some("episode")),
];

/// Las opciones de Ajustes > Spotify, como en Raycast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Cerrar el launcher después de reproducir, agregar a la cola, etc.
    pub close_on_action: bool,
    /// La búsqueda no muestra podcasts ni episodios.
    pub music_only: bool,
    /// Lo que sale primero en la búsqueda (tipo de Spotify).
    pub top_view: &'static str,
    /// Con qué filtro abre Tu biblioteca ("": todo).
    pub library_view: &'static str,
}

impl Options {
    const DEFAULT: Options =
        Options { close_on_action: false, music_only: false, top_view: "artist", library_view: "" };

    /// Los tipos para "Primero en la búsqueda": (tipo, nombre).
    pub fn top_views() -> Vec<(&'static str, &'static str)> {
        SEARCH_FILTERS
            .iter()
            .filter_map(|(es, en, _, kind)| Some(((*kind)?, t(es, en))))
            .collect()
    }

    /// Los de "Vista inicial" de Tu biblioteca.
    pub fn library_views() -> Vec<(&'static str, &'static str)> {
        LIBRARY_FILTERS
            .iter()
            .map(|(es, en, _, kind)| (kind.unwrap_or(""), t(es, en)))
            .collect()
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::DEFAULT
    }
}

static OPTIONS: RwLock<Options> = RwLock::new(Options::DEFAULT);

fn options() -> Options {
    OPTIONS.read().map_or(Options::DEFAULT, |o| *o)
}

pub fn set_options(new: Options) {
    if let Ok(mut options) = OPTIONS.write() {
        *options = new;
    }
}

static SEARCH_FILTER: AtomicUsize = AtomicUsize::new(0);
static LIBRARY_FILTER: AtomicUsize = AtomicUsize::new(0);

/// Una vista propia de Spotify, con flecha para volver (y selector arriba,
/// las que tienen filtros).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Lo que suena, sus datos y los controles.
    Now,
    Search,
    Library,
    /// Lo que suena y lo que viene.
    Queue,
    Devices,
    /// La letra, que sigue a la canción.
    Lyrics,
    /// Agregar una canción a tus playlists (o quitarla de las que la tienen).
    Add,
    /// Las playlists que tienen la canción, para quitarla.
    Remove,
    /// Lo que hay dentro de un álbum, una playlist, un artista o un podcast.
    Open,
    /// "Solo reproducir": escribes algo y Enter pone lo primero que sale.
    Play,
}

impl View {
    const ALL: [View; 10] = [
        View::Now,
        View::Search,
        View::Library,
        View::Queue,
        View::Devices,
        View::Lyrics,
        View::Add,
        View::Remove,
        View::Open,
        View::Play,
    ];

    /// El prefijo que el launcher agrega por dentro.
    pub fn prefix(self) -> &'static str {
        match self {
            View::Now => PREFIX,
            View::Search => SEARCH_PREFIX,
            View::Library => LIBRARY_PREFIX,
            View::Queue => "spqueue",
            View::Devices => "spdevices",
            View::Lyrics => "splyrics",
            View::Add => "spadd",
            View::Remove => "spremove",
            View::Open => "spopen",
            View::Play => "spplay",
        }
    }

    fn table(self) -> &'static [Filter] {
        match self {
            // Podcasts y episodios van al final.
            View::Search if options().music_only => &SEARCH_FILTERS[..SEARCH_FILTERS.len() - 2],
            View::Search => &SEARCH_FILTERS,
            View::Library => &LIBRARY_FILTERS,
            _ => &[],
        }
    }

    fn slot(self) -> &'static AtomicUsize {
        match self {
            View::Library => &LIBRARY_FILTER,
            _ => &SEARCH_FILTER,
        }
    }

    /// Los filtros del selector: (nombre, ícono). Vacío en las que no tienen.
    pub fn filters(self) -> Vec<(&'static str, &'static str)> {
        self.table()
            .iter()
            .map(|(es, en, icon, _)| (t(es, en), *icon))
            .collect()
    }

    /// El filtro elegido (índice en [`filters`](Self::filters)).
    pub fn filter(self) -> usize {
        let last = self.table().len().saturating_sub(1);
        self.slot().load(Ordering::Relaxed).min(last)
    }

    pub fn set_filter(self, index: usize) {
        if let Some(last) = self.table().len().checked_sub(1) {
            self.slot().store(index.min(last), Ordering::Relaxed);
        }
    }

    /// El filtro con el que abre la vista (Ajustes > Spotify).
    pub fn first_filter(self) -> usize {
        let kind = options().library_view;
        match self {
            View::Library => LIBRARY_FILTERS
                .iter()
                .position(|f| f.3 == Some(kind))
                .unwrap_or(0),
            _ => 0,
        }
    }

    /// El tipo de Spotify del filtro elegido (`None`: todo).
    fn kind(self) -> Option<&'static str> {
        self.table().get(self.filter())?.3
    }

    /// Texto de ayuda en la barra vacía.
    pub fn placeholder(self) -> &'static str {
        match self {
            View::Now | View::Search => {
                t("Buscar canciones, artistas, álbumes…", "Search songs, artists, albums…")
            }
            View::Library => t("Buscar en tu biblioteca…", "Search your library…"),
            View::Queue => t("Buscar en la cola…", "Search the queue…"),
            View::Devices => t("Buscar un dispositivo…", "Search for a device…"),
            View::Lyrics => t("Buscar en la letra…", "Search lyrics…"),
            View::Add | View::Remove => t("Buscar una playlist…", "Search for a playlist…"),
            View::Open => t("Buscar canciones…", "Search songs…"),
            View::Play => t("¿Qué quieres oír?", "What do you want to play?"),
        }
    }

    /// Nombre de la vista (abajo a la izquierda).
    pub fn title(self) -> &'static str {
        match self {
            View::Now => t("Ahora suena", "Now Playing"),
            View::Search => t("Buscar en Spotify", "Search Spotify"),
            View::Library => t("Tu biblioteca", "Your Library"),
            View::Queue => t("Cola de reproducción", "Queue"),
            View::Devices => t("Elegir dispositivo", "Choose Device"),
            View::Lyrics => t("Letra", "Lyrics"),
            View::Add => t("Agregar a una playlist", "Add to Playlist"),
            View::Remove => t("Quitar de una playlist", "Remove from Playlist"),
            View::Open => "Spotify",
            View::Play => t("Solo reproducir", "Just Play"),
        }
    }
}

/// ¿Es una vista de Spotify? Devuelve cuál y lo que se busca.
pub fn view_of(raw: &str) -> Option<(View, &str)> {
    View::ALL
        .into_iter()
        .find_map(|view| strip_prefix(raw, view.prefix()).map(|text| (view, text)))
        .or_else(|| strip_prefix(raw, LONG_PREFIX).map(|text| (View::Now, text)))
}

/// La sección de cada tipo en la búsqueda, como en Raycast.
fn section_of(kind: &str) -> &'static str {
    match kind {
        "artist" => t("Artistas", "Artists"),
        "track" => t("Canciones", "Songs"),
        "album" => t("Álbumes", "Albums"),
        "playlist" | "liked" => "Playlists",
        "show" => "Podcasts",
        "episode" => t("Episodios", "Episodes"),
        _ => t("Resultados", "Results"),
    }
}

/// La sección de cada tipo en tu biblioteca.
fn library_section_of(kind: &str) -> &'static str {
    match kind {
        "track" => t("Tus me gusta", "Liked Songs"),
        "episode" => t("Episodios guardados", "Saved Episodes"),
        other => section_of(other),
    }
}

/// Lo que se ve en cuadrícula, con la foto grande.
fn in_grid(kind: &str) -> bool {
    matches!(kind, "artist" | "album" | "show")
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
/// La fila de la vista del volumen (`sp vol`), con su casilla.
const VOLUME_ROW_KEY: &str = "spotify:row:volume";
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
/// Ir al álbum de una canción (de la fila, o la que suena).
const OPEN_ALBUM: u32 = 308;
const OPEN_NOW_ALBUM: u32 = 315;
/// Las canciones más conocidas del artista de la fila.
const OPEN_POPULAR: u32 = 309;
/// Guardar un álbum en tu biblioteca, o quitarlo.
const SAVE_ALBUM: u32 = 330;
const UNSAVE_ALBUM: u32 = 331;
/// Búsquedas recientes.
const SEARCH_AGAIN: u32 = 332;
const FORGET_SEARCH: u32 = 333;
const FORGET_SEARCHES: u32 = 334;
/// "Solo reproducir", "Empezar DJ" y "Copiar código para insertar".
const PLAY_FIRST: u32 = 335;
const START_DJ: u32 = 336;
const COPY_EMBED: u32 = 337;

/// Con "Cerrar al usar una acción", las que cierran el launcher.
const CLOSING: [u32; 17] = [
    PLAY_PAUSE, NEXT, PREVIOUS, SHUFFLE, REPEAT, RESTART, FORWARD, BACK, LIKE, UNLIKE, PLAY_ENTRY, QUEUE_ENTRY,
    LIKE_ENTRY, TRANSFER, TOGGLE_QUEUE, SAVE_ALBUM, UNSAVE_ALBUM,
];

/// La playlist del DJ de Spotify.
const DJ: &str = "spotify:playlist:37i9dQZF1EYkqdzj48dyYq";
/// La fila de la letra sin tiempos: el launcher la muestra como una página.
pub const SHEET_KEY: &str = "spotify:row:sheet";
/// "Canción actual": su subtítulo dice qué suena.
pub const CURRENT_KEY: &str = "spotify:current";
/// Agregar una canción de la lista a una playlist (abre la vista).
const ADD_ENTRY: u32 = 307;
/// Pausar o seguir lo primero de la cola, y saltar hasta una de las que siguen.
const TOGGLE_QUEUE: u32 = 320;
const SKIP_TO: u32 = 321;
/// Agregar la canción a la playlist de la fila (si ya está, solo se avisa).
const PICK: u32 = 322;
/// Quitar la canción de la playlist de la fila.
const DROP: u32 = 325;
/// Abrir el álbum, la playlist, el artista o el podcast de la fila.
const OPEN_ENTRY: u32 = 326;
/// Letra: ir al momento del renglón, y seguir (o no) la canción.
const SEEK_LINE: u32 = 323;
const FOLLOW: u32 = 324;

/// Verde que se lee bien en claro y en oscuro (etiquetas "Ahora", "Sonando aquí"…).
const GREEN: u32 = 0x16A34A;

/// Cuánto adelantan o atrasan los comandos de 15 segundos.
const SKIP: Duration = Duration::from_secs(15);
/// Separador de los datos de la canción en el pedido de la letra.
const SEP: char = '\u{1f}';

/// Lo que muestra un modo con lista (`sp biblioteca`, `sp letra`…).
#[derive(Clone)]
enum ListState {
    Loading,
    Entries(Vec<Entry>),
    Lines(Vec<Line>),
    Playlists(Picker),
    About(About),
    /// ¿Está en "Tus me gusta"?
    Liked(bool),
    Failed(String),
}

/// Una canción: (uri, título).
type Song = (String, String);

/// Lo que la cuenta dice de la canción que suena.
#[derive(Clone, Default, PartialEq)]
pub struct About {
    uri: String,
    /// ¿Está en "Tus me gusta"? (`None`: no se sabe.)
    pub liked: Option<bool>,
    /// Tus playlists que la tienen: nombre y foto (el enlace de la imagen o,
    /// al pedirla con [`SpotifyControl::about`], el archivo ya bajado).
    pub playlists: Vec<(String, Option<String>)>,
    /// Todavía se están revisando.
    pub checking: bool,
}

/// Las playlists a las que se puede agregar una canción.
#[derive(Clone)]
struct Picker {
    song: Song,
    list: Vec<Entry>,
    /// ¿Ya tiene la canción? (Por el uri de la playlist; se van revisando.)
    has: HashMap<String, bool>,
    /// Ya se revisaron todas.
    done: bool,
}

/// La letra que se está viendo, para seguir la canción.
#[derive(Default)]
struct Follow {
    req: String,
    lines: Vec<Line>,
    /// El renglón marcado como el que suena.
    active: Option<usize>,
    /// Se dejó de seguir (moviste la selección o lo apagaste).
    off: bool,
    /// Hay algo escrito en la barra: no se mueve la selección.
    filtered: bool,
    /// La fila que se eligió sola la última vez.
    followed: Option<String>,
}

/// Avisa algo con el launcher cerrado.
type Notify = Box<dyn Fn(&str) + Send + Sync>;

/// La letra sin tiempos, para verla entera.
#[derive(Clone, Default, PartialEq)]
pub struct Sheet {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub text: String,
}

/// Las búsquedas recientes, la última primero.
#[derive(Default)]
struct Recent {
    list: Vec<String>,
    /// La que se guarda si la dejas escrita un momento, como en Raycast.
    waiting: Option<(String, std::time::Instant)>,
}

impl Recent {
    /// Guarda la que esperaba. `true`: cambió la lista.
    fn settle(&mut self) -> bool {
        let ready = self.waiting.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(3));
        if !ready {
            return false;
        }
        self.waiting.take().is_some_and(|(text, _)| self.add(text))
    }

    fn add(&mut self, text: String) -> bool {
        if self.list.first() == Some(&text) {
            return false;
        }
        let same = text.to_lowercase();
        self.list.retain(|t| t.to_lowercase() != same);
        self.list.insert(0, text);
        self.list.truncate(50);
        true
    }
}

enum Job {
    /// Leer Spotify ya y contestar con lo que suena.
    Read(Sender<NowPlaying>),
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
    follow: Mutex<Follow>,
    /// Para qué canción se abre la vista de playlists (`None`: la que suena):
    /// la que se acaba de pedir y la de la vista abierta.
    next_song: Mutex<Option<Song>>,
    song: Mutex<Option<Song>>,
    /// Lo que se acaba de pedir abrir, y lo de la vista abierta.
    next_opened: Mutex<Option<Entry>>,
    opened: Mutex<Option<Entry>>,
    /// Las canciones de cada playlist revisada (su versión y, para que ocupen
    /// poco, solo un número por canción).
    songs_in: Mutex<HashMap<String, (String, HashSet<u64>)>>,
    /// Hay un salto en la cola o un cambio en una playlist en camino.
    busy: AtomicBool,
    /// Cómo salió lo que se hizo en segundo plano.
    notice: Mutex<Option<Result<Outcome, String>>>,
    /// Los álbumes que se sabe si están en tu biblioteca.
    saved: Mutex<HashMap<String, bool>>,
    /// Las fotos grandes ya pedidas.
    covers: Mutex<HashSet<String>>,
    recent: Mutex<Recent>,
    sheet: Mutex<Option<Sheet>>,
    /// Lo que se carga al abrir el menú junto al reloj.
    menu: Mutex<menu::Data>,
    menu_cv: Condvar,
    /// Cómo avisar con el launcher cerrado.
    notify: OnceLock<Notify>,
}

/// Suelta `busy` al terminar, pase lo que pase.
struct Busy(Arc<Inner>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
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
            follow: Mutex::new(Follow::default()),
            next_song: Mutex::new(None),
            song: Mutex::new(None),
            next_opened: Mutex::new(None),
            opened: Mutex::new(None),
            songs_in: Mutex::new(HashMap::new()),
            busy: AtomicBool::new(false),
            notice: Mutex::new(None),
            saved: Mutex::new(HashMap::new()),
            covers: Mutex::new(HashSet::new()),
            recent: Mutex::new(Recent { list: read_searches(art_dir.as_deref()), waiting: None }),
            sheet: Mutex::new(None),
            menu: Mutex::new(menu::Data::default()),
            menu_cv: Condvar::new(),
            notify: OnceLock::new(),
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

    /// Como [`Self::now`], pero recién leído de Windows (con el launcher
    /// cerrado, lo guardado puede ser de una canción anterior).
    fn now_fresh(&self) -> NowPlaying {
        let (tx, rx) = std::sync::mpsc::channel();
        self.post(Job::Read(tx));
        rx.recv_timeout(Duration::from_millis(600)).unwrap_or_else(|_| self.now())
    }

    /// La canción que se está viendo, en la cuenta (aunque esté en pausa).
    fn song(&self, api: &Api) -> Result<Option<Entry>, ApiError> {
        let np = self.now_fresh();
        if np.running && !np.title.is_empty() {
            api.find(&np.title, &np.artist, &np.album)
        } else {
            api.current()
        }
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

    /// Vuelve a pedir `req` sin quitar lo que ya se ve.
    fn reload(&self, req: &str) {
        let shown = self.inner.lists.lock().is_ok_and(|lists| {
            lists.get(req).is_some_and(|s| !matches!(s, ListState::Loading))
        });
        if shown && let Ok(tx) = self.inner.lists_tx.lock() {
            let _ = tx.send(req.to_string());
        }
    }

    /// Se entró a una vista: lo que cambia solo (la cola, los dispositivos,
    /// tus playlists) se vuelve a pedir.
    pub fn open_view(&self, view: View) {
        let forget = match view {
            View::Now => {
                // Se sigue viendo lo de antes mientras llega lo nuevo.
                let about: Vec<String> = self.inner.lists.lock().map_or(Vec::new(), |lists| {
                    lists.keys().filter(|k| k.starts_with("about:")).cloned().collect()
                });
                about.iter().for_each(|req| self.reload(req));
                return;
            }
            View::Queue => "queue",
            View::Devices => "devices",
            View::Add | View::Remove => {
                let next = self.inner.next_song.lock().ok().and_then(|mut s| s.take());
                if let Ok(mut song) = self.inner.song.lock() {
                    *song = next;
                }
                "picker:"
            }
            View::Lyrics => {
                self.reset_follow();
                return;
            }
            View::Open => {
                if let Some(next) = self.inner.next_opened.lock().ok().and_then(|mut e| e.take())
                    && let Ok(mut opened) = self.inner.opened.lock()
                {
                    *opened = Some(next);
                }
                return;
            }
            View::Search | View::Library | View::Play => return,
        };
        if let Ok(mut lists) = self.inner.lists.lock() {
            lists.retain(|req, _| !req.starts_with(forget));
        }
    }

    /// Lo que está abierto en la vista `View::Open`.
    pub fn opened(&self) -> Option<Entry> {
        self.inner.opened.lock().ok()?.clone()
    }

    /// Vuelve a abrir `entry` al entrar a la vista `View::Open` (al volver).
    pub fn open_next(&self, entry: Option<Entry>) {
        if let Ok(mut next) = self.inner.next_opened.lock() {
            *next = entry;
        }
    }

    /// El nombre de la vista (abajo) y la ayuda de la barra. En `View::Open`
    /// dependen de lo que se abrió.
    pub fn view_texts(&self, view: View) -> (String, &'static str) {
        match self.opened().filter(|_| view == View::Open) {
            Some(e) => (
                e.title,
                match e.kind.as_str() {
                    "artist" => t("Buscar álbumes…", "Search albums…"),
                    "show" => t("Buscar episodios…", "Search episodes…"),
                    _ => view.placeholder(),
                },
            ),
            None => (view.title().to_string(), view.placeholder()),
        }
    }

    /// Limpia las listas en caché (p. ej. al cambiar de idioma en vivo para
    /// regenerar contadores, nombres de dispositivos y mensajes de error).
    pub fn clear_cache(&self) {
        if let Ok(mut lists) = self.inner.lists.lock() {
            lists.clear();
        }
        self.inner.changed.store(true, Ordering::Release);
    }

    /// Lo que la cuenta dice de lo que suena (`None`: no hay cuenta, o
    /// todavía no llega).
    pub fn about(&self, np: &NowPlaying) -> Option<About> {
        let dir = self.inner.art_dir.as_deref().filter(|d| Api::connected(d));
        let lists = self.inner.lists.lock().ok()?;
        let Some(ListState::About(about)) = lists.get(&about_req(np)) else {
            return None;
        };
        let mut about = about.clone();
        for (_, image) in &mut about.playlists {
            *image = image.as_deref().and_then(|url| cached_thumb(dir, url));
        }
        dir.map(|_| about)
    }

    /// Le diste (o quitaste) "me gusta" a lo que suena.
    fn mark_liked(&self, liked: bool) {
        if let Ok(mut lists) = self.inner.lists.lock() {
            for state in lists.values_mut() {
                match state {
                    ListState::About(about) => about.liked = Some(liked),
                    ListState::Liked(now) => *now = liked,
                    _ => {}
                }
            }
        }
        self.inner.changed.store(true, Ordering::Release);
    }

    fn reset_follow(&self) {
        if let Ok(mut follow) = self.inner.follow.lock() {
            *follow = Follow::default();
        }
    }

    /// ¿La canción ya va en otro renglón de la letra que se ve?
    pub fn lyric_moved(&self) -> bool {
        let Ok(follow) = self.inner.follow.lock() else {
            return false;
        };
        !follow.lines.is_empty()
            && lyrics::active(&follow.lines, self.now().position_now()) != follow.active
    }

    /// Seguir la letra: la clave del renglón que hay que elegir, si cambió.
    /// `selected` es la fila elegida: si la moviste, se deja de seguir.
    pub fn follow_lyrics(&self, selected: Option<&str>) -> Option<String> {
        self.inner.follow.lock().ok()?.step(selected)
    }

    /// Cómo avisar lo que pasa con el launcher cerrado (desde el menú junto al
    /// reloj, o con "Cerrar al usar una acción").
    pub fn on_notify(&self, notify: impl Fn(&str) + Send + Sync + 'static) {
        let _ = self.inner.notify.set(Box::new(notify));
    }

    fn notify(&self, text: &str) {
        if let Some(notify) = self.inner.notify.get().filter(|_| !text.is_empty()) {
            notify(text);
        }
    }

    /// ¿La vista se muestra en cuadrícula? (Artistas, álbumes y podcasts.)
    pub fn grid(&self, view: View, text: &str) -> bool {
        match view {
            View::Search => !text.trim().is_empty() && view.kind().is_some_and(in_grid),
            View::Library => view.kind().is_some_and(in_grid),
            View::Open => self.opened().is_some_and(|e| e.kind == "artist"),
            _ => false,
        }
    }

    /// La letra sin tiempos de la fila [`SHEET_KEY`].
    pub fn sheet(&self) -> Option<Sheet> {
        self.inner.sheet.lock().ok()?.clone()
    }

    /// Baja las fotos grandes de `entries` que falten, mientras se esté viendo `req`.
    fn need_covers(&self, req: &str, entries: &[Entry]) {
        let (Some(dir), Ok(mut asked)) = (self.inner.art_dir.clone(), self.inner.covers.lock()) else {
            return;
        };
        let queue: std::collections::VecDeque<String> = entries
            .iter()
            .filter_map(|e| e.cover.as_ref())
            .filter(|url| cached_thumb(Some(&dir), url).is_none() && asked.insert(url.to_string()))
            .cloned()
            .collect();
        drop(asked);
        let workers = queue.len().min(6);
        let queue = Arc::new(Mutex::new(queue));
        for _ in 0..workers {
            let (queue, inner, dir, req) = (queue.clone(), self.inner.clone(), dir.clone(), req.to_string());
            let _ = std::thread::Builder::new().name("spotify-covers".into()).spawn(move || {
                let client = Api::new(&dir);
                loop {
                    let Some(url) = queue.lock().ok().and_then(|mut q| q.pop_front()) else {
                        return;
                    };
                    let seen = inner.wanted.lock().is_ok_and(|w| *w == req);
                    if seen && client.thumbnail(&url).is_some() {
                        inner.changed.store(true, Ordering::Release);
                    } else if !seen && let Ok(mut asked) = inner.covers.lock() {
                        // Se dejó de ver: se pide otra vez cuando vuelva.
                        asked.remove(&url);
                    }
                }
            });
        }
    }

    /// Anota la búsqueda: si se queda escrita un momento, pasa a las recientes.
    fn note_search(&self, text: &str) {
        if text.chars().count() > 3
            && let Ok(mut recent) = self.inner.recent.lock()
            && recent.waiting.as_ref().is_none_or(|(waiting, _)| waiting != text)
        {
            recent.waiting = Some((text.to_string(), std::time::Instant::now()));
        }
    }

    /// Quita una búsqueda reciente (`None`: todas).
    fn forget_search(&self, text: Option<&str>) {
        let Ok(mut recent) = self.inner.recent.lock() else {
            return;
        };
        // La que esperaba guardarse volvería a salir.
        if text.is_none_or(|t| recent.waiting.as_ref().is_some_and(|(w, _)| w.eq_ignore_ascii_case(t))) {
            recent.waiting = None;
        }
        recent.list.retain(|t| text.is_some_and(|gone| t != gone));
        write_searches(self.inner.art_dir.as_deref(), &recent.list);
    }

    /// Cómo salió lo último que se hizo en segundo plano.
    pub fn take_notice(&self) -> Option<Result<Outcome, String>> {
        self.inner.notice.lock().ok()?.take()
    }

    /// Hace algo con la cuenta sin frenar el launcher; `run` devuelve el
    /// aviso. De a uno: dos saltos en la cola a la vez se sumarían.
    fn background(
        &self,
        doing: String,
        run: impl FnOnce(&SpotifyControl, &Api) -> Result<Outcome, ApiError> + Send + 'static,
    ) -> Result<Outcome, String> {
        let dir = self.inner.art_dir.clone().ok_or(t(
            "No se encontró la carpeta de caché",
            "Cache folder not found",
        ))?;
        if !Api::connected(&dir) {
            return Err(ApiError::NotConnected.message());
        }
        if self.inner.busy.swap(true, Ordering::AcqRel) {
            return Ok(Outcome::Warn(
                t("Un momento, aún va lo anterior…", "Just a moment, previous action is still running…")
                    .into(),
            ));
        }
        let busy = Busy(self.inner.clone());
        let control = self.clone();
        let closes = options().close_on_action;
        std::thread::Builder::new()
            .name("spotify-do".into())
            .spawn(move || {
                let busy = busy;
                let result = run(&control, &Api::new(&dir)).map_err(|e| e.message());
                if closes {
                    // El launcher ya se cerró: solo se avisa si algo no salió.
                    if let Err(text) | Ok(Outcome::Warn(text)) = &result {
                        control.notify(text);
                    }
                } else if let Ok(mut notice) = busy.0.notice.lock() {
                    *notice = Some(result);
                }
                busy.0.changed.store(true, Ordering::Release);
            })
            .map_err(|e| {
                if i18n::is_en() {
                    format!("Action failed: {e}")
                } else {
                    format!("No se pudo: {e}")
                }
            })?;
        Ok(if closes { Outcome::Hide } else { Outcome::Working(doing) })
    }

    /// Salta en la cola hasta `uri`, que en la lista que viste (`listed`)
    /// estaba en `position`. Spotify no deja ir directo: se pasa de canción
    /// varias veces seguidas, y así el resto de la cola no se pierde.
    fn jump(&self, api: &Api, uri: &str, title: &str, position: usize, listed: &[String]) -> Result<Outcome, ApiError> {
        let skips = position_now(&queue_uris(&api.queue()?), uri, position, listed)
            .map_err(|e| ApiError::Other(e.into()))?;
        if skips > 0 {
            match api.skip_next() {
                Ok(()) => {
                    let left = AtomicUsize::new(skips - 1);
                    let dir = self.inner.art_dir.as_deref();
                    std::thread::scope(|s| {
                        for _ in 0..(skips - 1).min(6) {
                            s.spawn(|| {
                                let Some(api) = dir.map(Api::new) else { return };
                                while left
                                    .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
                                    .is_ok()
                                {
                                    let _ = api.skip_next();
                                }
                            });
                        }
                    });
                }
                // Sin Premium (o en un aparato que no se deja): con el control
                // de Windows, de a una.
                Err(ApiError::Premium | ApiError::NoDevice) if self.now().running => {
                    for _ in 0..skips {
                        self.send(Command::Next);
                        std::thread::sleep(Duration::from_millis(300));
                    }
                }
                Err(e) => return Err(e),
            }
        }
        // Spotify tarda un poco en contar dónde quedó.
        let mut reached = false;
        for attempt in 0..12 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(300));
            }
            if api.queue().is_ok_and(|q| q.first().is_some_and(|e| e.flag && e.uri == uri)) {
                reached = true;
                break;
            }
        }
        self.force_refresh();
        self.reload("queue");
        if reached {
            Ok(Outcome::Message(if i18n::is_en() {
                format!("Playing “{title}”")
            } else {
                format!("Reproduciendo «{title}»")
            }))
        } else {
            Err(ApiError::Other(if i18n::is_en() {
                format!("Couldn't confirm jump to “{title}”")
            } else {
                format!("No se pudo confirmar el salto a «{title}»")
            }))
        }
    }

    /// Quita la canción de la playlist.
    fn drop_from(&self, api: &Api, song: &Song, playlist: &Entry) -> Result<Outcome, ApiError> {
        let (uri, title) = song;
        let snapshot = api.remove_from_playlist(playlist_id(&playlist.uri), uri)?;
        self.mark(playlist, uri, snapshot, false);
        Ok(Outcome::Message(if i18n::is_en() {
            format!("Removed “{title}” from “{}”", playlist.title)
        } else {
            format!("«{title}» quitada de «{}»", playlist.title)
        }))
    }

    /// Agrega la canción a la playlist. Si ya está, no la toca: solo lo dice.
    fn add_to(&self, api: &Api, song: &Song, playlist: &Entry, known: Option<bool>) -> Result<Outcome, ApiError> {
        let (uri, title) = song;
        // Todavía no se había revisado: se mira antes, para no repetirla.
        if known.is_none() && self.contains(api, playlist, uri, || false)? == Some(true) {
            self.mark(playlist, uri, playlist.snapshot.clone(), true);
            return Ok(already_in(title, playlist));
        }
        let snapshot = api.add_to_playlist(playlist_id(&playlist.uri), uri)?;
        self.mark(playlist, uri, snapshot, true);
        Ok(Outcome::Message(if i18n::is_en() {
            format!("Added “{title}” to “{}”", playlist.title)
        } else {
            format!("«{title}» agregada a «{}»", playlist.title)
        }))
    }

    /// ¿La playlist tiene la canción? Solo se vuelve a leer si cambió.
    /// `None`: se dejó a medias porque `stop` dijo que sí.
    fn contains(&self, api: &Api, playlist: &Entry, uri: &str, stop: impl Fn() -> bool) -> Result<Option<bool>, ApiError> {
        if let Ok(songs) = self.inner.songs_in.lock()
            && let Some((snapshot, set)) = songs.get(&playlist.uri)
            && !snapshot.is_empty()
            && *snapshot == playlist.snapshot
        {
            return Ok(Some(set.contains(&hash(uri))));
        }
        let Some(uris) = api.playlist_uris(playlist_id(&playlist.uri), stop)? else {
            return Ok(None);
        };
        let set: HashSet<u64> = uris.iter().map(|u| hash(u)).collect();
        let found = set.contains(&hash(uri));
        if let Ok(mut songs) = self.inner.songs_in.lock() {
            songs.insert(playlist.uri.clone(), (playlist.snapshot.clone(), set));
        }
        Ok(Some(found))
    }

    /// Deja anotado si la playlist tiene la canción (y su versión nueva).
    fn mark(&self, playlist: &Entry, uri: &str, snapshot: String, inside: bool) {
        if let Ok(mut songs) = self.inner.songs_in.lock()
            && let Some((version, set)) = songs.get_mut(&playlist.uri)
        {
            *version = snapshot.clone();
            if inside {
                set.insert(hash(uri));
            } else {
                set.remove(&hash(uri));
            }
        }
        if let Ok(mut lists) = self.inner.lists.lock() {
            for state in lists.values_mut() {
                if let ListState::Playlists(p) = state
                    && p.song.0 == uri
                {
                    p.has.insert(playlist.uri.clone(), inside);
                    if let Some(e) = p.list.iter_mut().find(|e| e.uri == playlist.uri) {
                        e.snapshot = snapshot.clone();
                    }
                }
            }
        }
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
            // Lo de la canción que suena se queda: se vuelve a pedir al
            // abrir la vista, sin que parpadee.
            lists.retain(|_, state| matches!(state, ListState::About(_)));
        }
    }

    /// Al poner algo a sonar cambian la cola y los dispositivos; lo demás
    /// (lo que estás viendo) se queda.
    fn clear_playing(&self) {
        if let Ok(mut lists) = self.inner.lists.lock() {
            lists.retain(|req, _| req != "queue" && req != "devices");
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

impl Follow {
    fn step(&mut self, selected: Option<&str>) -> Option<String> {
        if let Some(followed) = &self.followed
            && selected.is_some_and(|s| s != followed)
        {
            self.off = true;
            self.followed = None;
        }
        if self.off || self.filtered {
            return None;
        }
        // Antes del primer renglón, la lista espera arriba.
        let i = self.active.unwrap_or(0);
        let key = lyric_key(i, self.lines.get(i)?);
        let changed = self.followed.as_ref() != Some(&key);
        self.followed = Some(key.clone());
        changed.then_some(key)
    }
}

/// La clave de un renglón de la letra: su número y cuándo se canta (en ms).
fn lyric_key(i: usize, line: &Line) -> String {
    let at = line.at.map(|at| at.as_millis().to_string()).unwrap_or_default();
    format!("spotify:row:lyric:{i}:{at}")
}

/// Los uris de la cola; el primero es lo que suena (vacío si no suena nada).
fn queue_uris(queue: &[Entry]) -> Vec<String> {
    let mut uris: Vec<String> = queue.iter().map(|e| e.uri.clone()).collect();
    if !queue.first().is_some_and(|e| e.flag) {
        uris.insert(0, String::new());
    }
    uris
}

/// Dónde está ahora en la cola (`fresh`) la canción que en la lista que viste
/// (`listed`) estaba en `position`: la cola pudo avanzar mientras tanto. Se
/// comparan las dos listas para no confundirla con otra vez que esté.
fn position_now(fresh: &[String], uri: &str, position: usize, listed: &[String]) -> Result<usize, &'static str> {
    let gone = t(
        "Esa canción ya no está en la cola. Ctrl+R la actualiza",
        "That song is no longer in the queue. Press Ctrl+R to refresh",
    );
    let shift = (0..listed.len()).find(|s| {
        let rest = &listed[*s..];
        rest.len().min(fresh.len()) >= listed.len().min(2) && rest.iter().zip(fresh).all(|(a, b)| a == b)
    });
    if let Some(shift) = shift {
        let now = position.checked_sub(shift).ok_or(gone)?;
        return if fresh.get(now).is_some_and(|u| u == uri) { Ok(now) } else { Err(gone) };
    }
    let mut copies = fresh.iter().enumerate().filter(|(_, u)| *u == uri).map(|(i, _)| i);
    match (copies.next(), copies.next()) {
        (Some(i), None) => Ok(i),
        (None, _) => Err(gone),
        _ => Err(t(
            "La cola cambió y esa canción está varias veces. Ctrl+R la actualiza",
            "The queue changed and that song appears multiple times. Press Ctrl+R to refresh",
        )),
    }
}

fn searches_file(dir: Option<&Path>) -> Option<PathBuf> {
    Some(dir?.join("busquedas.txt"))
}

fn read_searches(dir: Option<&Path>) -> Vec<String> {
    let text = searches_file(dir).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

fn write_searches(dir: Option<&Path>, list: &[String]) {
    if let Some(file) = searches_file(dir) {
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(file, list.join("\n"));
    }
}

/// Averigua cuáles de los álbumes de `entries` están en tu biblioteca.
fn check_saved(client: &Api, entries: &[Entry], inner: &Inner) {
    let unknown: Vec<String> = {
        let Ok(saved) = inner.saved.lock() else { return };
        let albums = entries.iter().filter(|e| e.kind == "album" && !saved.contains_key(&e.uri));
        albums.map(|e| e.uri.clone()).collect()
    };
    if unknown.is_empty() {
        return;
    }
    if let Ok(found) = client.saved_all(&unknown)
        && let Ok(mut saved) = inner.saved.lock()
    {
        saved.extend(unknown.into_iter().zip(found));
        inner.changed.store(true, Ordering::Release);
    }
}

fn work(rx: Receiver<Job>, inner: Arc<Inner>, art_dir: Option<PathBuf>) {
    // WinRT necesita COM iniciado en el hilo.
    // SAFETY: se inicia una vez en este hilo, que vive lo que dura la app.
    #[cfg(windows)]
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
                Job::Refresh | Job::Read(_) => {}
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
        for job in &jobs {
            if let Job::Read(reply) = job {
                let _ = reply.send(now.clone());
            }
        }
        if let Ok(mut recent) = inner.recent.lock()
            && recent.settle()
        {
            write_searches(art_dir.as_deref(), &recent.list);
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
        store(match lyrics::fetch(title, artist, album, seconds) {
            Ok(lines) => ListState::Lines(lines),
            Err(e) => ListState::Failed(e),
        });
        return;
    }
    let Some(dir) = dir else {
        store(ListState::Failed(
            t("No se encontró la carpeta de caché", "Cache folder not found").into(),
        ));
        return;
    };
    let client = Api::new(dir);
    if req.starts_with("picker:") {
        if let Err(e) = load_picker(&client, req, inner, dir, &stale) {
            store(ListState::Failed(e.message()));
        }
        return;
    }
    if let Some((kind, uri)) = req.strip_prefix("open:").and_then(|r| r.split_once(':')) {
        return load_open(&client, req, (kind, uri), inner, dir, &stale, &store);
    }
    if let Some(song) = req.strip_prefix("liked:") {
        let (title, artist) = song.split_once(SEP).unwrap_or((song, ""));
        let album = shown(inner, title).album;
        let track = client.find(title, artist, &album).ok().flatten();
        if let Some(liked) = track.and_then(|t| client.saved(&t.uri).ok()) {
            store(ListState::Liked(liked));
        }
        return;
    }
    if req.starts_with("about:") {
        let known = inner.lists.lock().ok().and_then(|lists| match lists.get(req) {
            Some(ListState::About(about)) => Some(about.clone()),
            _ => None,
        });
        // Sin respuesta (suena en otro lado, sin internet…): no se sabe.
        let mut about = known.unwrap_or_default();
        let done = load_about(&client, req, &mut about, inner, dir, &stale).unwrap_or(true);
        about.checking = false;
        if done {
            store_about(req, about, inner);
        } else if let Ok(mut lists) = inner.lists.lock() {
            lists.remove(req);
        }
        return;
    }
    let result = match req {
        "queue" => client.queue(),
        "devices" => client.devices(),
        "libraryview" => client.library_full(),
        _ => match req.strip_prefix("search:").and_then(|r| r.split_once(':')) {
            Some((kind, text)) => client.search(text, (kind != "all").then_some(kind)),
            None => return,
        },
    };
    match result {
        Ok(entries) => {
            if req == "libraryview"
                && let Ok(mut saved) = inner.saved.lock()
            {
                saved.extend(entries.iter().filter(|e| e.kind == "album").map(|e| (e.uri.clone(), true)));
            }
            let albums: Vec<Entry> = entries.iter().filter(|e| e.kind == "album").cloned().collect();
            // Lo que va en cuadrícula pide sus fotos grandes al mostrarse.
            let grid = req.strip_prefix("search:").is_some_and(|r| in_grid(r.split(':').next().unwrap_or("")));
            let show = |entries: Vec<Entry>| {
                let urls = if grid { Vec::new() } else { missing_thumbs(&entries, dir) };
                store(ListState::Entries(entries));
                // Las carátulas, después y en paralelo: la lista ya se ve, y
                // cada una aparece apenas llega (antes bajaban de a una y se
                // mostraban todas juntas al final).
                fetch_thumbs(urls, req, 60, inner, dir);
            };
            let playing = || {
                let now = inner.state.lock().map(|s| s.clone()).unwrap_or_default();
                now.playing.then_some(now.title).filter(|t| !t.is_empty())
            };
            let first = entries.first().map(|e| e.title.clone());
            show(entries);
            if !stale() {
                check_saved(&client, &albums, inner);
            }
            // Al cambiar de canción Windows lo sabe antes que la cuenta: si
            // la cola viene atrasada, se vuelve a mirar un par de veces.
            if req == "queue" {
                for _ in 0..3 {
                    if stale() || playing().is_none_or(|t| Some(t) == first) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(600));
                    if let Ok(entries) = client.queue()
                        && entries.first().map(|e| &e.title) != first.as_ref()
                    {
                        show(entries);
                        return;
                    }
                }
            }
        }
        Err(e) => store(ListState::Failed(e.message())),
    }
}

/// Lo que hay dentro de algo (`what`: su tipo y su uri). Llega por páginas: la
/// lista se ve con la primera y va creciendo, mientras la estés viendo.
fn load_open(
    client: &Api,
    req: &str,
    what: (&str, &str),
    inner: &Arc<Inner>,
    dir: &Path,
    stale: &dyn Fn() -> bool,
    store: &dyn Fn(ListState),
) {
    let (kind, uri) = what;
    // De un artista, 100 álbumes (son 10 pedidos); de lo demás, 500.
    let max = if kind == "artist" { 100 } else { 500 };
    let mut all: Vec<Entry> = Vec::new();
    let parent = inner.opened.lock().ok().and_then(|o| o.clone()).filter(|e| e.uri == uri);
    // Las fotos que faltan: las de la lista y la de lo que se abrió.
    let thumbs = |all: &[Entry]| {
        let with_parent: Vec<Entry> = parent.iter().chain(all).cloned().collect();
        fetch_thumbs(missing_thumbs(&with_parent, dir), req, max, inner, dir);
    };
    for page in 0.. {
        if stale() {
            // A medias no se guarda: al volver se pide otra vez.
            if let Ok(mut lists) = inner.lists.lock() {
                lists.remove(req);
            }
            return;
        }
        let found = if kind == "popular" {
            let name = parent.as_ref().map_or("", |e| e.title.as_str());
            client.popular(playlist_id(uri), name).map(|list| (list, false))
        } else {
            client.inside(kind, playlist_id(uri), page)
        };
        let more = match found {
            Ok((entries, more)) => {
                all.extend(entries);
                more
            }
            Err(e) if page == 0 => return store(ListState::Failed(e.message())),
            // Se queda con lo que alcanzó a llegar.
            Err(_) => break,
        };
        store(ListState::Entries(all.clone()));
        let last = !more || all.len() >= max;
        if kind == "artist" {
            // Van en cuadrícula: sus fotos grandes se piden al mostrarse.
            check_saved(client, &all, inner);
        } else if page == 0 || last {
            thumbs(&all);
        }
        if last {
            break;
        }
    }
}

/// Deja `about` como lo de la canción que suena (y olvida las anteriores).
fn store_about(req: &str, about: About, inner: &Inner) {
    if let Ok(mut lists) = inner.lists.lock() {
        lists.retain(|_, state| !matches!(state, ListState::About(_)));
        lists.insert(req.to_string(), ListState::About(about));
    }
    inner.changed.store(true, Ordering::Release);
}

/// ¿Te gusta lo que suena y en cuáles de tus playlists está? `Ok(false)`: se
/// dejó a medias porque ya no se está viendo.
fn load_about(
    client: &Api,
    req: &str,
    about: &mut About,
    inner: &Arc<Inner>,
    dir: &Path,
    stale: &dyn Fn() -> bool,
) -> Result<bool, ApiError> {
    let song = &req["about:".len()..];
    let (title, artist) = song.split_once(SEP).unwrap_or((song, ""));
    let np = shown(inner, title);
    // Al cambiar de canción, la cuenta lo sabe un momento después que Windows.
    let mut track = None;
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(600));
        }
        if stale() {
            return Ok(false);
        }
        track = client.current()?.filter(|t| t.title == title);
        if track.is_some() || !np.playing {
            break;
        }
    }
    if track.is_none() {
        track = client.find(title, artist, &np.album)?;
    }
    let Some(track) = track.filter(|t| t.uri.starts_with("spotify:track:")) else {
        return Ok(true);
    };
    about.uri = track.uri;
    about.liked = client.saved(&about.uri).ok();
    about.checking = true;
    store_about(req, about.clone(), inner);

    let control = SpotifyControl { inner: inner.clone() };
    let list = client.editable_playlists()?;
    let mut found = Vec::new();
    for playlist in &list {
        match control.contains(client, playlist, &about.uri, stale) {
            Ok(Some(true)) => found.push(playlist.clone()),
            Ok(None) => return Ok(false),
            _ => {}
        }
    }
    fetch_thumbs(missing_thumbs(&found, dir), req, 60, inner, dir);
    about.playlists = found.into_iter().map(|e| (e.title, e.image)).collect();
    // Pudiste darle "me gusta" mientras se revisaba.
    if let Some(ListState::About(now)) = inner.lists.lock().ok().and_then(|l| l.get(req).cloned()) {
        about.liked = now.liked;
    }
    Ok(true)
}

/// Lo que muestra Windows, si todavía es la canción `title`.
fn shown(inner: &Inner, title: &str) -> NowPlaying {
    let now = inner.state.lock().map(|s| s.clone()).unwrap_or_default();
    if now.title == title { now } else { NowPlaying::default() }
}

/// El pedido de lo que la cuenta dice de lo que suena.
fn about_req(np: &NowPlaying) -> String {
    format!("about:{}{SEP}{}", np.title, np.artist)
}

/// Tus playlists, y luego, una por una, si ya tienen la canción.
fn load_picker(
    client: &Api,
    req: &str,
    inner: &Arc<Inner>,
    dir: &Path,
    stale: &dyn Fn() -> bool,
) -> Result<(), ApiError> {
    let chosen = inner.song.lock().ok().and_then(|s| s.clone());
    let song = match chosen {
        Some(song) => song,
        None => SpotifyControl { inner: inner.clone() }
            .song(client)?
            .filter(|t| t.uri.starts_with("spotify:track:"))
            .map(|t| (t.uri, t.title))
            .ok_or_else(|| {
                ApiError::Other(
                    t(
                        "No suena ninguna canción en tu cuenta",
                        "No song is playing in your account",
                    )
                    .into(),
                )
            })?,
    };
    let list = client.editable_playlists()?;
    let put = |run: &mut dyn FnMut(&mut Picker)| {
        if let Ok(mut lists) = inner.lists.lock()
            && let Some(ListState::Playlists(picker)) = lists.get_mut(req)
            && picker.song == song
        {
            run(picker);
        }
        inner.changed.store(true, Ordering::Release);
    };
    if let Ok(mut lists) = inner.lists.lock() {
        let picker = Picker {
            song: song.clone(),
            list: list.clone(),
            has: HashMap::new(),
            done: list.is_empty(),
        };
        lists.insert(req.to_string(), ListState::Playlists(picker));
    }
    inner.changed.store(true, Ordering::Release);
    fetch_thumbs(missing_thumbs(&list, dir), req, 60, inner, dir);
    let control = SpotifyControl { inner: inner.clone() };
    for playlist in &list {
        match control.contains(client, playlist, &song.0, stale) {
            // Lo que se cambió a mano mientras tanto manda.
            Ok(Some(found)) => put(&mut |p| {
                p.has.entry(playlist.uri.clone()).or_insert(found);
            }),
            Ok(None) => {
                // Se cerró la vista a medias: la próxima vez se sigue.
                if let Ok(mut lists) = inner.lists.lock() {
                    lists.remove(req);
                }
                return Ok(());
            }
            Err(_) => {} // esa queda sin saber
        }
    }
    put(&mut |p| p.done = true);
    Ok(())
}

/// Las carátulas de `entries` que aún no se han bajado.
fn missing_thumbs(entries: &[Entry], dir: &Path) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for url in entries.iter().filter_map(|e| e.image.as_ref()) {
        if !urls.contains(url) && cached_thumb(Some(dir), url).is_none() {
            urls.push(url.clone());
        }
    }
    urls
}

/// Descarga las carátulas `urls` con varios hilos a la vez (en el orden de
/// la lista: primero las de arriba) y avisa por cada una que llega. Si ya
/// se pidió otra lista, deja de bajar las que faltan.
fn fetch_thumbs(urls: Vec<String>, req: &str, max: usize, inner: &Arc<Inner>, dir: &Path) {
    const THREADS: usize = 6;
    if urls.is_empty() {
        return;
    }
    let queue = Arc::new(Mutex::new(
        urls.into_iter().take(max).collect::<std::collections::VecDeque<_>>(),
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
    let path = dir?.join("thumbs").join(format!("{:016x}.jpg", hash(url)));
    path.is_file().then(|| path.to_string_lossy().into_owned())
}

/// Un número por texto (FNV-1a).
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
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
#[cfg(not(windows))]
fn open_uri(uri: &str) -> Result<(), String> {
    vermar_core::os::open(uri)
}

/// Abre la app de Spotify (o un `spotify:` en ella).
#[cfg(windows)]
fn open_uri(uri: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("explorer.exe")
        .arg(uri)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            if i18n::is_en() {
                format!("Couldn't open Spotify: {e}")
            } else {
                format!("No se pudo abrir Spotify: {e}")
            }
        })
}

fn open_spotify() -> Result<(), String> {
    open_uri("spotify:")
}

fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

/// Lo que se escribe después de `sp ` para llegar a una vista (sale su
/// comando arriba y Enter la abre).
const SUBMODES: [(&str, &str); 14] = [
    ("biblioteca", "spotify:library"),
    ("library", "spotify:library"),
    ("cola", "spotify:queue"),
    ("queue", "spotify:queue"),
    ("dispositivos", "spotify:devices"),
    ("devices", "spotify:devices"),
    ("letra", "spotify:lyrics"),
    ("lyrics", "spotify:lyrics"),
    ("agregar", "spotify:add"),
    ("add", "spotify:add"),
    ("quitar", "spotify:remove"),
    ("remove", "spotify:remove"),
    ("tocar", "spotify:just-play"),
    ("play", "spotify:just-play"),
];

/// Los comandos de Spotify en la búsqueda normal (se les puede dar atajo).
/// `(clave, título ES, título EN, id, ícono, botón ES, botón EN, action_icon, palabras)`.
const COMMAND_DEFS: &[(&str, &str, &str, u32, &str, &str, &str, &str, &str)] = &[
    ("spotify:open", "Ahora suena", "Now Playing", OPEN_MODE, "music", "Abrir", "Open", "app", "spotify musica music cancion song ahora suena reproductor player now playing"),
    (CURRENT_KEY, "Canción actual", "Current Track", OPEN_MODE, "music", "Abrir", "Open", "app", "spotify current track cancion actual que suena"),
    ("spotify:just-play", "Solo reproducir", "Just Play", OPEN_SUB, "sp-play", "Abrir", "Open", "play", "spotify just play solo reproducir tocar poner cancion"),
    ("spotify:dj", "Empezar DJ", "Start DJ", START_DJ, "sp-dj", "Ejecutar", "Run", "music", "spotify start dj empezar iniciar"),
    ("spotify:playpause", "Reproducir o pausar", "Play / Pause", PLAY_PAUSE, "sp-play", "Ejecutar", "Run", "play", "spotify play pause pausar reproducir musica toggle"),
    ("spotify:next", "Siguiente canción", "Next Track", NEXT, "sp-next", "Ejecutar", "Run", "next", "spotify next siguiente saltar cancion"),
    ("spotify:previous", "Canción anterior", "Previous Track", PREVIOUS, "sp-previous", "Ejecutar", "Run", "previous", "spotify previous anterior atras cancion"),
    ("spotify:shuffle", "Aleatorio", "Toggle Shuffle", SHUFFLE, "sp-shuffle", "Ejecutar", "Run", "shuffle", "spotify shuffle aleatorio mezclar"),
    ("spotify:repeat", "Repetir", "Toggle Repeat", REPEAT, "sp-repeat", "Ejecutar", "Run", "repeat", "spotify repeat repetir cycle"),
    ("spotify:restart", "Volver a empezar", "Restart Track", RESTART, "sp-restart", "Ejecutar", "Run", "restart", "spotify replay restart reiniciar volver empezar inicio"),
    ("spotify:forward", "Adelantar 15 segundos", "Skip Forward 15 Seconds", FORWARD, "sp-forward", "Ejecutar", "Run", "forward15", "spotify skip forward adelantar 15 segundos avanzar"),
    ("spotify:back", "Atrasar 15 segundos", "Skip Back 15 Seconds", BACK, "sp-back", "Ejecutar", "Run", "back15", "spotify back rewind atrasar retroceder 15 segundos"),
    ("spotify:volume-up", "Subir volumen", "Volume Up", VOLUME_UP, "sp-volume-up", "Ejecutar", "Run", "volume-up", "spotify volume up subir volumen"),
    ("spotify:volume-down", "Bajar volumen", "Volume Down", VOLUME_DOWN, "sp-volume-down", "Ejecutar", "Run", "volume-down", "spotify volume down bajar volumen"),
    ("spotify:volume-0", "Silenciar", "Mute Volume", VOLUME_SET, "sp-mute", "Ejecutar", "Run", "volume", "spotify volumen 0 mute silenciar"),
    ("spotify:volume-25", "Volumen al 25 %", "Volume 25%", VOLUME_SET + 25, "sp-volume", "Ejecutar", "Run", "volume", "spotify volumen volume 25"),
    ("spotify:volume-50", "Volumen al 50 %", "Volume 50%", VOLUME_SET + 50, "sp-volume", "Ejecutar", "Run", "volume", "spotify volumen volume 50"),
    ("spotify:volume-75", "Volumen al 75 %", "Volume 75%", VOLUME_SET + 75, "sp-volume", "Ejecutar", "Run", "volume", "spotify volumen volume 75"),
    ("spotify:volume-100", "Volumen al 100 %", "Volume 100%", VOLUME_SET + 100, "sp-volume", "Ejecutar", "Run", "volume", "spotify volumen volume 100 maximo max"),
    ("spotify:volume", "Poner volumen…", "Set Volume…", OPEN_SUB, "sp-volume", "Abrir", "Open", "volume", "spotify set volume volumen poner"),
    ("spotify:copy-url", "Copiar enlace", "Copy Link", COPY_URL, "sp-link", "Copiar", "Copy", "link", "spotify copy url link copiar enlace compartir"),
    ("spotify:copy-embed", "Copiar código para insertar", "Copy Embed Code", COPY_EMBED, "sp-embed", "Copiar", "Copy", "code", "spotify copy embed code copiar codigo insertar web iframe"),
    ("spotify:copy-song", "Copiar artista y título", "Copy Artist and Title", COPY_SONG, "sp-copy", "Copiar", "Copy", "clipboard", "spotify copy artist title copiar artista titulo cancion"),
    ("spotify:like", "Me gusta", "Like Current Track", LIKE, "sp-like", "Ejecutar", "Run", "heart", "spotify like me gusta guardar corazon favorito"),
    ("spotify:unlike", "Ya no me gusta", "Dislike Current Track", UNLIKE, "sp-unlike", "Ejecutar", "Run", "heart-off", "spotify dislike unlike ya no me gusta quitar"),
    ("spotify:add", "Agregar a una playlist", "Add to Playlist", OPEN_SUB, "sp-add", "Abrir", "Open", "playlist-add", "spotify add playlist agregar anadir lista"),
    ("spotify:remove", "Quitar de una playlist", "Remove from Playlist", OPEN_SUB, "sp-remove", "Abrir", "Open", "playlist-add", "spotify remove playlist quitar lista"),
    ("spotify:radio", "Iniciar radio", "Start Radio", RADIO, "sp-radio", "Ejecutar", "Run", "music", "spotify radio start iniciar parecida"),
    ("spotify:search", "Buscar", "Search", OPEN_SUB, "sp-search", "Abrir", "Open", "search", "spotify search buscar cancion artista album"),
    ("spotify:library", "Tu biblioteca", "Your Library", OPEN_SUB, "sp-library", "Abrir", "Open", "library", "spotify library biblioteca playlists albumes"),
    ("spotify:queue", "Cola de reproducción", "Queue", OPEN_SUB, "sp-queue", "Abrir", "Open", "list", "spotify queue cola siguiente lista"),
    ("spotify:devices", "Elegir dispositivo", "Choose Device", OPEN_SUB, "sp-devices", "Abrir", "Open", "devices", "spotify devices dispositivo parlante celular"),
    ("spotify:lyrics", "Letra", "Lyrics", OPEN_SUB, "sp-lyrics", "Abrir", "Open", "app", "spotify lyrics letra cancion"),
];

/// El texto que escribe un comando que abre un modo.
fn sub_query(key: &str) -> String {
    let view = match key {
        "spotify:search" => View::Search,
        "spotify:library" => View::Library,
        "spotify:queue" => View::Queue,
        "spotify:devices" => View::Devices,
        "spotify:lyrics" => View::Lyrics,
        "spotify:add" => View::Add,
        "spotify:remove" => View::Remove,
        "spotify:just-play" => View::Play,
        _ => return format!("{PREFIX} vol "),
    };
    format!("{} ", view.prefix())
}

fn command(key: &str) -> Option<(ResultItem, &'static str)> {
    let &(key, title_es, title_en, id, glyph, label_es, label_en, action_icon, words) =
        COMMAND_DEFS.iter().find(|d| d.0 == key)?;
    let (title, alt) = if i18n::is_en() {
        (title_en, title_es)
    } else {
        (title_es, title_en)
    };
    let mut item = ResultItem::new(key, title, Action::Custom(id))
        .alt_title(alt)
        .subtitle("Spotify")
        .command()
        .primary_label(t(label_es, label_en))
        .primary_icon(action_icon)
        .icon(Icon::Builtin(glyph));
    // Como en Raycast: el número se escribe en una casilla al lado de la
    // búsqueda (con un atajo, sin casilla, abre la vista del volumen).
    if key == "spotify:volume" {
        item = item
            .numeric_argument(t("Volumen", "Volume"))
            .primary_label(t("Poner", "Set"));
    }
    Some((item, words))
}

/// "vol 40", "volumen 40", "volume 40" → `Some(Some(40))`; "vol" → `Some(None)`.
fn volume_query(filter: &str) -> Option<Option<u32>> {
    let rest = filter.strip_prefix("vol")?;
    let rest = rest
        .strip_prefix("umen")
        .or_else(|| rest.strip_prefix("ume"))
        .unwrap_or(rest)
        .trim();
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
    /// En la cola, el lugar de cada fila (al filtrar no es el mismo).
    places: Vec<usize>,
    /// Lo que sonaba la última vez que se mostró la cola.
    queue_song: String,
    /// ¿Sonaba la última vez que se mostró la tarjeta?
    was_playing: bool,
    /// De dónde son las filas que se ven, si son de algo abierto.
    inside: Option<Entry>,
    /// El último volumen puesto: Spotify tarda en contarlo, y al subirlo
    /// varias veces seguidas se sigue desde aquí.
    last_volume: Option<(u32, std::time::Instant)>,
    /// Lo escrito en "Solo reproducir".
    typed: String,
}

impl SpotifyProvider {
    /// `art_dir`: dónde guardar las carátulas (`%LOCALAPPDATA%\vermar\spotify`).
    pub fn new(art_dir: Option<PathBuf>) -> Self {
        Self {
            control: SpotifyControl::start(art_dir),
            on_settings: None,
            shown: Vec::new(),
            places: Vec::new(),
            queue_song: String::new(),
            was_playing: false,
            inside: None,
            last_volume: None,
            typed: String::new(),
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
        let dir = self.dir().ok_or(t(
            "No se encontró la carpeta de caché",
            "Cache folder not found",
        ))?;
        if !Api::connected(dir) {
            return Err(ApiError::NotConnected.message());
        }
        Ok(Api::new(dir))
    }

    /// La tarjeta "Ahora suena" (Enter: pausar o seguir).
    fn card(&self, np: &NowPlaying) -> ResultItem {
        let (title, subtitle, label, icon, id) = if !np.running {
            (
                t("Spotify no está abierto", "Spotify isn't open").to_string(),
                t("Enter lo abre", "Press Enter to open").to_string(),
                t("Abrir Spotify", "Open Spotify"),
                "app",
                OPEN_APP,
            )
        } else if np.title.is_empty() {
            (
                t("Nada sonando", "Nothing playing").to_string(),
                t("Elige algo en Spotify", "Pick something in Spotify").to_string(),
                t("Reproducir", "Play"),
                "play",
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
                if np.playing {
                    t("Pausar", "Pause")
                } else {
                    t("Reproducir", "Play")
                },
                if np.playing { "pause" } else { "play" },
                PLAY_PAUSE,
            )
        };
        let mut item = ResultItem::new(CARD_KEY, title, Action::Custom(id))
            .subtitle(subtitle)
            .kind("Spotify")
            .primary_label(label)
            .primary_icon(icon)
            .no_usage()
            .icon(Icon::Builtin("music"))
            .score(score::TOP * 2);
        let connected = self.connected();
        if np.running {
            if connected {
                // Si se sabe si ya te gusta, solo la que sirve.
                let liked = self.control.about(np).and_then(|a| a.liked);
                if liked != Some(true) {
                    item = item.extra_key_styled(
                        t("Me gusta", "Like"),
                        Action::Custom(LIKE),
                        "Ctrl+L",
                        ActionStyle::new("heart", 11),
                    );
                }
                if liked != Some(false) {
                    item = item.extra_key_styled(
                        t("Ya no me gusta", "Dislike"),
                        Action::Custom(UNLIKE),
                        "Ctrl+D",
                        ActionStyle::new("heart-off", 11),
                    );
                }
            }
            item = item
                .extra_key_styled(
                    t("Siguiente canción", "Next Track"),
                    Action::Custom(NEXT),
                    "Ctrl+Right",
                    ActionStyle::new("next", 12),
                )
                .extra_key_styled(
                    t("Canción anterior", "Previous Track"),
                    Action::Custom(PREVIOUS),
                    "Ctrl+Left",
                    ActionStyle::new("previous", 12),
                )
                .extra_key_styled(
                    t("Iniciar radio de la canción", "Start Track Radio"),
                    Action::Custom(RADIO),
                    "Ctrl+Shift+R",
                    ActionStyle::new("music", 13),
                );
            if connected && !np.album.is_empty() {
                item = item.extra_key_styled(
                    t("Ir al álbum", "Go to Album"),
                    Action::Custom(OPEN_NOW_ALBUM),
                    "Ctrl+Shift+A",
                    ActionStyle::new("list", 13),
                );
            }
            if connected {
                item = item
                    .extra_key_styled(
                        t("Agregar a una playlist", "Add to Playlist"),
                        Action::Custom(OPEN_ADD),
                        "Ctrl+Shift+P",
                        ActionStyle::new("playlist-add", 13),
                    )
                    .extra_key_styled(
                        t("Elegir dispositivo", "Choose Device"),
                        Action::Custom(OPEN_DEVICES),
                        "Ctrl+Shift+K",
                        ActionStyle::new("devices", 13),
                    );
            }
            if let Some(on) = np.shuffle {
                item = item.extra_styled(
                    if on {
                        t("Desactivar aleatorio", "Turn Shuffle Off")
                    } else {
                        t("Activar aleatorio", "Turn Shuffle On")
                    },
                    Action::Custom(SHUFFLE),
                    ActionStyle::new("shuffle", 14),
                );
            }
            if let Some(r) = np.repeat {
                item = item.extra_styled(
                    format!("{}: {}", t("Repetir", "Repeat"), r.next().label()),
                    Action::Custom(REPEAT),
                    ActionStyle::new("repeat", 14),
                );
            }
            item = item
                .extra_styled(
                    t("Volver a empezar", "Restart Track"),
                    Action::Custom(RESTART),
                    ActionStyle::new("restart", 14),
                )
                .extra_styled(
                    t("Adelantar 15 segundos", "Skip Forward 15 Seconds"),
                    Action::Custom(FORWARD),
                    ActionStyle::new("forward15", 14),
                )
                .extra_styled(
                    t("Atrasar 15 segundos", "Skip Back 15 Seconds"),
                    Action::Custom(BACK),
                    ActionStyle::new("back15", 14),
                )
                .extra_styled(
                    t("Subir volumen", "Volume Up"),
                    Action::Custom(VOLUME_UP),
                    ActionStyle::new("volume-up", 14),
                )
                .extra_styled(
                    t("Bajar volumen", "Volume Down"),
                    Action::Custom(VOLUME_DOWN),
                    ActionStyle::new("volume-down", 14),
                );
            let song = np.song();
            if !song.is_empty() {
                item = item.extra_key_styled(
                    t("Copiar artista y título", "Copy Artist and Title"),
                    Action::Copy(song),
                    "Ctrl+Shift+T",
                    ActionStyle::new("clipboard", 1),
                );
            }
            if connected {
                item = item
                    .extra_key_styled(
                        t("Copiar enlace de la canción", "Copy Track Link"),
                        Action::Custom(COPY_URL),
                        "Ctrl+Shift+C",
                        ActionStyle::new("link", 1),
                    )
                    .extra_key_styled(
                        t("Copiar código para insertar", "Copy Embed Code"),
                        Action::Custom(COPY_EMBED),
                        "Ctrl+Shift+E",
                        ActionStyle::new("code", 1),
                    );
            }
        }
        item = item
            .extra_key_styled(
                t("Tu biblioteca", "Your Library"),
                Action::Custom(OPEN_LIBRARY),
                "Ctrl+Shift+L",
                ActionStyle::new("library", 15),
            )
            .extra_key_styled(
                t("Buscar", "Search"),
                Action::Custom(OPEN_SEARCH),
                "Ctrl+Shift+F",
                ActionStyle::new("search", 15),
            )
            .extra_key_styled(
                t("Actualizar", "Refresh"),
                Action::Custom(REFRESH),
                "Ctrl+R",
                ActionStyle::new("refresh", 15),
            );
        if np.running {
            item = item.extra_styled(
                t("Abrir Spotify", "Open Spotify"),
                Action::Custom(OPEN_APP),
                ActionStyle::new("app", 2),
            );
        }
        if self.on_settings.is_some() {
            let label = match self.control.auth_status() {
                AuthStatus::Connected(_) => t("Cuenta de Spotify…", "Spotify Account…"),
                _ => t(
                    "Conectar Spotify (buscar, biblioteca, me gusta…)…",
                    "Connect Spotify (search, library, liked…)…",
                ),
            };
            item = item.extra_styled(
                label,
                Action::Custom(CONNECT_SETTINGS),
                ActionStyle::new("person", 2),
            );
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

    /// Algo falló: Enter lo intenta otra vez.
    fn failed(message: &str) -> ResultItem {
        let mut item = Self::notice(
            message,
            t("Enter lo intenta otra vez", "Press Enter to retry"),
            "info",
        )
        .primary_label(t("Reintentar", "Retry"))
        .primary_icon("refresh")
        .extra_key_styled(
            t("Actualizar", "Refresh"),
            Action::Custom(REFRESH),
            "Ctrl+R",
            ActionStyle::new("refresh", 15),
        );
        item.action = Action::Custom(REFRESH);
        item
    }

    /// Falta conectar la cuenta: Enter abre Ajustes > Spotify.
    fn connect_notice(title: &str) -> ResultItem {
        let mut item = Self::notice(title, t("Ajustes > Spotify", "Settings > Spotify"), "info")
            .primary_label(t("Conectar", "Connect"))
            .primary_icon("person");
        item.action = Action::Custom(CONNECT_SETTINGS);
        item
    }

    /// Los resultados de `sp texto`, debajo de la tarjeta.
    fn entry_rows(&mut self, state: ListState, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        let entries = match state {
            ListState::Entries(entries) => arrange(entries),
            ListState::Failed(e) => {
                return out.push(Self::notice(&e, t("No se pudo", "Failed"), "info"));
            }
            _ => return out.push(Self::notice(t("Cargando…", "Loading…"), "Spotify", "music")),
        };
        if entries.is_empty() {
            out.push(Self::notice(
                t("Nada por aquí", "Nothing here"),
                "Spotify",
                "music",
            ));
        }
        let n = entries.len() as u32;
        for (i, e) in entries.into_iter().enumerate() {
            let kind = match e.kind.as_str() {
                "track" => t("Canción", "Song"),
                "artist" => t("Artista", "Artist"),
                "album" => t("Álbum", "Album"),
                "show" => "Podcast",
                "episode" => t("Episodio", "Episode"),
                _ => "Playlist",
            };
            let mut item = ResultItem::new(
                format!("spotify:row:{i}:{}", e.uri),
                e.title.clone(),
                Action::Custom(PLAY_ENTRY),
            )
            .subtitle(e.subtitle.clone())
            .kind(kind)
            .primary_label(t("Reproducir", "Play"))
            .primary_icon("play")
            .no_usage()
            .icon(self.cover(&e, "music"))
            .score(score::TOP + 400 + (n - i as u32));
            if let Some((label, icon)) = open_label(&e.kind) {
                item = item.extra_key_styled(
                    label,
                    Action::Custom(OPEN_ENTRY),
                    "Ctrl+Shift+A",
                    ActionStyle::new(icon, 0),
                );
            }
            if e.uri.starts_with("spotify:") {
                item = item.extra_styled(
                    t("Abrir en Spotify", "Open in Spotify"),
                    Action::Open(e.uri.clone()),
                    ActionStyle::new("external", 1),
                );
            }
            if !e.url.is_empty() {
                item = item.extra_styled(
                    t("Copiar enlace", "Copy Link"),
                    Action::Copy(e.url.clone()),
                    ActionStyle::new("link", 1),
                );
            }
            out.push(item);
            self.shown.push(e);
        }
    }

    /// La carátula ya bajada, o el ícono `glyph`.
    fn cover(&self, e: &Entry, glyph: &'static str) -> Icon {
        e.image
            .as_deref()
            .and_then(|url| cached_thumb(self.dir(), url))
            .map(Icon::Image)
            .unwrap_or(Icon::Builtin(glyph))
    }

    /// La foto grande para la cuadrícula, o la chica mientras baja.
    fn big_cover(&self, e: &Entry) -> Icon {
        e.cover
            .as_deref()
            .and_then(|url| cached_thumb(self.dir(), url))
            .map_or_else(|| self.cover(e, "music"), Icon::Image)
    }

    /// "Luna - Feid ♥" para el comando "Canción actual". `ask`: averigua si te gusta.
    fn current_label(&self, ask: bool) -> String {
        let np = self.control.now();
        if np.title.is_empty() {
            return t("Nada sonando", "Nothing playing").into();
        }
        let mut label = np.title.clone();
        if !np.artist.is_empty() {
            label.push_str(&format!(" - {}", np.artist));
        }
        let mut liked = self.control.about(&np).and_then(|a| a.liked);
        if liked.is_none() && ask && self.connected() {
            let req = format!("liked:{}{SEP}{}", np.title, np.artist);
            if let ListState::Liked(on) = self.control.list(&req) {
                liked = Some(on);
            }
        }
        match liked {
            Some(true) => label + " ♥",
            Some(false) => label + " ♡",
            None => label,
        }
    }

    /// Las búsquedas recientes, con la barra vacía.
    fn recent_rows(&self, out: &mut Vec<ResultItem>) {
        let list = self.control.inner.recent.lock().map(|r| r.list.clone()).unwrap_or_default();
        for (i, text) in list.into_iter().take(10).enumerate() {
            out.push(
                ResultItem::new(format!("spotify:row:recent:{i}"), text, Action::Custom(SEARCH_AGAIN))
                    .section(t("Búsquedas recientes", "Recent Searches"))
                    .primary_label(t("Buscar otra vez", "Search Again"))
                    .primary_icon("search")
                    .no_usage()
                    .icon(Icon::Builtin("@search"))
                    .extra_key_styled(
                        t("Borrar búsqueda", "Remove Search"),
                        Action::Custom(FORGET_SEARCH),
                        "Ctrl+X",
                        ActionStyle::danger("trash", 3),
                    )
                    .extra_key_styled(
                        t("Borrar todas las búsquedas", "Clear All Searches"),
                        Action::Custom(FORGET_SEARCHES),
                        "Ctrl+Shift+X",
                        ActionStyle::danger("trash", 3),
                    )
                    .score(score::TOP + 400 - i as u32),
            );
        }
    }

    /// "Solo reproducir": la primera canción que sale. Enter la pone y cierra.
    fn play_rows(&mut self, text: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        self.typed = text.trim().to_string();
        if !self.connected() {
            return out.push(Self::connect_notice(t(
                "Conecta tu cuenta para reproducir",
                "Connect your account to play",
            )));
        }
        if self.typed.is_empty() {
            self.control.warm_up();
            return;
        }
        match self.control.list(&format!("search:track:{}", self.typed)) {
            ListState::Entries(entries) => match entries.into_iter().next() {
                Some(e) => {
                    let mut item = self.entry_row(
                        &e,
                        0,
                        1,
                        t("Se va a reproducir", "Ready to Play"),
                        None,
                    );
                    item.action = Action::Custom(PLAY_FIRST);
                    out.push(item);
                    self.shown.push(e);
                }
                None => out.push(Self::notice(
                    t("No se encontró nada", "Nothing found"),
                    t("Prueba con otras palabras", "Try different words"),
                    "sp-play",
                )),
            },
            ListState::Failed(e) => out.push(Self::notice(&e, t("No se pudo", "Failed"), "info")),
            _ => {
                // Enter funciona aunque todavía no haya llegado.
                let title = if i18n::is_en() {
                    format!("Play “{}”", self.typed)
                } else {
                    format!("Reproducir «{}»", self.typed)
                };
                let mut waiting = Self::notice(&title, t("Buscando…", "Searching…"), "sp-play")
                    .primary_label(t("Reproducir", "Play"))
                    .primary_icon("play");
                waiting.action = Action::Custom(PLAY_FIRST);
                out.push(waiting);
            }
        }
    }

    /// Abre al DJ de Spotify y, si se deja, lo pone a sonar.
    fn start_dj(&self) -> Result<Outcome, String> {
        open_uri(DJ)?;
        if let Some(dir) = self.dir().filter(|d| Api::connected(d)).map(Path::to_path_buf) {
            let _ = std::thread::Builder::new().name("spotify-dj".into()).spawn(move || {
                let api = Api::new(&dir);
                let dj = Start::from(Entry { kind: "playlist".into(), uri: DJ.into(), ..Entry::default() });
                for _ in 0..10 {
                    std::thread::sleep(Duration::from_millis(1500));
                    // Si Spotify no está listo se intenta otra vez; si no lo
                    // permite, queda abierto para darle reproducir.
                    if !matches!(api.play(&dj), Err(ApiError::NoDevice)) {
                        return;
                    }
                }
            });
        }
        Ok(Outcome::Hide)
    }

    /// La fila que se tocó (por el número en su clave).
    fn shown_entry(&self, item: &ResultItem) -> Option<Entry> {
        self.shown.get(self.row_of(item)?).cloned()
    }

    fn row_of(&self, item: &ResultItem) -> Option<usize> {
        let rest = item.key.strip_prefix("spotify:row:")?;
        rest.split(':').next()?.parse().ok()
    }

    /// La canción para la que se va a abrir la vista de playlists.
    fn set_next_song(&self, song: Option<Song>) {
        if let Ok(mut next) = self.control.inner.next_song.lock() {
            *next = song;
        }
    }

    fn set_following(&self, on: bool) {
        if let Ok(mut follow) = self.control.inner.follow.lock() {
            follow.off = !on;
            follow.followed = None;
        }
    }

    /// Cambia el volumen de Spotify a `to`, que recibe el de ahora. Devuelve
    /// el que quedó.
    fn change_volume(&mut self, to: impl FnOnce(&dyn Fn() -> Result<u32, String>) -> Result<u32, String>) -> Result<u32, String> {
        let api = self.api()?;
        let recent = self.last_volume.filter(|(_, at)| at.elapsed() < Duration::from_secs(5));
        let level = to(&|| match recent {
            Some((level, _)) => Ok(level),
            None => api.volume().map_err(|e| e.message()),
        })?
        .min(100);
        api.set_volume(level).map_err(|e| e.message())?;
        self.last_volume = Some((level, std::time::Instant::now()));
        if let Ok(mut lists) = self.control.inner.lists.lock()
            && let Some(ListState::Entries(devices)) = lists.get_mut("devices")
        {
            let pct = if i18n::is_en() {
                format!("{level}%")
            } else {
                format!("{level} %")
            };
            devices
                .iter_mut()
                .filter(|d| d.flag)
                .for_each(|d| d.detail = pct.clone());
        }
        self.control.inner.changed.store(true, Ordering::Release);
        Ok(level)
    }

    /// `sp vol` y `sp vol 40`: el volumen de Spotify, no el de Windows.
    fn volume_rows(&self, wanted: Option<u32>, out: &mut Vec<ResultItem>) {
        if !self.connected() {
            return out.push(Self::connect_notice(t(
                "Conecta tu cuenta para cambiar el volumen",
                "Connect your account to change volume",
            )));
        }
        let current = match self.control.list("devices") {
            ListState::Entries(devices) => match devices.iter().find(|d| d.flag) {
                Some(d) if !d.detail.is_empty() => format!("{}: {}", t("Ahora", "Now"), d.detail),
                _ => t("Spotify no está sonando", "Spotify isn't playing").to_string(),
            },
            _ => String::new(),
        };
        // Como en Raycast: una sola fila y el número se escribe en su casilla,
        // al lado de la búsqueda. Lo escrito después de "vol" ya no cuenta.
        let _ = wanted;
        out.push(
            ResultItem::new(
                VOLUME_ROW_KEY,
                t("Poner volumen", "Set Volume"),
                Action::Custom(OPEN_SUB),
            )
            .subtitle(current)
            .kind("Spotify")
            .primary_label(t("Poner", "Set"))
            .primary_icon("volume")
            .numeric_argument(t("Volumen", "Volume"))
            .no_usage()
            .icon(Icon::Builtin("sp-volume"))
            .score(score::TOP + 400),
        );
    }

    /// La cola: lo que suena y lo que viene. Enter en lo que suena lo pausa o
    /// sigue; en otra, salta hasta ella sin perder el resto.
    fn queue_rows(&mut self, text: &str, np: &NowPlaying, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        self.places.clear();
        if !self.connected() {
            return out.push(Self::connect_notice(t(
                "Conecta tu cuenta para ver la cola",
                "Connect your account to view the queue",
            )));
        }
        // Cambió la canción: se pide la cola otra vez (sigue viéndose la de antes).
        let song = np.song();
        if song != self.queue_song {
            self.queue_song = song;
            self.control.reload("queue");
        }
        let entries = match self.control.list("queue") {
            ListState::Entries(entries) => entries,
            ListState::Failed(e) => return out.push(Self::failed(&e)),
            _ => {
                return out.push(Self::notice(
                    t("Cargando la cola…", "Loading queue…"),
                    "Spotify",
                    "sp-queue",
                ));
            }
        };
        if entries.is_empty() {
            let notice = Self::notice(
                t("La cola está vacía", "The queue is empty"),
                t("Pon algo a sonar en Spotify", "Play something in Spotify"),
                "sp-queue",
            );
            return out.push(notice.extra_key_styled(
                t("Actualizar", "Refresh"),
                Action::Custom(REFRESH),
                "Ctrl+R",
                ActionStyle::new("refresh", 15),
            ));
        }
        // El primer lugar es siempre el de lo que suena.
        let first = usize::from(!entries[0].flag);
        let matches = matcher(text);
        let picked: Vec<(usize, Entry)> = entries
            .into_iter()
            .enumerate()
            .filter(|(_, e)| matches(&[&e.title, &e.subtitle]))
            .map(|(i, e)| (i + first, e))
            .collect();
        if picked.is_empty() {
            return out.push(Self::notice(
                t("Nada de la cola coincide", "No matching items in queue"),
                t("Prueba con otras palabras", "Try different words"),
                "sp-queue",
            ));
        }
        let n = picked.len() as u32;
        // ¿Lo que suena es lo de este computador? (Puede ser el celular.)
        let here = |e: &Entry| np.running && np.title == e.title;
        for (i, (place, e)) in picked.into_iter().enumerate() {
            let section = if e.flag {
                t("Sonando ahora", "Now Playing")
            } else {
                t("A continuación", "Next Up")
            };
            let mut item = self.entry_row(&e, i, n, section, None).extra_key_styled(
                t("Actualizar", "Refresh"),
                Action::Custom(REFRESH),
                "Ctrl+R",
                ActionStyle::new("refresh", 15),
            );
            if e.flag {
                item.action = Action::Custom(TOGGLE_QUEUE);
                let (label, icon) = match (here(&e), np.playing) {
                    (true, true) => (t("Pausar", "Pause"), "pause"),
                    (true, false) => (t("Reproducir", "Play"), "play"),
                    _ => (t("Pausar o seguir", "Play / Pause"), "play"),
                };
                item.primary_label = Some(label);
                item.primary_style = ActionStyle::icon(icon);
                if here(&e) && !np.playing {
                    item = item.tag(t("En pausa", "Paused"), 0xD97706);
                }
            } else {
                item.action = Action::Custom(SKIP_TO);
            }
            out.push(item);
            self.shown.push(e);
            self.places.push(place);
        }
    }

    /// Los dispositivos con Spotify abierto. Enter pasa la música a uno.
    fn device_rows(&mut self, text: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        if !self.connected() {
            return out.push(Self::connect_notice(t(
                "Conecta tu cuenta para elegir el dispositivo",
                "Connect your account to choose a device",
            )));
        }
        let devices = match self.control.list("devices") {
            ListState::Entries(devices) => devices,
            ListState::Failed(e) => return out.push(Self::failed(&e)),
            _ => {
                return out.push(Self::notice(
                    t("Buscando dispositivos…", "Searching for devices…"),
                    "Spotify",
                    "sp-devices",
                ));
            }
        };
        let matches = matcher(text);
        let picked: Vec<Entry> = devices
            .into_iter()
            .filter(|e| matches(&[&e.title, &e.subtitle]))
            .collect();
        if picked.is_empty() {
            let notice = Self::notice(
                t("No hay dispositivos", "No devices available"),
                t(
                    "Abre Spotify en alguno con tu cuenta",
                    "Open Spotify on a device signed into your account",
                ),
                "sp-devices",
            );
            return out.push(notice.extra_key_styled(
                t("Actualizar", "Refresh"),
                Action::Custom(REFRESH),
                "Ctrl+R",
                ActionStyle::new("refresh", 15),
            ));
        }
        let n = picked.len() as u32;
        for (i, e) in picked.into_iter().enumerate() {
            let mut item = ResultItem::new(
                format!("spotify:row:{i}:{}", e.uri),
                e.title.clone(),
                Action::Custom(TRANSFER),
            )
            .subtitle(e.subtitle.clone())
            .section(t("Dispositivos", "Devices"))
            .primary_label(t("Pasar la música aquí", "Transfer Playback Here"))
            .primary_icon("devices")
            .no_usage()
            .icon(Icon::Builtin("sp-devices"))
            .extra_key_styled(
                t("Actualizar", "Refresh"),
                Action::Custom(REFRESH),
                "Ctrl+R",
                ActionStyle::new("refresh", 15),
            )
            .score(score::TOP + 400 + (n - i as u32));
            if e.flag {
                item = item.tag(t("Sonando aquí", "Playing Here"), GREEN);
            }
            out.push(item);
            self.shown.push(e);
        }
    }

    /// Tus playlists para una canción. En `View::Add`, todas, con un visto en
    /// las que ya la tienen; en `View::Remove`, solo esas.
    fn picker_rows(&mut self, view: View, text: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        if !self.connected() {
            return out.push(Self::connect_notice(t(
                "Conecta tu cuenta para ver tus playlists",
                "Connect your account to view your playlists",
            )));
        }
        let remove = view == View::Remove;
        let glyph = if remove { "sp-remove" } else { "sp-add" };
        let picker = match self.control.list(&self.picker_req()) {
            ListState::Playlists(picker) => picker,
            ListState::Failed(e) => return out.push(Self::failed(&e)),
            _ => {
                return out.push(Self::notice(
                    t("Cargando tus playlists…", "Loading your playlists…"),
                    "Spotify",
                    glyph,
                ));
            }
        };
        let title = &picker.song.1;
        let has = |e: &Entry| picker.has.get(&e.uri).copied();
        let matches = matcher(text);
        let picked: Vec<&Entry> = picker
            .list
            .iter()
            .filter(|e| !remove || has(e) == Some(true))
            .filter(|e| matches(&[&e.title]))
            .collect();
        let unknown = picker.list.iter().filter(|e| has(e).is_none()).count();
        let n = picked.len() as u32;
        let section = if remove {
            if i18n::is_en() {
                format!("Remove “{title}” from")
            } else {
                format!("Quitar «{title}» de")
            }
        } else if i18n::is_en() {
            format!("Add “{title}” to")
        } else {
            format!("Agregar «{title}» a")
        };
        for (i, e) in picked.into_iter().enumerate() {
            let inside = has(e) == Some(true);
            let (primary, icon) = if remove {
                (t("Quitar de aquí", "Remove from Here"), "minus")
            } else if inside {
                (t("Ya está agregada", "Already Added"), "check")
            } else {
                (t("Agregar aquí", "Add Here"), "plus")
            };
            let mut item = ResultItem::new(
                format!("spotify:row:{i}:{}", e.uri),
                e.title.clone(),
                Action::Custom(if remove { DROP } else { PICK }),
            )
            .section(section.clone())
            .primary_label(primary)
            .primary_icon(icon)
            .no_usage()
            .icon(self.cover(e, "music"))
            .extra_key_styled(
                t("Abrir en Spotify", "Open in Spotify"),
                Action::Open(e.uri.clone()),
                "Ctrl+O",
                ActionStyle::new("external", 1),
            )
            .score(score::TOP + 400 + (n - i as u32));
            if inside {
                item = item.kind("@installed"); // el visto verde
            }
            if !e.url.is_empty() {
                item = item.extra_key_styled(
                    t("Copiar enlace", "Copy Link"),
                    Action::Copy(e.url.clone()),
                    "Ctrl+Shift+C",
                    ActionStyle::new("link", 1),
                );
            }
            out.push(item.extra_key_styled(
                t("Actualizar", "Refresh"),
                Action::Custom(REFRESH),
                "Ctrl+R",
                ActionStyle::new("refresh", 15),
            ));
            self.shown.push(e.clone());
        }
        if remove && !picker.done {
            let mut notice = Self::notice(
                t("Revisando tus playlists…", "Checking your playlists…"),
                "",
                glyph,
            );
            notice.score = score::TOP;
            out.push(notice);
        } else if remove && unknown > 0 {
            let msg = if i18n::is_en() {
                format!("Couldn't check {unknown} of your playlists")
            } else {
                format!("No se pudieron revisar {unknown} de tus playlists")
            };
            let mut notice = Self::failed(&msg);
            notice.score = score::TOP;
            out.push(notice);
        } else if out.is_empty() {
            let (what, hint) = if picker.list.is_empty() {
                (
                    t(
                        "No tienes playlists que puedas editar",
                        "You have no editable playlists",
                    )
                    .to_string(),
                    t("Crea una en Spotify", "Create one in Spotify"),
                )
            } else if !text.trim().is_empty() {
                (
                    t("Ninguna playlist coincide", "No matching playlists").to_string(),
                    t("Prueba con otras palabras", "Try different words"),
                )
            } else {
                (
                    if i18n::is_en() {
                        format!("“{title}” isn't in any of your playlists")
                    } else {
                        format!("«{title}» no está en ninguna de tus playlists")
                    },
                    "",
                )
            };
            out.push(Self::notice(&what, hint, glyph));
        }
    }

    /// El pedido de la vista de playlists: cambia con la canción elegida.
    fn picker_req(&self) -> String {
        let song = self.control.inner.song.lock().ok().and_then(|s| s.clone());
        format!("picker:{}", song.map(|(uri, _)| uri).unwrap_or_default())
    }

    /// La letra de lo que suena. Si trae los tiempos, se marca el renglón que
    /// va y Enter salta a ese momento; si no, Enter copia el renglón.
    fn lyrics_rows(&mut self, text: &str, np: &NowPlaying, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        if !np.running || np.title.is_empty() {
            self.control.reset_follow();
            return out.push(Self::notice(
                t("No suena nada", "Nothing playing"),
                t("Pon una canción en Spotify", "Play a song in Spotify"),
                "sp-lyrics",
            ));
        }
        let req = format!(
            "lyrics:{}{SEP}{}{SEP}{}{SEP}{}",
            np.title,
            np.artist,
            np.album,
            np.duration.as_secs()
        );
        let state = self.control.list(&req);
        let Ok(mut follow) = self.control.inner.follow.lock() else {
            return;
        };
        if follow.req != req {
            // Otra canción: se vuelve a seguir desde el principio.
            *follow = Follow { req, ..Follow::default() };
        }
        let web = format!(
            "https://www.google.com/search?q={}",
            web::url_encode(&format!(
                "{} {} {}",
                np.artist,
                np.title,
                t("letra", "lyrics")
            ))
        );
        let lines = match state {
            ListState::Lines(lines) => lines,
            ListState::Failed(e) => return out.push(Self::failed(&e)),
            _ => {
                return out.push(Self::notice(
                    t("Buscando la letra…", "Searching lyrics…"),
                    "LRCLIB",
                    "sp-lyrics",
                ));
            }
        };
        if lines.iter().all(|l| l.text.is_empty()) {
            let mut notice = Self::notice(
                t("No se encontró la letra", "Lyrics not found"),
                t("Enter la busca en internet", "Press Enter to search online"),
                "sp-lyrics",
            )
            .primary_label(t("Buscar en internet", "Search Online"))
            .primary_icon("web");
            notice.action = Action::Open(web);
            return out.push(notice);
        }
        let text = text.trim();
        if text.is_empty() && lines.iter().all(|l| l.at.is_none()) {
            *follow = Follow::default();
            drop(follow);
            return out.push(self.sheet_row(&lines, np, web));
        }
        let active = lyrics::active(&lines, np.position_now());
        follow.lines = lines.clone();
        follow.active = active;
        follow.filtered = !text.is_empty();
        if follow.filtered {
            follow.followed = None;
        }
        let following = !follow.off;
        drop(follow);

        let all = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
        let wanted = text.to_lowercase();
        let section = if np.artist.is_empty() {
            np.title.clone()
        } else {
            format!("{} — {}", np.title, np.artist)
        };
        let n = lines.len() as u32;
        for (i, line) in lines.iter().enumerate() {
            if !wanted.is_empty() && !line.text.to_lowercase().contains(&wanted) {
                continue;
            }
            let words = if line.text.is_empty() { "♪" } else { line.text.as_str() };
            let mut item = ResultItem::new(lyric_key(i, line), words, Action::Copy(line.text.clone()))
                .section(section.clone())
                .primary_label(t("Copiar renglón", "Copy Line"))
                .primary_icon("clipboard")
                .no_usage()
                .icon(Icon::Builtin("@dot"))
                .score(score::TOP + 400 + (n - i as u32));
            if let Some(at) = line.at {
                item.action = Action::Custom(SEEK_LINE);
                item = item
                    .primary_label(t("Ir a este momento", "Jump to Line"))
                    .primary_icon("play")
                    .accessory(clock(at))
                    .dim(active.is_some_and(|a| i < a))
                    .extra_key_styled(
                        if following {
                            t("Dejar de seguir la letra", "Stop Following Lyrics")
                        } else {
                            t("Seguir la letra", "Follow Lyrics")
                        },
                        Action::Custom(FOLLOW),
                        "Ctrl+Shift+A",
                        ActionStyle::new(if following { "eye-off" } else { "eye" }, 13),
                    );
                if active == Some(i) {
                    item = item
                        .tag(
                            if np.playing {
                                t("Ahora", "Now")
                            } else {
                                t("En pausa", "Paused")
                            },
                            GREEN,
                        )
                        .icon(Icon::Builtin(if np.playing { "@play" } else { "@pause" }));
                }
            }
            item = item
                .extra_styled(
                    if np.playing {
                        t("Pausar", "Pause")
                    } else {
                        t("Reproducir", "Play")
                    },
                    Action::Custom(PLAY_PAUSE),
                    ActionStyle::new(if np.playing { "pause" } else { "play" }, 12),
                )
                .extra_key_styled(
                    t("Siguiente canción", "Next Track"),
                    Action::Custom(NEXT),
                    "Ctrl+Right",
                    ActionStyle::new("next", 12),
                )
                .extra_key_styled(
                    t("Canción anterior", "Previous Track"),
                    Action::Custom(PREVIOUS),
                    "Ctrl+Left",
                    ActionStyle::new("previous", 12),
                );
            if line.at.is_some() && !line.text.is_empty() {
                item = item.extra_styled(
                    t("Copiar renglón", "Copy Line"),
                    Action::Copy(line.text.clone()),
                    ActionStyle::new("clipboard", 1),
                );
            }
            item = item
                .extra_key_styled(
                    t("Copiar toda la letra", "Copy Full Lyrics"),
                    Action::Copy(all.clone()),
                    "Ctrl+Shift+C",
                    ActionStyle::new("clipboard", 1),
                )
                .extra_key_styled(
                    t("Copiar artista y título", "Copy Artist and Title"),
                    Action::Copy(np.song()),
                    "Ctrl+Shift+T",
                    ActionStyle::new("clipboard", 1),
                )
                .extra_key_styled(
                    t("Buscar la letra en internet", "Search Lyrics Online"),
                    Action::Open(web.clone()),
                    "Ctrl+S",
                    ActionStyle::new("web", 2),
                )
                .extra_key_styled(
                    t("Actualizar", "Refresh"),
                    Action::Custom(REFRESH),
                    "Ctrl+R",
                    ActionStyle::new("refresh", 15),
                );
            out.push(item);
        }
        if out.is_empty() {
            out.push(Self::notice(
                t("Ningún renglón coincide", "No matching lines"),
                t("Prueba con otras palabras", "Try different words"),
                "sp-lyrics",
            ));
        }
    }

    /// La letra sin tiempos no se puede seguir: va entera, como una página. La
    /// fila solo lleva sus acciones.
    fn sheet_row(&self, lines: &[Line], np: &NowPlaying, web: String) -> ResultItem {
        let text = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
        if let Ok(mut sheet) = self.control.inner.sheet.lock() {
            *sheet = Some(Sheet {
                title: np.title.clone(),
                artist: np.artist.clone(),
                album: np.album.clone(),
                text: text.clone(),
            });
        }
        ResultItem::new(SHEET_KEY, np.title.clone(), Action::Custom(PLAY_PAUSE))
            .primary_label(if np.playing {
                t("Pausar", "Pause")
            } else {
                t("Reproducir", "Play")
            })
            .primary_icon(if np.playing { "pause" } else { "play" })
            .no_usage()
            .extra_key_styled(
                t("Siguiente canción", "Next Track"),
                Action::Custom(NEXT),
                "Ctrl+Right",
                ActionStyle::new("next", 12),
            )
            .extra_key_styled(
                t("Canción anterior", "Previous Track"),
                Action::Custom(PREVIOUS),
                "Ctrl+Left",
                ActionStyle::new("previous", 12),
            )
            .extra_key_styled(
                t("Copiar toda la letra", "Copy Full Lyrics"),
                Action::Copy(text),
                "Ctrl+Shift+C",
                ActionStyle::new("clipboard", 1),
            )
            .extra_key_styled(
                t("Copiar artista y título", "Copy Artist and Title"),
                Action::Copy(np.song()),
                "Ctrl+Shift+T",
                ActionStyle::new("clipboard", 1),
            )
            .extra_key_styled(
                t("Buscar la letra en internet", "Search Lyrics Online"),
                Action::Open(web),
                "Ctrl+S",
                ActionStyle::new("web", 2),
            )
            .extra_key_styled(
                t("Actualizar", "Refresh"),
                Action::Custom(REFRESH),
                "Ctrl+R",
                ActionStyle::new("refresh", 15),
            )
            .score(score::TOP)
    }

    /// La vista "Buscar en Spotify": secciones (artistas, canciones,
    /// álbumes…) con carátula, como en Raycast. Enter reproduce.
    fn search_rows(&mut self, text: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        let text = text.trim();
        if text.is_empty() {
            // Recién entraste a la vista: la conexión queda lista mientras escribes.
            self.control.warm_up();
            self.recent_rows(out);
            return;
        }
        let in_app_title = if i18n::is_en() {
            format!("Search “{text}” in Spotify app")
        } else {
            format!("Buscar «{text}» en la app de Spotify")
        };
        let in_app = ResultItem::new(
            "spotify:row:app-search",
            in_app_title,
            Action::Open(search_uri(text)),
        )
        .primary_label(t("Buscar", "Search"))
        .primary_icon("search")
        .no_usage()
        .icon(Icon::Builtin("sp-search"));
        if !self.connected() {
            out.push(Self::connect_notice(t(
                "Conecta tu cuenta para ver los resultados aquí",
                "Connect your account to see results here",
            )));
            out.push(in_app.score(score::TOP));
            return;
        }
        let kind = View::Search.kind().unwrap_or("all");
        let req = format!("search:{kind}:{text}");
        match self.control.list(&req) {
            ListState::Loading => out.push(Self::notice(
                t("Buscando…", "Searching…"),
                "Spotify",
                "sp-search",
            )),
            ListState::Failed(e) => out.push(Self::notice(&e, t("No se pudo", "Failed"), "info")),
            ListState::Entries(entries) if entries.is_empty() => {
                self.control.note_search(text);
                out.push(Self::notice(
                    t("No se encontró nada", "Nothing found"),
                    t("Prueba con otras palabras", "Try different words"),
                    "sp-search",
                ));
                out.push(in_app.score(score::TOP));
            }
            ListState::Entries(entries) => {
                self.control.note_search(text);
                let grid = in_grid(kind);
                if grid {
                    self.control.need_covers(&req, &entries);
                }
                let entries = arrange(entries);
                let n = entries.len() as u32;
                for (i, e) in entries.into_iter().enumerate() {
                    let mut item = self.entry_row(&e, i, n, section_of(&e.kind), Some(text));
                    if grid {
                        item.icon = self.big_cover(&e);
                    }
                    out.push(item);
                    self.shown.push(e);
                }
            }
            _ => {}
        }
    }

    /// La vista "Tu biblioteca": playlists, álbumes, artistas, canciones que
    /// te gustan, podcasts y episodios, como en Raycast. Sin texto, en "Todo"
    /// van 6 de cada uno; al escribir, todo lo que coincide.
    fn library_rows(&mut self, text: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        if !self.connected() {
            return out.push(Self::connect_notice(t(
                "Conecta tu cuenta para ver tu biblioteca",
                "Connect your account to view your library",
            )));
        }
        let entries = match self.control.list("libraryview") {
            ListState::Entries(entries) => entries,
            ListState::Failed(e) => {
                out.push(Self::notice(&e, t("No se pudo", "Failed"), "info"));
                return;
            }
            _ => {
                out.push(Self::notice(
                    t("Cargando tu biblioteca…", "Loading your library…"),
                    "Spotify",
                    "sp-library",
                ));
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
            let notice = match text.trim().is_empty() {
                true => (
                    t("Nada por aquí todavía", "Nothing here yet"),
                    t(
                        "Lo que guardes en Spotify sale aquí",
                        "Items you save in Spotify will appear here",
                    ),
                ),
                false => (
                    t("Nada por aquí", "Nothing found"),
                    t("Prueba con otras palabras", "Try different words"),
                ),
            };
            out.push(Self::notice(notice.0, notice.1, "sp-library"));
            return;
        }
        let grid = only.is_some_and(in_grid);
        if grid {
            self.control.need_covers("libraryview", &picked);
        }
        let n = picked.len() as u32;
        for (i, e) in picked.into_iter().enumerate() {
            let mut item = self.entry_row(&e, i, n, library_section_of(&e.kind), None);
            if grid {
                item.icon = self.big_cover(&e);
            }
            out.push(item);
            self.shown.push(e);
        }
    }

    /// Lo que hay dentro de un álbum, una playlist, un artista o un podcast.
    /// Enter en una canción la reproduce y sigue con las demás.
    fn open_rows(&mut self, text: &str, out: &mut Vec<ResultItem>) {
        self.shown.clear();
        if !self.connected() {
            return out.push(Self::connect_notice(t(
                "Conecta tu cuenta para verlo",
                "Connect your account to view this",
            )));
        }
        let Some(parent) = self.control.opened() else {
            return out.push(Self::notice(
                t("No hay nada abierto", "Nothing open"),
                t("Búscalo en Spotify", "Search for it in Spotify"),
                "sp-search",
            ));
        };
        let entries = match self.control.list(&open_req(&parent)) {
            ListState::Entries(entries) => entries,
            ListState::Failed(e) => return out.push(Self::failed(&e)),
            _ => {
                let what = match parent.kind.as_str() {
                    "artist" => t("Cargando los álbumes…", "Loading albums…"),
                    "show" => t("Cargando los episodios…", "Loading episodes…"),
                    _ => t("Cargando las canciones…", "Loading songs…"),
                };
                return out.push(Self::notice(what, &parent.title, "music"));
            }
        };
        if entries.is_empty() {
            return out.push(Self::notice(
                t("Está vacío", "It's empty"),
                &parent.title,
                "music",
            ));
        }
        let matches = matcher(text);
        let picked: Vec<Entry> = entries
            .into_iter()
            .filter(|e| matches(&[&e.title, &e.subtitle]))
            .collect();
        if picked.is_empty() {
            return out.push(Self::notice(
                t("Nada coincide", "Nothing matches"),
                t("Prueba con otras palabras", "Try different words"),
                "music",
            ));
        }
        let grid = parent.kind == "artist";
        if grid {
            self.control.need_covers(&open_req(&parent), &picked);
        }
        let n = picked.len() as u32;
        for (i, mut e) in picked.into_iter().enumerate() {
            // Las canciones de un álbum y los episodios llevan su portada.
            e.image = e.image.or_else(|| parent.image.clone());
            let section = match parent.kind.as_str() {
                "artist" if e.flag => t("Sencillos y EP", "Singles & EPs").to_string(),
                "artist" => t("Álbumes", "Albums").to_string(),
                "popular" => {
                    if i18n::is_en() {
                        format!("Popular songs by {}", parent.title)
                    } else {
                        format!("Canciones populares de {}", parent.title)
                    }
                }
                _ if parent.detail.is_empty() => parent.title.clone(),
                _ => format!("{} · {}", parent.title, parent.detail),
            };
            let mut item = self.entry_row(&e, i, n, section, None).extra_key_styled(
                t("Actualizar", "Refresh"),
                Action::Custom(REFRESH),
                "Ctrl+R",
                ActionStyle::new("refresh", 15),
            );
            if grid {
                item.icon = self.big_cover(&e);
            }
            out.push(item);
            self.shown.push(e);
        }
        self.inside = Some(parent);
    }

    /// Cómo se reproduce `entry` según dónde está: dentro de un álbum o una
    /// playlist sigue con las demás; en "Tus me gusta", con las de abajo.
    fn start_of(&self, entry: Entry) -> Start {
        let mut start = Start::from(entry);
        match &self.inside {
            Some(p) if matches!(p.kind.as_str(), "album" | "playlist") => {
                start.context = Some(p.uri.clone());
            }
            Some(p) if matches!(p.kind.as_str(), "liked" | "popular") => {
                if let ListState::Entries(all) = self.control.list(&open_req(p)) {
                    let after = all.iter().skip_while(|e| e.uri != start.entry.uri).skip(1);
                    start.next = after.take(99).map(|e| e.uri.clone()).collect();
                }
            }
            _ => {}
        }
        start
    }

    /// Una fila de las vistas (búsqueda, biblioteca o cola), con las acciones de
    /// Raycast: Enter reproduce; las canciones también tienen radio, cola y
    /// "me gusta" con sus atajos, y lo que tiene algo dentro se puede abrir.
    fn entry_row(
        &self,
        e: &Entry,
        i: usize,
        n: u32,
        section: impl Into<std::borrow::Cow<'static, str>>,
        searched: Option<&str>,
    ) -> ResultItem {
        let icon = self.cover(e, if e.kind == "liked" { "sp-like" } else { "music" });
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
        .primary_label(t("Reproducir", "Play"))
        .primary_icon("play")
        .no_usage()
        .icon(icon)
        .score(score::TOP + 400 + (n - i as u32));
        if let Some((label, icon)) = open_label(&e.kind) {
            item = item.extra_key_styled(
                label,
                Action::Custom(OPEN_ENTRY),
                "Ctrl+Shift+A",
                ActionStyle::new(icon, 0),
            );
        }
        if e.album.is_some() {
            item = item.extra_key_styled(
                t("Ir al álbum", "Go to Album"),
                Action::Custom(OPEN_ALBUM),
                "Ctrl+Shift+A",
                ActionStyle::new("list", 0),
            );
        }
        if e.kind == "artist" {
            item = item
                .extra_key_styled(
                    t("Ver canciones populares", "View Popular Songs"),
                    Action::Custom(OPEN_POPULAR),
                    "Ctrl+Y",
                    ActionStyle::new("list", 0),
                )
                .extra_key_styled(
                    t("Iniciar radio", "Start Radio"),
                    Action::Custom(RADIO_ENTRY),
                    "Ctrl+Shift+R",
                    ActionStyle::new("music", 13),
                );
        }
        if e.kind == "album" {
            let saved = self.control.inner.saved.lock().ok().and_then(|s| s.get(&e.uri).copied());
            item = if saved == Some(true) {
                item.extra_key_styled(
                    t("Quitar de tu biblioteca", "Remove from Library"),
                    Action::Custom(UNSAVE_ALBUM),
                    "Ctrl+Shift+D",
                    ActionStyle::new("minus", 11),
                )
            } else {
                item.extra_key_styled(
                    t("Agregar a tu biblioteca", "Add to Library"),
                    Action::Custom(SAVE_ALBUM),
                    "Ctrl+Shift+S",
                    ActionStyle::new("plus", 11),
                )
            };
        }
        if e.kind == "episode" {
            item = item.extra_key_styled(
                t("Agregar a la cola", "Add to Queue"),
                Action::Custom(QUEUE_ENTRY),
                "Ctrl+Shift+Q",
                ActionStyle::new("plus", 13),
            );
        }
        if e.kind == "track" {
            item = item
                .extra_key_styled(
                    t("Agregar a Tus me gusta", "Add to Liked Songs"),
                    Action::Custom(LIKE_ENTRY),
                    "Ctrl+L",
                    ActionStyle::new("heart", 11),
                )
                .extra_key_styled(
                    t("Iniciar radio", "Start Radio"),
                    Action::Custom(RADIO_ENTRY),
                    "Ctrl+Shift+R",
                    ActionStyle::new("music", 13),
                )
                .extra_key_styled(
                    t("Agregar a la cola", "Add to Queue"),
                    Action::Custom(QUEUE_ENTRY),
                    "Ctrl+Shift+Q",
                    ActionStyle::new("plus", 13),
                )
                .extra_key_styled(
                    t("Agregar a una playlist", "Add to Playlist"),
                    Action::Custom(ADD_ENTRY),
                    "Ctrl+Shift+P",
                    ActionStyle::new("playlist-add", 13),
                );
        }
        if e.uri.starts_with("spotify:") {
            item = item.extra_key_styled(
                t("Abrir en Spotify", "Open in Spotify"),
                Action::Open(e.uri.clone()),
                "Ctrl+O",
                ActionStyle::new("external", 1),
            );
        } else if !e.url.is_empty() {
            item = item.extra_key_styled(
                t("Abrir en Spotify", "Open in Spotify"),
                Action::Open(e.url.clone()),
                "Ctrl+O",
                ActionStyle::new("external", 1),
            );
        }
        if !e.url.is_empty() {
            item = item.extra_key_styled(
                t("Copiar enlace", "Copy Link"),
                Action::Copy(e.url.clone()),
                "Ctrl+Shift+C",
                ActionStyle::new("link", 1),
            );
        }
        if let Some(code) = api::embed_code(&e.url).filter(|_| e.kind != "liked") {
            item = item.extra_key_styled(
                t("Copiar código para insertar", "Copy Embed Code"),
                Action::Copy(code),
                "Ctrl+Shift+E",
                ActionStyle::new("code", 1),
            );
        }
        if e.kind == "track" {
            let artist = e.subtitle.split(" · ").next().unwrap_or("");
            item = item.extra_key_styled(
                t("Copiar artista y título", "Copy Artist and Title"),
                Action::Copy(format!("{artist} – {}", e.title)),
                "Ctrl+Shift+T",
                ActionStyle::new("clipboard", 1),
            );
        }
        if let Some(text) = searched {
            item = item.extra_styled(
                t("Buscar en la app de Spotify", "Search in Spotify App"),
                Action::Open(search_uri(text)),
                ActionStyle::new("search", 15),
            );
        }
        item
    }

    /// Abre Spotify en `entry` y lo reproduce cuando Spotify ya está listo
    /// (hasta 30 s, en otro hilo: el launcher se cierra enseguida).
    fn open_and_play(&self, start: Start) -> Result<(), String> {
        let dir = self
            .dir()
            .ok_or(t("No se encontró la carpeta de caché", "Cache folder not found"))?
            .to_path_buf();
        if start.entry.uri.starts_with("spotify:") {
            open_uri(&start.entry.uri)?;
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
                        .or_else(|| devices.iter().find(|d| d.is_computer))
                        .or_else(|| devices.iter().find(|d| d.flag))
                        .or_else(|| devices.first())
                    else {
                        continue;
                    };
                    match api.play_on(&start, Some(&device.uri)) {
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
            .map_err(|e| {
                if i18n::is_en() {
                    format!("Couldn't start playback: {e}")
                } else {
                    format!("No se pudo reproducir: {e}")
                }
            })?;
        Ok(())
    }

    /// Ejecuta una orden de la cuenta y dice cómo salió.
    fn account<T>(&self, run: impl FnOnce(&Api) -> Result<T, ApiError>, ok: impl FnOnce(T) -> String) -> Result<Outcome, String> {
        let api = self.api()?;
        match run(&api) {
            Ok(v) => Ok(Outcome::Message(ok(v))),
            Err(e) => Err(e.message()),
        }
    }
}

impl Provider for SpotifyProvider {
    fn name(&self) -> &'static str {
        "spotify"
    }

    fn claims(&self, raw: &str) -> bool {
        view_of(raw).is_some()
    }

    fn on_show(&mut self) {
        // Al abrir el launcher ya se pide: si luego escribes «sp», está listo.
        self.control.refresh();
        // Las listas (cola, dispositivos…) cambian: se vuelven a pedir.
        self.control.clear_lists();
        self.control.reset_follow();
        self.control.take_notice();
        if let Ok(mut covers) = self.control.inner.covers.lock() {
            covers.clear(); // las que fallaron se intentan otra vez
        }
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        self.inside = None;
        if let Some((view, text)) = view_of(query.raw).filter(|(v, _)| *v != View::Now) {
            match view {
                View::Now => {}
                View::Search => self.search_rows(text, out),
                View::Library => self.library_rows(text, out),
                View::Devices => self.device_rows(text, out),
                View::Add | View::Remove => self.picker_rows(view, text, out),
                View::Open => self.open_rows(text, out),
                View::Play => self.play_rows(text, out),
                View::Queue | View::Lyrics => {
                    self.control.refresh();
                    self.control.wait_loaded(Duration::from_millis(400));
                    let np = self.control.now();
                    if view == View::Queue {
                        self.queue_rows(text, &np, out);
                    } else {
                        self.lyrics_rows(text, &np, out);
                    }
                }
            }
            return;
        }
        let Some(filter) = filter_of(query.raw) else {
            if query.text.is_empty() {
                return;
            }
            for &(key, ..) in COMMAND_DEFS {
                if let Some((mut item, words)) = command(key) {
                    let alt = item.alt_title.as_deref().unwrap_or("");
                    if let Some(s) = query.fuzzy.best_score([item.title.as_str(), alt, words]) {
                        if key == CURRENT_KEY {
                            item.subtitle = self.current_label(true);
                        }
                        out.push(item.score(score::FUZZY_BASE + s));
                    }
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
            if self.connected() && np.running && !np.title.is_empty() {
                let req = about_req(&np);
                self.control.list(&req);
                // Al ponerla a sonar ya se puede saber (en pausa, a veces la
                // cuenta no dice qué canción es).
                if np.playing
                    && !self.was_playing
                    && self.control.about(&np).is_some_and(|a| a.liked.is_none() && !a.checking)
                {
                    self.control.reload(&req);
                }
            }
            self.was_playing = np.playing;
            return;
        }
        if let Some(wanted) = volume_query(&lower) {
            self.volume_rows(wanted, out);
            return;
        }
        // `sp cola`, `sp letra`…: el comando que abre esa vista, primero.
        if let Some((item, _)) = SUBMODES
            .iter()
            .find(|(word, _)| *word == lower)
            .and_then(|(_, key)| command(key))
        {
            out.push(item.no_usage().score(score::TOP + 950));
        }
        // Buscar: con la cuenta, los resultados aquí mismo; siempre, la
        // búsqueda en la app.
        let search_title = if i18n::is_en() {
            format!("Search “{}” in Spotify app", filter.trim())
        } else {
            format!("Buscar «{}» en la app de Spotify", filter.trim())
        };
        out.push(
            ResultItem::new(
                "spotify:search",
                search_title,
                Action::Open(search_uri(filter)),
            )
            .subtitle(t("Abre la búsqueda en Spotify", "Open search in Spotify"))
            .kind("Spotify")
            .primary_label(t("Buscar", "Search"))
            .primary_icon("search")
            .no_usage()
            .icon(Icon::Builtin("sp-search"))
            .score(if self.connected() { score::TOP + 100 } else { score::TOP + 900 }),
        );
        if self.connected() {
            let state = self.control.list(&format!("search:all:{}", filter.trim()));
            self.entry_rows(state, out);
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(COMMAND_DEFS.iter().filter_map(|d| self.resolve(d.0)));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        let (mut item, _) = command(key)?;
        if key == CURRENT_KEY {
            item.subtitle = self.current_label(false);
        }
        Some(item)
    }

    fn run_confirmed(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        if id == FORGET_SEARCHES {
            self.control.forget_search(None);
            return Ok(Outcome::Refresh(
                t("Búsquedas borradas", "Searches cleared").into(),
            ));
        }
        Ok(Outcome::Hide)
    }

    /// «Poner volumen…» con el número escrito en su casilla.
    fn run_argument(&mut self, item: &ResultItem, id: u32, text: &str) -> Result<Outcome, String> {
        if item.key != "spotify:volume" && item.key != VOLUME_ROW_KEY {
            return self.run_custom(item, id);
        }
        let level = text
            .trim()
            .trim_end_matches('%')
            .trim()
            .parse::<u32>()
            .map_err(|_| {
                t(
                    "Escribe un número del 0 al 100",
                    "Enter a number from 0 to 100",
                )
                .to_string()
            })?;
        self.run_custom(item, VOLUME_SET + level.min(100))
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        let outcome = self.run_action(item, id)?;
        // "Cerrar al usar una acción" (menos viendo la letra, que se sigue leyendo).
        let closes = options().close_on_action
            && CLOSING.contains(&id)
            && item.key != SHEET_KEY
            && !item.key.starts_with("spotify:row:lyric:");
        Ok(match outcome {
            Outcome::Message(_) | Outcome::Refresh(_) if closes => Outcome::Hide,
            outcome => outcome,
        })
    }
}

impl SpotifyProvider {
    fn run_action(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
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
        // Lo mismo, pero el aviso solo sale si el launcher queda abierto.
        let quiet = |message: String| {
            Ok(if in_mode { Outcome::Message(message) } else { Outcome::Hide })
        };
        if id == u32::MAX {
            return Ok(Outcome::Message(String::new()));
        }
        if id == OPEN_MODE {
            return Ok(Outcome::SetQuery(format!("{PREFIX} ")));
        }
        if matches!(id, OPEN_SUB | OPEN_ADD) {
            self.set_next_song(None); // la que suena
        }
        if id == OPEN_SUB {
            return Ok(Outcome::SetQuery(sub_query(&item.key)));
        }
        match id {
            OPEN_LIBRARY => return Ok(Outcome::SetQuery(format!("{LIBRARY_PREFIX} "))),
            OPEN_SEARCH => return Ok(Outcome::SetQuery(format!("{SEARCH_PREFIX} "))),
            OPEN_ADD => return Ok(Outcome::SetQuery(sub_query("spotify:add"))),
            OPEN_DEVICES => return Ok(Outcome::SetQuery(sub_query("spotify:devices"))),
            REFRESH => {
                self.control.clear_lists();
                if let Ok(mut songs) = self.control.inner.songs_in.lock() {
                    songs.clear();
                }
                self.control.force_refresh();
                return Ok(Outcome::Refresh(String::new()));
            }
            TOGGLE_QUEUE => {
                // En este computador, con el control de Windows; si suena en
                // otro lado, con la cuenta.
                if self.control.now().playing
                    || self.shown_entry(item).is_some_and(|e| e.title == self.control.now().title)
                {
                    let playing = self.control.now().playing;
                    self.control.send(Command::PlayPause);
                    return quiet(
                        if playing {
                            t("En pausa", "Paused")
                        } else {
                            t("Reproduciendo", "Playing")
                        }
                        .into(),
                    );
                }
                return self.account(|a| a.toggle_playback(), |_| String::new());
            }
            SKIP_TO => {
                let entry = self
                    .shown_entry(item)
                    .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
                let place = self.row_of(item).and_then(|i| self.places.get(i).copied());
                let (Some(place), ListState::Entries(listed)) = (place, self.control.list("queue")) else {
                    return Ok(Outcome::Warn(
                        t("La cola cambió. Inténtalo otra vez", "The queue changed. Try again").into(),
                    ));
                };
                let listed = queue_uris(&listed);
                let doing = if i18n::is_en() {
                    format!("Jumping to “{}”…", entry.title)
                } else {
                    format!("Saltando a «{}»…", entry.title)
                };
                return self.control.background(doing, move |c, api| {
                    c.jump(api, &entry.uri, &entry.title, place, &listed)
                });
            }
            PICK | DROP => {
                let entry = self
                    .shown_entry(item)
                    .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
                let ListState::Playlists(picker) = self.control.list(&self.picker_req()) else {
                    return Ok(Outcome::Warn(t("Inténtalo otra vez", "Please try again").into()));
                };
                // La versión más nueva (pudo cambiar al agregar otra canción).
                let entry = picker.list.iter().find(|e| e.uri == entry.uri).cloned().unwrap_or(entry);
                let known = picker.has.get(&entry.uri).copied();
                if id == DROP {
                    let doing = if i18n::is_en() {
                        format!("Removing from “{}”…", entry.title)
                    } else {
                        format!("Quitando de «{}»…", entry.title)
                    };
                    return self.control.background(doing, move |c, api| {
                        c.drop_from(api, &picker.song, &entry)
                    });
                }
                if known == Some(true) {
                    return Ok(already_in(&picker.song.1, &entry));
                }
                let doing = if i18n::is_en() {
                    format!("Adding to “{}”…", entry.title)
                } else {
                    format!("Agregando a «{}»…", entry.title)
                };
                return self.control.background(doing, move |c, api| {
                    c.add_to(api, &picker.song, &entry, known)
                });
            }
            OPEN_ENTRY => {
                let entry = self
                    .shown_entry(item)
                    .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
                self.control.open_next(Some(entry));
                return Ok(Outcome::SetQuery(format!("{} ", View::Open.prefix())));
            }
            OPEN_ALBUM => {
                let entry = self
                    .shown_entry(item)
                    .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
                return self.open_album(entry);
            }
            OPEN_NOW_ALBUM => {
                let (_, song) = self.song_now()?;
                return self.open_album(song);
            }
            OPEN_POPULAR => {
                let entry = self
                    .shown_entry(item)
                    .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
                self.control.open_next(Some(Entry { kind: "popular".into(), ..entry }));
                return Ok(Outcome::SetQuery(format!("{} ", View::Open.prefix())));
            }
            SAVE_ALBUM | UNSAVE_ALBUM => {
                let entry = self
                    .shown_entry(item)
                    .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
                let on = id == SAVE_ALBUM;
                self.api()?.set_saved(&entry.uri, on).map_err(|e| e.message())?;
                if let Ok(mut saved) = self.control.inner.saved.lock() {
                    saved.insert(entry.uri.clone(), on);
                }
                // Tu biblioteca se pone al día sin volver a cargarla.
                if let Ok(mut lists) = self.control.inner.lists.lock()
                    && let Some(ListState::Entries(library)) = lists.get_mut("libraryview")
                {
                    library.retain(|e| e.uri != entry.uri);
                    if on {
                        let at = library.iter().position(|e| !matches!(e.kind.as_str(), "liked" | "playlist"));
                        library.insert(at.unwrap_or(library.len()), entry.clone());
                    }
                }
                let title = entry.title;
                return Ok(Outcome::Refresh(if on {
                    if i18n::is_en() {
                        format!("Saved “{title}” to Your Library")
                    } else {
                        format!("«{title}» está en tu biblioteca")
                    }
                } else if i18n::is_en() {
                    format!("Removed “{title}” from Your Library")
                } else {
                    format!("«{title}» ya no está en tu biblioteca")
                }));
            }
            SEARCH_AGAIN => return Ok(Outcome::SetQuery(format!("{SEARCH_PREFIX} {}", item.title))),
            FORGET_SEARCH => {
                self.control.forget_search(Some(&item.title));
                return Ok(Outcome::Refresh(
                    t("Búsqueda borrada", "Search removed").into(),
                ));
            }
            FORGET_SEARCHES => {
                return Ok(Outcome::Confirm(Confirm {
                    title: t("Borrar búsquedas", "Clear Searches").into(),
                    message: t(
                        "¿Seguro que quieres borrar todas las búsquedas recientes?",
                        "Are you sure you want to clear all recent searches?",
                    )
                    .into(),
                    button: t("Borrar", "Clear").into(),
                    icon: "sp-search",
                }));
            }
            START_DJ => return self.start_dj(),
            COPY_EMBED => {
                let (_, song) = self.song_now()?;
                let code = api::embed_code(&song.url)
                    .ok_or(t("No se pudo copiar el código", "Couldn't copy embed code"))?;
                return copy_to_clipboard(&code).map(|_| {
                    Outcome::Message(t("Se copió el código", "Embed code copied").into())
                });
            }
            PLAY_FIRST => {
                let entry = match self.shown.first() {
                    Some(entry) => entry.clone(),
                    None => {
                        let found = self.api()?.search(&self.typed, Some("track")).map_err(|e| e.message())?;
                        let Some(entry) = found.into_iter().next() else {
                            let msg = if i18n::is_en() {
                                format!("Couldn't find “{}”", self.typed)
                            } else {
                                format!("No se encontró «{}»", self.typed)
                            };
                            return Ok(Outcome::Warn(msg));
                        };
                        entry
                    }
                };
                self.play_entry(entry)?;
                return Ok(Outcome::Hide);
            }
            ADD_ENTRY => {
                let entry = self
                    .shown_entry(item)
                    .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
                self.set_next_song(Some((entry.uri, entry.title)));
                return Ok(Outcome::SetQuery(sub_query("spotify:add")));
            }
            SEEK_LINE => {
                let ms = item.key.rsplit(':').next().and_then(|ms| ms.parse().ok());
                let at = Duration::from_millis(ms.ok_or(t(
                    "Ese renglón no tiene tiempo",
                    "That line has no timestamp",
                ))?);
                // Se marca ya, sin esperar a que Spotify lo cuente.
                if let Ok(mut state) = self.control.inner.state.lock() {
                    state.position = at;
                    state.sampled = Some(SystemTime::now());
                }
                self.control.send(Command::SeekTo(at));
                self.set_following(true);
                let msg = if i18n::is_en() {
                    format!("Jumped to {}", clock(at))
                } else {
                    format!("Ahora en {}", clock(at))
                };
                return Ok(Outcome::Message(msg));
            }
            FOLLOW => {
                let on = self.control.inner.follow.lock().is_ok_and(|f| f.off);
                self.set_following(on);
                return Ok(Outcome::Refresh(
                    if on {
                        t("Siguiendo la letra", "Following lyrics")
                    } else {
                        t("La letra ya no se mueve sola", "Stopped following lyrics")
                    }
                    .into(),
                ));
            }
            _ => {}
        }
        // Radio, cola y "me gusta" de una canción de la lista.
        if matches!(id, RADIO_ENTRY | QUEUE_ENTRY | LIKE_ENTRY) {
            let entry = self
                .shown_entry(item)
                .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
            let track_id = entry.uri.rsplit(':').next().unwrap_or("").to_string();
            return match id {
                RADIO_ENTRY => {
                    open_uri(&format!("spotify:radio:{}:{track_id}", entry.kind))?;
                    Ok(Outcome::Hide)
                }
                QUEUE_ENTRY => self.account(
                    |a| a.queue_uri(&entry.uri),
                    |_| {
                        if i18n::is_en() {
                            format!("Added “{}” to queue", entry.title)
                        } else {
                            format!("«{}» va después en la cola", entry.title)
                        }
                    },
                ),
                _ => self.account(
                    |a| a.save_track(&entry.uri),
                    |_| {
                        if i18n::is_en() {
                            format!("Saved “{}” to Liked Songs", entry.title)
                        } else {
                            format!("«{}» está en Tus me gusta", entry.title)
                        }
                    },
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
        // El volumen de Spotify (el de su barra, no el de Windows).
        if (VOLUME_SET..=VOLUME_SET + 100).contains(&id) {
            let level = self.change_volume(|_| Ok(id - VOLUME_SET))?;
            let msg = if i18n::is_en() {
                format!("Spotify volume: {level}%")
            } else {
                format!("Volumen de Spotify: {level} %")
            };
            return done(&msg);
        }
        if id == VOLUME_UP || id == VOLUME_DOWN {
            let level = self.change_volume(|now| {
                let now = now()?;
                Ok(if id == VOLUME_UP { now + 10 } else { now.saturating_sub(10) })
            })?;
            let msg = if i18n::is_en() {
                format!("Spotify volume: {level}%")
            } else {
                format!("Volumen de Spotify: {level} %")
            };
            return done(&msg);
        }
        // Filas de las listas de la cuenta.
        if id == TRANSFER {
            let entry = self
                .shown_entry(item)
                .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
            if let Err(e) = self.api()?.transfer(&entry.uri) {
                return Err(e.message());
            }
            // Spotify tarda en contarlo: la marca se mueve ya.
            if let Ok(mut lists) = self.control.inner.lists.lock()
                && let Some(ListState::Entries(devices)) = lists.get_mut("devices")
            {
                devices.iter_mut().for_each(|d| d.flag = d.uri == entry.uri);
            }
            self.control.force_refresh();
            let msg = if i18n::is_en() {
                format!("Now playing on “{}”", entry.title)
            } else {
                format!("Ahora suena en «{}»", entry.title)
            };
            return Ok(Outcome::Refresh(msg));
        }
        if id == PLAY_ENTRY {
            let entry = self
                .shown_entry(item)
                .ok_or(t("Esa fila ya no está", "That item is no longer available"))?;
            return self.play_entry(entry);
        }
        match id {
            LIKE | UNLIKE => {
                let (api, song) = self.song_now()?;
                let on = id == LIKE;
                api.set_saved(&song.uri, on).map_err(|e| e.message())?;
                self.control.mark_liked(on);
                let title = song.title;
                return Ok(Outcome::Message(if on {
                    if i18n::is_en() {
                        format!("Saved “{title}” to Liked Songs")
                    } else {
                        format!("«{title}» está en Tus me gusta")
                    }
                } else if i18n::is_en() {
                    format!("Removed “{title}” from Liked Songs")
                } else {
                    format!("«{title}» ya no está en Tus me gusta")
                }));
            }
            COPY_URL => {
                let (_, song) = self.song_now()?;
                return copy_to_clipboard(&song.url)
                    .map(|_| Outcome::Message(t("Se copió el enlace", "Link copied").into()));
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
            return Ok(Outcome::Warn(
                t("Spotify no está abierto", "Spotify isn't open").into(),
            ));
        }
        match id {
            PLAY_PAUSE => {
                self.control.send(Command::PlayPause);
                quiet(
                    if np.playing {
                        t("En pausa", "Paused")
                    } else {
                        t("Reproduciendo", "Playing")
                    }
                    .into(),
                )
            }
            NEXT => {
                self.control.send(Command::Next);
                quiet(t("Siguiente canción", "Next track").into())
            }
            PREVIOUS => {
                self.control.send(Command::Previous);
                quiet(t("Canción anterior", "Previous track").into())
            }
            SHUFFLE => {
                let on = !np.shuffle.unwrap_or(false);
                self.control.send(Command::Shuffle(on));
                done(if on {
                    t("Aleatorio activado", "Shuffle on")
                } else {
                    t("Aleatorio desactivado", "Shuffle off")
                })
            }
            REPEAT => {
                let next = np.repeat.unwrap_or_default().next();
                self.control.send(Command::Repeat(next));
                done(&format!("{}: {}", t("Repetir", "Repeat"), next.label()))
            }
            RESTART => {
                self.control.send(Command::SeekTo(Duration::ZERO));
                quiet(t("Desde el principio", "Restarted track").into())
            }
            FORWARD => {
                let mut at = np.position_now() + SKIP;
                if np.duration > Duration::ZERO {
                    at = at.min(np.duration.saturating_sub(Duration::from_secs(1)));
                }
                self.control.send(Command::SeekTo(at));
                quiet(if i18n::is_en() {
                    format!("Skipped forward to {}", clock(at))
                } else {
                    format!("Adelantada a {}", clock(at))
                })
            }
            BACK => {
                let at = np.position_now().saturating_sub(SKIP);
                self.control.send(Command::SeekTo(at));
                quiet(if i18n::is_en() {
                    format!("Skipped back to {}", clock(at))
                } else {
                    format!("Atrasada a {}", clock(at))
                })
            }
            COPY_SONG => {
                let song = np.song();
                if song.is_empty() {
                    return Ok(Outcome::Warn(t("No suena nada", "Nothing playing").into()));
                }
                let msg = if i18n::is_en() {
                    format!("Copied “{song}”")
                } else {
                    format!("Se copió «{song}»")
                };
                copy_to_clipboard(&song).map(|_| Outcome::Message(msg))
            }
            RADIO => {
                // La radio de la canción: con la cuenta se sabe su id exacto;
                // sin ella, se busca en la app.
                let uri = self
                    .song_now()
                    .ok()
                    .map(|(_, song)| format!("spotify:radio:track:{}", playlist_id(&song.uri)))
                    .unwrap_or_else(|| search_uri(&np.song()));
                open_uri(&uri)?;
                Ok(Outcome::Hide)
            }
            _ => Ok(Outcome::Hide),
        }
    }
}

impl SpotifyProvider {
    /// Reproduce `entry` (con lo que le sigue, si está dentro de algo).
    fn play_entry(&self, entry: Entry) -> Result<Outcome, String> {
        let start = self.start_of(entry.clone());
        let api = self.api()?;
        // Spotify cerrado: se abre en lo elegido y, en cuanto aparece
        // como dispositivo de la cuenta, empieza a sonar.
        if !self.control.now().running {
            self.open_and_play(start)?;
            return Ok(Outcome::Hide);
        }
        match api.play(&start) {
            Ok(()) => {
                self.control.clear_playing();
                self.control.force_refresh();
                let msg = if i18n::is_en() {
                    format!("Playing “{}”", entry.title)
                } else {
                    format!("Reproduciendo «{}»", entry.title)
                };
                Ok(Outcome::Message(msg))
            }
            // Sin Premium, reproducir abre lo elegido en la app.
            Err(ApiError::Premium) if entry.uri.starts_with("spotify:") => {
                open_uri(&entry.uri)?;
                Ok(Outcome::Hide)
            }
            // Spotify abierto pero sin sonar en ningún lado: igual que
            // si estuviera cerrado.
            Err(ApiError::NoDevice) => {
                self.open_and_play(start)?;
                Ok(Outcome::Hide)
            }
            Err(e) => Err(e.message()),
        }
    }

    /// Abre el álbum de la canción `song`.
    /// La cuenta y la canción que se está viendo, o por qué no se puede.
    fn song_now(&self) -> Result<(Api, Entry), String> {
        let api = self.api()?;
        let song = self.control.song(&api).map_err(|e| e.message())?;
        let song = song.ok_or(t(
            "No se encontró en tu cuenta lo que suena",
            "Couldn't find the currently playing track in your account",
        ))?;
        Ok((api, song))
    }

    fn open_album(&self, song: Entry) -> Result<Outcome, String> {
        let Some(album) = song.album else {
            return Ok(Outcome::Warn(
                t(
                    "No se sabe de qué álbum es",
                    "Album information isn't available",
                )
                .into(),
            ));
        };
        self.control.open_next(Some(*album));
        Ok(Outcome::SetQuery(format!("{} ", View::Open.prefix())))
    }
}

/// Los resultados de "Todo" según Ajustes: sin podcasts, y primero lo elegido.
fn arrange(mut entries: Vec<Entry>) -> Vec<Entry> {
    let options = options();
    if options.music_only {
        entries.retain(|e| !matches!(e.kind.as_str(), "show" | "episode"));
    }
    entries.sort_by_key(|e| e.kind != options.top_view);
    entries
}

/// Dice si algo coincide con lo escrito (todo, si no hay nada escrito).
fn matcher(text: &str) -> impl Fn(&[&str]) -> bool {
    let text = text.trim().to_string();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(&text);
    let fuzzy = std::cell::RefCell::new(fuzzy);
    move |fields| text.is_empty() || fields.iter().any(|f| fuzzy.borrow_mut().score(f).is_some())
}

/// Qué se ve al abrir algo de este tipo (`None`: no tiene nada dentro): (etiqueta, ícono).
fn open_label(kind: &str) -> Option<(&'static str, &'static str)> {
    match kind {
        "album" | "playlist" | "liked" => Some((t("Ver canciones", "View Songs"), "list")),
        "artist" => Some((t("Ver álbumes", "View Albums"), "grid")),
        "show" => Some((t("Ver episodios", "View Episodes"), "list")),
        _ => None,
    }
}

/// El pedido de lo que hay dentro de `entry`.
fn open_req(entry: &Entry) -> String {
    format!("open:{}:{}", entry.kind, entry.uri)
}

/// `spotify:playlist:ID` → `ID`.
fn playlist_id(uri: &str) -> &str {
    uri.rsplit(':').next().unwrap_or(uri)
}

/// La canción ya está en la playlist: no se hizo nada.
fn already_in(title: &str, playlist: &Entry) -> Outcome {
    Outcome::Warn(if i18n::is_en() {
        format!("“{title}” is already in “{}”", playlist.title)
    } else {
        format!("«{title}» ya está en «{}»", playlist.title)
    })
}

/// Copia `text` al portapapeles. Aquí no hay acceso al del launcher, así que
/// se usa el de Windows directamente.
#[cfg(windows)]
fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    use std::io::Write;
    // `clip.exe` espera UTF-16 con BOM para no dañar las tildes.
    let mut child = std::process::Command::new("clip.exe")
        .stdin(std::process::Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            if i18n::is_en() {
                format!("Couldn't copy: {e}")
            } else {
                format!("No se pudo copiar: {e}")
            }
        })?;
    let mut bytes = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    if let Some(stdin) = child.stdin.as_mut() {
        stdin.write_all(&bytes).map_err(|e| {
            if i18n::is_en() {
                format!("Couldn't copy: {e}")
            } else {
                format!("No se pudo copiar: {e}")
            }
        })?;
    }
    drop(child.stdin.take());
    let _ = child.wait();
    Ok(())
}

#[cfg(not(windows))]
fn copy_to_clipboard(_text: &str) -> Result<(), String> {
    Err(t(
        "copiar todavía no está disponible en este sistema",
        "copying is not available on this system yet",
    )
    .into())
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
        assert_eq!(view_of("sp feid"), Some((View::Now, "feid")));
        assert_eq!(view_of("spotify "), Some((View::Now, "")));
        assert_eq!(view_of("spo"), None);
        assert_eq!(sub_query("spotify:search"), "spsearch ");
        assert_eq!(sub_query("spotify:library"), "splibrary ");
        assert_eq!(View::Library.filters()[1].0, "Playlists");
        View::Search.set_filter(99);
        assert_eq!(View::Search.filter(), SEARCH_FILTERS.len() - 1);
        View::Search.set_filter(0);
        assert_eq!(library_section_of("track"), "Tus me gusta");
        assert_eq!(filter_kind("liked"), "playlist");
        i18n::with_lang(vermar_core::Lang::En, || {
            assert_eq!(library_section_of("track"), "Liked Songs");
            assert_eq!(Options::top_views()[0], ("artist", "Artists"));
            assert_eq!(Options::library_views()[0], ("", "All"));
            let (vol, _) = command("spotify:volume").unwrap();
            assert_eq!(vol.title, "Set Volume…");
            assert_eq!(vol.argument, Some("Volume"));
            assert!(vol.arg_numeric);
        });
    }

    /// «Agregar a una playlist» nunca quita: si la canción ya está, avisa.
    #[test]
    fn agregar_no_quita() {
        let mut spotify = SpotifyProvider::new(None);
        let list = Entry {
            kind: "playlist".into(),
            title: "Salsa".into(),
            uri: "spotify:playlist:1".into(),
            snapshot: "a".into(),
            ..Entry::default()
        };
        let song: Song = ("spotify:track:1".into(), "Real Love".into());
        *spotify.control.inner.song.lock().unwrap() = Some(song.clone());
        let req = spotify.picker_req();
        let picker = Picker {
            song,
            list: vec![list.clone()],
            has: HashMap::from([(list.uri.clone(), true)]),
            done: true,
        };
        spotify.control.inner.lists.lock().unwrap().insert(req, ListState::Playlists(picker));
        spotify.shown = vec![list];
        let row = ResultItem::new("spotify:row:0:spotify:playlist:1", "Salsa", Action::Custom(PICK));
        // Dos veces seguidas: sigue igual.
        for _ in 0..2 {
            assert_eq!(
                spotify.run_custom(&row, PICK),
                Ok(Outcome::Warn("«Real Love» ya está en «Salsa»".into()))
            );
        }
    }

    #[test]
    fn busquedas_recientes() {
        let mut recent = Recent::default();
        recent.add("feid".into());
        recent.add("karol g".into());
        // Otra vez la misma (con otras mayúsculas): sube, no se repite.
        assert!(recent.add("Feid".into()));
        assert_eq!(recent.list, ["Feid", "karol g"]);
        assert!(!recent.add("Feid".into()));
        // Recién escrita todavía no se guarda.
        recent.waiting = Some(("mora".into(), std::time::Instant::now()));
        assert!(!recent.settle() && recent.waiting.is_some());
    }

    #[test]
    fn opciones() {
        assert_eq!(Options::top_views()[0], ("artist", "Artistas"));
        assert_eq!(Options::library_views()[0], ("", "Todo"));
        let of = |kind: &str| Entry { kind: kind.into(), ..Entry::default() };
        let kinds: Vec<String> =
            arrange(vec![of("track"), of("artist"), of("show")]).into_iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["artist", "track", "show"]);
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
        assert_eq!(volume_query("volume 70%"), Some(Some(70)));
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
    fn vistas_sin_filtros() {
        for view in View::ALL {
            assert_eq!(view_of(&format!("{} hola", view.prefix())), Some((view, "hola")));
            view.set_filter(0);
            assert_eq!(view.filter(), 0);
        }
        assert!(View::Queue.filters().is_empty());
        assert_eq!(View::Queue.kind(), None);
        // `sp cola` abre la vista con Enter; escribirlo no salta solo.
        assert_eq!(view_of("sp cola"), Some((View::Now, "cola")));
        for (_, key) in SUBMODES {
            assert!(command(key).is_some() && view_of(&sub_query(key)).is_some());
        }
    }

    fn uris(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn salto_en_la_cola() {
        let listed = uris("a b c d e");
        assert_eq!(position_now(&listed, "d", 3, &listed), Ok(3));
        // Avanzó una canción mientras tanto (y entró otra al final).
        assert_eq!(position_now(&uris("b c d e f"), "d", 3, &listed), Ok(2));
        // Esa ya sonó.
        assert!(position_now(&uris("c d e f"), "b", 1, &listed).is_err());
        // Repetida: se elige la que tocaste, no la primera.
        let twice = uris("a b c b d");
        assert_eq!(position_now(&twice, "b", 3, &twice), Ok(3));
        assert_eq!(position_now(&uris("b c b d e"), "b", 3, &twice), Ok(2));
        // La cola es otra: solo si está una sola vez.
        assert_eq!(position_now(&uris("x y d z"), "d", 3, &listed), Ok(2));
        assert!(position_now(&uris("x d y d"), "d", 3, &listed).is_err());
    }

    #[test]
    fn seguir_la_letra() {
        let line = |s: u64| Line { at: Some(Duration::from_secs(s)), text: "x".into() };
        let mut f = Follow { lines: vec![line(1), line(2)], active: Some(0), ..Follow::default() };
        let first = lyric_key(0, &f.lines[0]);
        let second = lyric_key(1, &f.lines[1]);
        assert_eq!(first, "spotify:row:lyric:0:1000");
        assert_eq!(f.step(Some("otra")), Some(first.clone()));
        assert_eq!(f.step(Some(&first)), None);
        f.active = Some(1);
        assert_eq!(f.step(Some(&first)), Some(second.clone()));
        // Moviste la selección: deja de seguir.
        assert_eq!(f.step(Some(&first)), None);
        assert!(f.off);
        assert_eq!(f.step(Some(&second)), None);
    }

    #[test]
    fn id_de_playlist() {
        assert_eq!(playlist_id("spotify:playlist:abc"), "abc");
    }
}
