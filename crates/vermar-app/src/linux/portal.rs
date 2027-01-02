//! Los "portales" de Linux: lo que un programa le pide al escritorio y la
//! persona acepta en una ventana del sistema.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{Array, OwnedObjectPath, OwnedValue, Value};

use super::HWND;

pub type Options<'a> = HashMap<&'a str, Value<'a>>;
pub type Results = HashMap<String, OwnedValue>;

pub const PORTAL: &str = "org.freedesktop.portal.Desktop";

pub fn proxy<'a>(conn: &Connection, interface: &'a str) -> Result<Proxy<'a>, String> {
    Proxy::new(conn, PORTAL, "/org/freedesktop/portal/desktop", interface).map_err(|e| e.to_string())
}

/// Le pide algo al portal y espera la respuesta, que llega aparte.
pub fn ask(
    conn: &Connection,
    call: impl FnOnce(&str) -> zbus::Result<OwnedObjectPath>,
) -> Result<Results, String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let token = format!("vermar{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let sender = conn.unique_name().ok_or("sin nombre")?.trim_start_matches(':').replace('.', "_");
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let request = Proxy::new(conn, PORTAL, path, "org.freedesktop.portal.Request")
        .map_err(|e| e.to_string())?;
    // Antes de pedirlo: la respuesta puede llegar enseguida.
    let mut answers = request.receive_signal("Response").map_err(|e| e.to_string())?;
    call(&token).map_err(|e| e.to_string())?;
    let answer = answers.next().ok_or("el portal no respondió")?;
    let (code, results): (u32, Results) =
        answer.body().deserialize().map_err(|e| e.to_string())?;
    if code == 0 { Ok(results) } else { Err(format!("la persona dijo que no ({code})")) }
}

pub fn text(results: &Results, key: &str) -> Option<String> {
    match &**results.get(key)? {
        Value::Str(s) => Some(s.to_string()),
        Value::ObjectPath(p) => Some(p.to_string()),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Folder,
    Image,
}

/// Abre el selector de archivos del sistema y, si se elige algo, sigue con
/// `then` en la interfaz. No espera: mientras tanto Vermar sigue respondiendo.
pub fn pick(owner: Option<HWND>, what: Pick, then: impl FnOnce(String) + Send + 'static) {
    let parent = owner.map(|h| format!("x11:{:x}", h.id())).unwrap_or_default();
    std::thread::spawn(move || match choose(&parent, what) {
        Ok(path) => {
            let _ = slint::invoke_from_event_loop(move || then(path));
        }
        Err(e) => crate::boottrace::mark(&format!("elegir archivo: {e}")),
    });
}

fn choose(parent: &str, what: Pick) -> Result<String, String> {
    use vermar_core::t;
    let conn = Connection::session().map_err(|e| e.to_string())?;
    let chooser = proxy(&conn, "org.freedesktop.portal.FileChooser")?;
    let title = match what {
        Pick::Folder => t("Elegir carpeta", "Choose Folder"),
        Pick::Image => t("Elegir imagen", "Choose Image"),
    };
    let results = ask(&conn, |token| {
        let mut options = Options::from([("handle_token", token.into())]);
        match what {
            Pick::Folder => {
                options.insert("directory", true.into());
            }
            Pick::Image => {
                let types = vec![(1u32, "image/*")];
                options.insert("filters", vec![(t("Imágenes", "Images"), types)].into());
            }
        }
        chooser.call("OpenFile", &(parent, title, options))
    })?;
    let uris = results.get("uris").ok_or("sin archivos")?;
    let uris: &Array = uris.downcast_ref().map_err(|e| e.to_string())?;
    let first: &str = uris.get(0).ok().flatten().ok_or("sin archivos")?;
    from_uri(first).ok_or_else(|| format!("no es un archivo: {first}"))
}

/// `file:///a%20b` → `/a b`
fn from_uri(uri: &str) -> Option<String> {
    let path = uri.strip_prefix("file://")?.as_bytes();
    let mut out = Vec::with_capacity(path.len());
    let mut i = 0;
    while i < path.len() {
        let code = (path[i] == b'%')
            .then(|| std::str::from_utf8(path.get(i + 1..i + 3)?).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(path[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok().filter(|p| p.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entiende_las_rutas_del_selector() {
        assert_eq!(from_uri("file:///a%20b/%C3%B1.png").as_deref(), Some("/a b/ñ.png"));
        assert_eq!(from_uri("file:///100%").as_deref(), Some("/100%"));
        assert_eq!(from_uri("https://a.com/x"), None);
    }
}
