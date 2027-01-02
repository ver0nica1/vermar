//! Ayudas de Win32 para la ventana: ocultarla de la barra de tareas,
//! centrarla en la pantalla donde está el mouse y darle el foco.

use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering};

pub use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
    MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, IsWindow, LWA_ALPHA, SW_HIDE, SW_SHOWNA,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CWPSTRUCT, CallNextHookEx, GetClassNameW, HC_ACTION, HHOOK, IsIconic, KBDLLHOOKSTRUCT,
    MSLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx, WH_CALLWNDPROC, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WINDOWPOS, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN,
    WM_WINDOWPOSCHANGING,
};
use windows::core::w;

/// Devuelve `false` si ya hay otra copia de Vermar corriendo. Con `wait`,
/// espera hasta ese tiempo a que la otra copia se cierre (al recargar, la
/// copia nueva arranca mientras la vieja termina).
pub fn acquire_single_instance(wait: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + wait;
    loop {
        // SAFETY: crear un mutex con nombre es inofensivo. Si lo conseguimos,
        // el handle se "filtra" a propósito para que viva hasta que el
        // proceso termine; si no, lo cerramos para no retener el mutex ajeno.
        unsafe {
            let handle = CreateMutexW(None, true, w!("Local\\vermar-single-instance"));
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return true;
            }
            if let Ok(h) = handle {
                let _ = CloseHandle(h);
            }
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Obtiene el HWND (identificador de ventana de Windows) de una ventana de Slint.
pub fn hwnd_of(window: &slint::Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Estilo de "ventana de herramienta": no aparece en la barra de tareas ni en
/// Alt+Tab. Además:
/// - es una ventana "en capas" (`WS_EX_LAYERED`): Windows le aplica una
///   opacidad al componer la pantalla, sin redibujarla. Así se anima la
///   aparición y se da la ligera transparencia gratis;
/// - pide esquinas redondeadas y sombra a Windows 11.
pub fn style_as_popup(hwnd: HWND) {
    silence_beeps(hwnd);
    // SAFETY: solo cambiamos atributos de nuestra propia ventana.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let ex = (ex | WS_EX_TOOLWINDOW.0 as isize | WS_EX_LAYERED.0 as isize)
            & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        // Sin botones de la barra de título: con el fondo translúcido, el
        // DWM los dibujaría detrás (se veía una "×" arriba a la derecha).
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                GWL_STYLE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU,
            };
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let buttons = (WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) as isize;
            if style & buttons != 0 {
                SetWindowLongPtrW(hwnd, GWL_STYLE, style & !buttons);
            }
        }
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);

        // Una franja de 1 px de "marco" hace que el DWM dibuje la sombra de
        // las ventanas normales en una ventana sin bordes.
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of_val(&pref) as u32,
        );
    }
}

/// Para el menú del ícono: no sale en la barra de tareas ni en Alt+Tab, sin
/// los botones que Windows dibujaría detrás del fondo translúcido y sin tomar
/// nunca el foco (si no, se cerraría el cuadro de los íconos ocultos).
pub fn style_as_menu(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, WS_EX_NOACTIVATE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU,
    };
    // SAFETY: solo cambiamos atributos de nuestra propia ventana.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let on = (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize;
        let ex = (ex | on) & !(WS_EX_APPWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let buttons = (WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) as isize;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !buttons);
    }
}

/// Con `on`, la ventana existe y se dibuja, pero no se ve en la pantalla.
pub fn set_cloaked(hwnd: HWND, on: bool) {
    use windows::Win32::Graphics::Dwm::DWMWA_CLOAK;
    use windows::core::BOOL;
    let on = BOOL::from(on);
    // SAFETY: solo cambia un atributo de nuestra propia ventana.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &on as *const _ as *const _,
            std::mem::size_of_val(&on) as u32,
        );
    }
}

/// Muestra la ventana por encima de todas, sin darle el foco.
pub fn show_on_top(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOMOVE, SWP_SHOWWINDOW};
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
    // SAFETY: solo cambia la visibilidad y el orden de nuestra propia ventana.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
    }
}

pub fn hide_window(hwnd: HWND) {
    // SAFETY: solo cambia la visibilidad de nuestra propia ventana.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// El área sin la barra de tareas de la pantalla que contiene el punto:
/// (izquierda, arriba, derecha, abajo).
pub fn work_area_at(x: i32, y: i32) -> (i32, i32, i32, i32) {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: consultas de solo lectura sobre un monitor.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    let work = info.rcWork;
    (work.left, work.top, work.right, work.bottom)
}

/// Mientras viva, las ventanas de este hilo se muestran sin tomar el foco.
/// Winit activa las suyas al mostrarlas por primera vez.
pub struct NoActivate(HHOOK);

impl NoActivate {
    pub fn new() -> Option<Self> {
        unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            if code == HC_ACTION as i32 {
                // SAFETY: con HC_ACTION, `lparam` apunta a un CWPSTRUCT válido
                // y el de WM_WINDOWPOSCHANGING, a un WINDOWPOS que se puede
                // cambiar: Windows lo lee después de avisar.
                unsafe {
                    let msg = &*(lparam.0 as *const CWPSTRUCT);
                    if msg.message == WM_WINDOWPOSCHANGING {
                        (*(msg.lParam.0 as *mut WINDOWPOS)).flags |= SWP_NOACTIVATE;
                    }
                }
            }
            // SAFETY: lo demás sigue su camino.
            unsafe { CallNextHookEx(None, code, wparam, lparam) }
        }
        // SAFETY: gancho solo de este hilo; se quita en `drop`.
        unsafe { SetWindowsHookExW(WH_CALLWNDPROC, Some(proc), None, GetCurrentThreadId()) }
            .ok()
            .map(Self)
    }
}

