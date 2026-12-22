//! Atajos globales y aviso de "otra ventana tomó el foco".
//!
//! Todo se escucha en un hilo propio con un bucle de mensajes de Windows
//! (`GetMessageW`), casi siempre dormido. Los atajos se registran *en ese
//! hilo* (Windows los asocia al hilo que los registra), así que para
//! cambiarlos sin reiniciar se le mandan órdenes con [`send`].
//!
//! La tecla Windows sola (`"Win"`, como "Replace Start Menu" de Raycast) no
//! se puede registrar con `RegisterHotKey`: se escucha con un gancho de
//! teclado de bajo nivel (ver [`win_hook`]).

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::LRESULT;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VkKeyScanW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EVENT_SYSTEM_FOREGROUND, GetMessageW, HHOOK, MSG, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, WH_KEYBOARD, WINEVENT_OUTOFCONTEXT, WM_APP, WM_HOTKEY, WM_TIMER,
};

/// Lo que este hilo le avisa al resto de la app.
pub enum Event {
    /// Se presionó el atajo principal. Incluye el instante, para medir la apertura.
    Hotkey(Instant),
    /// Se presionó el atajo de un resultado (su clave, p. ej. `apps:…`).
    Item(String),
    /// Otra ventana pasó a primer plano (su HWND como número).
    ForegroundChanged(isize),
    /// Resultado de cambiar el atajo principal.
    MainRegistered(Result<(), String>),
}

/// Órdenes para el hilo de atajos.
pub enum Command {
    /// Registrar este atajo principal (o ninguno: `None` lo suspende, p. ej.
    /// mientras se graba uno nuevo en la ventana de ajustes).
    SetMain(Option<Hotkey>),
    /// Reemplazar los atajos de resultados.
    SetItems(Vec<(Hotkey, String)>),
}

/// El atajo principal usa uno de estos dos ids: para cambiarlo se registra
/// el nuevo con el otro id y solo entonces se suelta el viejo. Así, si el
/// nuevo falla, el viejo sigue funcionando.
const MAIN_IDS: [i32; 2] = [1, 2];
const ITEM_BASE: i32 = 100;
const WM_COMMANDS: u32 = WM_APP + 7;
/// El gancho de la tecla Windows avisa con este mensaje (el aviso se hace
/// fuera del gancho, que tiene que contestar rápido).
const WM_WIN_ALONE: u32 = WM_APP + 8;
/// El gancho anota en el registro de arranque qué hizo con la tecla Windows
/// (se escribe fuera del gancho, por lo mismo).
const WM_TRACE: u32 = WM_APP + 9;
/// Cada cuánto se reinstala el gancho de la tecla Windows (ver `refresh_hook`):
/// durante el primer minuto (arranque del PC) más seguido para recuperarse al
/// instante si Windows lo quitó; luego cada 30 s.
const EARLY_HOOK_REFRESH_MS: u32 = 3_000;
const HOOK_REFRESH_MS: u32 = 30_000;
const EARLY_FOR: Duration = Duration::from_secs(60);
const TIMER_REFRESH: usize = 1;
const VK_LWIN: u32 = 0x5B;
const VK_RWIN: u32 = 0x5C;

/// Un atajo ya traducido a lo que entiende `RegisterHotKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: HOT_KEY_MODIFIERS,
    pub vk: u32,
}

