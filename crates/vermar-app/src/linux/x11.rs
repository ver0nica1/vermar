//! Lo que Vermar le pregunta y le pide al escritorio de Linux por X11 (en
//! Wayland, por XWayland): las pantallas, el mouse y qué ventana tiene el
//! foco. De las ventanas que no son de X11 no se sabe nada.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ClipOrdering,
    ConfigureWindowAux, ConnectionExt as _, EventMask, PropMode, Rectangle, Window,
};
use x11rb::wrapper::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_WORKAREA,
        _NET_WM_PID,
        _NET_FRAME_EXTENTS,
        _NET_CLOSE_WINDOW,
        _NET_WM_WINDOW_OPACITY,
        _NET_WM_STATE,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_SKIP_PAGER,
    }
}

/// Quién pide el cambio: así el escritorio no lo toma como un robo del foco.
const FROM_A_TASKBAR: u32 = 2;

/// Un rectángulo en píxeles: `(x, y, ancho, alto)`.
pub type Rect = (i32, i32, i32, i32);

pub struct X11 {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
}

thread_local! {
    static SHARED: OnceCell<Option<X11>> = const { OnceCell::new() };
}

/// Usa la conexión de este hilo. `None` si no hay X11.
pub fn with<T>(f: impl FnOnce(&X11) -> Option<T>) -> Option<T> {
    SHARED.with(|s| s.get_or_init(X11::connect).as_ref().and_then(f))
}

