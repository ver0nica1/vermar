//! Íconos reales de apps y archivos, nítidos a cualquier escala de pantalla.
//!
//! - Se dibujan a 24 px lógicos (24 px al 100 %, 30 px al 125 %, 36 px al
//!   150 %): el ícono se prepara *exactamente* a ese tamaño físico, así Slint lo
//!   copia píxel a píxel sin estirarlo.
//! - Se extraen grandes y se reducen con Lanczos3 en luz lineal ([`pixels`]),
//!   nunca estirando íconos pequeños. Las apps de la Tienda usan el logo sin
//!   placa de su paquete acorde al tema ([`uwp`]); el resto, el ícono del shell
//!   ([`extract`]).
//! - Ya procesados se guardan en un solo archivo empaquetado
//!   `%LOCALAPPDATA%\vermar\icons\icons-v3.pack` (uno por tamaño y tema).
//!   Al arrancar, un hilo lo lee de una sola vez en una sola lectura secuencial
//!   (~1 MB, unos milisegundos incluso al encender el PC; antes eran ~800
//!   archivos sueltos y tardaban más de 20 s). El hilo de la interfaz nunca
//!   lee íconos del disco al dibujar.
//! - La lista los pide fila por fila *cuando la fila se dibuja* (ver
//!   [`ResultsModel`]): de 50 resultados solo se cargan los visibles.
//! - Si no se puede extraer, la fila muestra un ícono genérico vectorial.

mod emoji_render;
#[cfg_attr(not(windows), path = "../linux/extract.rs")]
mod extract;
pub(crate) mod pixels;
#[cfg(windows)]
mod uwp;

pub use emoji_render::{EmojiCache, run_emoji_worker};

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use slint::{Image, Model, ModelNotify, ModelTracker, Rgba8Pixel, SharedPixelBuffer};
use vermar_core::Icon;
#[cfg(windows)]
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoFreeUnusedLibraries, CoInitializeEx,
};

use crate::ResultRow;

/// Tamaño lógico con que se dibujan los íconos (debe coincidir con launcher.slint y settings.slint).
pub const ICON_LOGICAL: f32 = 24.0;
/// Tamaño lógico de los avatares de creador en la Tienda (20 px = 25 px a 125 %).
pub const AVATAR_LOGICAL: f32 = 20.0;
/// Solo se retienen en memoria los pocos íconos visibles en pantalla (~10 filas).
const MAX_IN_MEMORY: usize = 32;

/// Extensiones cuyo ícono depende del archivo concreto (no solo del tipo).
const OWN_ICON: &[&str] = &["exe", "lnk", "ico", "url", "appref-ms", "msc", "cpl", "scr"];

/// Clave de caché y ruta a consultar para un ícono de Windows. `None` si el
/// ícono no viene de Windows (los propios y los emoji los dibuja la interfaz).
pub fn shell_key(icon: &Icon) -> Option<(String, &str)> {
    match icon {
        Icon::Shell(source) => Some((source.to_lowercase(), source)),
        Icon::File { path, folder: true } => {
            // Las carpetas comparten ícono; las de la carpeta de usuario
            // (Descargas, Documentos...) tienen el suyo.
            let depth = path.matches('\\').count();
            let key = if depth <= 3 {
                path.to_lowercase()
            } else {
                "kind:folder".to_string()
            };
            Some((key, path))
        }
        Icon::File {
            path,
            folder: false,
        } => {
            let ext = path
                .rsplit_once('.')
                .filter(|(_, e)| !e.contains('\\'))
                .map(|(_, e)| e.to_lowercase())
                .unwrap_or_default();
            let key = if OWN_ICON.contains(&ext.as_str()) {
                path.to_lowercase()
            } else {
                format!("ext:{ext}")
            };
            Some((key, path))
        }
        _ => None,
    }
}

/// Nombre de archivo estable para una clave, tamaño y tema (FNV-1a de 64 bits).
fn file_name(key: &str, px: u32, dark: bool) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in key.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let tag = if dark { 'd' } else { 'l' };
    // "-v3": Lanczos3 en luz lineal, 24 px lógicos, tema activo.
    format!("{hash:016x}-{px}-{tag}-v3.png")
}

struct Job {
    key: String,
    source: String,
    /// Nombre en la caché empaquetada (`<hash>-<px>-<tema>-v3.png`).
    name: String,
    /// Tamaño final en píxeles reales.
    px: u32,
    #[cfg_attr(not(windows), allow(dead_code))]
    dark: bool,
}

const PACK_FILE: &str = "icons-v3.pack";
const PACK_MAGIC: &[u8; 4] = b"VMI3";

pub struct IconCache {
    dir: Option<PathBuf>,
    /// Lado del ícono en píxeles reales para la escala actual.
    px: Cell<u32>,
    /// Escala física activa (para avatares de 20 px, etc.).
    scale: Cell<f32>,
    /// Tema activo de la interfaz (para variantes UWP `altform-unplated` / `lightunplated`).
    dark: Cell<bool>,
    /// Pequeño LRU (los más recientes al final) solo para los íconos visibles.
    memory: RefCell<Vec<(String, Image)>>,
    /// Pedidos al hilo (o que fallaron): no se vuelven a pedir en esta sesión.
    requested: RefCell<HashSet<String>>,
    jobs: Option<Sender<Job>>,
    /// Los PNG del paquete, ya en memoria (nombre → contenido).
    stored: Stored,
    /// ¿Ya se terminó de cargar el paquete en memoria?
    loaded: Arc<AtomicBool>,
}

