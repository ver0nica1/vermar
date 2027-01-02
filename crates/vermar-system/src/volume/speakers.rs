//! El control de volumen de Windows.

use vermar_core::{i18n, t};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};

/// El control de la salida que está en uso (parlantes, audífonos…). Se pide
/// cada vez: la salida puede cambiar mientras Vermar está abierto.
fn endpoint() -> Result<IAudioEndpointVolume, String> {
    thread_local! {
        /// COM se prepara una vez por hilo (en el de la interfaz ya lo está,
        /// y entonces esto no cambia nada).
        static COM: () = unsafe {
            // SAFETY: se puede llamar de más; solo cuenta cuántas veces.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        };
    }
    COM.with(|_| ());
    // SAFETY: llamadas COM sobre objetos que viven durante la función.
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let device = devices
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|_| {
                t(
                    "No hay parlantes ni audífonos conectados",
                    "No speakers or headphones connected",
                )
            })?;
        device.Activate(CLSCTX_ALL, None).map_err(failed)
    }
}

fn failed(e: windows::core::Error) -> String {
    if i18n::is_en() {
        format!("Could not change volume: {e}")
    } else {
        format!("No se pudo cambiar el volumen: {e}")
    }
}

/// El volumen (0 a 100) y si está silenciado.
pub fn get() -> Result<(u32, bool), String> {
    let control = endpoint()?;
    // SAFETY: lecturas sobre un control válido.
    unsafe {
        let level = control.GetMasterVolumeLevelScalar().map_err(failed)?;
        let muted = control.GetMute().map_err(failed)?.as_bool();
        Ok(((level * 100.0).round() as u32, muted))
    }
}

/// Pone el volumen (0 a 100) y, si estaba silenciado, vuelve a sonar.
pub fn set(level: u32) -> Result<u32, String> {
    let level = level.min(100);
    let control = endpoint()?;
    // SAFETY: escrituras sobre un control válido.
    unsafe {
        control
            .SetMasterVolumeLevelScalar(level as f32 / 100.0, std::ptr::null())
            .map_err(failed)?;
        control.SetMute(false, std::ptr::null()).map_err(failed)?;
    }
    Ok(level)
}

/// Silencia (o vuelve a sonar).
pub fn set_mute(mute: bool) -> Result<(), String> {
    let control = endpoint()?;
    // SAFETY: escritura sobre un control válido.
    unsafe { control.SetMute(mute, std::ptr::null()) }.map_err(failed)
}