impl Drop for NoActivate {
    fn drop(&mut self) {
        // SAFETY: gancho nuestro.
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

/// Lo que pasa mientras un menú está abierto.
#[derive(Clone, Copy)]
pub enum MenuInput {
    /// Clic fuera del menú.
    Outside,
    Escape,
    /// "up", "down", "left", "right" o "enter".
    Key(&'static str),
}

type Watched = (HWND, fn(MenuInput));

thread_local! {
    /// El menú que se está mostrando y a quién avisarle.
    static MENU_WATCH: Cell<Option<Watched>> = const { Cell::new(None) };
}

/// Vigila el teclado y el mouse por un menú que no tiene el foco, hasta que se
/// suelte. Las teclas del menú no le llegan a la ventana de atrás; los clics sí.
pub struct MenuWatch([Option<HHOOK>; 2]);

impl MenuWatch {
    pub fn new(hwnd: HWND, on_input: fn(MenuInput)) -> Self {
        MENU_WATCH.with(|w| w.set(Some((hwnd, on_input))));
        // SAFETY: ganchos atendidos por este hilo, que es el de la interfaz;
        // se quitan en `drop`.
        unsafe {
            let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
                .ok()
                .map(Into::into);
            Self([
                SetWindowsHookExW(WH_MOUSE_LL, Some(menu_mouse), module, 0).ok(),
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(menu_keys), module, 0).ok(),
            ])
        }
    }
}

impl Drop for MenuWatch {
    fn drop(&mut self) {
        MENU_WATCH.with(|w| w.set(None));
        for hook in self.0.iter().flatten() {
            // SAFETY: ganchos nuestros.
            let _ = unsafe { UnhookWindowsHookEx(*hook) };
        }
    }
}

/// Avisa después de soltar el gancho (Windows espera su respuesta).
fn menu_input(input: MenuInput) {
    if let Some((_, f)) = MENU_WATCH.with(Cell::get) {
        slint::Timer::single_shot(std::time::Duration::ZERO, move || f(input));
    }
}

unsafe extern "system" fn menu_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let down = [WM_LBUTTONDOWN, WM_RBUTTONDOWN, WM_MBUTTONDOWN];
    if code == HC_ACTION as i32
        && down.contains(&(wparam.0 as u32))
        && let Some((hwnd, _)) = MENU_WATCH.with(Cell::get)
    {
        // SAFETY: con HC_ACTION, `lparam` apunta a un MSLLHOOKSTRUCT válido.
        let at = unsafe { (*(lparam.0 as *const MSLLHOOKSTRUCT)).pt };
        if let Some((x, y, w, h)) = outer_rect(hwnd)
            && !((x..x + w).contains(&at.x) && (y..y + h).contains(&at.y))
        {
            menu_input(MenuInput::Outside);
        }
    }
    // SAFETY: el clic sigue su camino.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn menu_keys(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
    };
    // Con Alt es otro mensaje (WM_SYSKEYDOWN): esas no son del menú.
    if code == HC_ACTION as i32 && wparam.0 as u32 == WM_KEYDOWN {
        // SAFETY: con HC_ACTION, `lparam` apunta a un KBDLLHOOKSTRUCT válido.
        let vk = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
        let input = match VIRTUAL_KEY(vk as u16) {
            VK_ESCAPE => Some(MenuInput::Escape),
            VK_UP => Some(MenuInput::Key("up")),
            VK_DOWN => Some(MenuInput::Key("down")),
            VK_LEFT => Some(MenuInput::Key("left")),
            VK_RIGHT => Some(MenuInput::Key("right")),
            VK_RETURN => Some(MenuInput::Key("enter")),
            _ => None,
        };
        if let Some(input) = input {
            menu_input(input);
            return LRESULT(1);
        }
    }
    // SAFETY: lo demás sigue su camino.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// La última ventana al frente que no es de la barra de tareas ni de Vermar.
static LAST_APP: AtomicIsize = AtomicIsize::new(0);

/// ¿Es la barra de tareas o el cuadro de los íconos ocultos?
fn is_taskbar(hwnd: HWND) -> bool {
    let mut name = [0u16; 64];
    // SAFETY: consulta de solo lectura.
    let n = unsafe { GetClassNameW(hwnd, &mut name) }.max(0) as usize;
    matches!(
        String::from_utf16_lossy(&name[..n]).as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
    )
}

/// Otra ventana pasó al frente: se recuerda si es de una app.
pub fn note_foreground(raw: isize) {
    let hwnd = HWND(raw as *mut _);
    let mut process = 0;
    // SAFETY: consulta de solo lectura.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    if process != 0 && process != std::process::id() && !is_taskbar(hwnd) {
        LAST_APP.store(raw, Ordering::Relaxed);
    }
}