type Stored = Arc<Mutex<HashMap<String, Arc<[u8]>>>>;

fn lock_stored(stored: &Stored) -> std::sync::MutexGuard<'_, HashMap<String, Arc<[u8]>>> {
    stored.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lee el paquete binario `icons-v3.pack`: `VMI3` seguido de registros
/// `[name_len: u16 LE][data_len: u32 LE][name][png]`. Si el último registro
/// quedó truncado por un corte de luz, devuelve todo lo válido anterior.
fn parse_pack(bytes: &[u8]) -> Option<(HashMap<String, Arc<[u8]>>, usize)> {
    if bytes.len() < PACK_MAGIC.len() || &bytes[..PACK_MAGIC.len()] != PACK_MAGIC {
        return None;
    }
    let mut map = HashMap::new();
    let mut records = 0usize;
    let mut i = PACK_MAGIC.len();
    while i + 6 <= bytes.len() {
        let name_len = u16::from_le_bytes([bytes[i], bytes[i + 1]]) as usize;
        let data_len = u32::from_le_bytes([bytes[i + 2], bytes[i + 3], bytes[i + 4], bytes[i + 5]]) as usize;
        i += 6;
        let Some(end) = i.checked_add(name_len).and_then(|n| n.checked_add(data_len)) else {
            break;
        };
        if end > bytes.len() {
            break;
        }
        if let Ok(name) = std::str::from_utf8(&bytes[i..i + name_len]) {
            let png = &bytes[i + name_len..end];
            map.insert(name.to_string(), Arc::<[u8]>::from(png));
            records += 1;
        }
        i = end;
    }
    Some((map, records))
}

fn write_pack_atomic(path: &std::path::Path, map: &HashMap<String, Arc<[u8]>>) -> bool {
    let mut buf = Vec::with_capacity(
        PACK_MAGIC.len()
            + map
                .iter()
                .map(|(k, v)| 6 + k.len() + v.len())
                .sum::<usize>(),
    );
    buf.extend_from_slice(PACK_MAGIC);
    for (name, png) in map {
        let Ok(name_len) = u16::try_from(name.len()) else {
            continue;
        };
        let Ok(data_len) = u32::try_from(png.len()) else {
            continue;
        };
        buf.extend_from_slice(&name_len.to_le_bytes());
        buf.extend_from_slice(&data_len.to_le_bytes());
        buf.extend_from_slice(name.as_bytes());
        buf.extend_from_slice(png);
    }
    let tmp = path.with_extension("pack.tmp");
    std::fs::write(&tmp, &buf).is_ok() && std::fs::rename(&tmp, path).is_ok()
}

fn append_pack(path: &std::path::Path, name: &str, png: &[u8]) {
    use std::io::Write;
    let Ok(name_len) = u16::try_from(name.len()) else {
        return;
    };
    let Ok(data_len) = u32::try_from(png.len()) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let need_header = std::fs::metadata(path).map_or(true, |m| m.len() == 0);
    let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    else {
        return;
    };
    let mut rec = Vec::with_capacity((if need_header { 4 } else { 0 }) + 6 + name.len() + png.len());
    if need_header {
        rec.extend_from_slice(PACK_MAGIC);
    }
    rec.extend_from_slice(&name_len.to_le_bytes());
    rec.extend_from_slice(&data_len.to_le_bytes());
    rec.extend_from_slice(name.as_bytes());
    rec.extend_from_slice(png);
    let _ = f.write_all(&rec);
}

/// Carga el paquete de íconos en una sola lectura secuencial. La primera vez
/// (si todavía hay cientos de `.png` sueltos de una versión anterior), los
/// empaqueta y limpia los archivos sueltos en segundo plano.
fn load_stored(dir: &std::path::Path, stored: &Stored, pack_io: &Mutex<()>) -> Vec<PathBuf> {
    let _io = pack_io.lock().unwrap_or_else(|e| e.into_inner());
    let pack_path = dir.join(PACK_FILE);
    if let Ok(bytes) = std::fs::read(&pack_path)
        && let Some((map, records)) = parse_pack(&bytes)
    {
        let compact = records > map.len() + 64;
        let snapshot = compact.then(|| map.clone());
        let mut guard = lock_stored(stored);
        for (k, v) in map {
            guard.entry(k).or_insert(v);
        }
        drop(guard);
        if let Some(snapshot) = snapshot {
            let _ = write_pack_atomic(&pack_path, &snapshot);
        }
        return Vec::new();
    }
    // Migración única desde los archivos sueltos `*-v3.png`.
    let _ = std::fs::create_dir_all(dir);
    let mut map = HashMap::new();
    let mut to_remove = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with("-v3.png") {
            if let Ok(bytes) = std::fs::read(entry.path()) {
                map.insert(name, Arc::<[u8]>::from(bytes));
                to_remove.push(entry.path());
            }
        } else if name.ends_with(".icon") || name.ends_with(".png") {
            to_remove.push(entry.path());
        }
    }
    let packed = !map.is_empty() && write_pack_atomic(&pack_path, &map);
    {
        let mut guard = lock_stored(stored);
        for (k, v) in map {
            guard.entry(k).or_insert(v);
        }
    }
    if packed { to_remove } else { Vec::new() }
}

