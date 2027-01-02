//! Lo mismo que `tray.rs`, para Linux: el ícono junto al reloj (el
//! estándar "StatusNotifierItem", que Ubuntu muestra de fábrica) y los avisos.
//! El menú lo dibuja el escritorio.

use std::collections::HashMap;
use std::sync::Mutex;

use vermar_core::t;
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, Value};

use crate::win::single::Message;

/// Lo que el usuario eligió en el ícono o su menú.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub enum TrayEvent {
    /// Clic derecho en este punto de la pantalla: mostrar el menú.
    Menu(i32, i32),
    Open,
    Settings,
    ScriptsFolder,
    Quit,
    /// Abrir una herramienta con este comando.
    Tool(&'static str),
    /// Submenú "Colores": la lupa, copiar uno guardado o ver los favoritos.
    PickColor,
    CopyColor(u32),
    FavoriteColors,
    /// Una opción del submenú "Spotify".
    Spotify(u32),
}

static SINK: Mutex<Option<Box<dyn Fn(TrayEvent) + Send>>> = Mutex::new(None);

pub fn spawn(visible: bool, sink: impl Fn(TrayEvent) + Send + 'static) {
    *SINK.lock().unwrap() = Some(Box::new(sink));
    // Lo que se pidió cuando todavía no había quién lo atendiera.
    let pending = PENDING.lock().unwrap().take();
    if let Some(event) = pending {
        emit(event);
    }
    set_visible(visible);
}

static PENDING: Mutex<Option<TrayEvent>> = Mutex::new(None);

fn emit(event: TrayEvent) {
    match &*SINK.lock().unwrap() {
        Some(sink) => sink(event),
        None => *PENDING.lock().unwrap() = Some(event),
    }
}

/// Lo que pide otra copia de Vermar (ver `single.rs`).
pub fn on_message(message: Message) {
    match message {
        Message::Settings => emit(TrayEvent::Settings),
        _ => emit(TrayEvent::Open),
    }
}

/// Un aviso del sistema. El siguiente reemplaza al anterior.
pub fn notify(title: &str, body: &str) {
    let (title, body) = (title.to_string(), body.to_string());
    let _ = std::thread::Builder::new().name("aviso".into()).spawn(move || {
        if let Err(e) = send_notification(&title, &body) {
            crate::boottrace::mark(&format!("aviso: {e}"));
        }
    });
}

fn send_notification(title: &str, body: &str) -> zbus::Result<()> {
    static LAST: Mutex<u32> = Mutex::new(0);
    let mut last = LAST.lock().unwrap();
    let conn = Connection::session()?;
    let hints: HashMap<&str, Value> = HashMap::from([("transient", true.into())]);
    let actions: [&str; 0] = [];
    let reply = conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &("Vermar", *last, logo_file().as_str(), title, body, &actions[..], hints, -1i32),
    )?;
    *last = reply.body().deserialize()?;
    Ok(())
}

pub fn request_settings() {
    crate::win::single::send(&Message::Settings);
}

/// El logo en un archivo, para los avisos ("" si no se pudo).
fn logo_file() -> String {
    let Some(file) = vermar_core::os::data_dir().map(|d| d.join("logo.png")) else {
        return String::new();
    };
    if !file.exists() && std::fs::write(&file, LOGO).is_err() {
        return String::new();
    }
    file.to_string_lossy().into_owned()
}

const LOGO: &[u8] = include_bytes!("../../assets/logo.png");

/// La conexión con el ícono puesto: al cerrarla, desaparece.
static ICON: Mutex<Option<Connection>> = Mutex::new(None);

pub fn set_visible(visible: bool) {
    let mut icon = ICON.lock().unwrap();
    if visible == icon.is_some() {
        return;
    }
    if let Some(conn) = icon.take() {
        let _ = conn.close();
        return;
    }
    match put_icon() {
        Ok(conn) => *icon = Some(conn),
        Err(e) => crate::boottrace::mark(&format!("ícono: {e}")),
    }
}

pub fn remove() {
    set_visible(false);
}

const WATCHER: &str = "org.kde.StatusNotifierWatcher";