/// Si la barra de tareas tiene el foco (por el clic en el ícono), se lo
/// devuelve a la app de antes: así se cierra el cuadro de los íconos ocultos y
/// lo que se pegue llega a donde estabas. Devuelve si lo hizo.
pub fn leave_taskbar() -> bool {
    let last = HWND(LAST_APP.load(Ordering::Relaxed) as *mut _);
    // SAFETY: consulta de solo lectura.
    let usable = !last.is_invalid() && !unsafe { IsIconic(last) }.as_bool();
    usable && foreground_window().is_some_and(is_taskbar) && restore_focus(last)
}

/// Posición (en píxeles físicos) para una ventana de `width`×`height` píxeles
/// lógicos: centrada en horizontal y en vertical (dentro del área sin la barra
/// de tareas), en la pantalla donde está el mouse, como abre Raycast. Devuelve
/// también la escala de esa pantalla.
pub fn placement_near_cursor(width: f32, height: f32) -> (i32, i32, f32) {
    // SAFETY: consulta de solo lectura sobre el mouse y los monitores.
    let monitor = unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    };
    placement_on(monitor, width, height)
}

/// Como [`placement_near_cursor`], pero en la pantalla donde ya está `hwnd`
/// (para crecer o achicarse sin saltar a la pantalla del mouse).
pub fn placement_on_window_monitor(hwnd: HWND, width: f32, height: f32) -> (i32, i32, f32) {
    // SAFETY: consulta de solo lectura.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    placement_on(monitor, width, height)
}

/// Escala DPI de la pantalla donde vive `hwnd` (1.0 = 100 %, 1.25 = 125 %…).
pub fn monitor_scale(hwnd: HWND) -> f32 {
    // SAFETY: consulta de solo lectura sobre el monitor de la ventana.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let (mut dpi_x, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        dpi_x as f32 / 96.0
    }
}

/// Escala DPI de la pantalla que contiene el punto (`x`, `y`) en píxeles
/// físicos (o la más cercana).
pub fn monitor_scale_at(x: i32, y: i32) -> f32 {
    // SAFETY: consulta de solo lectura sobre un monitor.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let (mut dpi_x, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        dpi_x as f32 / 96.0
    }
}

/// Asigna a la ventana (barra de título y barra de tareas) los tamaños exactos
/// del ícono multi-resolución incrustado en el .exe (recurso 1), evitando que
/// Windows reescale un único PNG de 48 px y se vea borroso.
pub fn set_window_icon(hwnd: HWND) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, LoadImageW, SendMessageW,
        WM_SETICON,
    };
    use windows::core::PCWSTR;
    // SAFETY: carga recursos compartidos de ícono de nuestro ejecutable y los
    // asigna a la ventana con WM_SETICON.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let scale = monitor_scale(hwnd);
        let small = (16.0 * scale).round().max(16.0) as i32;
        let big = (32.0 * scale).round().max(32.0) as i32;
        let res = PCWSTR(std::ptr::without_provenance(1));
        if let Ok(h) = LoadImageW(
            Some(module.into()),
            res,
            IMAGE_ICON,
            small,
            small,
            LR_DEFAULTCOLOR | LR_SHARED,
        ) {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(h.0 as isize)),
            );
        }
        if let Ok(h) = LoadImageW(
            Some(module.into()),
            res,
            IMAGE_ICON,
            big,
            big,
            LR_DEFAULTCOLOR | LR_SHARED,
        ) {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(h.0 as isize)),
            );
        }
    }
}

fn placement_on(monitor: HMONITOR, width: f32, height: f32) -> (i32, i32, f32) {
    // SAFETY: consultas de solo lectura sobre un monitor.
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi_x, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let scale = dpi_x as f32 / 96.0;

        let work = info.rcWork; // área sin la barra de tareas
        let (w, h) = ((width * scale) as i32, (height * scale) as i32);
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top - h).max(0) / 2;
        (x, y, scale)
    }
}

/// Rectángulo exterior de una ventana (con su marco y la sombra invisible):
/// (x, y, ancho, alto) en píxeles físicos.
pub fn outer_rect(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT::default();
    // SAFETY: consulta de solo lectura sobre una ventana nuestra.
    unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
    Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
}

/// ¿Se ve al menos una parte razonable de este rectángulo en alguna pantalla?
/// (Una posición guardada puede quedar fuera si desconectas un monitor.)
pub fn rect_on_screen(x: i32, y: i32, w: i32) -> bool {
    // Basta con que la franja de la barra de título esté en alguna pantalla.
    let title = RECT {
        left: x + 40,
        top: y + 8,
        right: x + w.max(120) - 40,
        bottom: y + 40,
    };
    // SAFETY: consulta de solo lectura.
    unsafe { !MonitorFromRect(&title, MONITOR_DEFAULTTONULL).is_invalid() }
}

