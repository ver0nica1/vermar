//! Lo mismo que `win.rs`, para Linux, con lo que se sabe por X11 (ver
//! `x11.rs`). Lo que pide una ventana y aquí no hace nada es de la apariencia
//! que Windows le da a las suyas.

#![allow(unused_variables)]

use std::ffi::c_void;
use std::path::Path;
use std::time::Duration;

pub use vermar_core::os::local_time;

#[path = "single.rs"]
pub mod single;
#[path = "x11.rs"]
pub mod x11;

/// El identificador de una ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HWND(pub *mut c_void);

impl HWND {
    fn from_id(id: u32) -> Self {
        Self(std::ptr::without_provenance_mut(id as usize))
    }

    fn id(self) -> u32 {
        self.0.addr() as u32
    }
}

pub fn acquire_single_instance(wait: Duration) -> bool {
    single::acquire(wait)
}

pub fn hwnd_of(window: &slint::Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => Some(HWND::from_id(h.window as u32)),
        RawWindowHandle::Xcb(h) => Some(HWND::from_id(h.window.get())),
        _ => None,
    }
}

pub fn style_as_popup(hwnd: HWND) {}
pub fn style_as_menu(hwnd: HWND) {}
pub fn style_rounded(hwnd: HWND) {}
pub fn set_cloaked(hwnd: HWND, on: bool) {}
pub fn show_on_top(hwnd: HWND) {}
pub fn hide_window(hwnd: HWND) {}
pub fn set_window_icon(hwnd: HWND) {}
pub fn center_visible(hwnd: HWND) {}
pub fn silence_beeps(hwnd: HWND) {}
pub fn drop_taskbar_button(hwnd: HWND) {}
pub fn set_click_through(hwnd: HWND, on: bool) {}

pub fn set_rect(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    x11::with(|d| d.move_resize(hwnd.id(), (x, y, w, h)));
}

pub fn set_layered(hwnd: HWND, on: bool) {}
pub fn set_alpha(hwnd: HWND, alpha: u8) {}
pub fn set_dark_title_bar(hwnd: HWND, dark: bool) {}
pub fn set_title_bar_colors(hwnd: HWND, caption: [f32; 4], text: [f32; 4]) {}
pub fn set_acrylic(hwnd: HWND, dark: bool) {}
pub fn start_window_drag(hwnd: HWND, edge: Option<u8>) {}
pub fn remove_title_bar(hwnd: HWND) {}
pub fn request_close(hwnd: HWND) {}
pub fn note_foreground(raw: isize) {}

pub fn leave_taskbar() -> bool {
    false
}

pub fn is_layered(hwnd: HWND) -> bool {
    true
}

/// Le da el foco. El escritorio lo hace un instante después.
pub fn focus(hwnd: HWND) -> bool {
    restore_focus(hwnd)
}

pub fn restore_focus(hwnd: HWND) -> bool {
    x11::with(|d| d.activate(hwnd.id())).is_some()
}

pub fn foreground_window() -> Option<HWND> {
    x11::with(|d| d.active()).map(HWND::from_id)
}

pub fn program_of(hwnd: HWND) -> Option<String> {
    let pid = x11::with(|d| d.pid(hwnd.id()))?;
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(exe.to_string_lossy().into_owned())
}

pub fn outer_rect(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    x11::with(|d| d.outer(hwnd.id()))
}

pub fn client_size(hwnd: HWND) -> Option<(i32, i32)> {
    x11::with(|d| d.inner(hwnd.id())).map(|(_, _, w, h)| (w, h))
}

/// La pantalla que contiene el punto, o la más cercana.
fn area_at(x: i32, y: i32) -> x11::Rect {
    let away = |&(ax, ay, w, h): &x11::Rect| {
        let (dx, dy) = ((ax - x).max(x - ax - w + 1).max(0), (ay - y).max(y - ay - h + 1).max(0));
        i64::from(dx).pow(2) + i64::from(dy).pow(2)
    };
    x11::with(|d| d.work_areas())
        .and_then(|areas| areas.into_iter().min_by_key(away))
        .unwrap_or((0, 0, 1920, 1080))
}

fn area_of(hwnd: HWND) -> x11::Rect {
    let (x, y, w, h) = outer_rect(hwnd).unwrap_or_default();
    area_at(x + w / 2, y + h / 2)
}