impl X11 {
    fn connect() -> Option<Self> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn).ok()?.reply().ok()?;
        Some(Self { conn, root, atoms })
    }

    fn numbers(&self, window: Window, atom: u32) -> Option<Vec<u32>> {
        let reply = self
            .conn
            .get_property(false, window, atom, AtomEnum::ANY, 0, 64)
            .ok()?
            .reply()
            .ok()?;
        Some(reply.value32()?.collect())
    }

    /// La ventana con el foco (`None` si no hay o si no es de X11).
    pub fn active(&self) -> Option<Window> {
        self.numbers(self.root, self.atoms._NET_ACTIVE_WINDOW)?
            .first()
            .copied()
            .filter(|w| *w != 0)
    }

    /// Le pide algo sobre una ventana al escritorio.
    fn request(&self, window: Window, kind: u32, data: [u32; 5]) -> Option<()> {
        self.conn.get_window_attributes(window).ok()?.reply().ok()?;
        let message = ClientMessageEvent::new(32, window, kind, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, message).ok()?;
        self.conn.flush().ok()
    }

    /// Le da el foco a una ventana. Se pide como lo haría la barra de tareas:
    /// si no, GNOME a veces solo avisa que "la ventana está lista".
    pub fn activate(&self, window: Window) -> Option<()> {
        let data = [FROM_A_TASKBAR, x11rb::CURRENT_TIME, 0, 0, 0];
        self.request(window, self.atoms._NET_ACTIVE_WINDOW, data)
    }

    pub fn close(&self, window: Window) -> Option<()> {
        let data = [x11rb::CURRENT_TIME, FROM_A_TASKBAR, 0, 0, 0];
        self.request(window, self.atoms._NET_CLOSE_WINDOW, data)
    }

    /// Que no salga en la lista de ventanas abiertas ni en Alt+Tab.
    pub fn skip_taskbar(&self, window: Window) -> Option<()> {
        const ADD: u32 = 1;
        let a = &self.atoms;
        let data = [ADD, a._NET_WM_STATE_SKIP_TASKBAR, a._NET_WM_STATE_SKIP_PAGER, 1, 0];
        self.request(window, a._NET_WM_STATE, data)
    }

    /// Qué tan opaca se ve la ventana entera (255: del todo).
    pub fn set_opacity(&self, window: Window, alpha: u8) -> Option<()> {
        let atom = self.atoms._NET_WM_WINDOW_OPACITY;
        if alpha == 255 {
            self.conn.delete_property(window, atom).ok()?;
        } else {
            let value = [u32::from(alpha) * 0x0101_0101];
            self.conn
                .change_property32(PropMode::REPLACE, window, atom, AtomEnum::CARDINAL, &value)
                .ok()?;
        }
        self.conn.flush().ok()
    }

    /// Recorta las esquinas de la ventana. La sombra la pone el escritorio.
    fn cut_corners(&self, window: Window, width: u16, height: u16, radius: u16) -> Option<()> {
        let shape = corner_rows(width, height, radius);
        self.conn
            .shape_rectangles(SO::SET, SK::BOUNDING, ClipOrdering::UNSORTED, window, 0, 0, &shape)
            .ok()?;
        self.conn.flush().ok()
    }

    pub fn pid(&self, window: Window) -> Option<u32> {
        self.numbers(window, self.atoms._NET_WM_PID)?.first().copied()
    }

    pub fn cursor(&self) -> Option<(i32, i32)> {
        let p = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some((p.root_x.into(), p.root_y.into()))
    }

    /// Lo de adentro de la ventana, sin el marco del escritorio.
    pub fn inner(&self, window: Window) -> Option<Rect> {
        let size = self.conn.get_geometry(window).ok()?.reply().ok()?;
        let at = self.conn.translate_coordinates(window, self.root, 0, 0).ok()?.reply().ok()?;
        Some((at.dst_x.into(), at.dst_y.into(), size.width.into(), size.height.into()))
    }

    /// Con el marco.
    pub fn outer(&self, window: Window) -> Option<Rect> {
        let (x, y, w, h) = self.inner(window)?;
        let frame = self.numbers(window, self.atoms._NET_FRAME_EXTENTS).unwrap_or_default();
        let [left, right, top, bottom] = frame[..] else {
            return Some((x, y, w, h));
        };
        let [left, right, top, bottom] = [left, right, top, bottom].map(|n| n as i32);
        Some((x - left, y - top, w + left + right, h + top + bottom))
    }

    pub fn move_resize(&self, window: Window, (x, y, w, h): Rect) -> Option<()> {
        let to = ConfigureWindowAux::new().x(x).y(y).width(w.max(1) as u32).height(h.max(1) as u32);
        self.conn.configure_window(window, &to).ok()?;
        self.conn.flush().ok()
    }

    /// Las pantallas, sin el espacio de la barra del escritorio.
    pub fn work_areas(&self) -> Option<Vec<Rect>> {
        let monitors = self.conn.randr_get_monitors(self.root, true).ok()?.reply().ok()?.monitors;
        // El área libre abarca todas las pantallas juntas.
        let free = self
            .numbers(self.root, self.atoms._NET_WORKAREA)
            .and_then(|n| Some((*n.first()?, *n.get(1)?, *n.get(2)?, *n.get(3)?)))
            .map(|(x, y, w, h)| (x as i32, y as i32, w as i32, h as i32));
        let areas: Vec<Rect> = monitors
            .iter()
            .map(|m| (m.x.into(), m.y.into(), m.width.into(), m.height.into()))
            .map(|m| free.and_then(|f| intersect(m, f)).unwrap_or(m))
            .collect();
        (!areas.is_empty()).then_some(areas)
    }

    /// El tamaño de la interfaz que pide el escritorio (1.0 = normal): el
    /// mismo dato que usa Slint.
    pub fn scale(&self) -> Option<f32> {
        let db = x11rb::resource_manager::new_from_default(&self.conn).ok()?;
        let dpi: f32 = db.get_string("Xft.dpi", "")?.trim().parse().ok()?;
        Some(dpi / 96.0).filter(|s| (0.5..=8.0).contains(s))
    }
}

/// Presiona `key` con `modifier` (como los llama X11: "keysym"), como si lo
/// hiciera la persona. Solo llega a otras ventanas en una sesión de X11.
pub fn press_with(modifier: u32, key: u32) -> Option<()> {
    use x11rb::protocol::xproto::{KEY_PRESS_EVENT, KEY_RELEASE_EVENT};
    use x11rb::protocol::xtest::ConnectionExt as _;
    with(|d| {
        let setup = d.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let map = d.conn.get_keyboard_mapping(min, max - min + 1).ok()?.reply().ok()?;
        let per_key = usize::from(map.keysyms_per_keycode).max(1);
        let code = |sym: u32| {
            let i = map.keysyms.chunks(per_key).position(|k| k.first() == Some(&sym))?;
            Some(min + i as u8)
        };
        let (modifier, key) = (code(modifier)?, code(key)?);
        for (kind, code) in [
            (KEY_PRESS_EVENT, modifier),
            (KEY_PRESS_EVENT, key),
            (KEY_RELEASE_EVENT, key),
            (KEY_RELEASE_EVENT, modifier),
        ] {
            d.conn.xtest_fake_input(kind, code, 0, d.root, 0, 0, 0).ok()?;
        }
        d.conn.flush().ok()
    })
}