/// Centra una ventana ya visible en el área de trabajo de su pantalla. Usa el
/// borde que se ve (con la barra de título y sin la sombra invisible), así
/// queda centrada de verdad aunque tenga marco.
pub fn center_visible(hwnd: HWND) {
    // SAFETY: consultas sobre una ventana nuestra y un movimiento sin cambiar
    // su tamaño ni su orden.
    unsafe {
        let mut visible = RECT::default();
        let mut outer = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut visible as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
            || GetWindowRect(hwnd, &mut outer).is_err()
        {
            return;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let work = info.rcWork;
        let (w, h) = (visible.right - visible.left, visible.bottom - visible.top);
        let x = work.left + (work.right - work.left - w).max(0) / 2;
        let y = work.top + (work.bottom - work.top - h).max(0) / 2;
        // La sombra invisible queda fuera del borde visible: se compensa.
        let _ = SetWindowPos(
            hwnd,
            None,
            x - (visible.left - outer.left),
            y - (visible.top - outer.top),
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// ¿La ventana tiene el estilo "en capas"? (winit lo quita al mostrarla).
/// Quita el botón de la barra de tareas que Windows le pone a la ventana si
/// se mostró antes de tener el estilo de [`style_as_popup`] (winit la muestra
/// con sus propios estilos). Windows decide el botón al mostrar la ventana,
/// así que se oculta y se vuelve a mostrar, sin activarla (sigue invisible:
/// su opacidad está en 0 hasta que termina de abrirse).
/// Sin el "ding" de Windows: cuando una tecla le llega a Windows como atajo
/// de menú (`SC_KEYMENU`) y la ventana no tiene menú, suena. Winit se lo
/// deja a Windows, así que se corta aquí antes (la ventana no tiene menú
/// que abrir de todas formas).
pub fn silence_beeps(hwnd: HWND) {
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{SC_KEYMENU, WM_SYSCOMMAND};

    unsafe extern "system" fn proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_SYSCOMMAND && (wparam.0 & 0xFFF0) == SC_KEYMENU as usize {
            return LRESULT(0);
        }
        // SAFETY: lo demás sigue a winit, como si no hubiera nada en medio.
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    // SAFETY: subclase de nuestra propia ventana, en su mismo hilo. Con el
    // mismo id, llamarla otra vez solo la reemplaza.
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(proc), 0x5645_524D, 0);
    }
}

pub fn drop_taskbar_button(hwnd: HWND) {
    // SAFETY: solo cambia la visibilidad de nuestra propia ventana.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = ShowWindow(hwnd, SW_SHOWNA);
    }
}

pub fn is_layered(hwnd: HWND) -> bool {
    // SAFETY: lectura de un atributo de nuestra propia ventana.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize != 0 }
}

/// Con `on`, los clics y el mouse pasan a lo que hay debajo de la ventana
/// (para tenerla "guardada", invisible, sin que estorbe).
pub fn set_click_through(hwnd: HWND, on: bool) {
    // SAFETY: solo cambia un atributo de nuestra propia ventana.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let flag = WS_EX_TRANSPARENT.0 as isize;
        let new = if on { ex | flag } else { ex & !flag };
        if new != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
        }
    }
}

/// Mueve y cambia el tamaño de la ventana (rectángulo exterior, en píxeles
/// físicos), sin activarla.
pub fn set_rect(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER};
    // SAFETY: solo mueve nuestra propia ventana.
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Pone o quita el estilo "en capas" (`WS_EX_LAYERED`), necesario para
/// cambiar la opacidad de una ventana normal con [`set_alpha`].
pub fn set_layered(hwnd: HWND, on: bool) {
    // SAFETY: solo cambia un atributo de nuestra propia ventana.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let flag = WS_EX_LAYERED.0 as isize;
        let new = if on { ex | flag } else { ex & !flag };
        if new != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
            if on {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
        }
    }
}

/// Opacidad de la ventana (0 = invisible, 255 = opaca).
pub fn set_alpha(hwnd: HWND, alpha: u8) {
    // SAFETY: solo cambia un atributo de nuestra propia ventana.
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
}

/// Lleva la ventana al frente con foco de teclado.
/// Dice si quedó al frente.
pub fn focus(hwnd: HWND) -> bool {
    // Windows solo deja robar el foco al proceso que recibió la última
    // entrada del usuario. Con la tecla Windows (que se queda el gancho) eso
    // no siempre cuenta, sobre todo la primera vez que se abre la ventana.
    // Entonces se manda la tecla muda de Vermar y se vuelve a pedir: con eso
    // Windows lo permite. Como último recurso nos unimos un instante a la
    // cola de entrada de la ventana que está al frente; ojo, eso hacía que
    // se perdieran las teclas escritas justo después de abrir.
    // SAFETY: llamadas Win32 sobre nuestra ventana y la que está al frente;
    // la unión de colas se deshace siempre.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() == hwnd {
            crate::boottrace::mark("foco: directo");
            return true;
        }
        crate::hotkey::send_silent_key();
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() == hwnd {
            crate::boottrace::mark("foco: con tecla muda");
            return true;
        }
        crate::boottrace::mark("foco: con AttachThreadInput");
        let current = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(current, None);
        let ours = GetCurrentThreadId();
        let attached =
            theirs != 0 && theirs != ours && AttachThreadInput(ours, theirs, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(ours, theirs, false);
        }
        GetForegroundWindow() == hwnd
    }
}

