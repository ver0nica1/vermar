//! Lo que se le pide a Windows sobre una ventana ajena: dónde está, en qué
//! pantalla, y moverla, minimizarla o dejarla siempre encima.

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible,
    IsZoomed, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, ShowWindow, WS_EX_TOPMOST,
    WS_THICKFRAME,
};
use windows::core::BOOL;

use crate::layout::Rect;

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// Una ventana de otra app, guardada como número para poder pasarla entre
/// hilos (un `HWND` es un puntero).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Window(pub isize);

impl Window {
    fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    /// La ventana que está al frente, si no es de Vermar.
    pub fn foreground() -> Option<Window> {
        // SAFETY: consultas de solo lectura.
        unsafe {
            let h = GetForegroundWindow();
            if h.is_invalid() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            (pid != GetCurrentProcessId()).then_some(Window(h.0 as isize))
        }
    }

    /// ¿Es una ventana que se puede acomodar? (no el escritorio ni la barra
    /// de tareas, que también pueden quedar "al frente").
    pub fn is_movable(self) -> bool {
        // SAFETY: consultas de solo lectura.
        unsafe {
            let h = self.hwnd();
            if !IsWindow(Some(h)).as_bool() || !IsWindowVisible(h).as_bool() {
                return false;
            }
            let mut class = [0u16; 64];
            let len = GetClassNameW(h, &mut class) as usize;
            let class = String::from_utf16_lossy(&class[..len]);
            !matches!(
                class.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
        }
    }

    /// ¿Windows nos deja moverla? Las ventanas de apps abiertas como
    /// administrador no se dejan tocar por un programa normal: una orden que
    /// no cambia nada lo dice sin mover la ventana.
    pub fn allows_changes(self) -> bool {
        // SAFETY: una orden que no mueve, no cambia el tamaño ni el orden.
        unsafe {
            SetWindowPos(
                self.hwnd(),
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
            .is_ok()
        }
    }

    pub fn is_maximized(self) -> bool {
        // SAFETY: consulta de solo lectura.
        unsafe { IsZoomed(self.hwnd()).as_bool() }
    }

    pub fn is_minimized(self) -> bool {
        // SAFETY: consulta de solo lectura.
        unsafe { IsIconic(self.hwnd()).as_bool() }
    }

    /// ¿Se le puede cambiar el tamaño? (algunas ventanas, como la
    /// calculadora clásica, solo se pueden mover).
    pub fn resizable(self) -> bool {
        // SAFETY: consulta de solo lectura.
        unsafe { GetWindowLongPtrW(self.hwnd(), GWL_STYLE) & WS_THICKFRAME.0 as isize != 0 }
    }

    /// Lo que se ve de la ventana, sin los bordes invisibles.
    pub fn visible_rect(self) -> Rect {
        // SAFETY: consultas de solo lectura con búferes de su tamaño.
        unsafe {
            let mut frame = RECT::default();
            let dwm = DwmGetWindowAttribute(
                self.hwnd(),
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut frame as *mut RECT as *mut _,
                std::mem::size_of::<RECT>() as u32,
            );
            if dwm.is_ok() {
                return rect(frame);
            }
            let mut r = RECT::default();
            let _ = GetWindowRect(self.hwnd(), &mut r);
            rect(r)
        }
    }

    /// Sale de maximizada o minimizada sin robar el foco (para poder
    /// ponerle una posición).
    pub fn unmaximize(self) {
        if self.is_maximized() || self.is_minimized() {
            // SAFETY: cambia el estado de la ventana.
            unsafe {
                let _ = ShowWindow(self.hwnd(), SW_SHOWNOACTIVATE);
            }
        }
    }

    /// Pone lo *visible* de la ventana en `target`: suma los bordes
    /// invisibles, que cambian según la app y la escala de la pantalla.
    pub fn set_visible_rect(self, target: Rect) {
        self.unmaximize();
        let target = if self.resizable() {
            target
        } else {
            // Solo se mueve: se centra en la zona con su tamaño.
            let now = self.visible_rect();
            let left = target.left + (target.width() - now.width()) / 2;
            let top = target.top + (target.height() - now.height()) / 2;
            Rect::new(left, top, left + now.width(), top + now.height())
        };
        // Dos pasadas: si la ventana cambia de pantalla y esa tiene otra
        // escala, Windows la reescala al llegar y cambian sus bordes.
        for _ in 0..2 {
            // SAFETY: lectura de su posición y orden de moverla.
            unsafe {
                let mut outer = RECT::default();
                let _ = GetWindowRect(self.hwnd(), &mut outer);
                let visible = self.visible_rect();
                let (l, t) = (visible.left - outer.left, visible.top - outer.top);
                let (r, b) = (outer.right - visible.right, outer.bottom - visible.bottom);
                let _ = SetWindowPos(
                    self.hwnd(),
                    None,
                    target.left - l,
                    target.top - t,
                    target.width() + l + r,
                    target.height() + t + b,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
            if self.visible_rect().near(&target, 1) {
                break;
            }
        }
    }

    pub fn maximize(self) {
        // SAFETY: cambia el estado de la ventana.
        unsafe {
            let _ = ShowWindow(self.hwnd(), SW_MAXIMIZE);
        }
    }

    pub fn minimize(self) {
        // SAFETY: cambia el estado de la ventana.
        unsafe {
            let _ = ShowWindow(self.hwnd(), SW_MINIMIZE);
        }
    }

    pub fn restore(self) {
        // SAFETY: cambia el estado de la ventana.
        unsafe {
            let _ = ShowWindow(self.hwnd(), SW_RESTORE);
        }
    }

    pub fn is_topmost(self) -> bool {
        // SAFETY: consulta de solo lectura.
        unsafe { GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 }
    }

    /// Siempre encima de las demás, o ya no.
    pub fn set_topmost(self, on: bool) {
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        // SAFETY: solo cambia el orden de la ventana.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd(),
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// La pantalla donde está (la que tiene la mayor parte de la ventana).
    pub fn screen(self) -> Screen {
        // SAFETY: consulta de solo lectura.
        let monitor = unsafe { MonitorFromWindow(self.hwnd(), MONITOR_DEFAULTTONEAREST) };
        Screen::of(monitor)
    }
}

/// Una pantalla: su área de trabajo (sin la barra de tareas) y su escala.
#[derive(Debug, Clone, Copy)]
pub struct Screen {
    pub work: Rect,
    /// 1.0 = 100 %, 1.5 = 150 %…
    pub scale: f32,
    handle: isize,
}

impl Screen {
    fn of(monitor: HMONITOR) -> Screen {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dx, mut dy) = (96u32, 96u32);
        // SAFETY: consultas de solo lectura con estructuras de su tamaño.
        unsafe {
            let _ = GetMonitorInfoW(monitor, &mut info);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        }
        Screen {
            work: rect(info.rcWork),
            scale: dx.max(96) as f32 / 96.0,
            handle: monitor.0 as isize,
        }
    }

    /// Todas las pantallas, de izquierda a derecha (y de arriba abajo).
    pub fn all() -> Vec<Screen> {
        unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
            // SAFETY: `data` es el Vec de abajo, vivo durante la búsqueda.
            unsafe {
                let list = &mut *(data.0 as *mut Vec<Screen>);
                list.push(Screen::of(m));
            }
            true.into()
        }
        let mut list: Vec<Screen> = Vec::new();
        // SAFETY: el callback solo usa `list` mientras dura la búsqueda.
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(each),
                LPARAM(&mut list as *mut Vec<Screen> as isize),
            );
        }
        list.sort_by_key(|s| (s.work.left, s.work.top));
        list
    }

    pub fn same(&self, other: &Screen) -> bool {
        self.handle == other.handle
    }
}
