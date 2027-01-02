//! La CPU que se está usando y la prioridad de Vermar, en Windows.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetSystemTimes;

/// (tiempo ocioso, tiempo total) de la CPU desde que arrancó Windows.
pub fn times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: solo lee contadores del sistema en variables nuestras.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let value = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // El tiempo de núcleo ya incluye el ocioso.
    Some((value(idle), value(kernel) + value(user)))
}

/// Al encender el PC arrancan decenas de programas en los mismos segundos, y
/// Vermar hacía fila con todos: lo que normalmente tarda 0,2 s tardaba 20.
/// Con `on`, sus hilos pasan primero; sin él, vuelve a la prioridad normal.
/// Vermar trabaja muy poco, así que no le quita nada apreciable a los demás
/// (y los programas que abre no heredan esta prioridad).
pub fn boost(on: bool) {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass,
    };
    let class = if on {
        HIGH_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    // SAFETY: solo cambia la prioridad de este mismo proceso.
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), class) };
}

/// Pide traer del disco todo `vermar.exe` de una vez. Windows lo va leyendo
/// de a pedacitos, a medida que se usa cada parte, y con el disco ocupado
/// (al encender el PC) cada pedacito hace su propia fila.
pub fn prefetch_exe() {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{PrefetchVirtualMemory, WIN32_MEMORY_RANGE_ENTRY};
    use windows::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
    use windows::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: se pregunta dónde está cargado nuestro propio .exe y se le pasa
    // ese rango a Windows, que solo lo lee. Si falla, todo sigue como antes.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let mut info = MODULEINFO::default();
        let size = size_of::<MODULEINFO>() as u32;
        if GetModuleInformation(GetCurrentProcess(), module, &mut info, size).is_ok() {
            let range = WIN32_MEMORY_RANGE_ENTRY {
                VirtualAddress: info.lpBaseOfDll,
                NumberOfBytes: info.SizeOfImage as usize,
            };
            let _ = PrefetchVirtualMemory(GetCurrentProcess(), &[range], 0);
        }
    }
}

/// Baja la prioridad de un hilo auxiliar (extracción de íconos, registro,
/// sincronización del arranque…) para que nunca compita con la interfaz ni con
/// el gancho del teclado aunque el proceso tenga `HIGH_PRIORITY_CLASS`.
pub fn set_background_thread() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: solo cambia la prioridad de este mismo hilo.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Pide a Windows que no "frene" a Vermar para ahorrar energía. Windows
/// baja la velocidad de los procesos que no tienen una ventana a la vista, y
/// Vermar pasa casi todo el tiempo así; justo cuando lo abres tiene que
/// responder al instante. Mientras espera no usa la CPU, así que no gasta más.
pub fn no_power_throttling() {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: le pasa a Windows una estructura nuestra, con su tamaño.
    let _ = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
}
