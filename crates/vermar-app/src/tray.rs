//! Ícono en la bandeja del sistema (junto al reloj), su menú y los avisos.
//!
//! Vive en un hilo propio con una ventana invisible: Windows le manda a esa
//! ventana los clics sobre el ícono y las opciones elegidas del menú.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetCursorPos, GetMessageW, GetSystemMetrics, HICON, HMENU, IMAGE_ICON, LR_DEFAULTCOLOR,
    LoadImageW, MENUITEMINFOW, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MIIM_BITMAP, MSG, PostMessageW, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON,
    SM_CYSMICON, SetForegroundWindow, SetMenuItemInfoW, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON,
    TrackPopupMenu, WINDOW_EX_STYLE, WM_APP, WM_COMMAND, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
    WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Lo que el usuario eligió en el ícono o su menú.
#[derive(Debug, Clone, Copy)]
pub enum TrayEvent {
    Open,
    Settings,
    ScriptsFolder,
    ToggleAutostart,
    Quit,
    /// Submenú "Colores": la lupa, copiar uno guardado o ver los favoritos.
    PickColor,
    CopyColor(u32),
    FavoriteColors,
}

const CALLBACK: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;

const MENU: &[(u32, TrayEvent)] = &[
    (1, TrayEvent::Open),
    (2, TrayEvent::Settings),
    (3, TrayEvent::ScriptsFolder),
    (4, TrayEvent::ToggleAutostart),
    (6, TrayEvent::Quit),
    (7, TrayEvent::PickColor),
    (8, TrayEvent::FavoriteColors),
];
/// Los colores del submenú: este número más su lugar.
const FIRST_COLOR: u32 = 100;

/// Los favoritos y los recientes que muestra el submenú: el color y su texto.
/// Se preguntan al abrir el menú.
type ColorSource = Box<dyn Fn() -> (ColorRows, ColorRows) + Send + Sync>;
type ColorRows = Vec<(u32, String)>;
static COLORS: OnceLock<ColorSource> = OnceLock::new();
/// Si Colores está prendida (apagada en Ajustes, el submenú no sale).
static COLORS_ON: AtomicBool = AtomicBool::new(false);

/// De dónde salen los colores del submenú "Colores".
pub fn set_colors(source: impl Fn() -> (ColorRows, ColorRows) + Send + Sync + 'static) {
    let _ = COLORS.set(Box::new(source));
}

/// Muestra o quita el submenú "Colores".
pub fn show_colors(on: bool) {
    COLORS_ON.store(on, Ordering::Relaxed);
}

/// HWND de la ventana del ícono, para avisar desde cualquier hilo.
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
/// Si el ícono debe verse (`tray_icon` en config.toml).
static VISIBLE: AtomicBool = AtomicBool::new(true);

type Sink = Box<dyn Fn(TrayEvent)>;

thread_local! {
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
    /// Los colores del menú que se está mostrando, en orden.
    static MENU_COLORS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// Mensaje que manda Windows cuando la barra de tareas se reinicia (p. ej.
    /// si explorer.exe se cuelga): hay que volver a agregar el ícono.
    static TASKBAR_CREATED: RefCell<u32> = const { RefCell::new(0) };
}

/// Crea el hilo del ícono (visible o no). `sink` se llama (en el hilo del
/// ícono) con cada elección.
pub fn spawn(visible: bool, sink: impl Fn(TrayEvent) + Send + 'static) {
    VISIBLE.store(visible, Ordering::Relaxed);
    let _ = std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || {
            SINK.with(|s| *s.borrow_mut() = Some(Box::new(sink)));
            // SAFETY: ventana normal (nunca visible) creada y atendida en este hilo.
            unsafe {
                let Ok(module) = GetModuleHandleW(None) else {
                    return;
                };
                let class = w!("VermarTray");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: module.into(),
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassW(&wc);
                // No usamos una ventana "solo de mensajes" porque esas no
                // reciben el aviso TaskbarCreated.
                let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    w!("Vermar"),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(module.into()),
                    None,
                ) else {
                    return;
                };
                TASKBAR_CREATED
                    .with(|t| *t.borrow_mut() = RegisterWindowMessageW(w!("TaskbarCreated")));
                TRAY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
                if VISIBLE.load(Ordering::Relaxed) {
                    add_icon(hwnd);
                }

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
        });
}

