//! Lo mismo que `win.rs`, para Linux. Todavía no se manejan las ventanas una
//! por una: [`hwnd_of`] no da ninguna, así que la app las muestra y las
//! esconde con Slint, y lo que pide una ventana aquí no hace nada.

#![allow(unused_variables)]

use std::ffi::c_void;
use std::path::Path;
use std::time::Duration;

pub use vermar_core::os::local_time;

/// El identificador de una ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HWND(pub *mut c_void);

/// ¿Es la única copia abierta? Por ahora no se comprueba.
pub fn acquire_single_instance(wait: Duration) -> bool {
    true
}

pub fn hwnd_of(window: &slint::Window) -> Option<HWND> {
    None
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
pub fn set_rect(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {}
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

pub fn focus(hwnd: HWND) -> bool {
    false
}

pub fn restore_focus(hwnd: HWND) -> bool {
    false
}

pub fn foreground_window() -> Option<HWND> {
    None
}

pub fn program_of(hwnd: HWND) -> Option<String> {
    None
}

pub fn outer_rect(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    None
}

pub fn client_size(hwnd: HWND) -> Option<(i32, i32)> {
    None
}

/// La pantalla, mientras no se pregunte cuál es: `(x, y, ancho, alto)`.
const SCREEN: (i32, i32, i32, i32) = (0, 0, 1920, 1080);

pub fn work_area_at(x: i32, y: i32) -> (i32, i32, i32, i32) {
    SCREEN
}

pub fn work_area_height(hwnd: HWND) -> f32 {
    SCREEN.3 as f32
}

pub fn rect_on_screen(x: i32, y: i32, w: i32) -> bool {
    x + w > SCREEN.0 && x < SCREEN.0 + SCREEN.2 && y >= SCREEN.1 && y < SCREEN.1 + SCREEN.3
}

pub fn placement_near_cursor(width: f32, height: f32) -> (i32, i32, f32) {
    let (x, y, w, h) = SCREEN;
    (
        x + (w - width.round() as i32) / 2,
        y + (h - height.round() as i32) / 2,
        1.0,
    )
}

pub fn placement_on_window_monitor(hwnd: HWND, width: f32, height: f32) -> (i32, i32, f32) {
    placement_near_cursor(width, height)
}

pub fn monitor_scale(hwnd: HWND) -> f32 {
    1.0
}

pub fn monitor_scale_at(x: i32, y: i32) -> f32 {
    1.0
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