impl IconCache {
    /// `on_ready(key)` se llama en el hilo de la interfaz cuando un ícono nuevo
    /// queda listo (o con `""` al terminar de cargar el paquete inicial).
    pub fn new(dir: Option<PathBuf>, scale: f32, dark: bool, on_ready: fn(String)) -> Self {
        let stored: Stored = Arc::default();
        let loaded = Arc::new(AtomicBool::new(false));
        let pack_io = Arc::new(Mutex::new(()));
        {
            let (dir, stored, done, pack_io) = (
                dir.clone(),
                stored.clone(),
                loaded.clone(),
                pack_io.clone(),
            );
            let spawned = std::thread::Builder::new()
                .name("icons-load".into())
                .spawn(move || {
                    let cleanup = match &dir {
                        Some(dir) => load_stored(dir, &stored, &pack_io),
                        None => Vec::new(),
                    };
                    crate::boottrace::mark(&format!(
                        "íconos en memoria: {}",
                        lock_stored(&stored).len()
                    ));
                    done.store(true, Ordering::Release);
                    let _ = slint::invoke_from_event_loop(move || on_ready(String::new()));
                    if !cleanup.is_empty() {
                        crate::ready::set_background_thread();
                        for old in cleanup {
                            let _ = std::fs::remove_file(old);
                        }
                    }
                });
            if spawned.is_err() {
                loaded.store(true, Ordering::Release);
            }
        }
        let worker_stored = stored.clone();
        let worker_pack = dir.as_ref().map(|d| d.join(PACK_FILE));
        let worker_io = pack_io;
        let (tx, rx) = channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                crate::ready::set_background_thread();
                // SAFETY: COM se inicia una vez en este hilo, que solo hace extracciones.
                #[cfg(windows)]
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                while let Ok(mut job) = rx.recv() {
                    loop {
                        if let Some(png) = process(&job) {
                            let arc: Arc<[u8]> = png.into();
                            lock_stored(&worker_stored).insert(job.name.clone(), arc.clone());
                            if let Some(pack_path) = &worker_pack {
                                let _io = worker_io.lock().unwrap_or_else(|e| e.into_inner());
                                append_pack(pack_path, &job.name, &arc);
                            }
                            let key = job.key;
                            let _ = slint::invoke_from_event_loop(move || on_ready(key));
                        }
                        match rx.try_recv() {
                            Ok(next) => job = next,
                            Err(_) => break,
                        }
                    }
                    // Al terminar el lote, permite descargar DLLs COM temporales.
                    #[cfg(windows)]
                    unsafe { CoFreeUnusedLibraries() };
                }
            })
            .is_ok();
        Self {
            dir,
            px: Cell::new(icon_px(scale)),
            scale: Cell::new(scale.clamp(1.0, 4.0)),
            dark: Cell::new(dark),
            memory: RefCell::new(Vec::new()),
            requested: RefCell::new(HashSet::new()),
            jobs: spawned.then_some(tx),
            stored,
            loaded,
        }
    }

    /// La escala de la pantalla donde está la ventana.
    pub fn scale(&self) -> f32 {
        self.scale.get()
    }

    /// Se vuelve `true` cuando ya se leyeron del disco todos los íconos.
    pub fn loaded_flag(&self) -> Arc<AtomicBool> {
        self.loaded.clone()
    }

    /// Ajusta el tamaño a la escala de la pantalla donde se abre la ventana.
    /// Devuelve `true` si cambió (hay que recargar los íconos visibles).
    pub fn set_scale(&self, scale: f32) -> bool {
        let clamped = scale.clamp(1.0, 4.0);
        let px = icon_px(clamped);
        let changed = px != self.px.get() || (clamped - self.scale.get()).abs() > 0.001;
        if !changed {
            return false;
        }
        self.px.set(px);
        self.scale.set(clamped);
        self.memory.borrow_mut().clear();
        self.requested.borrow_mut().clear();
        true
    }

    /// Ajusta la variante según el tema activo (`dark`).
    pub fn set_dark(&self, dark: bool) -> bool {
        if dark == self.dark.get() {
            return false;
        }
        self.dark.set(dark);
        self.memory.borrow_mut().clear();
        self.requested.borrow_mut().clear();
        true
    }

    /// Conserva en memoria solo los íconos presentes en `keep` (libera los que salieron).
    pub fn retain_keys(&self, keep: &HashSet<String>) {
        // Las fotos (carátulas) se quedan: al llegar otra carátula se redibuja
        // la lista, y así no se vuelven a leer del disco las que ya estaban.
        // El tope del LRU las limita igual.
        self.memory
            .borrow_mut()
            .retain(|(k, _)| keep.contains(k) || k.starts_with("file-image:"));
    }

    /// El ícono si ya está en memoria o en disco. Si no, lo pide al hilo y
    /// devuelve `None` (la fila muestra un ícono genérico mientras tanto).
    /// Una imagen del disco (SVG o PNG), con la misma caché en memoria que los
    /// íconos. Si el archivo todavía no existe, `None` (y se reintenta la
    /// próxima vez: puede estar descargándose).
    ///
    /// Las fotos (carátulas de Spotify…) se preparan al tamaño físico exacto
    /// del ícono: si Slint las achicara al dibujar, tomaría un píxel de cada
    /// tantos y se verían granuladas. `round`: recortada en círculo.
    fn load_file(&self, path: &str, round: bool, px: u32) -> Option<Image> {
        let key = format!("file-image:{px}:{round}:{path}");
        let mut memory = self.memory.borrow_mut();
        if let Some(pos) = memory.iter().position(|(k, _)| *k == key) {
            let entry = memory.remove(pos);
            let img = entry.1.clone();
            memory.push(entry);
            return Some(img);
        }
        // Un ícono de línea: de 16 px en el centro del recuadro de 24, como los demás.
        if let Some(svg) = vermar_extensions::tree::icon_svg(path) {
            let svg = svg.replace("viewBox=\"0 0 16 16\"", "viewBox=\"-3 -3 22 22\"");
            let img = crate::imgscale::render_svg_bytes(svg.as_bytes(), px)?;
            if memory.len() >= MAX_IN_MEMORY {
                memory.remove(0);
            }
            memory.push((key, img.clone()));
            return Some(img);
        }
        if let Some(wm_id) = path.strip_prefix("wm:") {
            let svg = vermar_wm::icon_svg(wm_id)?;
            let img = crate::imgscale::render_svg_bytes(svg.as_bytes(), px)?;
            if memory.len() >= MAX_IN_MEMORY {
                memory.remove(0);
            }
            memory.push((key, img.clone()));
            return Some(img);
        }
        let remote_path;
        let disk_path = if path.starts_with("http://") || path.starts_with("https://") {
            remote_path = vermar_extensions::images::remote(path)?;
            remote_path.as_path()
        } else {
            std::path::Path::new(path)
        };
        let before = crate::boottrace::doing("leer una imagen del disco");
        let img = load_icon_image(disk_path, px, round, !round);
        crate::boottrace::doing(before);
        let img = img?;
        if memory.len() >= MAX_IN_MEMORY {
            memory.remove(0);
        }
        memory.push((key, img.clone()));
        Some(img)
    }

    /// Carga un avatar circular de GitHub (20 px lógicos) bajo demanda, con
    /// caché en memoria. Devuelve `None` si aún se está descargando o no existe.
    pub fn load_avatar(&self, url: &str) -> Option<Image> {
        let px = (AVATAR_LOGICAL * self.scale.get()).round().max(12.0) as u32;
        let key = format!("file-image:avatar:{px}:{url}");
        let mut memory = self.memory.borrow_mut();
        if let Some(pos) = memory.iter().position(|(k, _)| *k == key) {
            let entry = memory.remove(pos);
            let img = entry.1.clone();
            memory.push(entry);
            return Some(img);
        }
        let disk_path = vermar_extensions::images::remote(url)?;
        let img = load_icon_image(&disk_path, px, true, false)?;
        if memory.len() >= MAX_IN_MEMORY {
            memory.remove(0);
        }
        memory.push((key, img.clone()));
        Some(img)
    }

    pub fn get(&self, key: &str, source: &str) -> Option<Image> {
        {
            let mut memory = self.memory.borrow_mut();
            if let Some(pos) = memory.iter().position(|(k, _)| k == key) {
                let entry = memory.remove(pos);
                let img = entry.1.clone();
                memory.push(entry);
                return Some(img);
            }
        }
        let px = self.px.get();
        let dark = self.dark.get();
        let name = file_name(key, px, dark);
        let stored = lock_stored(&self.stored).get(&name).cloned();
        if let Some(bytes) = stored
            && let Some(img) = decode_png(&bytes)
        {
            let mut memory = self.memory.borrow_mut();
            if memory.len() >= MAX_IN_MEMORY {
                memory.remove(0);
            }
            memory.push((key.to_string(), img.clone()));
            return Some(img);
        }
        // Mientras se termina de cargar el paquete (~10 ms), nunca tocar el
        // disco desde el hilo de la interfaz: se muestra el ícono genérico y
        // se redibuja al terminar `icons-load`.
        if !self.loaded.load(Ordering::Acquire) {
            return None;
        }
        let _ = self.dir.as_ref()?;
        if self.requested.borrow_mut().insert(key.to_string())
            && let Some(tx) = &self.jobs
        {
            let _ = tx.send(Job {
                key: key.to_string(),
                source: source.to_string(),
                name,
                px,
                dark,
            });
        }
        None
    }
}

