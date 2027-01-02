//! Imágenes de las notas.
//!
//! - Las que se pegan (Ctrl+V con una imagen copiada) llegan como DIB, el
//!   formato del portapapeles de Windows; se guardan como PNG en `assets\`.
//! - Las que se eligen con el botón de imagen se copian también a `assets\`,
//!   así la nota no depende de que el archivo original siga ahí.
//! - Las de internet (`![](https://...)`) se bajan una vez a una caché.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vermar_core::i18n;

/// Convierte una imagen DIB (cabecera BITMAPINFOHEADER + píxeles) en PNG.
/// Acepta 24 y 32 bits por píxel, que es lo que dejan las capturas y los
/// navegadores en el portapapeles.
pub fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let i32_at = |at: usize| Some(i32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let header = u32_at(0)? as usize;
    let width = i32_at(4)?;
    let height = i32_at(8)?;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = u32_at(16)?;
    let colors_used = u32_at(32)? as usize;
    // BI_RGB (0) o BI_BITFIELDS (3) con los colores en el orden de siempre.
    if !(compression == 0 || compression == 3) || !(bits == 24 || bits == 32) {
        return None;
    }
    if width <= 0 || height == 0 || width > 20_000 || height.unsigned_abs() > 20_000 {
        return None;
    }
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    let start = header + masks + colors_used * 4;
    let stride = (w * bits as usize).div_ceil(32) * 4;
    let pixels = dib.get(start..start + stride * h)?;
    let bytes_pp = bits as usize / 8;

    let mut rgba = Vec::with_capacity(w * h * 4);
    let mut any_alpha = false;
    for y in 0..h {
        // Con altura positiva, la primera fila del archivo es la de abajo.
        let row = if height > 0 { h - 1 - y } else { y };
        let line = &pixels[row * stride..row * stride + w * bytes_pp];
        for px in line.chunks_exact(bytes_pp) {
            let a = if bytes_pp == 4 { px[3] } else { 255 };
            any_alpha |= bytes_pp == 4 && a != 0;
            rgba.extend_from_slice(&[px[2], px[1], px[0], a]);
        }
    }
    // Muchas apps dejan el canal alfa en 0: entonces la imagen es opaca.
    if bytes_pp == 4 && !any_alpha {
        for px in rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(out)
}

/// Un nombre libre en `dir` del estilo `img-<segundos>.ext`.
fn free_name(dir: &Path, ext: &str) -> PathBuf {
    let base = format!("img-{}", crate::now());
    let mut path = dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{n}.{ext}"));
        n += 1;
    }
    path
}

/// Guarda un PNG en `assets` y devuelve la ruta para la nota (`assets/…`).
pub fn save_png(assets: &Path, png: &[u8]) -> Result<String, String> {
    std::fs::create_dir_all(assets).map_err(|e| e.to_string())?;
    let path = free_name(assets, "png");
    std::fs::write(&path, png).map_err(|e| {
        if i18n::is_en() {
            format!("could not save image: {e}")
        } else {
            format!("no se pudo guardar la imagen: {e}")
        }
    })?;
    Ok(relative(&path))
}

/// Copia una imagen elegida a `assets` y devuelve la ruta para la nota.
pub fn import_file(assets: &Path, file: &Path) -> Result<String, String> {
    std::fs::create_dir_all(assets).map_err(|e| e.to_string())?;
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let path = free_name(assets, &ext);
    std::fs::copy(file, &path).map_err(|e| {
        if i18n::is_en() {
            format!("could not copy image: {e}")
        } else {
            format!("no se pudo copiar la imagen: {e}")
        }
    })?;
    Ok(relative(&path))
}

fn relative(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    format!("assets/{name}")
}

/// Las extensiones de imagen que se pueden mostrar.
pub const EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "bmp", "svg", "webp"];

pub fn is_remote(src: &str) -> bool {
    src.starts_with("http://") || src.starts_with("https://")
}

/// Ruta en disco de una imagen local de la nota (relativa a la carpeta de
/// notas, absoluta o `file:///`).
pub fn local_path(notes_dir: &Path, src: &str) -> PathBuf {
    // "file:///C:/…" en Windows; en Linux la tercera barra ya es de la ruta.
    let scheme = if cfg!(windows) { "file:///" } else { "file://" };
    let src = src.strip_prefix(scheme).unwrap_or(src);
    let src = src.replace("%20", " ");
    let path = Path::new(&src);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        notes_dir.join(src.trim_start_matches("./"))
    }
}

/// Un hash estable (FNV-1a) para nombrar los archivos de la caché.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Las imágenes de internet: se bajan en segundo plano y quedan en caché.
#[derive(Clone)]
pub struct Remote {
    inner: Arc<RemoteInner>,
}

