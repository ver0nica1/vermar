//! "Escuchar": la voz de Google Traductor dice el texto.
//!
//! Google da el audio (MP3) de hasta unos 200 caracteres por vez: el texto se
//! corta en trozos (por las pausas y los espacios), cada trozo se baja a un
//! archivo temporal y se reproduce con el reproductor de Windows (MCI), uno
//! tras otro. Si se pide escuchar otra cosa, lo anterior se corta.

use std::io::Read;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use vermar_core::{i18n, t};

/// Más largo que esto Google no lo lee de una vez.
const CHUNK: usize = 200;
/// Cada pedido nuevo corta el anterior.
static TURN: AtomicU64 = AtomicU64::new(0);
/// Uno a la vez con el reproductor.
static PLAYER: Mutex<()> = Mutex::new(());

/// Corta `text` en trozos de hasta [`CHUNK`] caracteres, de preferencia
/// después de un punto o una coma, si no en un espacio.
pub fn chunks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    while !rest.is_empty() {
        if rest.len() <= CHUNK {
            out.push(rest.iter().collect());
            break;
        }
        let window = &rest[..CHUNK];
        let cut = window
            .iter()
            .rposition(|c| ".!?;:,。！？、".contains(*c))
            .map(|i| i + 1)
            .filter(|&i| i > CHUNK / 3)
            .or_else(|| window.iter().rposition(|c| *c == ' ').filter(|&i| i > 0))
            .unwrap_or(CHUNK);
        let piece: String = rest[..cut].iter().collect();
        if !piece.trim().is_empty() {
            out.push(piece.trim().to_string());
        }
        rest.drain(..cut);
        while rest.first() == Some(&' ') {
            rest.remove(0);
        }
    }
    out
}

/// Dice `text` en el idioma `lang`. Bloquea hasta terminar (o hasta que otro
/// pedido lo corte): llamar en un hilo aparte.
pub fn speak(agent: &ureq::Agent, text: &str, lang: &str) -> Result<(), String> {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    stop();
    let _player = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
    let pieces = chunks(text);
    let total = pieces.len().to_string();
    for (i, piece) in pieces.iter().enumerate() {
        if TURN.load(Ordering::SeqCst) != turn {
            return Ok(());
        }
        let mut response = agent
            .get("https://translate.google.com/translate_tts")
            .query("ie", "UTF-8")
            .query("client", "tw-ob")
            .query("tl", lang)
            .query("q", piece)
            .query("total", &total)
            .query("idx", i.to_string())
            .query("textlen", piece.chars().count().to_string())
            .header("User-Agent", "Mozilla/5.0")
            .header("Referer", "https://translate.google.com/")
            .call()
            .map_err(|_| {
                t(
                    "No se pudo bajar el audio de Google",
                    "Could not download audio from Google",
                )
                .to_string()
            })?;
        let mut mp3 = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(4 * 1024 * 1024)
            .read_to_end(&mut mp3)
            .map_err(|_| {
                t(
                    "No se pudo bajar el audio de Google",
                    "Could not download audio from Google",
                )
                .to_string()
            })?;
        if TURN.load(Ordering::SeqCst) != turn {
            return Ok(());
        }
        let path = std::env::temp_dir().join(format!("vermar-voz-{}.mp3", std::process::id()));
        std::fs::write(&path, &mp3).map_err(|e| {
            if i18n::is_en() {
                format!("Could not save audio: {e}")
            } else {
                format!("No se pudo guardar el audio: {e}")
            }
        })?;
        let played = play(&path.to_string_lossy());
        let _ = std::fs::remove_file(&path);
        played?;
    }
    Ok(())
}

#[cfg(windows)]
const ALIAS: &str = "vermar_voz";

#[cfg(windows)]
fn mci(command: &str) -> u32 {
    use windows::Win32::Media::Multimedia::mciSendStringW;
    let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
    // SAFETY: el texto termina en 0 y vive durante la llamada.
    unsafe { mciSendStringW(windows::core::PCWSTR(wide.as_ptr()), None, None) }
}

/// Reproduce el MP3 y espera a que termine (o a que [`stop`] lo corte).
#[cfg(windows)]
fn play(path: &str) -> Result<(), String> {
    mci(&format!("close {ALIAS}"));
    if mci(&format!("open \"{path}\" type mpegvideo alias {ALIAS}")) != 0 {
        return Err(t(
            "Windows no pudo reproducir el audio",
            "Windows could not play the audio",
        )
        .into());
    }
    mci(&format!("play {ALIAS} wait"));
    mci(&format!("close {ALIAS}"));
    Ok(())
}

/// Corta lo que se esté diciendo.
#[cfg(windows)]
pub fn stop() {
    mci(&format!("stop {ALIAS}"));
}

#[cfg(not(windows))]
fn play(_path: &str) -> Result<(), String> {
    Err(t(
        "Escuchar solo funciona en Windows",
        "Listen only works on Windows",
    )
    .into())
}

#[cfg(not(windows))]
pub fn stop() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corta_en_trozos_que_google_puede_leer() {
        assert_eq!(chunks("hola  mundo"), ["hola mundo"]);
        assert!(chunks("").is_empty());
        let long = "Esta es una frase bastante larga, con comas. ".repeat(12);
        let parts = chunks(&long);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|p| p.chars().count() <= CHUNK && !p.is_empty()));
        assert_eq!(parts.join(" "), long.trim());
        // Una palabra enorme sin espacios también se corta.
        let word = "a".repeat(450);
        assert_eq!(chunks(&word).len(), 3);
    }
}