/// Lo que necesita la interfaz para dibujar un ícono: la imagen real (si
/// ya está), o el nombre de un ícono propio, o un emoji.
#[derive(Default)]
pub struct IconParts {
    pub image: Image,
    pub has_image: bool,
    pub glyph: String,
    pub emoji: String,
}

impl IconCache {
    /// Partes para dibujar `icon`. Si el ícono real todavía no está, pide
    /// extraerlo y devuelve uno genérico vectorial del mismo tipo.
    pub fn parts(&self, icon: &Icon) -> IconParts {
        self.parts_shaped(icon, false)
    }

    /// El de la casilla de la búsqueda, dibujado a su tamaño: el de la fila,
    /// encogido por Slint, sale con los bordes rotos.
    fn small(&self, icon: &Icon) -> Option<Image> {
        let Icon::Image(path) = icon else { return None };
        self.load_file(path, false, (16.0 * self.scale().clamp(1.0, 4.0)).round() as u32)
    }

    /// Como [`IconCache::parts`]; `round`: las fotos van recortadas en círculo.
    pub fn parts_shaped(&self, icon: &Icon, round: bool) -> IconParts {
        let mut out = IconParts::default();
        match icon {
            Icon::Builtin(name) => out.glyph = (*name).into(),
            Icon::Text(text) => out.emoji = text.clone(),
            Icon::None => out.glyph = "app".into(),
            Icon::Color(rgb) => {
                // Redondo: un círculo de color, como los íconos de Raycast.
                out.image = swatch(*rgb, round);
                out.has_image = true;
            }
            Icon::Image(path) => match self.load_file(path, round, self.px.get()) {
                Some(img) => {
                    out.image = img;
                    out.has_image = true;
                }
                None => {
                    out.glyph = if path.starts_with("http://") || path.starts_with("https://") {
                        "store"
                    } else {
                        "image"
                    }
                    .into();
                }
            },
            icon => {
                let fallback = match icon {
                    Icon::File { folder: true, .. } => "folder",
                    Icon::File { .. } => "file",
                    _ => "app",
                };
                match shell_key(icon).and_then(|(key, source)| self.get(&key, source)) {
                    Some(img) => {
                        out.image = img;
                        out.has_image = true;
                    }
                    None => out.glyph = fallback.into(),
                }
            }
        }
        out
    }
}

