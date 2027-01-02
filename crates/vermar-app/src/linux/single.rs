//! Una sola copia abierta en Linux, y cómo las demás le hablan.
//!
//! El atajo lo registra el escritorio, y lo que sabe hacer es ejecutar un
//! programa: `vermar --toggle`. Esa segunda copia le deja el recado a la que
//! ya está abierta (por un socket que solo ve la misma persona) y se cierra.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Lo que una copia le pide a la que ya está abierta.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// El atajo: mostrar u ocultar.
    Toggle,
    /// La abrieron otra vez desde el menú de apps: mostrar.
    Open,
    Settings,
    /// El atajo de un resultado.
    Run(String),
}

impl Message {
    pub fn from_args(args: &[String]) -> Self {
        let has = |name: &str| args.iter().any(|a| a == name);
        if let Some(i) = args.iter().position(|a| a == "--run")
            && let Some(key) = args.get(i + 1)
        {
            return Self::Run(key.clone());
        }
        match () {
            _ if has("--toggle") => Self::Toggle,
            _ if has("--settings") => Self::Settings,
            _ => Self::Open,
        }
    }

    fn to_text(&self) -> String {
        match self {
            Self::Toggle => "toggle".into(),
            Self::Open => "open".into(),
            Self::Settings => "settings".into(),
            Self::Run(key) => format!("run {key}"),
        }
    }

    fn from_text(text: &str) -> Option<Self> {
        match text {
            "toggle" => Some(Self::Toggle),
            "open" => Some(Self::Open),
            "settings" => Some(Self::Settings),
            _ => text.strip_prefix("run ").map(|key| Self::Run(key.into())),
        }
    }
}

/// El candado (abierto mientras viva Vermar) y por dónde llegan los recados.
static LOCK: Mutex<Option<File>> = Mutex::new(None);
static LISTENER: Mutex<Option<UnixListener>> = Mutex::new(None);

/// La carpeta de la sesión: solo la puede leer quien la inició.
fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
        .or_else(vermar_core::os::data_dir)
}

/// ¿Es la única copia abierta? Espera hasta `wait` a que la otra se cierre.
pub fn acquire(wait: Duration) -> bool {
    let Some(dir) = runtime_dir() else {
        return true;
    };
    let _ = std::fs::create_dir_all(&dir);
    let Ok(file) = File::create(dir.join("vermar.lock")) else {
        return true;
    };
    let start = Instant::now();
    // SAFETY: el descriptor es de `file`, que sigue abierto.
    while unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        if start.elapsed() >= wait {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Con el candado en la mano, el socket que quede es de una copia que ya
    // no está.
    let socket = dir.join("vermar.sock");
    let _ = std::fs::remove_file(&socket);
    *LISTENER.lock().unwrap() = UnixListener::bind(socket).ok();
    *LOCK.lock().unwrap() = Some(file);
    true
}

/// Le deja el recado a la copia abierta. Si todavía está arrancando, lo
/// recibe cuando esté lista (ver [`listen`]).
pub fn send(message: &Message) {
    let Some(socket) = runtime_dir().map(|d| d.join("vermar.sock")) else {
        return;
    };
    if let Ok(mut stream) = UnixStream::connect(socket) {
        let _ = stream.write_all(message.to_text().as_bytes());
    }
}

/// Empieza a atender los recados, en otro hilo.
pub fn listen(sink: impl Fn(Message) + Send + 'static) {
    let Some(listener) = LISTENER.lock().unwrap().take() else {
        return;
    };
    let _ = std::thread::Builder::new().name("recados".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut text = String::new();
            if stream.take(4096).read_to_string(&mut text).is_ok()
                && let Some(message) = Message::from_text(&text)
            {
                sink(message);
            }
        }
    });
}

/// El programa que hay que ejecutar para abrir Vermar. Dentro de un AppImage,
/// el archivo `.AppImage`: lo de adentro cambia de lugar cada vez.
pub fn program() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_recados_llegan_igual() {
        let args = |list: &[&str]| {
            Message::from_args(&list.iter().map(|a| a.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(args(&[]), Message::Open);
        assert_eq!(args(&["--toggle"]), Message::Toggle);
        assert_eq!(args(&["--settings"]), Message::Settings);
        assert_eq!(args(&["--run", "apps:/a b.desktop"]), Message::Run("apps:/a b.desktop".into()));
        assert_eq!(args(&["--run"]), Message::Open);
        for m in [Message::Open, Message::Toggle, Message::Settings, Message::Run("x y".into())] {
            assert_eq!(Message::from_text(&m.to_text()), Some(m));
        }
        assert_eq!(Message::from_text("otra cosa"), None);
    }
}
