//! Lo que se le pregunta a Windows: qué procesos hay, cuánta memoria y CPU
//! usan, cómo se llama la app de cada `.exe`, y cerrarlos.

use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, PROCESS_VM_READ,
    QueryFullProcessImageNameW, TerminateProcess,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GW_OWNER, GetClassNameW, GetWindow, GetWindowThreadProcessId,
    IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

/// Procesos del sistema que no se muestran: cerrarlos cuelga o reinicia Windows
/// (o la sesión), y no son "apps" que uno quiera cerrar.
const HIDDEN: &[&str] = &[
    "csrss.exe",
    "smss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "logonui.exe",
    "conhost.exe",
    "registry",
    "memory compression",
    "secure system",
    "system",
];

/// Un proceso, tal como lo vio la última muestra.
#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: u32,
    /// Nombre del `.exe` ("brave.exe").
    pub exe: String,
    /// Ruta completa, si Windows la deja leer.
    pub path: Option<String>,
    /// Memoria privada en bytes (la columna "Memoria" del Administrador de tareas).
    pub memory: Option<u64>,
    /// Tiempo de CPU acumulado (en unidades de 100 ns), para calcular el %.
    pub cpu_time: Option<u64>,
    /// Proceso que lo abrió (puede que ya no exista).
    pub parent: u32,
    /// Cuándo arrancó (FILETIME), para no confundir al padre con otro
    /// proceso que heredó su número después de que él se cerró.
    pub created: Option<u64>,
}

/// Los procesos de la sesión del usuario (los de otros usuarios y los de
/// Windows en la sesión 0 no se pueden cerrar sin ser administrador).
pub fn list() -> Vec<Proc> {
    let mut out = Vec::new();
    // SAFETY: instantánea de solo lectura; cada handle abierto se cierra.
    unsafe {
        let me = GetCurrentProcessId();
        let mut my_session = 0u32;
        let _ = ProcessIdToSessionId(me, &mut my_session);
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
        while ok {
            let pid = entry.th32ProcessID;
            let exe = wide_to_string(&entry.szExeFile);
            let mut session = u32::MAX;
            let same_session =
                ProcessIdToSessionId(pid, &mut session).is_ok() && session == my_session;
            if pid > 4
                && pid != me
                && same_session
                && !HIDDEN.iter().any(|h| exe.eq_ignore_ascii_case(h))
            {
                out.push(inspect(pid, exe, entry.th32ParentProcessID));
            }
            ok = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

/// Ruta, memoria y CPU de un proceso (lo que se pueda leer).
fn inspect(pid: u32, exe: String, parent: u32) -> Proc {
    let mut proc = Proc {
        pid,
        exe,
        path: None,
        memory: None,
        cpu_time: None,
        parent,
        created: None,
    };
    // SAFETY: el handle se cierra al final; los búferes son de su tamaño.
    unsafe {
        // La memoria pide además VM_READ; con apps elevadas eso falla y
        // nos quedamos sin memoria, pero con ruta y CPU.
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            false,
            pid,
        )
        .or_else(|_| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid));
        let Ok(handle) = handle else {
            return proc;
        };
        proc.path = image_path(handle);
        proc.memory = private_memory(handle);
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        if GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user).is_ok() {
            proc.cpu_time = Some(filetime(kernel) + filetime(user));
            proc.created = Some(filetime(created));
        }
        let _ = CloseHandle(handle);
    }
    proc
}