/// Muestra de color estilo Apple: squircle continuo (`p = 4`) con un sutil brillo
/// vítreo interior y borde de contraste para que el blanco y el negro destaquen
/// sobre cualquier tema. Se dibuja a 64 px y Slint lo reduce limpio.
pub(crate) fn swatch(rgb: u32, round: bool) -> Image {
    const SIDE: u32 = 64;
    // Esquinas de squircle; 2 es un círculo (más chico, como en Raycast).
    let exp: f32 = if round { 2.0 } else { 4.0 };
    let (r, g, b) = ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(SIDE, SIDE);
    let half = (SIDE as f32 - 1.0) / 2.0;
    let rad = SIDE as f32 * if round { 0.36 } else { 0.46 };
    for (i, px) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % SIDE) as f32, (i as u32 / SIDE) as f32);
        let nx = ((x - half).abs() / rad).max(1e-5);
        let ny = ((y - half).abs() / rad).max(1e-5);
        let s = nx.powf(exp) + ny.powf(exp);
        let d = s.powf(1.0 / exp);
        let grad = (s.powf(1.0 / exp - 1.0) / rad) * (nx.powf(exp - 1.0).hypot(ny.powf(exp - 1.0)));
        // Distancia en píxeles hacia adentro (> 0 adentro, < 0 afuera).
        let dist_px = (1.0 - d) / grad.max(1e-5);
        let coverage = (dist_px + 0.5).clamp(0.0, 1.0);
        if coverage <= 0.0 {
            *px = Rgba8Pixel {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            };
            continue;
        }
        // Sutil iluminación vertical y borde interior estilo Apple.
        let ty = y / (SIDE as f32 - 1.0);
        let mut fr = r as f32;
        let mut fg = g as f32;
        let mut fb = b as f32;
        let top_sheen = ((1.0 - ty) * 0.08).max(0.0);
        fr = fr * (1.0 - top_sheen) + 255.0 * top_sheen;
        fg = fg * (1.0 - top_sheen) + 255.0 * top_sheen;
        fb = fb * (1.0 - top_sheen) + 255.0 * top_sheen;
        // Borde interior suave (1.8 px): ligeramente claro arriba, neutro abajo.
        if (0.0..2.6).contains(&dist_px) {
            let rim = (1.0 - (dist_px - 0.9).abs() / 1.5).clamp(0.0, 1.0);
            let ring_val = if ty < 0.5 { 240.0 } else { 140.0 };
            let strength = rim * (0.28 - ty * 0.08);
            fr = fr * (1.0 - strength) + ring_val * strength;
            fg = fg * (1.0 - strength) + ring_val * strength;
            fb = fb * (1.0 - strength) + ring_val * strength;
        }
        *px = Rgba8Pixel {
            r: fr.round().clamp(0.0, 255.0) as u8,
            g: fg.round().clamp(0.0, 255.0) as u8,
            b: fb.round().clamp(0.0, 255.0) as u8,
            a: (coverage * 255.0).round() as u8,
        };
    }
    Image::from_rgba8(buffer)
}

/// Lado en píxeles reales para dibujar a `ICON_LOGICAL` con escala `scale`.
fn icon_px(scale: f32) -> u32 {
    (ICON_LOGICAL * scale.clamp(1.0, 4.0)).round() as u32
}