struct RemoteInner {
    dir: Option<PathBuf>,
    pending: Mutex<HashSet<String>>,
    failed: Mutex<HashSet<String>>,
    changed: AtomicBool,
}

impl Remote {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            inner: Arc::new(RemoteInner {
                dir,
                pending: Mutex::new(HashSet::new()),
                failed: Mutex::new(HashSet::new()),
                changed: AtomicBool::new(false),
            }),
        }
    }

    /// La imagen en la caché, si ya se bajó. Si no, la pide (una sola vez).
    pub fn get(&self, url: &str) -> Option<PathBuf> {
        let dir = self.inner.dir.as_ref()?;
        let stem = format!("{:016x}", hash(url));
        for ext in EXTENSIONS {
            let path = dir.join(format!("{stem}.{ext}"));
            if path.is_file() {
                return Some(path);
            }
        }
        if self.inner.failed.lock().is_ok_and(|f| f.contains(url)) {
            return None;
        }
        let first = self
            .inner
            .pending
            .lock()
            .is_ok_and(|mut p| p.insert(url.to_string()));
        if first {
            let inner = self.inner.clone();
            let url = url.to_string();
            let dir = dir.clone();
            std::thread::spawn(move || {
                let ok = download(&url, &dir, &stem).is_some();
                if let Ok(mut p) = inner.pending.lock() {
                    p.remove(&url);
                }
                if !ok && let Ok(mut f) = inner.failed.lock() {
                    f.insert(url);
                }
                inner.changed.store(true, Ordering::Release);
            });
        }
        None
    }

    /// ¿Falló la descarga de esta imagen?
    pub fn failed(&self, url: &str) -> bool {
        self.inner.failed.lock().is_ok_and(|f| f.contains(url))
    }

    /// ¿Terminó alguna descarga desde la última vez que se preguntó?
    pub fn take_changed(&self) -> bool {
        self.inner.changed.swap(false, Ordering::AcqRel)
    }

    /// ¿Queda alguna descarga en curso?
    pub fn busy(&self) -> bool {
        self.inner.pending.lock().is_ok_and(|p| !p.is_empty())
    }
}

/// Imágenes de más de esto no se bajan.
const MAX_DOWNLOAD: u64 = 20 * 1024 * 1024;

fn download(url: &str, dir: &Path, stem: &str) -> Option<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut response = agent.get(url).call().ok()?;
    let mime = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = match mime.split(';').next().unwrap_or("").trim() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => {
            // Sin tipo claro: la extensión de la URL, si es de imagen.
            let path = url.split(['?', '#']).next().unwrap_or(url);
            let ext = path.rsplit('.').next()?.to_ascii_lowercase();
            EXTENSIONS.into_iter().find(|e| *e == ext)?
        }
    };
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()
        .ok()?;
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(format!("{stem}.{ext}"));
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).ok()?;
    std::fs::rename(&tmp, &path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_de_2x2() {
        // BITMAPINFOHEADER de 2×2 a 24 bits, de abajo hacia arriba.
        let mut dib = vec![0u8; 40];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        // Fila de abajo: azul, verde (+2 bytes de relleno); arriba: rojo, blanco.
        dib.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
        dib.extend_from_slice(&[0, 0, 255, 255, 255, 255, 0, 0]);
        let png = dib_to_png(&dib).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        assert_eq!(&buf[0..4], &[255, 0, 0, 255]); // rojo arriba a la izquierda
        assert_eq!(&buf[8..12], &[0, 0, 255, 255]); // azul abajo a la izquierda
    }

    #[test]
    fn rutas() {
        let dir = Path::new("C:\\notas");
        assert_eq!(local_path(dir, "assets/a.png"), dir.join("assets/a.png"));
        #[cfg(windows)]
        assert_eq!(
            local_path(dir, "file:///D:/x%20y.png"),
            PathBuf::from("D:/x y.png")
        );
        #[cfg(unix)]
        assert_eq!(
            local_path(dir, "file:///home/ana/x%20y.png"),
            PathBuf::from("/home/ana/x y.png")
        );
        assert!(is_remote("https://a.b/c.png"));
    }

    #[test]
    fn errores_de_imagen_en_ambos_idiomas() {
        let dir =
            std::env::temp_dir().join(format!("vermar-notes-img-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let missing = dir.join("no-existe.png");

        i18n::with_lang(vermar_core::Lang::Es, || {
            let err = import_file(&dir, &missing).unwrap_err();
            assert!(err.starts_with("no se pudo copiar la imagen: "), "{err}");
        });
        i18n::with_lang(vermar_core::Lang::En, || {
            let err = import_file(&dir, &missing).unwrap_err();
            assert!(err.starts_with("could not copy image: "), "{err}");
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}
