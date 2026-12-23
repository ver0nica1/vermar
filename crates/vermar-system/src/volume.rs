//! El volumen general de Windows (el del ícono junto al reloj): afecta a todas
//! las apps. El de Spotify es otro y va con su herramienta.

use vermar_core::{i18n, t};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};

/// Cuánto sube o baja cada vez.
pub const STEP: u32 = 10;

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

/// Sube o baja un paso. Devuelve cómo quedó.
pub fn step(up: bool) -> Result<u32, String> {
    set(next(get()?.0, up))
}

/// De 43 sube a 50 y baja a 40: siempre a números redondos.
fn next(level: u32, up: bool) -> u32 {
    if up {
        ((level / STEP + 1) * STEP).min(100)
    } else {
        level.saturating_sub(1) / STEP * STEP
    }
}

/// Silencia o vuelve a sonar. Devuelve si quedó silenciado.
pub fn toggle_mute() -> Result<bool, String> {
    let mute = !get()?.1;
    let control = endpoint()?;
    // SAFETY: escritura sobre un control válido.
    unsafe { control.SetMute(mute, std::ptr::null()) }.map_err(failed)?;
    Ok(mute)
}

/// "volumen 40", "vol 40 %", "volumen al 40", "volume to 40%", "sound 50":
/// el número escrito.
pub fn level_in(text: &str) -> Option<u32> {
    let text = text.trim().to_lowercase();
    let mut words = text.trim_end_matches('%').split_whitespace();
    if !matches!(
        words.next()?,
        "vol" | "volumen" | "volume" | "sonido" | "sound"
    ) {
        return None;
    }
    let mut last = words.next()?;
    if matches!(last, "al" | "a" | "en" | "to" | "at") {
        last = words.next()?;
    }
    if words.next().is_some() {
        return None;
    }
    last.parse().ok().filter(|n| *n <= 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numero_escrito() {
        assert_eq!(level_in("volumen 40"), Some(40));
        assert_eq!(level_in("Vol al 35 %"), Some(35));
        assert_eq!(level_in("volume to 35%"), Some(35));
        assert_eq!(level_in("sound at 50"), Some(50));
        assert_eq!(level_in("vol 7%"), Some(7));
        assert_eq!(level_in("volumen"), None);
        assert_eq!(level_in("volumen 140"), None);
        assert_eq!(level_in("volumen 40 algo"), None);
        assert_eq!(level_in("volver 40"), None);
    }

    #[test]
    fn pasos_redondos() {
        assert_eq!((next(43, true), next(43, false)), (50, 40));
        assert_eq!((next(40, true), next(40, false)), (50, 30));
        assert_eq!((next(100, true), next(0, false)), (100, 0));
        assert_eq!((next(95, true), next(5, false)), (100, 0));
    }

    /// Deja el volumen como está: `cargo test -p vermar-system -- --ignored`.
    #[test]
    #[ignore]
    fn lee_y_pone_lo_mismo() {
        let (level, muted) = get().unwrap();
        if !muted {
            set(level).unwrap();
        }
        assert_eq!(get().unwrap(), (level, muted));
        println!("{level} {muted}");
    }
}
