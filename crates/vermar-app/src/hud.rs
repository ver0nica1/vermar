//! Aviso flotante abajo en la pantalla, como el HUD de Raycast: un texto
//! corto ("✓ Copiado al portapapeles") o una traducción, sin quitarle el foco
//! a nadie, que se va solo (o con un clic). Uno a la vez: el nuevo cierra al
//! anterior.
//!
//! Es GDI de Windows en un hilo propio, con su bucle de mensajes: no toca la
//! interfaz del launcher.

#[cfg_attr(windows, path = "hud/layered.rs")]
#[cfg_attr(not(windows), path = "linux/hud.rs")]
mod window;

use std::time::Duration;

/// Muestra `text` durante `duration`.
pub fn show(text: impl Into<String>, duration: Duration) {
    window::show(text.into(), duration);
}

/// Cuánto se deja un texto para leerlo: 150 ms por letra, entre 2 y 15 s
/// (como "Traducción instantánea" de Raycast).
pub fn reading_time(text: &str) -> Duration {
    Duration::from_millis((text.chars().count() as u64 * 150).clamp(2000, 15000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiempo_para_leer() {
        assert_eq!(reading_time("hola"), Duration::from_secs(2));
        assert_eq!(reading_time(&"a".repeat(40)), Duration::from_millis(6000));
        assert_eq!(reading_time(&"a".repeat(500)), Duration::from_secs(15));
    }
}