/// Carga una imagen de disco (PNG con Lanczos3 en luz lineal, o cualquier otro
/// formato soportado por Slint) al tamaño físico exacto `px`×`px`.
/// - `round`: recorta en círculo suavizado (fotos de artistas).
/// - `squircle`: deja un margen sutil como los tiles de Vermar y redondea
///   esquinas cuadradas llenas (p. ej. logos PNG de extensiones de Raycast),
///   sin tocar logos que ya tienen bordes transparentes.
pub fn load_icon_image(
    path: &std::path::Path,
    px: u32,
    round: bool,
    squircle: bool,
) -> Option<Image> {
    if px == 0 {
        return None;
    }
    // Los de las extensiones: uno de línea ya pintado, o una imagen suya que
    // se pinta de un color.
    if let Some(source) = path.to_str() {
        if let Some(svg) = vermar_extensions::tree::icon_svg(source) {
            return crate::imgscale::render_svg_bytes(svg.as_bytes(), px);
        }
        if let Some((color, file)) = vermar_extensions::tree::tinted(source) {
            let file = std::path::Path::new(file);
            let image = match crate::imgscale::render_svg_rect(file, px, px) {
                Some(image) => image,
                None => load_icon_image(file, px, round, false)?,
            };
            return Some(crate::imgscale::tint(&image, color));
        }
    }
    if let Ok(bytes) = std::fs::read(path)
        && let Some((w, h, straight)) = pixels::decode_png(&bytes)
    {
        let raw = pixels::Rgba {
            width: w,
            height: h,
            px: straight,
        };
        let raw = if round { pixels::center_square(raw) } else { raw };
        let margin = if squircle {
            if px >= 64 {
                2
            } else if px >= 24 {
                1
            } else {
                0
            }
        } else {
            0
        };
        let inner = px.saturating_sub(2 * margin).max(1);
        let mut fitted = pixels::fit_square(&raw, inner);
        if round || squircle {
            let radius = if round {
                inner as f32 / 2.0
            } else {
                (inner as f32 * 0.225).max(2.0)
            };
            apply_rounded_alpha(&mut fitted.px, inner as usize, radius);
        }
        let mut out = vec![0u8; (px * px * 4) as usize];
        for y in 0..inner {
            for x in 0..inner {
                let s = ((y * inner + x) * 4) as usize;
                let d = (((y + margin) * px + (x + margin)) * 4) as usize;
                let a = fitted.px[s + 3];
                if a == 0 {
                    continue;
                }
                let af = a as f32 / 255.0;
                out[d] = (fitted.px[s] as f32 * af).round().clamp(0.0, 255.0) as u8;
                out[d + 1] = (fitted.px[s + 1] as f32 * af).round().clamp(0.0, 255.0) as u8;
                out[d + 2] = (fitted.px[s + 2] as f32 * af).round().clamp(0.0, 255.0) as u8;
                out[d + 3] = a;
            }
        }
        return Some(Image::from_rgba8_premultiplied(
            SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&out, px, px),
        ));
    }
    let img = Image::load_from_path(path).ok()?;
    if round {
        return Some(crate::imgscale::rounded_cover(&img, px, px, px as f32 / 2.0));
    }
    let radius = if squircle {
        (px as f32 * 0.225).max(2.0)
    } else {
        0.0
    };
    Some(crate::imgscale::thumb(&img, px, radius))
}

/// Carga una captura de pantalla para la Tienda al tamaño físico exacto
/// `w`×`h` con esquinas suavemente redondeadas.
pub fn load_screenshot_image(path: &std::path::Path, w: u32, h: u32, radius: f32) -> Option<Image> {
    let img = Image::load_from_path(path).ok()?;
    Some(crate::imgscale::rounded_cover(&img, w, h, radius))
}

/// Inicial y color determinístico para avatares sin foto de GitHub (como los
/// círculos de color con inicial en la Store de Raycast).
pub fn initial_avatar(name: &str) -> (String, u32) {
    const PALETTE: [u32; 8] = [
        0xE9547A, 0x5B7CFA, 0x22A86B, 0xF08C2E, 0x8B5CF6, 0x0EA5E9, 0xE0565B, 0x14B8A6,
    ];
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h ^= b.to_ascii_lowercase() as u32;
        h = h.wrapping_mul(16777619);
    }
    (initial, PALETTE[(h as usize) % PALETTE.len()])
}