/// Ventana que tiene el foco ahora mismo (si hay alguna).
pub fn foreground_window() -> Option<HWND> {
    // SAFETY: consulta de solo lectura.
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_invalid()).then_some(hwnd)
}

/// Devuelve el foco a `hwnd` si la ventana sigue existiendo. Funciona porque
/// en ese momento la ventana activa es la nuestra. Dice si lo logró.
pub fn restore_focus(hwnd: HWND) -> bool {
    // SAFETY: IsWindow y SetForegroundWindow aceptan cualquier HWND.
    unsafe { IsWindow(Some(hwnd)).as_bool() && SetForegroundWindow(hwnd).as_bool() }
}

/// Simula Ctrl+C en la ventana que tenga el foco (para leer lo
/// seleccionado). Antes espera a que sueltes las teclas del atajo (si
/// siguiera apretado Shift, por ejemplo, llegaría Ctrl+Shift+C). Espera:
/// no llamar desde la interfaz.
pub fn send_ctrl_c() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_C, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    let held = || {
        [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            // SAFETY: solo consulta el estado de una tecla.
            .any(|vk| unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000 != 0)
    };
    let start = std::time::Instant::now();
    while held() && start.elapsed() < std::time::Duration::from_millis(1500) {
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    send_ctrl_and(VK_C);
}

/// Simula Ctrl+V en la ventana que tenga el foco.
pub fn send_ctrl_v() {
    send_ctrl_and(VK_V);
}

/// Simula Ctrl + `letter`.
fn send_ctrl_and(letter: VIRTUAL_KEY) {
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    };
    let inputs = [
        key(VK_CONTROL, false),
        key(letter, false),
        key(letter, true),
        key(VK_CONTROL, true),
    ];
    // SAFETY: SendInput solo lee el arreglo que le pasamos.
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// ¿Windows usa el tema claro en las apps? (Configuración > Personalización > Colores.)
pub fn system_light_theme() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let mut value = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: lee un DWORD del registro del usuario en `value`.
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        );
    }
    value != 0
}

/// Barra de título oscura o clara (la de Windows, en ventanas con marco como
/// la de ajustes).
pub fn set_dark_title_bar(hwnd: HWND, dark: bool) {
    use windows::Win32::Graphics::Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE;
    let value: u32 = dark as u32;
    // SAFETY: solo cambia un atributo de nuestra propia ventana.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Elige una carpeta y sigue con `then`.
pub fn pick_folder_then(owner: Option<HWND>, then: impl FnOnce(String) + Send + 'static) {
    if let Some(folder) = pick_folder(owner) {
        then(folder);
    }
}

/// Elige una imagen y sigue con `then`.
pub fn pick_image_then(owner: Option<HWND>, then: impl FnOnce(String) + Send + 'static) {
    if let Some(image) = pick_image(owner) {
        then(image);
    }
}

/// Diálogo de Windows para elegir una carpeta. `None` si se cancela.
pub fn pick_folder(owner: Option<HWND>) -> Option<String> {
    pick_path(owner, true)
}

/// Diálogo de Windows para elegir un archivo. `None` si se cancela.
pub fn pick_file(owner: Option<HWND>) -> Option<String> {
    pick_path(owner, false)
}

fn pick_path(owner: Option<HWND>, folder: bool) -> Option<String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree,
    };
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    // SAFETY: protocolo COM estándar en el hilo de la interfaz; el texto que
    // devuelve GetDisplayName se copia y se libera.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        let mut options = options | FOS_FORCEFILESYSTEM;
        if folder {
            options |= FOS_PICKFOLDERS;
        }
        dialog.SetOptions(options).ok()?;
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path
    }
}

/// Diálogo de Windows para elegir uno o varios archivos (o carpetas). Vacío
/// si se cancela.
pub fn pick_paths(owner: Option<HWND>, many: bool, folders: bool) -> Vec<String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree,
    };
    use windows::Win32::UI::Shell::{
        FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog,
        IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    let pick = || -> windows::core::Result<Vec<String>> {
        // SAFETY: protocolo COM estándar en el hilo de la interfaz; los textos
        // que devuelve GetDisplayName se copian y se liberan.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
            if many {
                options |= FOS_ALLOWMULTISELECT;
            }
            if folders {
                options |= FOS_PICKFOLDERS;
            }
            dialog.SetOptions(options)?;
            dialog.Show(owner)?;
            let items = dialog.GetResults()?;
            let mut out = Vec::new();
            for i in 0..items.GetCount()? {
                let name = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                out.extend(name.to_string().ok());
                CoTaskMemFree(Some(name.0 as *const _));
            }
            Ok(out)
        }
    };
    pick().unwrap_or_default()
}

/// Muestra un archivo en el Explorador.
pub fn reveal(path: &str) {
    use std::os::windows::process::CommandExt;
    // Explorer necesita las comillas exactamente así: /select,"ruta".
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.replace('/', "\\").replace('"', "")))
        .spawn();
}

