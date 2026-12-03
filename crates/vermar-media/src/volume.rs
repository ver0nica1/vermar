//! Volumen de Spotify en el mezclador de volumen de Windows.
//!
//! Spotify tiene su propio control de volumen, pero solo se puede mover
//! desde fuera con la API web y una cuenta Premium. El mezclador de Windows
//! (Configuración > Sonido > Mezclador de volumen) sí deja cambiar el de cada
//! app, sin cuenta: es lo que se usa aquí. Se cambian todas las sesiones de
//! audio de Spotify del dispositivo de salida predeterminado.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{Interface, PWSTR};

/// ¿El proceso `pid` es Spotify? (por el nombre de su .exe).
fn is_spotify(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: se abre el proceso solo para leer su nombre y se cierra al final.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        ok && String::from_utf16_lossy(&buf[..len as usize])
            .to_lowercase()
            .ends_with("\\spotify.exe")
    }
}

/// Los controles de volumen de las sesiones de audio de Spotify. Vacío si
/// Spotify no está sonando por la salida predeterminada (Windows crea la
/// sesión cuando la app empieza a reproducir).
fn spotify_volumes() -> Vec<ISimpleAudioVolume> {
    // SAFETY: llamadas COM sobre objetos que viven durante la función; el hilo
    // que llama ya inició COM (el hilo de Spotify de este crate).
    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return Vec::new();
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return Vec::new();
        };
        let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return Vec::new();
        };
        let Ok(sessions) = manager.GetSessionEnumerator() else {
            return Vec::new();
        };
        let count = sessions.GetCount().unwrap_or(0);
        (0..count)
            .filter_map(|i| sessions.GetSession(i).ok())
            .filter_map(|s| s.cast::<IAudioSessionControl2>().ok())
            .filter(|s| s.GetProcessId().is_ok_and(is_spotify))
            .filter_map(|s| s.cast::<ISimpleAudioVolume>().ok())
            .collect()
    }
}

/// El volumen de Spotify (0.0 a 1.0), si suena.
pub fn get() -> Option<f32> {
    let volumes = spotify_volumes();
    // SAFETY: lectura sobre un control válido.
    volumes
        .first()
        .and_then(|v| unsafe { v.GetMasterVolume() }.ok())
}

/// Pone el volumen de Spotify (0.0 a 1.0). `Err` con un mensaje para mostrar.
pub fn set(level: f32) -> Result<(), String> {
    let volumes = spotify_volumes();
    if volumes.is_empty() {
        return Err("Spotify no está sonando (pon algo y vuelve a intentar)".into());
    }
    let level = level.clamp(0.0, 1.0);
    for v in &volumes {
        // SAFETY: escritura sobre un control válido.
        unsafe { v.SetMasterVolume(level, std::ptr::null()) }
            .map_err(|e| format!("No se pudo cambiar el volumen: {e}"))?;
    }
    Ok(())
}
