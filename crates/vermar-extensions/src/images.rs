//! Las imágenes que muestran las extensiones y la Tienda: las de internet se
//! bajan una vez (en un pequeño grupo de hilos en segundo plano, dando
//! prioridad a las más recientes que están en pantalla) y las `data:` se
//! escriben a un archivo, así Vermar las dibuja como cualquier imagen en disco.

use std::collections::{HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

type Ready = Arc<dyn Fn(&str) + Send + Sync>;

const WORKERS: usize = 4;

struct State {
    requested: HashSet<String>,
    /// Las que no se pudieron bajar (o no eran imágenes).
    failed: HashSet<String>,
    queue: VecDeque<String>,
    started: bool,
    on_ready: Vec<Ready>,
}

struct Pool {
    state: Mutex<State>,
    wake: Condvar,
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool {
        state: Mutex::new(State {
            requested: HashSet::new(),
            failed: HashSet::new(),
            queue: VecDeque::new(),
            started: false,
            on_ready: Vec::new(),
        }),
        wake: Condvar::new(),
    })
}

/// Registra un aviso para cuando termina de bajar una imagen, o falla (recibe la URL).
/// Se pueden registrar varios (la vista de extensiones y la Tienda).
pub fn on_ready(f: Ready) {
    pool().state.lock().unwrap().on_ready.push(f);
}

fn cache_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| {
        PathBuf::from(p)
            .join("vermar")
            .join("extensions-data")
            .join("_images")
    })
}

fn hash(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// La extensión del archivo según cómo empieza (o `None` si no parece una
/// imagen válida, p. ej. una página 404 de GitHub).
fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8") {
        Some("jpg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).to_lowercase();
        if head.contains("<svg") || head.starts_with("<?xml") {
            Some("svg")
        } else {
            None
        }
    }
}

/// La extensión del archivo según cómo empieza (o la URL).
fn extension_of(bytes: &[u8], hint: &str) -> &'static str {
    detect_image_ext(bytes).unwrap_or_else(|| {
        if hint.contains("svg") {
            "svg"
        } else {
            "png"
        }
    })
}

fn cached_in(dir: &std::path::Path, stem: &str) -> Option<PathBuf> {
    for ext in ["png", "jpg", "gif", "svg", "webp"] {
        let path = dir.join(format!("{stem}.{ext}"));
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// El archivo ya descargado de `url`, si existe en caché (no inicia descarga).
pub fn cached(url: &str) -> Option<PathBuf> {
    let dir = cache_dir()?;
    let stem = format!("{:016x}", hash(url));
    cached_in(&dir, &stem)
}

/// El archivo de una imagen `http(s)`, si ya está; si no, la pone en la cola
/// de descarga (con prioridad a lo último pedido) y avisa con [`on_ready`].
pub fn remote(url: &str) -> Option<PathBuf> {
    let dir = cache_dir()?;
    let stem = format!("{:016x}", hash(url));
    if let Some(path) = cached_in(&dir, &stem) {
        return Some(path);
    }
    let p = pool();
    let mut s = p.state.lock().unwrap();
    if s.requested.insert(url.to_string()) {
        s.queue.push_back(url.to_string());
    } else if let Some(pos) = s.queue.iter().position(|u| u == url) {
        // Si ya estaba esperando y volvió a quedar visible, sube al frente (LIFO).
        if let Some(item) = s.queue.remove(pos) {
            s.queue.push_back(item);
        }
    }
    if !s.started {
        s.started = true;
        spawn_workers();
    }
    p.wake.notify_one();
    None
}

/// La primera de `urls` que se pueda bajar: pasa a la siguiente solo si falla.
pub fn first_remote(urls: &[String]) -> Option<PathBuf> {
    let url = urls.iter().find(|u| !pool().state.lock().unwrap().failed.contains(*u))?;
    remote(url)
}

fn spawn_workers() {
    for n in 0..WORKERS {
        let _ = std::thread::Builder::new()
            .name(format!("ext-image-{n}"))
            .spawn(worker_loop);
    }
}

fn worker_loop() {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let p = pool();
    loop {
        let url = {
            let mut s = p.state.lock().unwrap();
            loop {
                // LIFO: lo último pedido (lo que está en pantalla ahora) baja primero.
                if let Some(url) = s.queue.pop_back() {
                    break url;
                }
                s = p.wake.wait(s).unwrap();
            }
        };
        let Some(dir) = cache_dir() else {
            continue;
        };
        let stem = format!("{:016x}", hash(&url));
        if cached_in(&dir, &stem).is_none() {
            let saved = download(&agent, &url, &dir, &stem).is_some();
            let listeners = {
                let mut s = p.state.lock().unwrap();
                if !saved {
                    s.failed.insert(url.clone());
                }
                s.on_ready.clone()
            };
            for notify in listeners {
                notify(&url);
            }
        }
    }
}

/// Baja la imagen `url` a `dir`; `None` si no se pudo o no es una imagen.
fn download(agent: &ureq::Agent, url: &str, dir: &std::path::Path, stem: &str) -> Option<()> {
    let mut response = agent.get(url).header("User-Agent", "vermar").call().ok()?;
    let bytes = response.body_mut().with_config().limit(8 << 20).read_to_vec().ok()?;
    let ext = detect_image_ext(&bytes)?;
    let _ = std::fs::create_dir_all(dir);
    let tmp = dir.join(format!("{stem}.tmp"));
    let done = std::fs::write(&tmp, &bytes).and_then(|()| std::fs::rename(&tmp, dir.join(format!("{stem}.{ext}"))));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done.ok()
}

/// Una imagen `data:image/…;base64,…` (o sin base64) escrita a un archivo.
pub fn data_uri(uri: &str) -> Option<PathBuf> {
    let dir = cache_dir()?;
    let (meta, body) = uri.strip_prefix("data:")?.split_once(',')?;
    let bytes = if meta.ends_with(";base64") {
        base64(body)?
    } else {
        percent_decode(body)
    };
    let path = dir.join(format!("{:016x}.{}", hash(uri), extension_of(&bytes, meta)));
    if !path.is_file() {
        std::fs::create_dir_all(&dir).ok()?;
        let tmp = dir.join(format!("{:016x}.tmp", hash(uri)));
        std::fs::write(&tmp, &bytes).ok()?;
        std::fs::rename(&tmp, &path).ok()?;
    }
    Some(path)
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' => continue,
            _ => return None,
        };
        buffer = (buffer << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodifica() {
        assert_eq!(base64("aG9sYQ==").unwrap(), b"hola");
        assert_eq!(percent_decode("a%20b%3Cc"), b"a b<c");
        assert_eq!(extension_of(b"<svg xmlns=", ""), "svg");
        assert_eq!(extension_of(b"\x89PNG....", ""), "png");
    }
}
