//! Pegar en la ventana de antes: presionar Ctrl+V por la persona.
//!
//! En Wayland ningún programa puede escribir en otro sin permiso. Se le pide
//! al escritorio (el portal "RemoteDesktop"): la primera vez GNOME pregunta, y
//! si la persona deja marcado que lo recuerde no vuelve a preguntar. El permiso
//! se abre para pegar y se cierra enseguida. Si dice que no, Vermar solo copia
//! (y no vuelve a preguntar hasta que se reinicie). En X11 no hace falta.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use vermar_core::t;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

use super::portal::{self, Options, PORTAL, ask, text};

const CONTROL: u32 = 0xffe3;

/// La persona dijo que no.
static DENIED: AtomicBool = AtomicBool::new(false);

/// Presiona Ctrl+V, en otro hilo. Si no se puede, avisa: el texto ya quedó
/// copiado.
pub fn paste() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::Relaxed) {
        return; // todavía está la pregunta del permiso en pantalla
    }
    std::thread::spawn(|| {
        let result = if on_wayland() {
            if DENIED.load(Ordering::Relaxed) {
                Err("sin permiso".into())
            } else {
                with_portal('v')
            }
        } else {
            crate::win::x11::press_with(CONTROL, 'v' as u32)
                .ok_or_else(|| "XTEST".to_string())
        };
        BUSY.store(false, Ordering::Relaxed);
        if let Err(e) = result {
            crate::boottrace::mark(&format!("pegar: {e}"));
            crate::tray::notify(
                t("Quedó copiado", "Copied"),
                t("Pégalo con Ctrl+V.", "Paste it with Ctrl+V."),
            );
        }
    });
}

fn on_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
}

const REMOTE: &str = "org.freedesktop.portal.RemoteDesktop";

fn with_portal(key: char) -> Result<(), String> {
    let conn = Connection::session().map_err(|e| e.to_string())?;
    let remote = portal::proxy(&conn, REMOTE)?;
    let created = ask(&conn, |token| {
        let options = Options::from([
            ("handle_token", token.into()),
            ("session_handle_token", "vermar".into()),
        ]);
        remote.call("CreateSession", &(options,))
    })?;
    let session = text(&created, "session_handle").ok_or("sin sesión")?;
    let session = OwnedObjectPath::try_from(session).map_err(|e| e.to_string())?;
    let result = press(&conn, &remote, &session, key);
    if let Ok(s) = Proxy::new(&conn, PORTAL, &session, "org.freedesktop.portal.Session") {
        let _ = s.call::<_, _, ()>("Close", &());
    }
    result
}

fn press(
    conn: &Connection,
    remote: &Proxy,
    session: &OwnedObjectPath,
    key: char,
) -> Result<(), String> {
    const KEYBOARD: u32 = 1;
    const UNTIL_REVOKED: u32 = 2;
    let saved = permission_file().and_then(|f| std::fs::read_to_string(f).ok());
    ask(conn, |token| {
        let mut options = Options::from([
            ("handle_token", token.into()),
            ("types", KEYBOARD.into()),
            ("persist_mode", UNTIL_REVOKED.into()),
        ]);
        if let Some(saved) = saved.as_deref().filter(|s| !s.is_empty()) {
            options.insert("restore_token", saved.into());
        }
        remote.call("SelectDevices", &(session, options))
    })?;
    if saved.is_none() {
        // La ventana de GNOME no dice ni quién pregunta ni para qué.
        crate::tray::notify(
            t("Vermar quiere pegar por ti", "Vermar wants to paste for you"),
            t(
                "Activa el interruptor y pulsa «Compartir».",
                "Turn on the switch and press “Share”.",
            ),
        );
    }
    let asked = Instant::now();
    let started = ask(conn, |token| {
        remote.call("Start", &(session, "", Options::from([("handle_token", token.into())])))
    })
    .inspect_err(|_| DENIED.store(true, Ordering::Relaxed))?;
    // Cada vez entrega uno nuevo, que sirve para la próxima.
    save_permission(text(&started, "restore_token").as_deref().unwrap_or_default());
    if asked.elapsed() > Duration::from_millis(600) {
        // Salió la pregunta: que la ventana de antes recupere el teclado.
        std::thread::sleep(Duration::from_millis(350));
    }
    for (key, down) in [(CONTROL, 1u32), (key as u32, 1), (key as u32, 0), (CONTROL, 0)] {
        remote
            .call::<_, _, ()>(
                "NotifyKeyboardKeysym",
                &(session, Options::new(), key as i32, down),
            )
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(8));
    }
    // Que alcance a llegar antes de cerrar el permiso.
    std::thread::sleep(Duration::from_millis(40));
    Ok(())
}

fn permission_file() -> Option<PathBuf> {
    vermar_core::os::data_dir().map(|d| d.join("permiso-pegar"))
}

/// Solo lo puede leer la persona.
fn save_permission(token: &str) {
    let Some(file) = permission_file() else {
        return;
    };
    let _ = std::fs::remove_file(&file);
    if token.is_empty() {
        return;
    }
    let opened = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file);
    if let Ok(mut f) = opened {
        let _ = f.write_all(token.as_bytes());
    }
}