impl Hotkey {
    /// Convierte un texto como `"Alt+|"` o `"Ctrl+Shift+Space"` en un atajo.
    ///
    /// Para teclas de símbolo (como `|`) le preguntamos a Windows qué tecla
    /// física lo produce con la distribución de teclado actual. Así funciona
    /// igual en teclado latinoamericano, español o de EE. UU.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut modifiers = MOD_NOREPEAT; // no repetir si se mantiene presionado
        let mut vk = None;
        // `rsplit_once` separa la última tecla: así "Ctrl++" funciona.
        let (mods, key) = match text.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None => text.rsplit_once('+').unwrap_or(("", text)),
        };
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            modifiers |= match m.trim().to_ascii_lowercase().as_str() {
                "alt" => MOD_ALT,
                "ctrl" | "control" => MOD_CONTROL,
                "shift" | "mayús" => MOD_SHIFT,
                "win" | "super" => MOD_WIN,
                other => return Err(format!("modificador desconocido: {other}")),
            };
        }
        let key = key.trim();
        let named = match key.to_ascii_lowercase().as_str() {
            "space" | "espacio" => Some(0x20),
            "enter" => Some(0x0D),
            "tab" => Some(0x09),
            "esc" | "escape" => Some(0x1B),
            "backspace" => Some(0x08),
            "delete" | "supr" => Some(0x2E),
            "insert" => Some(0x2D),
            "home" | "inicio" => Some(0x24),
            "end" | "fin" => Some(0x23),
            "pageup" | "repág" => Some(0x21),
            "pagedown" | "avpág" => Some(0x22),
            "up" => Some(0x26),
            "down" => Some(0x28),
            "left" => Some(0x25),
            "right" => Some(0x27),
            // La tecla Windows sola (sin otra tecla): ver `is_win_alone`.
            "win" | "super" if mods.trim().is_empty() => Some(VK_LWIN),
            k if k.len() >= 2 && k.starts_with('f') => k[1..]
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=24).contains(n))
                .map(|n| 0x6F + n),
            _ => None,
        };
        if let Some(code) = named {
            vk = Some(code);
        } else if let Some(c) = single_char(key) {
            // SAFETY: VkKeyScanW solo lee la distribución de teclado actual.
            let res = unsafe { VkKeyScanW(c as u16) };
            if res == -1 {
                return Err(format!("ninguna tecla produce '{c}' en este teclado"));
            }
            vk = Some((res as u16 & 0xFF) as u32);
            let shift_state = (res as u16 >> 8) & 0xFF;
            if shift_state & 1 != 0 {
                modifiers |= MOD_SHIFT;
            }
        }
        match vk {
            Some(vk) => Ok(Self { modifiers, vk }),
            None => Err(format!("tecla desconocida: {key}")),
        }
    }

    /// ¿Es la tecla Windows sola (presionarla y soltarla, como el menú Inicio)?
    pub fn is_win_alone(&self) -> bool {
        self.vk == VK_LWIN
            && self.modifiers.0 & (MOD_ALT.0 | MOD_CONTROL.0 | MOD_SHIFT.0 | MOD_WIN.0) == 0
    }

    /// ¿Es una tecla de función (F1–F24)? Esas pueden usarse sin modificador.
    pub fn is_function_key(&self) -> bool {
        (0x70..=0x87).contains(&self.vk)
    }

    /// ¿Tiene Ctrl, Alt o Win? (Shift solo no basta: chocaría al escribir.)
    pub fn has_modifier(&self) -> bool {
        self.modifiers.0 & (MOD_ALT.0 | MOD_CONTROL.0 | MOD_WIN.0) != 0
    }
}

/// Valida un atajo escrito por el usuario. Devuelve el mensaje de error.
pub fn validate(text: &str) -> Result<Hotkey, String> {
    let h = Hotkey::parse(text)?;
    if !h.has_modifier() && !h.is_function_key() && !h.is_win_alone() {
        return Err("El atajo necesita Ctrl, Alt o Win (salvo las teclas F1–F24)".into());
    }
    Ok(h)
}

/// ¿Está libre la combinación? La prueba registrándola un instante. Ojo: los
/// atajos que ya registró Vermar cuentan como ocupados.
pub fn is_available(h: &Hotkey) -> bool {
    if h.is_win_alone() {
        // Es un gancho de teclado: no hay que pedírsela a nadie.
        return true;
    }
    // SAFETY: registrar y soltar un atajo en este hilo, con un id propio.
    unsafe {
        if RegisterHotKey(None, 0xBEEF, h.modifiers, h.vk).is_ok() {
            let _ = UnregisterHotKey(None, 0xBEEF);
            true
        } else {
            false
        }
    }
}

