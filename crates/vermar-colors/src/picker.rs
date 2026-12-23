//! La capa para elegir un color de la pantalla.
//!
//! 1. Se toma una captura de todas las pantallas (así lo que se ve queda
//!    "congelado" mientras eliges y no cambia bajo el mouse).
//! 2. Una ventana sin bordes la cubre entera y la dibuja tal cual, con una
//!    lupa junto al cursor: 11 × 11 píxeles ampliados, el del centro marcado,
//!    y abajo su código HEX.
//! 3. Clic o Enter: elige ese píxel. Esc o clic derecho: cancela. Flechas:
//!    mueven el cursor de a un píxel (Shift: de a 10).
//! 4. Al elegir, la ventana se achica a un aviso "#A1B2C3 copiado" abajo en
//!    la pantalla durante un momento, y se cierra.
//!
//! Todo es GDI de Windows en un hilo propio, con su propio bucle de mensajes:
//! no toca la interfaz del launcher. La captura (unos 8 MB a 1080p) se libera
//! al terminar.

use std::cell::RefCell;

use crate::Format;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE,
    DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, GdiFlush, GetDC, GetMonitorInfoW,
    GetPixel, GetTextExtentPoint32W, HBITMAP, HDC, HFONT, HGDIOBJ, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT, ReleaseDC, SRCCOPY,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MOD_NOREPEAT, RegisterHotKey, SetFocus, UnregisterHotKey, VK_DOWN, VK_ESCAPE,
    VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics,
    GetWindowThreadProcessId, HWND_TOPMOST, IDC_CROSS, KillTimer, LoadCursorW, MSG,
    PostQuitMessage, RegisterClassW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SWP_SHOWWINDOW, SetCursor, SetCursorPos, SetForegroundWindow, SetTimer,
    SetWindowPos, TranslateMessage, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows::core::{HSTRING, w};

/// Píxeles que muestra la lupa por lado (impar: hay un centro).
const ZOOM_CELLS: i32 = 11;
/// Cuánto dura el aviso "copiado".
const TOAST_MS: u32 = 1100;
const TIMER_ID: usize = 1;
/// Esc como atajo mientras la capa está abierta (ver [`take_focus`]).
const ESC_HOTKEY: i32 = 0x7C01;

/// La captura de la pantalla, en un DC de memoria.
struct Shot {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}