/// La conexión del hilo que escucha, y el radio de las ventanas redondeadas.
static WATCH: OnceLock<Option<Arc<X11>>> = OnceLock::new();
static ROUNDED: Mutex<Option<HashMap<Window, u16>>> = Mutex::new(None);

fn watch() -> Option<&'static Arc<X11>> {
    WATCH.get_or_init(|| X11::connect().map(Arc::new)).as_ref()
}

/// Le redondea las esquinas a una ventana, también cuando cambie de tamaño.
pub fn round(window: Window, radius: u16) {
    let Some(x) = watch() else {
        return;
    };
    let old = ROUNDED.lock().unwrap().get_or_insert_default().insert(window, radius);
    if old.is_none() {
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        let _ = x.conn.change_window_attributes(window, &events);
    }
    if let Some((_, _, w, h)) = x.inner(window) {
        x.cut_corners(window, w as u16, h as u16, radius);
    }
}

/// Las filas que quedan de un rectángulo con las esquinas redondas.
fn corner_rows(width: u16, height: u16, radius: u16) -> Vec<Rectangle> {
    let r = radius.min(width / 2).min(height / 2);
    let mut rows = vec![Rectangle { x: 0, y: r as i16, width, height: height - 2 * r }];
    for y in 0..r {
        let up = f32::from(r) - f32::from(y) - 0.5;
        let inset = (f32::from(r) - (f32::from(r).powi(2) - up * up).sqrt()).round() as u16;
        let row = Rectangle { x: inset as i16, y: y as i16, width: width - 2 * inset, height: 1 };
        rows.extend([row, Rectangle { y: (height - 1 - y) as i16, ..row }]);
    }
    rows
}

/// Avisa (en otro hilo) cada vez que cambia la ventana con el foco. 0: una
/// que no es de X11, o ninguna.
pub fn watch_active(sink: impl Fn(Window) + Send + 'static) {
    let _ = std::thread::Builder::new().name("foco".into()).spawn(move || -> Option<()> {
        let x = watch()?;
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        x.conn.change_window_attributes(x.root, &events).ok()?;
        x.conn.flush().ok()?;
        let mut last = x.active().unwrap_or(0);
        loop {
            let mut changed = false;
            let mut next = Some(x.conn.wait_for_event().ok()?);
            while let Some(event) = next {
                match event {
                    Event::PropertyNotify(e) => changed |= e.atom == x.atoms._NET_ACTIVE_WINDOW,
                    Event::ConfigureNotify(e) => {
                        let radius = ROUNDED.lock().unwrap().get_or_insert_default().get(&e.window).copied();
                        if let Some(radius) = radius {
                            x.cut_corners(e.window, e.width, e.height, radius);
                        }
                    }
                    Event::DestroyNotify(e) => {
                        ROUNDED.lock().unwrap().get_or_insert_default().remove(&e.window);
                    }
                    _ => {}
                }
                next = x.conn.poll_for_event().ok()?;
                if next.is_none() && changed {
                    // Al pasar de una ventana a otra hay un instante sin ninguna.
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    next = x.conn.poll_for_event().ok()?;
                }
            }
            let now = if changed { x.active().unwrap_or(0) } else { last };
            if now != last {
                last = now;
                sink(now);
            }
        }
    });
}

pub fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.0.max(b.0), a.1.max(b.1));
    let (right, bottom) = ((a.0 + a.2).min(b.0 + b.2), (a.1 + a.3).min(b.1 + b.3));
    (right > x && bottom > y).then_some((x, y, right - x, bottom - y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_esquinas_redondas_cubren_toda_la_ventana() {
        let rows = corner_rows(100, 60, 12);
        assert_eq!(rows.iter().map(|r| u32::from(r.height)).sum::<u32>(), 60);
        assert!(rows.iter().all(|r| r.x as u16 * 2 + r.width == 100));
        let top = rows.iter().find(|r| r.y == 0).unwrap();
        assert!((6..=11).contains(&top.x), "{}", top.x);
        // Una ventana más chica que las esquinas no se sale de sus bordes.
        assert_eq!(corner_rows(10, 4, 12).iter().map(|r| u32::from(r.height)).sum::<u32>(), 4);
    }
}
