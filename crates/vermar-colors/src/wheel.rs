//! El dibujo de "Rueda de colores": todos los tonos alrededor y el blanco en
//! el centro, como la de Raycast (rojo a la derecha, amarillo abajo).

use crate::from_hsl;

/// La rueda en RGBA (sin premultiplicar), de `side` × `side` píxeles.
pub fn pixels(side: u32) -> Vec<u8> {
    let radius = f64::from(side) / 2.0;
    let mut out = Vec::with_capacity(side as usize * side as usize * 4);
    for y in 0..side {
        for x in 0..side {
            let (dx, dy) = (f64::from(x) + 0.5 - radius, f64::from(y) + 0.5 - radius);
            let distance = dx.hypot(dy);
            // El borde, suavizado en un píxel.
            let alpha = (radius - distance).clamp(0.0, 1.0);
            if alpha == 0.0 {
                out.extend([0; 4]);
                continue;
            }
            let hue = dy.atan2(dx).to_degrees().rem_euclid(360.0);
            // Con el brillo al máximo, ir al blanco es subir la luz de 50 a 100 %.
            let saturation = (distance / radius).min(1.0);
            let rgb = from_hsl(hue, 1.0, 1.0 - saturation / 2.0);
            out.extend([
                (rgb >> 16) as u8,
                (rgb >> 8) as u8,
                rgb as u8,
                (alpha * 255.0) as u8,
            ]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_tonos_en_su_lugar() {
        let side = 201;
        let px = pixels(side);
        let at = |x: u32, y: u32| {
            let i = ((y * side + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        assert_eq!(at(100, 100), [255, 255, 255, 255]); // centro
        assert_eq!(at(0, 0)[3], 0); // esquina, transparente
        let [r, g, b, _] = at(198, 100); // derecha: rojo
        assert!(r == 255 && g < 10 && b < 10);
        let [r, g, b, _] = at(2, 100); // izquierda: celeste
        assert!(r < 10 && g == 255 && b == 255);
        let [r, g, b, _] = at(149, 185); // abajo a la derecha: amarillo
        assert!(r > 245 && g > 245 && b < 15);
    }
}