/// El espacio libre de esa pantalla: `(izquierda, arriba, derecha, abajo)`.
pub fn work_area_at(x: i32, y: i32) -> (i32, i32, i32, i32) {
    let (x, y, w, h) = area_at(x, y);
    (x, y, x + w, y + h)
}

pub fn work_area_height(hwnd: HWND) -> f32 {
    area_of(hwnd).3 as f32 / monitor_scale(hwnd)
}

pub fn rect_on_screen(x: i32, y: i32, w: i32) -> bool {
    // Basta con que la franja de la barra de título esté en alguna pantalla.
    let title = (x + 40, y + 8, w.max(120) - 80, 32);
    x11::with(|d| d.work_areas())
        .is_some_and(|areas| areas.into_iter().any(|a| x11::intersect(a, title).is_some()))
}

fn placement((x, y, w, h): x11::Rect, width: f32, height: f32) -> (i32, i32, f32) {
    let scale = monitor_scale_at(x, y);
    let (width, height) = ((width * scale).round() as i32, (height * scale).round() as i32);
    (x + (w - width) / 2, y + (h - height) / 2, scale)
}

/// Al centro de la pantalla donde está el mouse, como en Windows.
pub fn placement_near_cursor(width: f32, height: f32) -> (i32, i32, f32) {
    let (x, y) = x11::with(|d| d.cursor()).unwrap_or_default();
    placement(area_at(x, y), width, height)
}

pub fn placement_on_window_monitor(hwnd: HWND, width: f32, height: f32) -> (i32, i32, f32) {
    placement(area_of(hwnd), width, height)
}

/// En X11 la escala es una sola para todas las pantallas.
pub fn monitor_scale(hwnd: HWND) -> f32 {
    x11::with(|d| d.scale()).unwrap_or(1.0)
}

pub fn monitor_scale_at(x: i32, y: i32) -> f32 {
    x11::with(|d| d.scale()).unwrap_or(1.0)
}

/// Mientras vive, las ventanas que se muestran no toman el foco.
pub struct NoActivate;

impl NoActivate {
    pub fn new() -> Option<Self> {
        None
    }
}

/// Lo que se hace con el menú de la bandeja abierto.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub enum MenuInput {
    Outside,
    Escape,
    Key(&'static str),
}

pub struct MenuWatch;

impl MenuWatch {
    pub fn new(hwnd: HWND, on_input: fn(MenuInput)) -> Self {
        Self
    }
}

pub fn send_ctrl_c() {}
pub fn send_ctrl_v() {}

pub fn system_light_theme() -> bool {
    true
}

pub fn pick_folder(owner: Option<HWND>) -> Option<String> {
    None
}

pub fn pick_file(owner: Option<HWND>) -> Option<String> {
    None
}

pub fn pick_image(owner: Option<HWND>) -> Option<String> {
    None
}

pub fn pick_paths(owner: Option<HWND>, many: bool, folders: bool) -> Vec<String> {
    Vec::new()
}

/// Muestra el archivo en su carpeta.
pub fn reveal(path: &str) {
    let _ = vermar_core::os::reveal(path);
}

pub fn trash(paths: &[String]) -> bool {
    false
}

pub fn idle_time() -> Duration {
    Duration::ZERO
}

pub fn free_space(dir: &Path) -> Option<u64> {
    None
}

/// Memoria propia de Vermar en bytes (la que no comparte con otros programas).
pub fn private_memory() -> Option<usize> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("RssAnon:"))?;
    let kb: usize = line.trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kb * 1024)
}

/// El idioma del sistema: español, o inglés para cualquier otro.
pub fn system_language() -> vermar_core::Lang {
    if locale("LC_MESSAGES").is_some_and(|l| l.starts_with("es")) {
        vermar_core::Lang::Es
    } else {
        vermar_core::Lang::En
    }
}

/// La región elegida para `category` ("es_CO.UTF-8").
fn locale(category: &str) -> Option<String> {
    ["LC_ALL", category, "LANG"]
        .iter()
        .find_map(|var| std::env::var(var).ok().filter(|v| !v.is_empty()))
}

/// La moneda del país. Por ahora no se sabe: se usa la de respaldo.
pub fn region_currency() -> Option<String> {
    None
}
