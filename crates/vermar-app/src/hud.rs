//! Aviso flotante abajo en la pantalla, como el HUD de Raycast: un texto
//! corto ("✓ Copiado al portapapeles") o una traducción, sin quitarle el foco
//! a nadie, que se va solo (o con un clic). Uno a la vez: el nuevo cierra al
//! anterior.
//!
//! Es GDI de Windows en un hilo propio, con su bucle de mensajes: no toca la
//! interfaz del launcher.

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DT_WORDBREAK,
    DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetMonitorInfoW, HFONT,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT, ReleaseDC, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetCursorPos, GetMessageW, HWND_TOPMOST, KillTimer, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer, SetWindowPos,
    WM_CLOSE, WM_DESTROY, WM_LBUTTONDOWN, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

/// El aviso que se está viendo (para cerrarlo si llega otro).
static CURRENT: AtomicIsize = AtomicIsize::new(0);
const TIMER_ID: usize = 1;
/// Fondo y texto (oscuro, como el de Raycast, en los dos temas).
const BACKGROUND: u32 = 0x1F1E1E;
const TEXT: u32 = 0xF5F5F7;

/// El texto, la letra y el margen (a los lados y arriba) del aviso.
type Hud = (Vec<u16>, HFONT, (i32, i32));

thread_local! {
    /// El aviso de este hilo.
    static STATE: RefCell<Option<Hud>> = const { RefCell::new(None) };
}

/// Muestra `text` durante `duration`.
pub fn show(text: impl Into<String>, duration: Duration) {
    let text: String = text.into();
    let _ = std::thread::Builder::new()
        .name("hud".into())
        .spawn(move || {
            // SAFETY: la ventana y la letra se crean y se destruyen en este hilo.
            unsafe { run(&text, duration) }
        });
}

/// Cuánto se deja un texto para leerlo: 150 ms por letra, entre 2 y 15 s
/// (como "Traducción instantánea" de Raycast).
pub fn reading_time(text: &str) -> Duration {
    Duration::from_millis((text.chars().count() as u64 * 150).clamp(2000, 15000))
}

fn rgb(color: u32) -> COLORREF {
    // COLORREF va al revés: 0x00BBGGRR.
    COLORREF(((color & 0xFF) << 16) | (color & 0xFF00) | ((color >> 16) & 0xFF))
}

unsafe fn run(text: &str, duration: Duration) {
    // SAFETY: llamadas normales de Win32 sobre nuestra ventana.
    unsafe {
        let old = CURRENT.swap(0, Ordering::SeqCst);
        if old != 0 {
            let _ = PostMessageW(Some(HWND(old as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        let class = w!("VermarHud");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("Vermar"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            return;
        };
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let px = |v: f32| (v * scale).round() as i32;
        let font = CreateFontW(
            -px(15.0),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            0,
            w!("Segoe UI"),
        );
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        // Medir el texto: hasta 560 px de ancho, en varias líneas si hace falta.
        let (pad_x, pad_y) = (px(22.0), px(13.0));
        let mut measure = RECT {
            right: px(560.0),
            ..Default::default()
        };
        let dc = GetDC(Some(hwnd));
        let old_font = SelectObject(dc, font.into());
        DrawTextW(
            dc,
            &mut wide,
            &mut measure,
            DT_CALCRECT | DT_WORDBREAK | DT_CENTER | DT_NOPREFIX,
        );
        SelectObject(dc, old_font);
        ReleaseDC(Some(hwnd), dc);
        let w = (measure.right + 2 * pad_x).max(px(180.0));
        let h = (measure.bottom + 2 * pad_y).max(px(44.0));
        STATE.with(|s| *s.borrow_mut() = Some((wide, font, (pad_x, pad_y))));

        // Abajo al centro de la pantalla donde está el mouse.
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(
            MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
            &mut info,
        );
        let work = info.rcWork;
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.bottom - h - px(70.0);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as *const _,
            std::mem::size_of_val(&round) as u32,
        );
        let no_border = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &no_border as *const _ as *const _,
            std::mem::size_of_val(&no_border) as u32,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w,
            h,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
        CURRENT.store(hwnd.0 as isize, Ordering::SeqCst);
        SetTimer(Some(hwnd), TIMER_ID, duration.as_millis() as u32, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
        let _ = CURRENT.compare_exchange(hwnd.0 as isize, 0, Ordering::SeqCst, Ordering::SeqCst);
        if let Some((_, font, _)) = STATE.with(|s| s.borrow_mut().take()) {
            let _ = DeleteObject(font.into());
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: mensajes de nuestra ventana; el estado vive en este hilo.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                let brush = CreateSolidBrush(rgb(BACKGROUND));
                FillRect(dc, &client, brush);
                let _ = DeleteObject(brush.into());
                STATE.with(|s| {
                    if let Some((text, font, (pad_x, pad_y))) = s.borrow_mut().as_mut() {
                        let old = SelectObject(dc, (*font).into());
                        SetBkMode(dc, TRANSPARENT);
                        SetTextColor(dc, rgb(TEXT));
                        let mut area = RECT {
                            left: client.left + *pad_x,
                            top: client.top + *pad_y,
                            right: client.right - *pad_x,
                            bottom: client.bottom - *pad_y,
                        };
                        DrawTextW(dc, text, &mut area, DT_WORDBREAK | DT_CENTER | DT_NOPREFIX);
                        SelectObject(dc, old);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ID => {
                let _ = KillTimer(Some(hwnd), TIMER_ID);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiempo_para_leer() {
        assert_eq!(reading_time("hola"), Duration::from_secs(2));
        assert_eq!(reading_time(&"a".repeat(40)), Duration::from_millis(6000));
        assert_eq!(reading_time(&"a".repeat(500)), Duration::from_secs(15));
    }
}