impl Drop for Shot {
    fn drop(&mut self) {
        // SAFETY: devolvemos el objeto original al DC y liberamos lo nuestro.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

enum Mode {
    /// Eligiendo: la captura y dónde está el cursor (en la ventana).
    Picking { shot: Shot, cursor: POINT },
    /// Mostrando "copiado" con el color elegido.
    Toast(u32),
}

struct State {
    mode: Mode,
    /// Esquina de la pantalla virtual (puede ser negativa con varios monitores).
    origin: POINT,
    size: POINT,
    scale: f32,
    font: HFONT,
    /// En qué formato se copia (lo dice el aviso).
    format: Format,
    /// Si el aviso también dice el nombre del color.
    show_name: bool,
    /// `Some(color)` al elegir; `None` si se canceló.
    result: Option<u32>,
    /// Qué hacer con el color apenas se elige (antes del aviso).
    on_pick: Option<Box<dyn FnOnce(u32)>>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// COLORREF (0x00BBGGRR) → 0xRRGGBB.
fn to_rgb(c: COLORREF) -> u32 {
    let v = c.0;
    ((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF)
}

/// 0xRRGGBB → COLORREF.
fn to_colorref(rgb: u32) -> COLORREF {
    COLORREF(((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Solo el aviso "copiado" (para un color que se copió sin la lupa), en este
/// hilo, hasta que se cierra. No le quita el foco a nadie.
pub fn toast(format: Format, show_name: bool, rgb: u32) {
    // SAFETY: la ventana y la letra se crean y se destruyen en este hilo.
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        let class = w!("VermarColorToast");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                mode: Mode::Toast(rgb),
                origin: POINT::default(),
                size: POINT::default(),
                scale: 1.0,
                font: HFONT::default(),
                format,
                show_name,
                result: None,
                on_pick: None,
            })
        });
        let title = HSTRING::from(vermar_core::t("Color copiado", "Color Copied"));
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            &title,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        );
        if let Ok(hwnd) = window {
            set_font(hwnd);
            show_toast(hwnd, rgb);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        if let Some(st) = STATE.with(|s| s.borrow_mut().take()) {
            let _ = DeleteObject(st.font.into());
        }
    }
}

/// La escala de la pantalla donde está la ventana y la letra a ese tamaño.
unsafe fn set_font(hwnd: HWND) {
    // SAFETY: la letra la borra quien cierra la ventana.
    unsafe {
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let font = CreateFontW(
            -(15.0 * scale).round() as i32,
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
        STATE.with(|s| {
            if let Some(st) = s.borrow_mut().as_mut() {
                st.scale = scale;
                st.font = font;
            }
        });
    }
}

/// Muestra la capa y espera. Devuelve el color elegido (`0xRRGGBB`) o `None`.
/// `on_pick` se llama apenas se elige, antes del aviso "copiado" (que dura un
/// momento): así ya se puede pegar. El aviso lo muestra en `format` (el
/// formato en que se copia) y, con `show_name`, dice cómo se llama.
pub fn pick(format: Format, show_name: bool, on_pick: impl FnOnce(u32) + 'static) -> Option<u32> {
    // SAFETY: todo el GDI se crea y se libera en este hilo; la ventana se
    // destruye antes de salir.
    unsafe {
        let origin = POINT {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
        };
        let size = POINT {
            x: GetSystemMetrics(SM_CXVIRTUALSCREEN),
            y: GetSystemMetrics(SM_CYVIRTUALSCREEN),
        };

        // 1. Captura de todas las pantallas.
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, size.x, size.y);
        let old = SelectObject(dc, bitmap.into());
        let _ = BitBlt(
            dc,
            0,
            0,
            size.x,
            size.y,
            Some(screen),
            origin.x,
            origin.y,
            SRCCOPY | CAPTUREBLT,
        );
        ReleaseDC(None, screen);
        let shot = Shot { dc, bitmap, old };

        // 2. La ventana que la cubre.
        let instance = GetModuleHandleW(None).ok()?;
        let class = w!("VermarColorPicker");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).ok()?,
            lpszClassName: class,
            ..Default::default()
        };
        // Si ya estaba registrada (segunda vez), falla sin problema.
        RegisterClassW(&wc);

        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        cursor.x -= origin.x;
        cursor.y -= origin.y;
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                mode: Mode::Picking { shot, cursor },
                origin,
                size,
                scale: 1.0,
                font: HFONT::default(),
                format,
                show_name,
                result: None,
                on_pick: Some(Box::new(on_pick)),
            })
        });

        let title = HSTRING::from(vermar_core::t("Elegir color", "Pick Color"));
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            &title,
            WS_POPUP | WS_VISIBLE,
            origin.x,
            origin.y,
            size.x,
            size.y,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        set_font(hwnd);
        take_focus(hwnd);

        // 3. Bucle de mensajes hasta que se elija o se cancele.
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        STATE.with(|s| s.borrow_mut().take()).and_then(|st| {
            let _ = DeleteObject(st.font.into());
            st.result
        })
    }
}