/// El ícono de la bandeja (recurso 2 del .exe: solo la V sin fondo).
fn load_icon() -> HICON {
    // SAFETY: carga un recurso de nuestro propio ejecutable.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return HICON::default();
        };
        LoadImageW(
            Some(module.into()),
            // MAKEINTRESOURCE(2): solo la V (el recurso 1 es el ícono del .exe).
            PCWSTR(std::ptr::without_provenance(2)),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default()
    }
}

fn base_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

/// Copia `text` a un arreglo UTF-16 de tamaño fijo, recortando y con 0 al final.
fn copy_wide<const N: usize>(dest: &mut [u16; N], text: &str) {
    let mut i = 0;
    for unit in text.encode_utf16() {
        if i + 1 >= N {
            break;
        }
        dest[i] = unit;
        i += 1;
    }
    dest[i] = 0;
}

fn add_icon(hwnd: HWND) {
    let mut data = base_data(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = CALLBACK;
    data.hIcon = load_icon();
    copy_wide(&mut data.szTip, "Vermar");
    // SAFETY: `data` es válido durante la llamada.
    let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
}

/// Muestra un aviso junto al ícono (en Windows 11, una notificación).
pub fn notify(title: &str, body: &str) {
    let raw = TRAY_HWND.load(Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    let mut data = base_data(HWND(raw as *mut _));
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_INFO;
    copy_wide(&mut data.szInfoTitle, title);
    // Windows no muestra el aviso si el texto está vacío.
    copy_wide(&mut data.szInfo, if body.is_empty() { " " } else { body });
    // SAFETY: Shell_NotifyIconW se puede llamar desde cualquier hilo.
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

/// Desde otra copia de vermar.exe: pide a la que ya corre que abra los
/// ajustes (como si se eligiera "Ajustes…" en el menú del ícono).
pub fn request_settings() {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    // SAFETY: busca la ventana del ícono por su clase y le manda un mensaje.
    unsafe {
        if let Ok(hwnd) = FindWindowW(w!("VermarTray"), None) {
            let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(2), LPARAM(0));
        }
    }
}

/// Muestra u oculta el ícono sin reiniciar. Sin ícono, los avisos (p. ej.
/// de los scripts) no se ven.
pub fn set_visible(visible: bool) {
    if VISIBLE.swap(visible, Ordering::Relaxed) == visible {
        return;
    }
    let raw = TRAY_HWND.load(Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    if visible {
        add_icon(HWND(raw as *mut _));
    } else {
        remove();
    }
}

/// Quita el ícono (al salir). Si no, queda un "fantasma" hasta pasar el mouse.
pub fn remove() {
    let raw = TRAY_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        let data = base_data(HWND(raw as *mut _));
        // SAFETY: igual que en `notify`.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
    }
}

fn send(event: TrayEvent) {
    SINK.with(|s| {
        if let Some(f) = &*s.borrow() {
            f(event);
        }
    });
}

/// Un círculo del color, del tamaño de los íconos de los menús.
fn swatch(rgb: u32) -> Option<HBITMAP> {
    // SAFETY: crea una imagen nuestra y escribe justo sus píxeles; la borra
    // `show_menu` al cerrar el menú.
    unsafe {
        let side = GetSystemMetrics(SM_CXSMICON).max(16);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (side * side) as usize);
        let center = side as f32 / 2.0;
        for (i, px) in pixels.iter_mut().enumerate() {
            let (x, y) = (i as i32 % side, i as i32 / side);
            let distance = (x as f32 + 0.5 - center).hypot(y as f32 + 0.5 - center);
            let alpha = (center - 1.0 - distance).clamp(0.0, 1.0);
            // Windows lo quiere con el color ya multiplicado por la opacidad.
            let channel = |shift: u32| (((rgb >> shift & 0xFF) as f32 * alpha) as u32) << shift;
            *px = ((alpha * 255.0) as u32) << 24 | channel(16) | channel(8) | channel(0);
        }
        Some(bitmap)
    }
}

/// El submenú "Colores" (como "Menu Bar Color Picker" de Raycast) y las
/// imágenes que hay que borrar cuando se cierre.
fn colors_menu() -> Option<(HMENU, Vec<HBITMAP>)> {
    let source = COLORS.get().filter(|_| COLORS_ON.load(Ordering::Relaxed))?;
    let (favorites, recent) = source();
    let mut bitmaps = Vec::new();
    let mut shown = Vec::new();
    // SAFETY: menú nuestro; se destruye junto con el menú que lo contiene.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, 7, w!("Elegir color"));
        for (title, rows) in [(w!("Favoritos"), &favorites), (w!("Recientes"), &recent)] {
            if rows.is_empty() {
                continue;
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, title);
            for (rgb, label) in rows {
                let id = FIRST_COLOR + shown.len() as u32;
                shown.push(*rgb);
                // Un & solo subraya la letra que sigue.
                let label = HSTRING::from(label.replace('&', "&&"));
                let _ = AppendMenuW(menu, MF_STRING, id as usize, &label);
                if let Some(bitmap) = swatch(*rgb) {
                    let item = MENUITEMINFOW {
                        cbSize: size_of::<MENUITEMINFOW>() as u32,
                        fMask: MIIM_BITMAP,
                        hbmpItem: bitmap,
                        ..Default::default()
                    };
                    let _ = SetMenuItemInfoW(menu, id, false, &item);
                    bitmaps.push(bitmap);
                }
            }
            if std::ptr::eq(rows, &favorites) {
                let _ = AppendMenuW(menu, MF_STRING, 8, w!("Ver todos los favoritos"));
            }
        }
        MENU_COLORS.with(|c| *c.borrow_mut() = shown);
        Some((menu, bitmaps))
    }
}