unsafe fn image_path(handle: HANDLE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `len` dice cuánto cabe en `buf`; Windows lo cambia por lo escrito.
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

unsafe fn private_memory(handle: HANDLE) -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: la estructura tiene el tamaño que dice `cb`.
    unsafe {
        GetProcessMemoryInfo(
            handle,
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
        .ok()?;
    }
    Some(counters.PrivateWorkingSetSize as u64)
}

fn filetime(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

fn wide_to_string(wide: &[u16]) -> String {
    let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..len])
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Nombre de la app según el `.exe` ("Brave Browser"), o `None`.
/// Se guarda en `cache` porque leerlo cuesta (abre el archivo).
pub fn description(path: &str, cache: &mut HashMap<String, Option<String>>) -> Option<String> {
    if let Some(found) = cache.get(path) {
        return found.clone();
    }
    let found = read_description(path);
    cache.insert(path.to_string(), found.clone());
    found
}

fn read_description(path: &str) -> Option<String> {
    let wide = to_wide(path);
    // SAFETY: el bloque de versión se lee en un búfer del tamaño que pide
    // Windows, y los punteros que devuelve VerQueryValueW apuntan dentro de él.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wide.as_ptr()), None, size, block.as_mut_ptr().cast()).ok()?;

        // Idioma y página de códigos del primer recurso de texto.
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let mut lang = (0x0409u16, 0x04B0u16); // inglés (EE. UU.), Unicode
        if VerQueryValueW(
            block.as_ptr().cast(),
            w!("\\VarFileInfo\\Translation"),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            && len >= 4
        {
            let pair = ptr.cast::<u16>();
            lang = (*pair, *pair.add(1));
        }
        let key = to_wide(&format!(
            "\\StringFileInfo\\{:04x}{:04x}\\FileDescription",
            lang.0, lang.1
        ));
        if !VerQueryValueW(
            block.as_ptr().cast(),
            PCWSTR(key.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            || len == 0
        {
            return None;
        }
        let chars = std::slice::from_raw_parts(ptr.cast::<u16>(), len as usize);
        let text = wide_to_string(chars).trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// Le pide a las ventanas de esos procesos que se cierren (como la ✕): la app
/// puede preguntar si guardar. Devuelve cuántas ventanas avisó.
///
/// Las apps de la Tienda (Calculadora, Fotos…) no tienen ventana propia: las
/// dibuja dentro de un marco el proceso `ApplicationFrameHost`. Para esas se
/// cierra el marco que contiene una ventana del proceso.
pub fn close_windows(pids: &[u32]) -> usize {
    struct State<'a> {
        pids: &'a [u32],
        count: usize,
        /// Para la búsqueda dentro de un marco de app de la Tienda.
        found: bool,
    }
    unsafe fn pid_of(hwnd: HWND) -> u32 {
        let mut pid = 0u32;
        // SAFETY: solo lee el proceso dueño de la ventana.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid
    }
    unsafe extern "system" fn child(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` es el `State` de `each`, vivo durante la búsqueda.
        unsafe {
            let state = &mut *(data.0 as *mut State);
            if state.pids.contains(&pid_of(hwnd)) {
                state.found = true;
                return false.into(); // listo, no seguir buscando
            }
        }
        true.into()
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` es el `State` que le pasamos a EnumWindows abajo.
        unsafe {
            let state = &mut *(data.0 as *mut State);
            // Solo las ventanas principales: visibles y sin dueño.
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if !IsWindowVisible(hwnd).as_bool() || owned {
                return true.into();
            }
            let mine = state.pids.contains(&pid_of(hwnd)) || {
                let mut class = [0u16; 64];
                let len = GetClassNameW(hwnd, &mut class) as usize;
                String::from_utf16_lossy(&class[..len]) == "ApplicationFrameWindow" && {
                    state.found = false;
                    let _ = EnumChildWindows(Some(hwnd), Some(child), data);
                    state.found
                }
            };
            if mine && PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok() {
                state.count += 1;
            }
        }
        true.into()
    }
    let mut state = State {
        pids,
        count: 0,
        found: false,
    };
    // SAFETY: los callbacks solo usan `state` mientras duran las búsquedas.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut state as *mut State as isize));
    }
    state.count
}

/// Nombre de la clase de una ventana.
unsafe fn class_of(hwnd: HWND) -> String {
    let mut class = [0u16; 64];
    // SAFETY: solo lee el nombre de la clase.
    let len = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    String::from_utf16_lossy(&class[..len])
}

/// Procesos que tienen alguna ventana principal visible. Las apps de la
/// Tienda cuentan por la ventana que llevan dentro de su marco. Los demás
/// están "en segundo plano" (p. ej. solo con su ícono en la bandeja).
pub fn pids_with_windows() -> HashSet<u32> {
    unsafe extern "system" fn child(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` es el conjunto de `each`, vivo durante la búsqueda.
        unsafe {
            let set = &mut *(data.0 as *mut HashSet<u32>);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            set.insert(pid);
        }
        true.into()
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` es el conjunto que le pasamos a EnumWindows abajo.
        unsafe {
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if !IsWindowVisible(hwnd).as_bool() || owned {
                return true.into();
            }
            let set = &mut *(data.0 as *mut HashSet<u32>);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            set.insert(pid);
            if class_of(hwnd) == "ApplicationFrameWindow" {
                let _ = EnumChildWindows(Some(hwnd), Some(child), data);
            }
        }
        true.into()
    }
    let mut set = HashSet::new();
    // SAFETY: los callbacks solo usan `set` mientras dura la búsqueda.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut set as *mut HashSet<u32> as isize));
    }
    set
}

/// Para apps sin ventana visible (las de la bandeja): les pide que se cierren
/// mandando WM_CLOSE a sus ventanas ocultas, sin forzar nada.
/// Muchas se cierran así; las que no, siguen abiertas (y se pueden forzar).
/// Devuelve a cuántas ventanas se les pidió.
pub fn close_hidden_windows(pids: &[u32]) -> usize {
    struct State<'a> {
        pids: &'a [u32],
        /// (ventana, tiene dueño)
        found: Vec<(HWND, bool)>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` es el `State` que le pasamos a EnumWindows abajo.
        unsafe {
            let state = &mut *(data.0 as *mut State);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if !state.pids.contains(&pid) {
                return true.into();
            }
            // Las ventanas del teclado (IME) de cada hilo no son de la app.
            let class = class_of(hwnd);
            if class == "IME" || class == "MSCTFIME UI" {
                return true.into();
            }
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            state.found.push((hwnd, owned));
        }
        true.into()
    }
    let mut state = State {
        pids,
        found: Vec::new(),
    };
    // SAFETY: el callback solo usa `state` mientras dura la búsqueda.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut state as *mut State as isize));
    }
    // Primero las que tienen dueño: muchas apps (p. ej. las de .NET) cuelgan
    // su ventana principal oculta de otra ventana suya, y si la dueña se
    // cierra antes, se lleva a la principal sin que alcance a leer el pedido.
    state.found.sort_by_key(|&(_, owned)| !owned);
    state
        .found
        .into_iter()
        // SAFETY: solo deja un mensaje en la cola de esa ventana.
        .filter(|&(hwnd, _)| {
            unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
        })
        .count()
}

/// Termina esos procesos a la fuerza. Devuelve (cerrados, sin permiso).
pub fn terminate(pids: &[u32]) -> (usize, usize) {
    let (mut done, mut denied) = (0, 0);
    for &pid in pids {
        // SAFETY: el handle se cierra enseguida.
        unsafe {
            match OpenProcess(PROCESS_TERMINATE, false, pid) {
                Ok(handle) => {
                    if TerminateProcess(handle, 1).is_ok() {
                        done += 1;
                    } else {
                        denied += 1;
                    }
                    let _ = CloseHandle(handle);
                }
                // Ya no existe (cerró solo) o no hay permiso (app elevada).
                Err(e) if e.code().0 as u32 == 0x8007_0005 => denied += 1,
                Err(_) => {}
            }
        }
    }
    (done, denied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_ve_a_si_mismo_no() {
        // La lista no incluye a Vermar (este proceso) ni los de Windows.
        let procs = list();
        let me = unsafe { GetCurrentProcessId() };
        assert!(procs.iter().all(|p| p.pid != me));
        assert!(
            procs
                .iter()
                .all(|p| !p.exe.eq_ignore_ascii_case("csrss.exe"))
        );
        assert!(!procs.is_empty(), "debería ver al menos el explorador");
    }

    #[test]
    fn lee_el_nombre_de_una_app() {
        let mut cache = HashMap::new();
        let notepad = r"C:\Windows\System32\notepad.exe";
        if std::path::Path::new(notepad).exists() {
            assert!(description(notepad, &mut cache).is_some());
            assert!(cache.contains_key(notepad));
        }
    }
}