/// Suaviza el canal alfa (recto) en las esquinas con un radio `radius`.
fn apply_rounded_alpha(straight: &mut [u8], side: usize, radius: f32) {
    let half = side as f32 / 2.0;
    let corner = |v: usize| ((v as f32 + 0.5 - half).abs() - (half - radius)).max(0.0);
    for y in 0..side {
        for x in 0..side {
            let dist = corner(x).hypot(corner(y));
            let coverage = (radius - dist + 0.5).clamp(0.0, 1.0);
            if coverage < 1.0 {
                let i = (y * side + x) * 4 + 3;
                straight[i] = (straight[i] as f32 * coverage).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Extrae el ícono, lo normaliza y devuelve el PNG (se guarda en el paquete).
fn process(job: &Job) -> Option<Vec<u8>> {
    #[cfg(windows)]
    let store_logo = uwp::store_logo(&job.source, (job.px * 3).max(96), job.dark);
    #[cfg(not(windows))]
    let store_logo = None;
    let big = store_logo.or_else(|| extract::shell_icon(&job.source, job.px))?;
    // Centrado y con margen uniforme: ningún ícono toca el borde ni se corta.
    let icon = pixels::normalize(&big, job.px);
    pixels::encode_png(icon.width, icon.height, &icon.px)
}

fn decode_png(bytes: &[u8]) -> Option<Image> {
    let (w, h, px) = pixels::decode_png(bytes)?;
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&px, w, h);
    Some(Image::from_rgba8(buffer))
}

/// Lo que la lista necesita de cada resultado (sin el ícono ya cargado).
pub struct RowSpec {
    /// Título de sección encima de esta fila ("Sugerencias", "Comandos"…), o vacío.
    pub header: String,
    pub title: String,
    pub subtitle: String,
    pub kind: &'static str,
    /// Píldora accesoria a la derecha (RAM/CPU en `k `, editor en `code `, estado en `sp `…).
    pub badge: String,
    /// Tono de la píldora: "", "accent", "warn", "green" o "color" (pintada
    /// con `badge_color`).
    pub badge_tone: &'static str,
    pub badge_color: u32,
    pub icon: Icon,
    /// Nombre de la acción de Enter ("Abrir", "Copiar"...), para la barra inferior.
    pub action: String,
    /// Número del atajo Ctrl+N ("1".."9") o vacío.
    pub shortcut: String,
    /// Texto gris a la derecha (la duración de una canción…).
    pub accessory: String,
    /// Ícono redondo (fotos de artistas).
    pub round: bool,
    /// Texto atenuado.
    pub dim: bool,
    /// Tienda: ícono de la categoría de la herramienta, o vacío.
    pub category: &'static str,
    /// Tienda: URL del avatar de GitHub del creador, o vacío.
    pub avatar_url: String,
    /// Tienda: inicial y color si aún no llegó el avatar o no tiene en GitHub.
    pub avatar_initial: String,
    pub avatar_color: u32,
    /// Tienda: usar el logo de Vermar como avatar del creador.
    pub avatar_vermar: bool,
    /// Tienda: sus descargas («553,4 mil»), o vacío.
    pub downloads: String,
    /// Lo que pide antes de ejecutarse («Volumen»).
    pub inputs: Vec<vermar_core::Input>,
    /// Varios datos a la derecha (las filas de las extensiones).
    pub accessories: Vec<vermar_core::Accessory>,
    /// Lo que va al lado del título de la sección.
    pub header_note: String,
    /// Si el argumento solo acepta porcentaje numérico (0–100).
    pub arg_numeric: bool,
}

/// Modelo de la lista que arma cada fila al pedirla Slint. Como `ListView`
/// solo pide las filas visibles, los íconos se cargan solo cuando se ven.
pub struct ResultsModel {
    rows: RefCell<Vec<RowSpec>>,
    notify: ModelNotify,
    icons: Rc<IconCache>,
}

impl ResultsModel {
    pub fn new(icons: Rc<IconCache>) -> Self {
        Self {
            rows: RefCell::new(Vec::new()),
            notify: ModelNotify::default(),
            icons,
        }
    }

    pub fn set(&self, rows: Vec<RowSpec>) {
        let keep: HashSet<String> = rows
            .iter()
            .filter_map(|r| shell_key(&r.icon).map(|(k, _)| k))
            .collect();
        self.icons.retain_keys(&keep);
        // Misma lista con otros datos (llegó una carátula, cambió el estado):
        // se avisa fila por fila. Un `reset` hace que el ListView de Slint
        // recalcule dónde va cada fila estimando alturas, y como las filas
        // con título de sección son más altas, a veces deja un hueco arriba.
        let same_shape = {
            let old = self.rows.borrow();
            old.len() == rows.len() && old.iter().zip(&rows).all(|(a, b)| a.header == b.header)
        };
        let count = rows.len();
        *self.rows.borrow_mut() = rows;
        if same_shape {
            for i in 0..count {
                self.notify.row_changed(i);
            }
        } else {
            self.notify.reset();
        }
    }

    /// Vacía la lista al cerrar la ventana. Conserva el pequeño LRU de 32
    /// íconos decodificados (~120 KB) para que abrir otra vez sea instantáneo.
    pub fn clear(&self) {
        self.rows.borrow_mut().clear();
        self.notify.reset();
    }

    /// La ventana se abre en una pantalla con escala `scale`.
    pub fn set_scale(&self, scale: f32) {
        if self.icons.set_scale(scale) {
            self.notify.reset();
        }
    }

    /// Cambió el tema claro/oscuro: recarga variantes UWP si hace falta.
    pub fn set_dark(&self, dark: bool) {
        if self.icons.set_dark(dark) {
            self.notify.reset();
        }
    }

    /// Un ícono llegó del hilo (o terminó de cargar el paquete): redibuja las filas.
    pub fn icon_ready(&self, key: &str) {
        if key.is_empty() {
            self.notify.reset();
            return;
        }
        let changed: Vec<usize> = self
            .rows
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, r)| shell_key(&r.icon).is_some_and(|(k, _)| k == key))
            .map(|(i, _)| i)
            .collect();
        for i in changed {
            self.notify.row_changed(i);
        }
    }

    /// Una imagen remota terminó de bajar: redibuja solo las filas que la usan
    /// (ícono de la extensión o avatar del creador).
    pub fn image_ready(&self, url: &str) {
        let changed: Vec<usize> = self
            .rows
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                matches!(&r.icon, Icon::Image(p) if p == url) || r.avatar_url == url
            })
            .map(|(i, _)| i)
            .collect();
        for i in changed {
            self.notify.row_changed(i);
        }
    }
}

