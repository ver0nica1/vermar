//! Lo que Vermar le pregunta y le pide al escritorio de Linux por X11 (en
//! Wayland, por XWayland): las pantallas, el mouse y qué ventana tiene el
//! foco. De las ventanas que no son de X11 no se sabe nada.

use std::cell::OnceCell;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux,
    ConnectionExt as _, EventMask, Window,
};
use x11rb::rust_connection::RustConnection;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_WORKAREA,
        _NET_WM_PID,
        _NET_FRAME_EXTENTS,
    }
}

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

    /// Le da el foco a una ventana. Se pide como lo haría la barra de tareas:
    /// si no, GNOME a veces solo avisa que "la ventana está lista".
    pub fn activate(&self, window: Window) -> Option<()> {
        const FROM_A_TASKBAR: u32 = 2;
        self.conn.get_window_attributes(window).ok()?.reply().ok()?;
        let message = ClientMessageEvent::new(
            32,
            window,
            self.atoms._NET_ACTIVE_WINDOW,
            [FROM_A_TASKBAR, x11rb::CURRENT_TIME, 0, 0, 0],
        );
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, message).ok()?;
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

/// Avisa (en otro hilo) cada vez que cambia la ventana con el foco. 0: una
/// que no es de X11, o ninguna.
pub fn watch_active(sink: impl Fn(Window) + Send + 'static) {
    let _ = std::thread::Builder::new().name("foco".into()).spawn(move || {
        let x = X11::connect()?;
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        x.conn.change_window_attributes(x.root, &events).ok()?;
        x.conn.flush().ok()?;
        let mut last = x.active().unwrap_or(0);
        loop {
            let event = x.conn.wait_for_event().ok()?;
            if !matches!(event, Event::PropertyNotify(e) if e.atom == x.atoms._NET_ACTIVE_WINDOW) {
                continue;
            }
            // Al pasar de una ventana a otra hay un instante sin ninguna.
            std::thread::sleep(std::time::Duration::from_millis(40));
            while let Ok(Some(_)) = x.conn.poll_for_event() {}
            let now = x.active().unwrap_or(0);
            if now != last {
                last = now;
                sink(now);
            }
        }
        #[allow(unreachable_code)]
        Some(())
    });
}

pub fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.0.max(b.0), a.1.max(b.1));
    let (right, bottom) = ((a.0 + a.2).min(b.0 + b.2), (a.1 + a.3).min(b.1 + b.3));
    (right > x && bottom > y).then_some((x, y, right - x, bottom - y))
}