fn put_icon() -> zbus::Result<Connection> {
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let conn = zbus::blocking::connection::Builder::session()?
        .serve_at("/StatusNotifierItem", Item { icon: pixmaps() })?
        .serve_at("/MenuBar", Menu)?
        .name(name.as_str())?
        .build()?;
    let listener = conn.clone();
    let _ = std::thread::Builder::new().name("icono".into()).spawn(move || {
        // El escritorio puede tardar en estar listo (o reiniciarse): se
        // anuncia ahora y cada vez que aparezca quien muestra los íconos.
        let bus = zbus::blocking::fdo::DBusProxy::new(&listener)?;
        let changes = bus.receive_name_owner_changed_with_args(&[(0, WATCHER)])?;
        let register = || {
            listener.call_method(
                Some(WATCHER),
                "/StatusNotifierWatcher",
                Some(WATCHER),
                "RegisterStatusNotifierItem",
                &(name.as_str(),),
            )
        };
        let _ = register();
        for change in changes {
            if change.args()?.new_owner().is_some() {
                let _ = register();
            }
        }
        zbus::Result::Ok(())
    });
    Ok(conn)
}

/// El logo en los tamaños de las barras, como lo pide el estándar: ARGB.
fn pixmaps() -> Vec<(i32, i32, Vec<u8>)> {
    use crate::icons::pixels::{Rgba, decode_png, fit_square};
    let Some((width, height, px)) = decode_png(LOGO) else {
        return Vec::new();
    };
    let logo = Rgba { width, height, px };
    [22, 24, 32, 48, 64]
        .into_iter()
        .map(|size| {
            let img = fit_square(&logo, size);
            let argb = img.px.as_chunks::<4>().0.iter().flat_map(|p| [p[3], p[0], p[1], p[2]]);
            (size as i32, size as i32, argb.collect())
        })
        .collect()
}

struct Item {
    icon: Vec<(i32, i32, Vec<u8>)>,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "vermar"
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        "Vermar"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        self.icon.clone()
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked("/MenuBar")
    }
    fn activate(&self, _x: i32, _y: i32) {
        emit(TrayEvent::Open);
    }
    fn secondary_activate(&self, _x: i32, _y: i32) {
        emit(TrayEvent::Open);
    }
}

type Properties = HashMap<String, Value<'static>>;
type Node = (i32, Properties, Vec<Value<'static>>);

/// Lo que hay en el menú: el texto y lo que hace (`None`: una línea).
fn entries() -> [Option<(&'static str, TrayEvent)>; 5] {
    [
        Some((t("Abrir Vermar", "Open Vermar"), TrayEvent::Open)),
        None,
        Some((t("Ajustes…", "Settings…"), TrayEvent::Settings)),
        None,
        Some((t("Salir", "Quit"), TrayEvent::Quit)),
    ]
}

/// Cada opción se llama por su lugar en [`entries`], desde 1 (0 es el menú).
fn properties(id: i32) -> Properties {
    let pair = |key: &str, value: Value<'static>| (key.to_string(), value);
    let entry = usize::try_from(id - 1).ok().and_then(|i| entries().get(i).copied());
    match entry {
        None => Properties::from([pair("children-display", "submenu".into())]),
        Some(None) => Properties::from([pair("type", "separator".into())]),
        Some(Some((label, _))) => Properties::from([pair("label", label.into())]),
    }
}

/// El menú, como lo leen los escritorios ("dbusmenu").
struct Menu;

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(&self, parent: i32, _depth: i32, _names: Vec<String>) -> (u32, Node) {
        let children = if parent == 0 {
            (1..=entries().len() as i32)
                .map(|id| Value::new((id, properties(id), Vec::<Value>::new())))
                .collect()
        } else {
            Vec::new()
        };
        (1, (parent, properties(parent), children))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        ids.into_iter().map(|id| (id, properties(id))).collect()
    }

    fn get_property(&self, id: i32, name: &str) -> Value<'static> {
        properties(id).remove(name).unwrap_or_else(|| "".into())
    }

    fn event(&self, id: i32, kind: &str, _data: Value<'_>, _time: u32) {
        let entry = usize::try_from(id - 1).ok().and_then(|i| entries().get(i).copied());
        if kind == "clicked"
            && let Some(Some((_, action))) = entry
        {
            emit(action);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, Value<'_>, u32)>) -> Vec<i32> {
        for (id, kind, data, time) in events {
            self.event(id, &kind, data, time);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_menu_tiene_lo_que_debe() {
        let (_, (_, root, children)) = Menu.get_layout(0, -1, Vec::new());
        assert_eq!(children.len(), 5);
        assert!(root.contains_key("children-display"));
        assert!(properties(1).contains_key("label") && properties(2).contains_key("type"));
        let icons = pixmaps();
        assert_eq!(icons.len(), 5);
        assert!(icons.iter().all(|(w, h, px)| px.len() as i32 == w * h * 4));
    }
}