/// Manda archivos a la papelera. `false` si no se pudo.
pub fn trash(paths: &[String]) -> bool {
    use windows::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        SHFILEOPSTRUCTW, SHFileOperationW,
    };
    // Solo rutas completas: Windows no manda las otras a la papelera, las borra.
    let paths: Vec<&String> =
        paths.iter().filter(|p| std::path::Path::new(p).is_absolute()).collect();
    if paths.is_empty() {
        return false;
    }
    // Una lista de textos terminados en cero, y otro cero al final.
    let mut list: Vec<u16> = Vec::new();
    for path in paths {
        list.extend(path.replace('/', "\\").encode_utf16().filter(|c| *c != 0));
        list.push(0);
    }
    list.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(list.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    // SAFETY: la lista vive hasta que termina la llamada.
    unsafe { SHFileOperationW(&mut operation) == 0 && !operation.fAnyOperationsAborted.as_bool() }
}

/// El programa (su archivo .exe) dueño de una ventana.
pub fn program_of(hwnd: HWND) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    let mut process = 0;
    let mut name = [0u16; 1024];
    let mut length = name.len() as u32;
    // SAFETY: consulta de solo lectura; el proceso se cierra al terminar.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let found = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(name.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        found.ok()?;
    }
    Some(String::from_utf16_lossy(&name[..length as usize]))
}

/// Un momento (segundos desde 1970; `None` es ahora) en la hora de aquí:
/// `(año, mes, día, hora, minuto)`.
pub fn local_time(unix: Option<i64>) -> (i64, i64, i64, i64, i64) {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::SystemInformation::GetLocalTime;
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let convert = |unix: i64| -> Option<SYSTEMTIME> {
        // FILETIME cuenta de a 100 ns desde 1601.
        let ticks = unix.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
        let file_time = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        // SAFETY: solo convierten fechas entre estructuras que les pasamos.
        unsafe {
            FileTimeToSystemTime(&file_time, &mut utc).ok()?;
            SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
        }
        Some(local)
    };
    // SAFETY: GetLocalTime solo lee el reloj del sistema.
    let time = unix.and_then(convert).unwrap_or_else(|| unsafe { GetLocalTime() });
    let n = |v: u16| v as i64;
    (n(time.wYear), n(time.wMonth), n(time.wDay), n(time.wHour), n(time.wMinute))
}