impl Model for ResultsModel {
    type Data = ResultRow;

    fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<ResultRow> {
        let rows = self.rows.borrow();
        let spec = rows.get(row)?;
        // Mientras llega el ícono real (o si no se pudo extraer), uno genérico
        // vectorial del mismo tipo: nítido a cualquier escala.
        let icon = self.icons.parts_shaped(&spec.icon, spec.round);
        let (avatar, has_avatar) = if !spec.avatar_url.is_empty() {
            match self.icons.load_avatar(&spec.avatar_url) {
                Some(img) => (img, true),
                None => (Image::default(), false),
            }
        } else {
            (Image::default(), false)
        };
        let small = if spec.inputs.is_empty() { None } else { self.icons.small(&spec.icon) };
        Some(ResultRow {
            has_arg_icon: small.is_some(),
            arg_icon: small.unwrap_or_default(),
            header: spec.header.as_str().into(),
            title: spec.title.as_str().into(),
            subtitle: spec.subtitle.as_str().into(),
            kind: spec.kind.into(),
            badge: spec.badge.as_str().into(),
            badge_tone: spec.badge_tone.into(),
            badge_color: slint::Color::from_rgb_u8(
                (spec.badge_color >> 16) as u8,
                (spec.badge_color >> 8) as u8,
                spec.badge_color as u8,
            ),
            action: spec.action.as_str().into(),
            shortcut: spec.shortcut.as_str().into(),
            accessory: spec.accessory.as_str().into(),
            dim: spec.dim,
            category: spec.category.into(),
            avatar,
            has_avatar,
            avatar_initial: spec.avatar_initial.as_str().into(),
            avatar_color: slint::Color::from_rgb_u8(
                (spec.avatar_color >> 16) as u8,
                (spec.avatar_color >> 8) as u8,
                spec.avatar_color as u8,
            ),
            avatar_vermar: spec.avatar_vermar,
            downloads: spec.downloads.as_str().into(),
            inputs: crate::extensions_ui::row_inputs(&spec.inputs),
            accessories: crate::extensions_ui::row_accessories(&spec.accessories, self.icons.scale()),
            header_note: spec.header_note.as_str().into(),
            arg_numeric: spec.arg_numeric,
            icon: icon.image,
            has_icon: icon.has_image,
            glyph: icon.glyph.into(),
            emoji: icon.emoji.into(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_archivos_comparten_icono_por_tipo() {
        let key = |p: &str| {
            shell_key(&Icon::File {
                path: p.into(),
                folder: false,
            })
            .unwrap()
            .0
        };
        assert_eq!(key(r"C:\a\x.PDF"), "ext:pdf");
        assert_eq!(key(r"C:\a\y.pdf"), "ext:pdf");
        assert_eq!(key(r"C:\a\app.exe"), r"c:\a\app.exe");
        assert_eq!(key(r"C:\a.b\sin_ext"), "ext:");
    }

    #[test]
    fn paquete_de_iconos_guarda_agrega_y_migra() {
        let dir = std::env::temp_dir().join(format!("vermar-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Simula archivos sueltos previos y uno de formato viejo.
        std::fs::write(dir.join("aaa-30-l-v3.png"), b"png-a").unwrap();
        std::fs::write(dir.join("bbb-30-d-v3.png"), b"png-b").unwrap();
        std::fs::write(dir.join("viejo.icon"), b"old").unwrap();

        let stored: Stored = Arc::default();
        let io = Mutex::new(());
        let cleanup = load_stored(&dir, &stored, &io);
        assert_eq!(cleanup.len(), 3);
        assert_eq!(lock_stored(&stored).len(), 2);
        assert!(dir.join(PACK_FILE).is_file());
        for old in cleanup {
            let _ = std::fs::remove_file(old);
        }

        // Agrega un ícono nuevo al paquete y recarga desde cero.
        append_pack(&dir.join(PACK_FILE), "ccc-30-l-v3.png", b"png-c");
        let stored2: Stored = Arc::default();
        let cleanup2 = load_stored(&dir, &stored2, &io);
        assert!(cleanup2.is_empty());
        let map = lock_stored(&stored2);
        assert_eq!(map.get("aaa-30-l-v3.png").map(|b| &**b), Some(b"png-a".as_slice()));
        assert_eq!(map.get("bbb-30-d-v3.png").map(|b| &**b), Some(b"png-b".as_slice()));
        assert_eq!(map.get("ccc-30-l-v3.png").map(|b| &**b), Some(b"png-c".as_slice()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tamano_segun_la_escala() {
        assert_eq!(icon_px(1.0), 24);
        assert_eq!(icon_px(1.25), 30);
        assert_eq!(icon_px(1.5), 36);
        // Un archivo por tamaño y tema: cambiar de pantalla o tema no reusa otro.
        assert_ne!(
            file_name("ext:pdf", 30, true),
            file_name("ext:pdf", 36, true)
        );
        assert_ne!(
            file_name("ext:pdf", 30, true),
            file_name("ext:pdf", 30, false)
        );
    }
}