/// Rectángulo total de la lupa circular estilo Apple + píldora flotante HEX
/// (incluyendo margen para sombra suave) para el cursor en `p`.
fn loupe_rect(p: POINT, size: POINT, scale: f32) -> RECT {
    let cell = (12.0 * scale).round() as i32;
    let diam = cell * ZOOM_CELLS;
    let pad = (16.0 * scale).round() as i32;
    let pill_gap = (9.0 * scale).round() as i32;
    let pill_h = (32.0 * scale).round() as i32;
    let gap = (20.0 * scale).round() as i32;
    let w = diam + pad * 2;
    let h = diam + pill_gap + pill_h + pad * 2;
    let mut x = p.x + gap;
    let mut y = p.y + gap;
    if x + w > size.x {
        x = p.x - gap - w;
    }
    if y + h > size.y {
        y = p.y - gap - h;
    }
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// Un rectángulo un poco más grande (para borrar también el borde).
fn inflate(r: RECT, by: i32) -> RECT {
    RECT {
        left: r.left - by,
        top: r.top - by,
        right: r.right + by,
        bottom: r.bottom + by,
    }
}

/// Texto claro u oscuro según el fondo, para que siempre se lea.
#[cfg_attr(not(test), allow(dead_code))]
fn contrast(rgb: u32) -> u32 {
    let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
    if r * 299 + g * 587 + b * 114 > 140_000 {
        0x111111
    } else {
        0xFFFFFF
    }
}

/// Mezcla un color RGB con opacidad `a` (0..1) sobre un píxel BGRA del DIB.
#[inline]
fn blend_px(dst: &mut [u8], r: u8, g: u8, b: u8, a: f32) {
    if a <= 0.0 {
        return;
    }
    if a >= 0.999 {
        dst[0] = b;
        dst[1] = g;
        dst[2] = r;
        return;
    }
    let inv = 1.0 - a;
    dst[0] = (dst[0] as f32 * inv + b as f32 * a).round() as u8;
    dst[1] = (dst[1] as f32 * inv + g as f32 * a).round() as u8;
    dst[2] = (dst[2] as f32 * inv + r as f32 * a).round() as u8;
}

/// Distancia con signo a un rectángulo redondeado (negativa adentro).
#[inline]
fn sdf_round_rect(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, rad: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - rad);
    let qy = (py - cy).abs() - (hh - rad);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

/// Crea un DIBSection top-down de 32 bits BGRA para dibujar con anti-aliasing suave.
unsafe fn make_dib(dc: HDC, w: i32, h: i32) -> Option<(HDC, HBITMAP, HGDIOBJ, *mut u8)> {
    // SAFETY: creación estándar de DC en memoria y DIBSection de 32 bits.
    unsafe {
        let mem = CreateCompatibleDC(Some(dc));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            return None;
        }
        let old = SelectObject(mem, bmp.into());
        Some((mem, bmp, old, bits as *mut u8))
    }
}