/// Cuánto lleva el PC sin que nadie toque el teclado ni el mouse.
pub fn idle_time() -> std::time::Duration {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` es válido y dice su tamaño.
    let ms = unsafe {
        if GetLastInputInfo(&mut info).as_bool() {
            GetTickCount().wrapping_sub(info.dwTime)
        } else {
            0
        }
    };
    std::time::Duration::from_millis(ms.into())
}

/// Bytes libres en el disco de `dir`.
pub fn free_space(dir: &std::path::Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut free = 0u64;
    // SAFETY: la ruta y el número viven durante la llamada.
    unsafe {
        GetDiskFreeSpaceExW(
            &windows::core::HSTRING::from(dir.as_os_str()),
            Some(&mut free),
            None,
            None,
        )
    }
    .ok()?;
    Some(free)
}

/// Memoria propia de Vermar en bytes: el "conjunto de trabajo privado", lo
/// que muestra el Administrador de tareas en la columna Memoria.
pub fn private_memory() -> Option<usize> {
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: le pasamos una estructura de su mismo tamaño para que la llene.
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
        .ok()?;
    }
    Some(counters.PrivateWorkingSetSize)
}

/// Esquinas redondeadas y sombra de Windows 11 para una ventana sin marco
/// normal (la de notas: sí aparece en la barra de tareas).
pub fn style_rounded(hwnd: HWND) {
    // SAFETY: solo cambiamos atributos de nuestra propia ventana.
    unsafe {
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of_val(&pref) as u32,
        );
    }
}

/// Fondo translúcido con desenfoque, como el de Raycast: lo que haya
/// detrás se ve borroso a través de las partes semitransparentes de la
/// ventana. Usa el "acento" de composición de Windows (el mismo que usan
/// los lanzadores sin marco), que funciona en ventanas sin barra de título;
/// el fondo del sistema (Mica/acrílico de DWM) no las pinta.
pub fn set_acrylic(hwnd: HWND, dark: bool) {
    use std::ffi::c_void;
    use windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{BOOL, s};

    #[repr(C)]
    struct AccentPolicy {
        state: i32,
        flags: i32,
        gradient: u32,
        animation: i32,
    }
    #[repr(C)]
    struct CompositionData {
        attribute: i32,
        data: *mut c_void,
        size: usize,
    }
    type SetCompositionAttribute = unsafe extern "system" fn(HWND, *mut CompositionData) -> BOOL;
    // WCA_ACCENT_POLICY = 19; ACCENT_ENABLE_BLURBEHIND = 3.
    const ACCENT_POLICY: i32 = 19;
    const BLUR_BEHIND: i32 = 3;
    // DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (el borde y la sombra en oscuro).
    const DARK_MODE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);

    // SAFETY: la función se busca por nombre en user32 (existe desde Windows
    // 7; si no está, no se hace nada) y recibe estructuras de su tamaño que
    // viven durante la llamada.
    unsafe {
        let dark = BOOL::from(dark);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of_val(&dark) as u32,
        );
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
            return;
        };
        let Some(proc) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else {
            return;
        };
        let set: SetCompositionAttribute = std::mem::transmute(proc);
        let mut accent = AccentPolicy {
            state: BLUR_BEHIND,
            flags: 0,
            gradient: 0,
            animation: 0,
        };
        let mut data = CompositionData {
            attribute: ACCENT_POLICY,
            data: &mut accent as *mut AccentPolicy as *mut c_void,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        let _ = set(hwnd, &mut data);
    }
}

/// Empieza a mover la ventana con el mouse, como si se arrastrara su barra de
/// título. `edge` (1..8, ver `ui/notes.slint`) la redimensiona por ese borde.
pub fn start_window_drag(hwnd: HWND, edge: Option<u8>) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::WindowsAndMessaging::{
        HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
        HTTOPRIGHT, PostMessageW, WM_NCLBUTTONDOWN,
    };
    let hit = match edge {
        Some(1) => HTLEFT,
        Some(2) => HTRIGHT,
        Some(3) => HTTOP,
        Some(4) => HTTOPLEFT,
        Some(5) => HTTOPRIGHT,
        Some(6) => HTBOTTOM,
        Some(7) => HTBOTTOMLEFT,
        Some(8) => HTBOTTOMRIGHT,
        _ => HTCAPTION,
    };
    // SAFETY: mensajes a nuestra propia ventana. Windows se encarga del
    // arrastre (con su bucle propio) al recibir WM_NCLBUTTONDOWN.
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = ReleaseCapture();
        let lparam = ((pt.y as u32 & 0xffff) << 16) | (pt.x as u32 & 0xffff);
        let _ = PostMessageW(
            Some(hwnd),
            WM_NCLBUTTONDOWN,
            WPARAM(hit as usize),
            LPARAM(lparam as isize),
        );
    }
}

/// Quita la barra de título de Windows y deja el resto del marco: la ventana
/// conserva su sombra y sus esquinas redondeadas. La barra la dibuja la
/// ventana misma (ver `ui/settings.slint`) y la arrastra con
/// [`start_window_drag`]. Es lo que hacen, p. ej., Windows Terminal o Raycast.
///
/// Es para la ventana de ajustes, que tiene un tamaño fijo: no se agranda,
/// no se achica y no se maximiza (Slint ya le quita a Windows el borde para
/// redimensionar y el botón de maximizar, porque su mínimo es su máximo).
pub fn remove_title_bar(hwnd: HWND) {
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::Win32::UI::WindowsAndMessaging::{SWP_FRAMECHANGED, SWP_NOMOVE};
    // SAFETY: engancha nuestro procedimiento a nuestra propia ventana (el
    // subclassing de comctl32 se suelta solo al destruirla) y le pide a
    // Windows que vuelva a medir el marco.
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(title_bar_proc), 0x7C5E, 0);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

unsafe extern "system" fn title_bar_proc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Shell::DefSubclassProc;
    use windows::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, GetClientRect, HTCLIENT, NCCALCSIZE_PARAMS, WM_GETMINMAXINFO,
        WM_NCCALCSIZE, WM_NCHITTEST,
    };
    // SAFETY: mensajes de nuestra ventana; `lparam` es lo que Windows dice
    // para cada mensaje (en WM_NCCALCSIZE con wparam=1, un NCCALCSIZE_PARAMS).
    unsafe {
        match msg {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let top = params.rgrc[0].top;
                // Windows calcula el marco normal (con la barra de título)…
                let result = DefSubclassProc(hwnd, msg, wparam, lparam);
                // …y se le quita solo la barra: arriba, el contenido empieza
                // en el borde de la ventana.
                params.rgrc[0].top = top;
                // A los lados y abajo Windows deja además una línea visible: el
                // contenido la cubre, para que el rojo del botón de cerrar
                // llegue hasta el borde.
                let line = visible_border(hwnd);
                params.rgrc[0].left -= line;
                params.rgrc[0].right += line;
                params.rgrc[0].bottom += line;
                result
            }
            // winit limita el tamaño al de Slint más una barra de título que
            // la ventana ya no tiene: la ventana quedaría más alta de la
            // cuenta. El tamaño lo pone Vermar (ver `settings::open`), así que
            // aquí van los límites de Windows.
            WM_GETMINMAXINFO => DefWindowProcW(hwnd, msg, wparam, lparam),
            WM_NCHITTEST => {
                let x = (lparam.0 & 0xffff) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
                // Lo de adentro es de la ventana. (Windows cree que arriba
                // sigue su barra y respondería "botón cerrar" donde están los
                // nuestros: se le gana antes de preguntarle.)
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                let mut inside = POINT { x, y };
                let _ = ScreenToClient(hwnd, &mut inside);
                let in_client = inside.x >= client.left
                    && inside.x < client.right
                    && inside.y >= client.top
                    && inside.y < client.bottom;
                if in_client {
                    LRESULT(HTCLIENT as isize)
                } else {
                    DefSubclassProc(hwnd, msg, wparam, lparam)
                }
            }
            _ => DefSubclassProc(hwnd, msg, wparam, lparam),
        }
    }
}

/// Grosor (en píxeles) de la línea que Windows deja alrededor de una ventana
/// con marco: 1, o más en pantallas con mucha escala.
fn visible_border(hwnd: HWND) -> i32 {
    use windows::Win32::Graphics::Dwm::DWMWA_VISIBLE_FRAME_BORDER_THICKNESS;
    let mut line = 0u32;
    // SAFETY: consulta de solo lectura sobre una ventana nuestra.
    let read = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_VISIBLE_FRAME_BORDER_THICKNESS,
            &mut line as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
    };
    // En Windows 10 no existe: la línea es siempre de 1.
    if read.is_ok() { line.clamp(1, 4) as i32 } else { 1 }
}

/// Tamaño del interior de una ventana, en píxeles físicos.
pub fn client_size(hwnd: HWND) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    // SAFETY: consulta de solo lectura sobre una ventana nuestra.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r) }.ok()?;
    Some((r.right, r.bottom))
}

/// Pide cerrar la ventana como la ✕ de Windows (pasa por su
/// `on_close_requested`).
pub fn request_close(hwnd: HWND) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    // SAFETY: un mensaje a nuestra propia ventana.
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Alto (en píxeles lógicos) del área de trabajo de la pantalla de `hwnd`.
pub fn work_area_height(hwnd: HWND) -> f32 {
    // SAFETY: consultas de solo lectura sobre un monitor.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi_x, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        (info.rcWork.bottom - info.rcWork.top) as f32 / (dpi_x as f32 / 96.0)
    }
}

/// Idioma de la interfaz de Windows. Si es español devuelve [`Lang::Es`];
/// para inglés o cualquier otro idioma usa [`Lang::En`] como respaldo.
pub fn system_language() -> vermar_core::Lang {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    // PRIMARYLANGID son los 10 bits bajos (0x0A = español).
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x03FF;
    if primary == 0x0A {
        vermar_core::Lang::Es
    } else {
        vermar_core::Lang::En
    }
}

/// La moneda (código ISO, p. ej. "COP") del país elegido en Windows
/// (Configuración > Hora e idioma > Región). `None` si no tiene una.
pub fn region_currency() -> Option<String> {
    use windows::Win32::Globalization::{GEO_CURRENCYCODE, GetGeoInfoEx, GetUserDefaultGeoName};
    use windows::core::PCWSTR;
    // El país ("CO") y la moneda ("COP"), cada uno terminado en 0.
    let mut region = [0u16; 16];
    let mut code = [0u16; 16];
    // SAFETY: Windows escribe como mucho lo que mide cada arreglo.
    let written = unsafe {
        if GetUserDefaultGeoName(&mut region) <= 0 {
            return None;
        }
        GetGeoInfoEx(PCWSTR(region.as_ptr()), GEO_CURRENCYCODE, Some(&mut code))
    };
    let len = usize::try_from(written).ok()?.min(code.len());
    let code = String::from_utf16_lossy(&code[..len]);
    let code = code.trim_end_matches('\0');
    // "XXX" es "sin moneda".
    (code.len() == 3 && code != "XXX" && code.chars().all(|c| c.is_ascii_uppercase()))
        .then(|| code.to_string())
}

/// Diálogo de Windows para elegir una imagen. `None` si se cancela.
pub fn pick_image(owner: Option<HWND>) -> Option<String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    // SAFETY: protocolo COM estándar en el hilo de la interfaz; el texto que
    // devuelve GetDisplayName se copia y se libera.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)
            .ok()?;
        let filter_name = windows::core::HSTRING::from(vermar_core::t("Imágenes", "Images"));
        let dialog_title =
            windows::core::HSTRING::from(vermar_core::t("Insertar imagen", "Insert image"));
        let filters = [COMDLG_FILTERSPEC {
            pszName: windows::core::PCWSTR(filter_name.as_ptr()),
            pszSpec: w!("*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.svg;*.webp"),
        }];
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.SetTitle(&dialog_title);
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path
    }
}

/// Pinta la barra de título con los colores del tema: fondo `caption` y texto
/// `text`, en RGBA de 0 a 1, y quita la línea del borde (alrededor del rojo del
/// botón de cerrar se veía como un espacio). Windows 11 lo permite; en Windows
/// 10 no hace nada (queda la barra clara u oscura normal).
pub fn set_title_bar_colors(hwnd: HWND, caption: [f32; 4], text: [f32; 4]) {
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_NONE, DWMWA_TEXT_COLOR,
    };
    // COLORREF: 0x00BBGGRR.
    let colorref = |c: [f32; 4]| -> u32 {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        b(c[0]) | (b(c[1]) << 8) | (b(c[2]) << 16)
    };
    for (attr, value) in [
        (DWMWA_CAPTION_COLOR, colorref(caption)),
        (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE),
        (DWMWA_TEXT_COLOR, colorref(text)),
    ] {
        // SAFETY: solo cambia un atributo de nuestra propia ventana.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                attr,
                &value as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}