fn show_menu(hwnd: HWND) {
    // SAFETY: menú creado, mostrado y destruido aquí mismo.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let autostart = if crate::autostart::is_enabled() {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("Abrir Vermar"));
        let colors = colors_menu();
        if let Some((submenu, _)) = &colors {
            let _ = AppendMenuW(menu, MF_POPUP, submenu.0 as usize, w!("Colores"));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 2, w!("Ajustes…"));
        let _ = AppendMenuW(menu, MF_STRING, 3, w!("Carpeta de scripts"));
        let _ = AppendMenuW(menu, autostart, 4, w!("Iniciar con Windows"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 6, w!("Salir"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Sin esto el menú no se cierra al hacer clic fuera (comportamiento
        // documentado de Windows con los íconos de la bandeja).
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu); // y con él, el submenú
        for bitmap in colors.into_iter().flat_map(|(_, bitmaps)| bitmaps) {
            let _ = DeleteObject(bitmap.into());
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        CALLBACK => match lparam.0 as u32 {
            WM_LBUTTONUP => send(TrayEvent::Open),
            WM_RBUTTONUP => show_menu(hwnd),
            _ => {}
        },
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u32;
            if let Some((_, event)) = MENU.iter().find(|(i, _)| *i == id) {
                send(*event);
            } else if let Some(i) = id.checked_sub(FIRST_COLOR)
                && let Some(rgb) = MENU_COLORS.with(|c| c.borrow().get(i as usize).copied())
            {
                send(TrayEvent::CopyColor(rgb));
            }
        }
        _ if msg != 0 && TASKBAR_CREATED.with(|t| *t.borrow()) == msg => {
            if VISIBLE.load(Ordering::Relaxed) {
                add_icon(hwnd);
            }
        }
        // SAFETY: el resto de mensajes los atiende Windows.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}