fn single_char(s: &str) -> Option<char> {
    let mut chars = s.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

/// Función que recibe los eventos del hilo del atajo (y del de foco).
type Sink = Arc<dyn Fn(Event) + Send + Sync>;

thread_local! {
    // La función de aviso vive en el hilo que la usa. `SetWinEventHook` llama a
    // una función "suelta" (sin contexto), así que la guardamos aquí para que
    // `on_foreground` la encuentre.
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
    /// Atajos de resultados registrados: id → clave.
    static ITEMS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Atajo principal registrado ahora: (id, atajo).
    static MAIN: RefCell<Option<(i32, Hotkey)>> = const { RefCell::new(None) };
    /// El gancho de la tecla Windows, si el atajo principal es "Win".
    static WIN_HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
}

static FOREGROUND_STARTED: AtomicBool = AtomicBool::new(false);

/// Registra el atajo principal en este hilo (la tecla Windows sola, con el
/// gancho de teclado).
fn register_main(id: i32, h: Hotkey) -> windows::core::Result<()> {
    if h.is_win_alone() {
        let hook = win_hook::install()?;
        WIN_HOOK.with(|w| w.set(Some(hook)));
        WIN_IS_HOTKEY.store(true, Ordering::Relaxed);
        Ok(())
    } else {
        // SAFETY: registrar un atajo de este hilo.
        unsafe { RegisterHotKey(None, id, h.modifiers, h.vk) }
    }
}

/// Vuelve a instalar el gancho de la tecla Windows (cada `HOOK_REFRESH_MS`).
/// Si Windows lo quitó porque una vez no contestó a tiempo (al encender el
/// PC), así vuelve a funcionar solo; no hay forma de saber si lo quitó.
fn refresh_hook() {
    let Some(old) = WIN_HOOK.with(|w| w.get()) else {
        return;
    };
    // Nunca con la tecla Windows presionada (se perdería a medias).
    if !win_hook::idle() {
        return;
    }
    if let Ok(new) = win_hook::install() {
        WIN_HOOK.with(|w| w.set(Some(new)));
        win_hook::uninstall(old);
    }
}

/// Suelta el atajo principal que registró [`register_main`].
fn unregister_main(id: i32, h: Hotkey) {
    if h.is_win_alone() {
        WIN_IS_HOTKEY.store(false, Ordering::Relaxed);
        if let Some(hook) = WIN_HOOK.with(|w| w.take()) {
            win_hook::uninstall(hook);
        }
    } else {
        // SAFETY: soltar un atajo de este hilo.
        let _ = unsafe { UnregisterHotKey(None, id) };
    }
}

static THREAD_ID: AtomicU32 = AtomicU32::new(0);
/// ¿El atajo principal activo es la tecla Windows sola? (Lo mira el gancho
/// de las ventanas de Vermar, que vive en otro hilo.)
static WIN_IS_HOTKEY: AtomicBool = AtomicBool::new(false);
/// La tecla muda (sin uso en ninguna app) que evita que Windows abra Inicio.
const MASK_VK: u32 = 0xE8;
static PENDING: Mutex<Vec<Command>> = Mutex::new(Vec::new());

/// Manda una orden al hilo de atajos (se procesa en ese hilo).
pub fn send(command: Command) {
    PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(command);
    let id = THREAD_ID.load(Ordering::Relaxed);
    if id != 0 {
        // SAFETY: solo despierta al hilo; los datos van en PENDING.
        let _ = unsafe { PostThreadMessageW(id, WM_COMMANDS, WPARAM(0), LPARAM(0)) };
    }
}

fn emit(event: Event) {
    SINK.with(|s| {
        if let Some(f) = &*s.borrow() {
            f(event);
        }
    });
}

/// Arranca el hilo del atajo. `sink` se llama (en ese hilo) con cada evento.
/// Devuelve error si el atajo ya está tomado por otra aplicación.
///
/// El aviso de cambio de ventana activa (`SetWinEventHook`) corre en un hilo
/// aparte para que las tormentas de ventanas al encender el PC nunca frenen el
/// gancho de teclado de bajo nivel (`WH_KEYBOARD_LL`).
pub fn spawn(hotkey: Hotkey, sink: impl Fn(Event) + Send + Sync + 'static) -> Result<(), String> {
    let sink: Sink = Arc::new(sink);
    let fg_sink = sink.clone();
    // Canal de un solo uso para saber si el registro funcionó.
    let (tx, rx) = std::sync::mpsc::channel();
    thread::Builder::new()
        .name("hotkey".into())
        .spawn(move || {
            // SAFETY: llamadas Win32 normales desde el mismo hilo que recibe los mensajes.
            unsafe {
                // Prioridad máxima, `THREAD_ID` y `SINK` listos *antes* de
                // instalar `WH_KEYBOARD_LL`, para entrar a `GetMessageW` en
                // microsegundos sin riesgo de que Windows quite el gancho.
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                THREAD_ID.store(GetCurrentThreadId(), Ordering::Relaxed);
                SINK.with(|s| *s.borrow_mut() = Some(sink));
                // Atajos de cada resultado ya encolados antes de instalar el gancho.
                run_commands();
                if let Err(e) = register_main(MAIN_IDS[0], hotkey) {
                    let _ = tx.send(Err(format!(
                        "no se pudo registrar el atajo (¿otra app ya lo usa?): {e}"
                    )));
                    return;
                }
                MAIN.with(|m| *m.borrow_mut() = Some((MAIN_IDS[0], hotkey)));
                let started = Instant::now();
                let mut slow_timer = false;
                SetTimer(None, TIMER_REFRESH, EARLY_HOOK_REFRESH_MS, None);
                let _ = tx.send(Ok(()));

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    match msg.message {
                        WM_HOTKEY if MAIN_IDS.contains(&(msg.wParam.0 as i32)) => {
                            emit(Event::Hotkey(Instant::now()));
                        }
                        WM_HOTKEY => {
                            let index = msg.wParam.0 as i32 - ITEM_BASE;
                            let key = ITEMS.with(|k| k.borrow().get(index as usize).cloned());
                            if let Some(key) = key {
                                emit(Event::Item(key));
                            }
                        }
                        WM_COMMANDS => run_commands(),
                        WM_WIN_ALONE => emit(Event::Hotkey(Instant::now())),
                        WM_TRACE => crate::boottrace::mark(match msg.wParam.0 {
                            win_hook::TRACE_HELD => "tecla Windows: presionada (para Vermar)",
                            win_hook::TRACE_MODIFIER => {
                                "tecla Windows: con Ctrl/Alt/Shift presionado (para Windows)"
                            }
                            _ => "tecla Windows: soltada sola (abrir)",
                        }),
                        WM_TIMER => {
                            refresh_hook();
                            if !slow_timer && started.elapsed() >= EARLY_FOR {
                                slow_timer = true;
                                SetTimer(None, TIMER_REFRESH, HOOK_REFRESH_MS, None);
                            }
                        }
                        _ => {}
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    let result = rx.recv().map_err(|e| e.to_string())?;
    if result.is_ok() && !FOREGROUND_STARTED.swap(true, Ordering::AcqRel) {
        let _ = thread::Builder::new()
            .name("foreground".into())
            .spawn(move || {
                SINK.with(|s| *s.borrow_mut() = Some(fg_sink));
                // SAFETY: gancho fuera de contexto atendido en su propio bucle de mensajes.
                unsafe {
                    let _hook = SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        None,
                        Some(on_foreground),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    );
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                }
            });
    }
    result
}

/// Procesa las órdenes pendientes (en el hilo de atajos).
fn run_commands() {
    let commands = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    for command in commands {
        // SAFETY: (des)registrar atajos de este mismo hilo.
        unsafe {
            match command {
                Command::SetMain(None) => {
                    // Suspender (p. ej. mientras se graba un atajo nuevo).
                    if let Some((id, h)) = MAIN.with(|m| m.borrow_mut().take()) {
                        unregister_main(id, h);
                    }
                }
                Command::SetMain(Some(h)) => {
                    let current = MAIN.with(|m| *m.borrow());
                    if current.is_some_and(|(_, c)| c == h) {
                        emit(Event::MainRegistered(Ok(())));
                        continue;
                    }
                    // Primero el nuevo (con el id libre); el viejo se suelta
                    // solo si el nuevo quedó registrado.
                    let id = match current {
                        Some((old, _)) if old == MAIN_IDS[0] => MAIN_IDS[1],
                        _ => MAIN_IDS[0],
                    };
                    if register_main(id, h).is_ok() {
                        if let Some((old, old_h)) = current {
                            unregister_main(old, old_h);
                        }
                        MAIN.with(|m| *m.borrow_mut() = Some((id, h)));
                        emit(Event::MainRegistered(Ok(())));
                    } else {
                        emit(Event::MainRegistered(Err(
                            "otra aplicación ya usa esa combinación".to_string(),
                        )));
                    }
                }
                Command::SetItems(items) => {
                    let old = ITEMS.with(|k| k.borrow().len());
                    for i in 0..old {
                        let _ = UnregisterHotKey(None, ITEM_BASE + i as i32);
                    }
                    let mut keys = Vec::new();
                    // La tecla Windows sola es solo para abrir Vermar.
                    for (h, key) in items.into_iter().filter(|(h, _)| !h.is_win_alone()) {
                        let id = ITEM_BASE + keys.len() as i32;
                        // Si otra app ya lo usa, simplemente no se registra.
                        if RegisterHotKey(None, id, h.modifiers, h.vk).is_ok() {
                            keys.push(key);
                        }
                    }
                    ITEMS.with(|k| *k.borrow_mut() = keys);
                }
            }
        }
    }
}

unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    emit(Event::ForegroundChanged(hwnd.0 as isize));
}

/// Manda la tecla muda de Vermar (sin uso en ninguna app). Sirve para que
/// Windows deje a Vermar tomar el foco (ver `win::focus`).
pub fn send_silent_key() {
    win_hook::mask_start_menu();
}

/// Respaldo para las ventanas de Vermar (el launcher, Ajustes, Notas, la
/// bienvenida): llamar una vez desde el hilo de la interfaz, que es el dueño
/// de todas.
///
/// Justo después de que una ventana de Vermar toma el foco, Windows no llama
/// al gancho de bajo nivel con la primera tecla: si era Win, le llegaba a la
/// ventana y Windows abría Inicio o el buscador al soltarla. Este gancho de
/// las ventanas la atrapa ahí: al presionarla manda la tecla muda (Windows ya
/// no abre Inicio) y al soltarla hace lo mismo que el atajo.
pub fn install_window_fallback() {
    // SAFETY: un gancho solo de este hilo; Windows llama a `window_key` en
    // este mismo hilo cuando una de sus ventanas saca un mensaje de teclado.
    unsafe {
        let _ = SetWindowsHookExW(WH_KEYBOARD, Some(window_key), None, GetCurrentThreadId());
    }
}

thread_local! {
    /// ¿La tecla Windows se presionó en una ventana de Vermar (sin pasar por
    /// el gancho de bajo nivel) y sin otra tecla después?
    static WIN_IN_WINDOW: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "system" fn window_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // HC_ACTION (0): el mensaje se está sacando de la cola.
    if code == 0 && (lparam.0 as u32) & 0x8000_0000 == 0 {
        crate::boottrace::mark("tecla: llegó a la ventana");
    }
    if code == 0 && WIN_IS_HOTKEY.load(Ordering::Relaxed) {
        let vk = wparam.0 as u32;
        let flags = lparam.0 as u32;
        let up = flags & 0x8000_0000 != 0;
        let repeat = flags & 0x4000_0000 != 0;
        if vk == VK_LWIN || vk == VK_RWIN {
            if !up {
                if !repeat {
                    win_hook::mask_start_menu();
                    WIN_IN_WINDOW.with(|w| w.set(true));
                }
            } else if WIN_IN_WINDOW.with(|w| w.replace(false)) {
                let thread = THREAD_ID.load(Ordering::Relaxed);
                // SAFETY: solo avisa al hilo de atajos, como el gancho de bajo nivel.
                let _ = unsafe { PostThreadMessageW(thread, WM_WIN_ALONE, WPARAM(0), LPARAM(0)) };
            }
            // La ventana no necesita ver la tecla Windows.
            return LRESULT(1);
        }
        if vk == MASK_VK {
            // La tecla muda que manda Vermar: no cuenta como otra tecla.
            return LRESULT(1);
        }
        if !up {
            // Otra tecla en medio: era una combinación, no la tecla sola.
            WIN_IN_WINDOW.with(|w| w.set(false));
        }
    }
    // SAFETY: pasar el mensaje al siguiente gancho, como pide Windows.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// La tecla Windows sola como atajo, con un gancho de teclado de bajo nivel
/// (vive en el hilo de atajos, que ya tiene su bucle de mensajes).
///
/// Vermar se queda con la tecla Windows apenas se presiona, y Windows no se
/// entera todavía:
/// - Si se suelta sola, se abre Vermar. Windows nunca la vio, así que no
///   puede abrir Inicio ni el buscador (no hay que "engañarlo" con teclas
///   falsas, que en algunas versiones de Windows 11 no basta).
/// - Si mientras está presionada llega otra tecla (Win+E, Win+D,
///   Win+Shift+S…), se le entrega a Windows la tecla Windows y luego esa
///   tecla, en orden: la combinación funciona como siempre.
/// - Win+L no se puede simular (Windows lo bloquea): se bloquea el equipo
///   directamente.
/// - Con Ctrl, Alt o Shift ya presionados no es "sola": pasa sin tocarla.
///
/// Al cambiar el atajo, el gancho se quita (ver `unregister_main`) y la
/// tecla Windows vuelve a ser solo de Windows.
mod win_hook {
    use std::cell::Cell;
    use std::sync::atomic::Ordering;

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Shutdown::LockWorkStation;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_MENU,
        VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, PostThreadMessageW,
        SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
        WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    use super::{THREAD_ID, VK_LWIN, VK_RWIN, WM_TRACE, WM_WIN_ALONE};

    /// Lo que el gancho anota en el registro de arranque (ver `WM_TRACE`).
    pub const TRACE_HELD: usize = 1;
    pub const TRACE_MODIFIER: usize = 2;
    pub const TRACE_OPEN: usize = 3;

    fn trace(what: usize) {
        let thread = THREAD_ID.load(Ordering::Relaxed);
        // SAFETY: solo deja un mensaje en la cola del hilo de atajos.
        let _ = unsafe { PostThreadMessageW(thread, WM_TRACE, WPARAM(what), LPARAM(0)) };
    }

    /// ¿La tecla Windows está suelta? (Así se puede reinstalar el gancho.)
    pub fn idle() -> bool {
        STATE.with(|s| s.get()) == State::Idle
    }

    /// Marca de las teclas que manda Vermar (para no verlas como del usuario).
    const MARK: usize = 0x5645_524D; // "VERM"
    const VK_L: u32 = 0x4C;

    /// En qué va la tecla Windows.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        /// Suelta.
        Idle,
        /// Presionada, y Vermar se la guardó (Windows no la vio). Lleva la
        /// tecla (izquierda o derecha) y su código de escaneo.
        Held { vk: u32, scan: u32 },
        /// Presionada y ya entregada a Windows (es una combinación).
        Passed,
        /// Se usó para Win+L: al soltarla, Windows tampoco la ve.
        Swallow,
    }

    thread_local! {
        static STATE: Cell<State> = const { Cell::new(State::Idle) };
    }

    pub fn install() -> windows::core::Result<HHOOK> {
        STATE.with(|s| s.set(State::Idle));
        // SAFETY: un gancho de este hilo; Windows llama a `proc` en este
        // mismo hilo mientras atiende su bucle de mensajes.
        unsafe {
            let module = GetModuleHandleW(None)?;
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), Some(module.into()), 0)
        }
    }

    /// Manda una tecla muda (0xE8, sin uso) mientras la tecla Windows está
    /// presionada: así Windows lo toma como una combinación y no abre Inicio
    /// al soltarla. Lleva la marca de Vermar, así el gancho la deja pasar.
    pub fn mask_start_menu() {
        let key = |up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(super::MASK_VK as u16),
                    wScan: 0,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: MARK,
                },
            },
        };
        // SAFETY: SendInput solo lee el arreglo que le pasamos.
        unsafe {
            SendInput(
                &[key(false), key(true)],
                std::mem::size_of::<INPUT>() as i32,
            )
        };
    }

    pub fn uninstall(hook: HHOOK) {
        // Si se quita con la tecla guardada, Windows nunca la vio presionada:
        // su "soltar" llegará sola y no hace nada.
        STATE.with(|s| s.set(State::Idle));
        // SAFETY: el gancho lo instaló este hilo.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
    }

    fn held(vk: VIRTUAL_KEY) -> bool {
        // SAFETY: solo lee el estado del teclado.
        unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 }
    }

    /// Una tecla presionada (con su código de escaneo, como la real).
    fn key_down(vk: u32, scan: u32, extended: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk as u16),
                    wScan: scan as u16,
                    dwFlags: if extended {
                        KEYEVENTF_EXTENDEDKEY
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: MARK,
                },
            },
        }
    }

    unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: con code >= 0, `lparam` es un KBDLLHOOKSTRUCT (dice Windows).
        unsafe {
            let pass = || CallNextHookEx(None, code, wparam, lparam);
            if code < 0 {
                return pass();
            }
            let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if info.dwExtraInfo == MARK {
                return pass();
            }
            let is_win = info.vkCode == VK_LWIN || info.vkCode == VK_RWIN;
            let msg = wparam.0 as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            let state = STATE.with(|s| s.get());
            let set = |s: State| STATE.with(|c| c.set(s));

            if is_win && down {
                return match state {
                    // La repetición de la tecla mantenida.
                    State::Held { .. } | State::Swallow => LRESULT(1),
                    State::Passed => pass(),
                    State::Idle => {
                        if held(VK_CONTROL) || held(VK_MENU) || held(VK_SHIFT) {
                            // Ctrl+Win, Alt+Win…: no es nuestra.
                            set(State::Passed);
                            trace(TRACE_MODIFIER);
                            pass()
                        } else {
                            set(State::Held {
                                vk: info.vkCode,
                                scan: info.scanCode,
                            });
                            trace(TRACE_HELD);
                            LRESULT(1)
                        }
                    }
                };
            }
            if is_win && up {
                set(State::Idle);
                return match state {
                    State::Held { .. } => {
                        // Sola: se abre Vermar y Windows no ve nada.
                        trace(TRACE_OPEN);
                        let thread = THREAD_ID.load(Ordering::Relaxed);
                        let _ = PostThreadMessageW(thread, WM_WIN_ALONE, WPARAM(0), LPARAM(0));
                        LRESULT(1)
                    }
                    State::Swallow => LRESULT(1),
                    State::Passed | State::Idle => pass(),
                };
            }
            if down && let State::Held { vk, scan } = state {
                if info.vkCode == VK_L {
                    // Win+L: Windows no deja simularlo, así que bloqueamos aquí.
                    set(State::Swallow);
                    let _ = LockWorkStation();
                    return LRESULT(1);
                }
                // Una combinación: primero la tecla Windows y después esta,
                // en orden, como si Vermar no hubiera estado.
                set(State::Passed);
                let extended = info.flags.0 & LLKHF_EXTENDED.0 != 0;
                let inputs = [
                    key_down(vk, scan, true),
                    key_down(info.vkCode, info.scanCode, extended),
                ];
                SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
                return LRESULT(1);
            }
            pass()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Prueba de verdad con atajos globales (F21–F23 con Ctrl+Alt+Shift, que
    /// nadie usa): cambiar el atajo libera el viejo; si el nuevo está ocupado,
    /// el viejo se conserva.
    #[test]
    fn cambia_el_atajo_en_vivo_y_conserva_el_anterior_si_falla() {
        let a = Hotkey::parse("Ctrl+Alt+Shift+F21").unwrap();
        let b = Hotkey::parse("Ctrl+Alt+Shift+F22").unwrap();
        let c = Hotkey::parse("Ctrl+Alt+Shift+F23").unwrap();
        if !is_available(&a) || !is_available(&b) || !is_available(&c) {
            return; // alguna combinación está tomada en este equipo: no se puede probar
        }
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        spawn(a, move |event| {
            if let Event::MainRegistered(result) = event {
                let _ = tx.lock().unwrap().send(result);
            }
        })
        .unwrap();
        assert!(!is_available(&a), "A quedó registrado al arrancar");

        // Cambio a B: B ocupado por Vermar, A liberado.
        send(Command::SetMain(Some(b)));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), Ok(()));
        assert!(!is_available(&b));
        assert!(is_available(&a), "el atajo viejo se liberó");

        // C lo tiene "otra app" (este hilo): el cambio falla y B sigue activo.
        unsafe { RegisterHotKey(None, 0x4321, c.modifiers, c.vk).unwrap() };
        send(Command::SetMain(Some(c)));
        assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap().is_err());
        assert!(!is_available(&b), "el atajo anterior se conservó");
        unsafe {
            let _ = UnregisterHotKey(None, 0x4321);
        }
        send(Command::SetMain(None));
    }

    #[test]
    fn lee_atajos() {
        let h = Hotkey::parse("Ctrl+Shift+Space").unwrap();
        assert_eq!(h.vk, 0x20);
        assert!(h.has_modifier());
        assert_eq!(Hotkey::parse("F9").unwrap().vk, 0x78);
        assert!(Hotkey::parse("Ctrl+Patata").is_err());
        assert!(Hotkey::parse("Hiper+K").is_err());
        assert!(Hotkey::parse("Win").unwrap().is_win_alone());
        assert!(!Hotkey::parse("Win+K").unwrap().is_win_alone());
    }

    #[test]
    fn valida_que_tenga_modificador() {
        assert!(validate("K").is_err());
        assert!(validate("Shift+K").is_err());
        assert!(validate("F9").is_ok());
        assert!(validate("Ctrl+Alt+K").is_ok());
        assert!(validate("Win").is_ok());
    }
}
