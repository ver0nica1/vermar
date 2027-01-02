//! El volumen general de Windows (el del ícono junto al reloj): afecta a todas
//! las apps. El de Spotify es otro y va con su herramienta.

#[cfg_attr(not(windows), path = "volume/nospeakers.rs")]
mod speakers;

use speakers::set_mute;
pub use speakers::{get, set};

/// Cuánto sube o baja cada vez.
pub const STEP: u32 = 10;

/// Silencia o vuelve a sonar. Devuelve si quedó silenciado.
pub fn toggle_mute() -> Result<bool, String> {
    let mute = !get()?.1;
    set_mute(mute)?;
    Ok(mute)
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
