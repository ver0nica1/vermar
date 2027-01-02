//! "Extraer colores de imagen" (como "Extract Color from Selected Image"
//! de Raycast): los colores de la imagen elegida en el Explorador.
//!
//! La imagen elegida se le pregunta al Explorador (o al escritorio) y se lee
//! con WIC, el lector de imágenes de Windows: abre PNG, JPG, WebP, HEIC, GIF,
//! BMP, TIFF… sin sumar nada a Vermar. El cálculo es el de Raycast: los
//! colores se redondean de a 5 %, se cuentan, y se dejan los más usados que
//! no se parezcan entre sí.

// Sin el Explorador no hay de dónde sacar la imagen, y el cálculo no se usa.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg_attr(not(windows), path = "extract/noexplorer.rs")]
mod explorer;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(crate) use explorer::desktop_in_front;

/// Cuántos colores se muestran como mucho (los mismos que Raycast).
const MAX_COLORS: usize = 40;
/// Qué tan distintos deben ser dos colores (0 a 1) para mostrar los dos.
const MIN_DISTANCE: f64 = 0.2;
/// Desde cuántos píxeles se achica la imagen antes de contar.
const BIG_IMAGE: u64 = 1_000_000;

/// En qué va la extracción.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Progress {
    /// Todavía no se pidió.
    #[default]
    Idle,
    Working,
    /// Los colores, del más usado al menos usado, y el nombre del archivo.
    Done {
        file: String,
        colors: Vec<u32>,
    },
    /// No hay ningún archivo elegido en el Explorador.
    NoSelection,
    /// El archivo elegido no es una imagen que Windows sepa abrir.
    NotAnImage {
        file: String,
    },
}

/// La extracción en curso, compartida con el hilo que la hace.
#[derive(Clone, Default)]
pub(crate) struct Extraction(Arc<Mutex<(u64, Progress)>>);

impl Extraction {
    pub fn get(&self) -> Progress {
        self.0.lock().map(|p| p.1.clone()).unwrap_or_default()
    }

    /// Olvida lo anterior: la próxima vez se vuelve a mirar el Explorador.
    pub fn reset(&self) {
        if let Ok(mut p) = self.0.lock() {
            *p = (p.0 + 1, Progress::Idle);
        }
    }

    /// Empieza, si no había empezado. `desktop`: la última ventana usada era
    /// el escritorio. `done` se llama (en otro hilo) al terminar.
    pub fn start(&self, desktop: bool, done: impl FnOnce() + Send + 'static) {
        let Ok(mut p) = self.0.lock() else { return };
        if p.1 != Progress::Idle {
            return;
        }
        p.1 = Progress::Working;
        let turn = p.0;
        drop(p);
        let shared = self.clone();
        let spawned = std::thread::Builder::new()
            .name("color-extract".into())
            .spawn(move || {
                let result = explorer::run(desktop);
                // Si mientras tanto se pidió otra, esta ya no sirve.
                if let Ok(mut p) = shared.0.lock()
                    && p.0 == turn
                {
                    p.1 = result;
                }
                done();
            });
        if spawned.is_err() {
            self.reset();
        }
    }
}

/// Los colores más usados que no se parecen entre sí, de una imagen BGRA.
fn main_colors(bgra: &[u8], w: usize, h: usize) -> Vec<u32> {
    // Con unas 100 muestras en el lado corto alcanza.
    let step = (w.min(h) / 100).max(1);
    let round = |v: u8| ((f64::from(v) / 255.0 * 20.0).round() / 20.0 * 255.0).round() as u32;
    let mut counts: HashMap<u32, u32> = HashMap::new();
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            let Some(&[b, g, r, a]) = bgra.get(i..i + 4) else {
                continue;
            };
            // El fondo transparente de un logo no es un color de la imagen.
            if a < 128 {
                continue;
            }
            *counts
                .entry(round(r) << 16 | round(g) << 8 | round(b))
                .or_default() += 1;
        }
    }
    let mut sorted: Vec<(u32, u32)> = counts.into_iter().collect();
    // Los empates, siempre en el mismo orden.
    sorted.sort_by_key(|&(rgb, n)| (std::cmp::Reverse(n), rgb));
    let mut chosen: Vec<u32> = Vec::new();
    for (rgb, _) in sorted {
        if chosen.len() == MAX_COLORS {
            break;
        }
        if chosen.iter().all(|c| distance(*c, rgb) >= MIN_DISTANCE) {
            chosen.push(rgb);
        }
    }
    chosen
}

/// Distancia entre dos colores, con cada canal de 0 a 1.
fn distance(a: u32, b: u32) -> f64 {
    [16, 8, 0]
        .map(|s| (f64::from(a >> s & 0xFF) - f64::from(b >> s & 0xFF)) / 255.0)
        .iter()
        .map(|d| d * d)
        .sum::<f64>()
        .sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una imagen BGRA a partir de sus colores (`0xAARRGGBB`).
    fn image(pixels: &[u32]) -> Vec<u8> {
        pixels.iter().flat_map(|p| p.to_le_bytes()).collect()
    }

    #[test]
    fn los_mas_usados_primero_y_sin_parecidos() {
        // Tres rojos, dos azules, un rojo casi igual y un píxel transparente.
        let px = [
            0xFFFF0000, 0xFFFF0000, 0xFFFF0000, 0xFF0000FF, 0xFF0000FF, 0xFFF20000, 0x0000FF00,
            0xFF0000FF,
        ];
        assert_eq!(main_colors(&image(&px), 4, 2), [0x0000FF, 0xFF0000]);
    }
}
