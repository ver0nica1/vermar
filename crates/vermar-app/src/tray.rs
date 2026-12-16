//! Ícono en la bandeja del sistema (junto al reloj) y los avisos.
//!
//! Vive en un hilo propio con una ventana invisible: Windows le manda a esa
//! ventana los clics sobre el ícono. El menú está en `traymenu.rs`.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, MSG, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, WINDOW_EX_STYLE, WM_APP, WM_COMMAND,
    WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

/// Lo que el usuario eligió en el ícono o su menú.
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

const CALLBACK: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;

/// Mensaje con el que otra copia de vermar.exe pide los ajustes.
const OPEN_SETTINGS: usize = 2;

/// HWND de la ventana del ícono, para avisar desde cualquier hilo.
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
/// Si el ícono debe verse (`tray_icon` en config.toml).
static VISIBLE: AtomicBool = AtomicBool::new(true);

type Sink = Box<dyn Fn(TrayEvent)>;

thread_local! {
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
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
            let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(OPEN_SETTINGS), LPARAM(0));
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

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        CALLBACK => match lparam.0 as u32 {
            WM_LBUTTONUP => send(TrayEvent::Open),
            WM_RBUTTONUP => {
                let mut at = POINT::default();
                // SAFETY: consulta de solo lectura.
                let _ = unsafe { GetCursorPos(&mut at) };
                send(TrayEvent::Menu(at.x, at.y));
            }
            _ => {}
        },
        WM_COMMAND if wparam.0 == OPEN_SETTINGS => send(TrayEvent::Settings),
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