unsafe fn paint_picking(dc: HDC, st: &State, shot: &Shot, cursor: POINT, dirty: &RECT) {
    // SAFETY: dibujamos en el DC de la ventana con objetos que creamos y
    // borramos aquí; la captura vive mientras dura `st`.
    unsafe {
        let _ = BitBlt(
            dc,
            dirty.left,
            dirty.top,
            dirty.right - dirty.left,
            dirty.bottom - dirty.top,
            Some(shot.dc),
            dirty.left,
            dirty.top,
            SRCCOPY,
        );
        let r = loupe_rect(cursor, st.size, st.scale);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return;
        }
        let Some((mem, bmp, old_bmp, bits)) = make_dib(dc, w, h) else {
            return;
        };

        // Copiamos el fondo real donde caerá la lupa para mezclar sombras y bordes suaves.
        let _ = BitBlt(mem, 0, 0, w, h, Some(shot.dc), r.left, r.top, SRCCOPY);
        let _ = GdiFlush();

        // Muestra de la cuadrícula 11×11 alrededor del cursor.
        let half = ZOOM_CELLS / 2;
        let mut grid = [0u32; (ZOOM_CELLS * ZOOM_CELLS) as usize];
        for gy in 0..ZOOM_CELLS {
            for gx in 0..ZOOM_CELLS {
                let sx = (cursor.x + gx - half).clamp(0, st.size.x - 1);
                let sy = (cursor.y + gy - half).clamp(0, st.size.y - 1);
                grid[(gy * ZOOM_CELLS + gx) as usize] = to_rgb(GetPixel(shot.dc, sx, sy));
            }
        }
        let rgb = grid[(half * ZOOM_CELLS + half) as usize];
        let (sr, sg, sb) = (
            ((rgb >> 16) & 0xFF) as u8,
            ((rgb >> 8) & 0xFF) as u8,
            (rgb & 0xFF) as u8,
        );

        let scale = st.scale;
        let cell = (12.0 * scale).round() as i32;
        let diam = (cell * ZOOM_CELLS) as f32;
        let pad = (16.0 * scale).round();
        let cx = pad + diam * 0.5;
        let cy = pad + diam * 0.5;
        let outer_r = diam * 0.5;
        let bezel_w = (2.8 * scale).max(2.5);
        let accent_w = (2.6 * scale).max(2.2);
        let inner_r = outer_r - bezel_w - accent_w;

        // Píldora flotante debajo del círculo (sin borde blanco).
        let pill_gap = (9.0 * scale).round();
        let pill_h = (32.0 * scale).round();
        let pill_w = (122.0 * scale).round().min(w as f32 - 8.0);
        let pill_cx = w as f32 * 0.5;
        let pill_cy = pad + diam + pill_gap + pill_h * 0.5;
        let pill_hw = pill_w * 0.5;
        let pill_hh = pill_h * 0.5;
        let pill_rad = pill_hh;

        // Muestra circular de color dentro de la píldora (izquierda).
        let dot_r = (8.0 * scale).max(6.5);
        let dot_cx = pill_cx - pill_hw + pill_hh;
        let dot_cy = pill_cy;

        // Retícula del píxel central.
        let ret_half = cell as f32 * 0.5;

        let buf = std::slice::from_raw_parts_mut(bits, (w * h * 4) as usize);
        for py_i in 0..h {
            let py = py_i as f32 + 0.5;
            for px_i in 0..w {
                let px = px_i as f32 + 0.5;
                let off = ((py_i * w + px_i) * 4) as usize;
                let dst = &mut buf[off..off + 4];

                // 1. Sombra continua bajo el círculo (sin hueco blanco en la parte inferior).
                let s_dist = (px - cx).hypot(py - (cy + 3.5 * scale)) - outer_r;
                if s_dist < 13.0 * scale {
                    let t = 1.0 - (s_dist.max(0.0) / (13.0 * scale)).clamp(0.0, 1.0);
                    blend_px(dst, 0, 0, 0, t * t * 0.36);
                }

                // 2. Círculo de la lupa + aro de color muestreado + bisel oscuro limpio.
                let d_circle = (px - cx).hypot(py - cy);
                if d_circle < outer_r + 1.2 {
                    // Contenido ampliado 11×11 adentro.
                    if d_circle < inner_r + 0.8 {
                        let gx_f = (px - (cx - diam * 0.5)) / cell as f32;
                        let gy_f = (py - (cy - diam * 0.5)) / cell as f32;
                        let gx = (gx_f.floor() as i32).clamp(0, ZOOM_CELLS - 1);
                        let gy = (gy_f.floor() as i32).clamp(0, ZOOM_CELLS - 1);
                        let c_rgb = grid[(gy * ZOOM_CELLS + gx) as usize];
                        let (mut cr, mut cg, mut cb) = (
                            ((c_rgb >> 16) & 0xFF) as u8,
                            ((c_rgb >> 8) & 0xFF) as u8,
                            (c_rgb & 0xFF) as u8,
                        );
                        // Sutil grilla de píxeles (como Digital Color Meter de macOS).
                        let fx = gx_f.fract();
                        let fy = gy_f.fract();
                        let line_w = 1.0 / cell as f32;
                        if fx < line_w || fy < line_w {
                            let luma = cr as u32 * 299 + cg as u32 * 587 + cb as u32 * 114;
                            let (lr, lg, lb) = if luma > 135_000 {
                                (0, 0, 0)
                            } else {
                                (255, 255, 255)
                            };
                            cr = (cr as f32 * 0.90 + lr as f32 * 0.10).round() as u8;
                            cg = (cg as f32 * 0.90 + lg as f32 * 0.10).round() as u8;
                            cb = (cb as f32 * 0.90 + lb as f32 * 0.10).round() as u8;
                        }
                        let cov = (inner_r + 0.5 - d_circle).clamp(0.0, 1.0);
                        blend_px(dst, cr, cg, cb, cov);

                        // Retícula redondeada en el píxel central.
                        let rd = sdf_round_rect(
                            px,
                            py,
                            cx,
                            cy,
                            ret_half + 0.5,
                            ret_half + 0.5,
                            2.5 * scale,
                        );
                        if rd.abs() <= 1.2 {
                            let a = (1.1 - rd.abs()).clamp(0.0, 1.0);
                            blend_px(dst, 255, 255, 255, a * 0.95);
                        } else if (rd - 1.4).abs() <= 0.9 {
                            let a = (0.9 - (rd - 1.4).abs()).clamp(0.0, 1.0);
                            blend_px(dst, 0, 0, 0, a * 0.65);
                        }
                    }

                    // Anillo interior con el color muestreado en vivo.
                    let cov_accent = (inner_r + accent_w + 0.5 - d_circle).clamp(0.0, 1.0)
                        * (d_circle - (inner_r - 0.5)).clamp(0.0, 1.0);
                    if cov_accent > 0.0 {
                        blend_px(dst, sr, sg, sb, cov_accent);
                    }

                    // Bisel exterior oscuro limpio (sin aro blanco grueso).
                    let cov_bezel = (outer_r + 0.5 - d_circle).clamp(0.0, 1.0)
                        * (d_circle - (inner_r + accent_w - 0.5)).clamp(0.0, 1.0);
                    if cov_bezel > 0.0 {
                        blend_px(dst, 22, 22, 27, cov_bezel);
                    }
                }

                // 3. Sombra continua bajo la píldora (sin hueco blanco abajo).
                let ps_dist = sdf_round_rect(
                    px,
                    py - 2.5 * scale,
                    pill_cx,
                    pill_cy,
                    pill_hw,
                    pill_hh,
                    pill_rad,
                );
                if ps_dist < 11.0 * scale {
                    let t = 1.0 - (ps_dist.max(0.0) / (11.0 * scale)).clamp(0.0, 1.0);
                    blend_px(dst, 0, 0, 0, t * t * 0.36);
                }
                // Píldora flotante oscura limpia (sin borde blanco) con muestra de color y HEX.
                let p_dist = sdf_round_rect(px, py, pill_cx, pill_cy, pill_hw, pill_hh, pill_rad);
                if p_dist < 1.0 {
                    let cov = (0.5 - p_dist).clamp(0.0, 1.0);
                    blend_px(dst, 22, 22, 27, cov * 0.96);
                    let dd = (px - dot_cx).hypot(py - dot_cy);
                    if dd < dot_r + 1.0 {
                        let dc_cov = (dot_r + 0.5 - dd).clamp(0.0, 1.0);
                        blend_px(dst, sr, sg, sb, dc_cov);
                    }
                }
            }
        }

        // Texto HEX nítido dentro de la píldora.
        let old_font = SelectObject(mem, st.font.into());
        SetBkMode(mem, TRANSPARENT);
        SetTextColor(mem, to_colorref(0xF5F5F7));
        let mut text = wide(&format!("#{rgb:06X}"));
        let mut tr = RECT {
            left: (dot_cx + dot_r + 6.0 * scale).round() as i32,
            top: (pill_cy - pill_hh).round() as i32,
            right: (pill_cx + pill_hw - 8.0 * scale).round() as i32,
            bottom: (pill_cy + pill_hh).round() as i32,
        };
        DrawTextW(
            mem,
            &mut text,
            &mut tr,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(mem, old_font);

        let _ = BitBlt(dc, r.left, r.top, w, h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
    }
}

unsafe fn paint_toast(dc: HDC, st: &State, rgb: u32, client: &RECT) {
    // SAFETY: dibujamos el HUD "copiado" en un DIBSection anti-aliased estilo Apple.
    unsafe {
        let (w, h) = (client.right - client.left, client.bottom - client.top);
        if w <= 0 || h <= 0 {
            return;
        }
        let Some((mem, bmp, old_bmp, bits)) = make_dib(dc, w, h) else {
            return;
        };
        let scale = st.scale;
        let (sr, sg, sb) = (
            ((rgb >> 16) & 0xFF) as u8,
            ((rgb >> 8) & 0xFF) as u8,
            (rgb & 0xFF) as u8,
        );
        let dot_r = (13.0 * scale).max(10.0);
        let dot_cx = (14.0 * scale) + dot_r;
        let dot_cy = h as f32 * 0.5;

        let buf = std::slice::from_raw_parts_mut(bits, (w * h * 4) as usize);
        for py_i in 0..h {
            let py = py_i as f32 + 0.5;
            for px_i in 0..w {
                let px = px_i as f32 + 0.5;
                let off = ((py_i * w + px_i) * 4) as usize;
                let dst = &mut buf[off..off + 4];
                dst[0] = 27;
                dst[1] = 22;
                dst[2] = 22;
                dst[3] = 255;
                // Muestra circular limpia del color elegido.
                let dd = (px - dot_cx).hypot(py - dot_cy);
                if dd < dot_r + 1.0 {
                    let cov = (dot_r + 0.5 - dd).clamp(0.0, 1.0);
                    blend_px(dst, sr, sg, sb, cov);
                }
            }
        }

        let old_font = SelectObject(mem, st.font.into());
        SetBkMode(mem, TRANSPARENT);
        SetTextColor(mem, to_colorref(0xF5F5F7));
        let mut text = wide(&toast_text(st.format, st.show_name, rgb));
        let mut tr = RECT {
            left: (dot_cx + dot_r + 12.0 * scale).round() as i32,
            top: 0,
            right: w - (12.0 * scale).round() as i32,
            bottom: h,
        };
        DrawTextW(mem, &mut text, &mut tr, DT_VCENTER | DT_SINGLELINE);
        SelectObject(mem, old_font);

        let _ = BitBlt(dc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
    }
}

/// Termina: guarda el resultado y cierra la ventana.
/// Pone la capa al frente con el teclado, para que lleguen Esc, Enter y las
/// flechas. Windows suele negarle el foco a una ventana nueva si el usuario
/// no acaba de tocarla; uniéndose un momento a la entrada de la ventana que
/// lo tiene, sí lo da. Y por si igual lo niega, Esc queda como atajo mientras
/// la capa esté abierta: así siempre se puede salir sin hacer clic.
unsafe fn take_focus(hwnd: HWND) {
    // SAFETY: solo se cambia el foco a nuestra ventana; la unión de entradas
    // se deshace enseguida.
    unsafe {
        let me = GetCurrentThreadId();
        let other = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let attached = other != 0 && other != me && AttachThreadInput(me, other, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if attached {
            let _ = AttachThreadInput(me, other, false);
        }
        let _ = RegisterHotKey(Some(hwnd), ESC_HOTKEY, MOD_NOREPEAT, VK_ESCAPE.0 as u32);
    }
}

unsafe fn finish(hwnd: HWND, result: Option<u32>) {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.result = result;
        }
    });
    // SAFETY: destruimos nuestra ventana; WM_DESTROY corta el bucle.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// El texto del aviso: el color como se copió.
fn toast_text(format: Format, show_name: bool, rgb: u32) -> String {
    let code = format.apply(rgb);
    let copied = vermar_core::t("copiado", "copied");
    if show_name {
        format!("{code} ({})  {copied}", crate::name_of(rgb))
    } else {
        format!("{code}  {copied}")
    }
}

/// Se eligió `rgb`: suelta la captura y muestra el aviso abajo en la pantalla.
unsafe fn show_toast(hwnd: HWND, rgb: u32) {
    let (scale, origin, font, format, show_name) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut().expect("estado de la capa");
        st.mode = Mode::Toast(rgb); // la captura se libera aquí
        st.result = Some(rgb);
        (st.scale, st.origin, st.font, st.format, st.show_name)
    });
    // SAFETY: consultas y cambios sobre nuestra ventana.
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info);
        let work = info.rcWork;
        // Ancho: el del texto (los formatos largos, como OKLCH o P3, no
        // caben en el de siempre), con la muestra de color a la izquierda.
        let text = wide(&toast_text(format, show_name, rgb));
        let mut size = SIZE::default();
        let dc = GetDC(Some(hwnd));
        let old_font = SelectObject(dc, font.into());
        let _ = GetTextExtentPoint32W(dc, &text, &mut size);
        SelectObject(dc, old_font);
        ReleaseDC(Some(hwnd), dc);
        let dot_r = (13.0 * scale).max(10.0);
        let needed = 14.0 * scale + 2.0 * dot_r + 12.0 * scale + size.cx as f32 + 16.0 * scale;
        let (w, h) = ((250.0 * scale).max(needed) as i32, (52.0 * scale) as i32);
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.bottom - h - (70.0 * scale) as i32;
        let _ = origin;
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of_val(&pref) as u32,
        );
        // Quita el borde claro por defecto de Windows 11 alrededor del aviso redondeado.
        let no_border = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &no_border as *const _ as *const _,
            std::mem::size_of_val(&no_border) as u32,
        );
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(hwnd), None, false);
        SetTimer(Some(hwnd), TIMER_ID, TOAST_MS, None);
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
                STATE.with(|s| {
                    if let Some(st) = s.borrow().as_ref() {
                        match &st.mode {
                            Mode::Picking { shot, cursor } => {
                                paint_picking(dc, st, shot, *cursor, &ps.rcPaint)
                            }
                            Mode::Toast(rgb) => {
                                let mut client = RECT::default();
                                let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(
                                    hwnd,
                                    &mut client,
                                );
                                paint_toast(dc, st, *rgb, &client)
                            }
                        }
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let p = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                // Se redibujan la lupa vieja y la nueva (lo demás no cambia).
                let rects = STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    let st = s.as_mut()?;
                    let (size, scale) = (st.size, st.scale);
                    match &mut st.mode {
                        Mode::Picking { cursor, .. } if *cursor != p => {
                            let old = loupe_rect(*cursor, size, scale);
                            *cursor = p;
                            Some((old, loupe_rect(p, size, scale)))
                        }
                        _ => None,
                    }
                });
                if let Some((old, new)) = rects {
                    let _ = InvalidateRect(Some(hwnd), Some(&inflate(old, 3)), false);
                    let _ = InvalidateRect(Some(hwnd), Some(&inflate(new, 3)), false);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                pick_here(hwnd);
                LRESULT(0)
            }
            WM_RBUTTONDOWN => {
                finish(hwnd, None);
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let key = wparam.0 as u16;
                let step = if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                    10
                } else {
                    1
                };
                let (dx, dy) = match key {
                    k if k == VK_LEFT.0 => (-step, 0),
                    k if k == VK_RIGHT.0 => (step, 0),
                    k if k == VK_UP.0 => (0, -step),
                    k if k == VK_DOWN.0 => (0, step),
                    _ => (0, 0),
                };
                if dx != 0 || dy != 0 {
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let _ = SetCursorPos(p.x + dx, p.y + dy);
                } else if key == VK_ESCAPE.0 {
                    finish(hwnd, None);
                } else if key == VK_RETURN.0 || key == VK_SPACE.0 {
                    pick_here(hwnd);
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let _ = SetCursor(LoadCursorW(None, IDC_CROSS).ok());
                LRESULT(1)
            }
            WM_TIMER if wparam.0 == TIMER_ID => {
                let _ = KillTimer(Some(hwnd), TIMER_ID);
                let result = STATE.with(|s| s.borrow().as_ref().and_then(|st| st.result));
                finish(hwnd, result);
                LRESULT(0)
            }
            WM_HOTKEY if wparam.0 == ESC_HOTKEY as usize => {
                // Esc sin foco: cancela (o, si ya se eligió, cierra el aviso
                // dejando el color elegido).
                let result = STATE.with(|s| s.borrow().as_ref().and_then(|st| st.result));
                finish(hwnd, result);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = UnregisterHotKey(Some(hwnd), ESC_HOTKEY);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Elige el píxel bajo el cursor (si todavía se está eligiendo).
unsafe fn pick_here(hwnd: HWND) {
    let rgb = STATE.with(|s| match s.borrow().as_ref().map(|st| &st.mode) {
        // SAFETY: lectura de un píxel de nuestra captura.
        Some(Mode::Picking { shot, cursor }) => {
            Some(to_rgb(unsafe { GetPixel(shot.dc, cursor.x, cursor.y) }))
        }
        _ => None,
    });
    if let Some(rgb) = rgb {
        let on_pick = STATE.with(|s| s.borrow_mut().as_mut().and_then(|st| st.on_pick.take()));
        if let Some(on_pick) = on_pick {
            on_pick(rgb);
        }
        // SAFETY: cambia nuestra ventana al aviso.
        unsafe { show_toast(hwnd, rgb) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convierte_colorref_y_rgb() {
        assert_eq!(to_rgb(COLORREF(0x00332211)), 0x112233);
        assert_eq!(to_colorref(0x112233).0, 0x00332211);
    }

    #[test]
    fn la_lupa_no_se_sale_de_la_pantalla() {
        let size = POINT { x: 1920, y: 1080 };
        let r = loupe_rect(POINT { x: 1910, y: 1070 }, size, 1.25);
        assert!(r.right <= 1910 && r.bottom <= 1070, "{r:?}");
        let r = loupe_rect(POINT { x: 10, y: 10 }, size, 1.25);
        assert!(r.left > 10 && r.top > 10);
    }

    #[test]
    fn texto_del_aviso_en_ambos_idiomas() {
        use vermar_core::{Lang, i18n};
        i18n::with_lang(Lang::Es, || {
            assert_eq!(toast_text(Format::Hex, false, 0x4682B4), "#4682B4  copiado");
            assert_eq!(
                toast_text(Format::Hex, true, 0x4682B4),
                "#4682B4 (Azul acero)  copiado"
            );
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(toast_text(Format::Hex, false, 0x4682B4), "#4682B4  copied");
            assert_eq!(
                toast_text(Format::Hex, true, 0x4682B4),
                "#4682B4 (Steel Blue)  copied"
            );
        });
    }

    #[test]
    fn texto_que_se_lee_sobre_cualquier_color() {
        assert_eq!(contrast(0xFFFFFF), 0x111111);
        assert_eq!(contrast(0x000000), 0xFFFFFF);
        assert_eq!(contrast(0xFFDD00), 0x111111);
    }
}
