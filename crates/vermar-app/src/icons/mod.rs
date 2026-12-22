//! Íconos reales de apps y archivos, nítidos a cualquier escala de pantalla.
//!
//! - Se dibujan a 24 px lógicos (24 px al 100 %, 30 px al 125 %, 36 px al
//!   150 %): el ícono se prepara *exactamente* a ese tamaño físico, así Slint lo
//!   copia píxel a píxel sin estirarlo.
//! - Se extraen grandes y se reducen con Lanczos3 en luz lineal ([`pixels`]),
//!   nunca estirando íconos pequeños. Las apps de la Tienda usan el logo sin
//!   placa de su paquete acorde al tema ([`uwp`]); el resto, el ícono del shell
//!   ([`extract`]).
//! - Ya procesados se guardan en `%LOCALAPPDATA%\vermar\icons` como PNG (uno
//!   por tamaño y tema). En memoria solo queda un LRU pequeño para las filas
//!   visibles y se vacía al cerrar o cambiar resultados.
//! - La lista los pide fila por fila *cuando la fila se dibuja* (ver
//!   [`ResultsModel`]): de 50 resultados solo se cargan los visibles.
//! - Si no se puede extraer, la fila muestra un ícono genérico vectorial.

mod emoji_render;
mod extract;
pub(crate) mod pixels;
mod uwp;

pub use emoji_render::{EmojiCache, run_emoji_worker};

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};

use slint::{Image, Model, ModelNotify, ModelTracker, Rgba8Pixel, SharedPixelBuffer};
use vermar_core::Icon;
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
    path: PathBuf,
    /// Tamaño final en píxeles reales.
    px: u32,
    dark: bool,
}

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
}

impl IconCache {
    /// `on_ready(key)` se llama en el hilo de la interfaz cuando un ícono nuevo
    /// queda en disco.
    pub fn new(dir: Option<PathBuf>, scale: f32, dark: bool, on_ready: fn(String)) -> Self {
        if let Some(d) = &dir {
            let _ = std::fs::create_dir_all(d);
            // Formatos anteriores (sin margen, sin Lanczos3 o sin tema): ya no se usan.
            for entry in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".icon") || (name.ends_with(".png") && !name.ends_with("-v3.png"))
                {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        let (tx, rx) = channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                // SAFETY: COM se inicia una vez en este hilo, que solo hace extracciones.
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                while let Ok(mut job) = rx.recv() {
                    loop {
                        if process(&job).is_some() {
                            let key = job.key;
                            let _ = slint::invoke_from_event_loop(move || on_ready(key));
                        }
                        match rx.try_recv() {
                            Ok(next) => job = next,
                            Err(_) => break,
                        }
                    }
                    // Al terminar el lote, permite descargar DLLs COM temporales.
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
        }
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

    /// Libera de memoria todos los bitmaps decodificados (quedan en disco).
    pub fn clear_memory(&self) {
        self.memory.borrow_mut().clear();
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
    fn load_file(&self, path: &str, round: bool) -> Option<Image> {
        let px = self.px.get();
        let key = format!("file-image:{px}:{round}:{path}");
        let mut memory = self.memory.borrow_mut();
        if let Some(pos) = memory.iter().position(|(k, _)| *k == key) {
            let entry = memory.remove(pos);
            let img = entry.1.clone();
            memory.push(entry);
            return Some(img);
        }
        let remote_path;
        let disk_path = if path.starts_with("http://") || path.starts_with("https://") {
            remote_path = vermar_extensions::images::remote(path)?;
            remote_path.as_path()
        } else {
            std::path::Path::new(path)
        };
        let img = load_icon_image(disk_path, px, round, !round)?;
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
        let path = self.dir.as_ref()?.join(file_name(key, px, dark));
        if let Some(img) = read_png(&path) {
            let mut memory = self.memory.borrow_mut();
            if memory.len() >= MAX_IN_MEMORY {
                memory.remove(0);
            }
            memory.push((key.to_string(), img.clone()));
            return Some(img);
        }
        if self.requested.borrow_mut().insert(key.to_string())
            && let Some(tx) = &self.jobs
        {
            let _ = tx.send(Job {
                key: key.to_string(),
                source: source.to_string(),
                path,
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
            Icon::Image(path) => match self.load_file(path, round) {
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
    if let Ok(bytes) = std::fs::read(path)
        && let Some((w, h, straight)) = pixels::decode_png(&bytes)
    {
        let raw = pixels::Rgba {
            width: w,
            height: h,
            px: straight,
        };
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
    let radius = if round {
        px as f32 / 2.0
    } else if squircle {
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

/// Extrae, reduce al tamaño exacto y guarda el PNG. Corre en el hilo de íconos.
fn process(job: &Job) -> Option<()> {
    let big = uwp::store_logo(&job.source, (job.px * 3).max(96), job.dark)
        .or_else(|| extract::shell_icon(&job.source, job.px))?;
    // Centrado y con margen uniforme: ningún ícono toca el borde ni se corta.
    let icon = pixels::normalize(&big, job.px);
    let png = pixels::encode_png(icon.width, icon.height, &icon.px)?;
    let tmp = job.path.with_extension("tmp");
    std::fs::write(&tmp, png).ok()?;
    std::fs::rename(tmp, &job.path).ok()
}

fn read_png(path: &std::path::Path) -> Option<Image> {
    let bytes = std::fs::read(path).ok()?;
    let (w, h, px) = pixels::decode_png(&bytes)?;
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
    /// Texto de ayuda de su casilla, si pide un dato («Volumen»), o vacío.
    pub argument: &'static str,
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

    /// Vacía la lista y suelta los íconos de memoria (al cerrar la ventana).
    pub fn clear(&self) {
        self.rows.borrow_mut().clear();
        self.icons.clear_memory();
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

    /// Un ícono llegó del hilo: redibuja las filas que lo usan.
    pub fn icon_ready(&self, key: &str) {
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
        Some(ResultRow {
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
            round: spec.round,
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
            argument: spec.argument.into(),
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
