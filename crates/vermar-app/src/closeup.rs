//! La V de la bienvenida en primer plano: tan cerca que sus brazos salen por
//! arriba de la ventana.
//!
//! Cada cuadro de la animación se dibuja aquí, píxel a píxel: el renderizador
//! por software de Slint escala por vecino cercano, y el borde de la V se
//! vería dentado mientras la cámara se aleja.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// La V con su resplandor (scripts/make-icon.py). La punta queda en el centro
/// del ancho, y debajo solo hay resplandor.
const PNG: &[u8] = include_bytes!("../ui/icons/vermar-closeup.png");
/// Ancho de la V y margen debajo de su punta, dentro de la imagen.
const V_WIDTH: f32 = 1100.0;
const MARGIN: f32 = 290.0;

/// Tamaño de la ventana y sitio de la V en ella (ancho de la V y altura a la
/// que queda su punta), antes del tamaño de la interfaz.
const WINDOW: (f32, f32) = (860.0, 540.0);
const REST_WIDTH: f32 = 600.0;
const REST_TIP: f32 = 335.0;
/// Al empezar la cámara está casi pegada al vidrio.
const START_ZOOM: f32 = 2.1;
const START_TIP: f32 = 520.0;

pub struct Closeup {
    width: usize,
    height: usize,
    /// Premultiplicado, para que el borde no arrastre color de lo transparente.
    pixels: Vec<[u8; 4]>,
}

impl Closeup {
    pub fn load() -> Option<Self> {
        let (w, h, straight) = crate::icons::pixels::decode_png(PNG)?;
        let pixels = straight
            .chunks_exact(4)
            .map(|p| {
                let a = p[3] as u32;
                let mul = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                [mul(p[0]), mul(p[1]), mul(p[2]), p[3]]
            })
            .collect();
        Some(Self {
            width: w as usize,
            height: h as usize,
            pixels,
        })
    }

    /// Un cuadro del tamaño de la ventana. `progress` va de 0 (dentro del
    /// vidrio) a 1 (en su sitio); `sheen`, si hay, es por dónde va el destello.
    pub fn frame(&self, scale: f32, progress: f32, sheen: Option<f32>) -> Image {
        let w = (WINDOW.0 * scale).round() as usize;
        let h = (WINDOW.1 * scale).round() as usize;
        // El tamaño baja en proporción constante: así se siente una cámara que
        // se aleja y no una imagen que se encoge.
        let zoom = START_ZOOM.powf(1.0 - progress);
        let tip = (REST_TIP + (START_TIP - REST_TIP) * (1.0 - progress)) * scale;
        let step = V_WIDTH / (REST_WIDTH * scale * zoom);
        let tip_x = self.width as f32 / 2.0;
        let tip_y = self.height as f32 - MARGIN;

        let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
        // Repartido por franjas: en un solo hilo no llega a 60 cuadros por segundo.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(6));
        let band = h.div_ceil(threads);
        std::thread::scope(|scope| {
            for (i, rows) in out.make_mut_slice().chunks_mut(band * w).enumerate() {
                let camera = Camera {
                    step,
                    tip: (w as f32 / 2.0, tip),
                    source_tip: (tip_x, tip_y),
                    scale,
                };
                scope.spawn(move || self.draw(rows, w, i * band, camera, sheen));
            }
        });
        Image::from_rgba8_premultiplied(out)
    }

    /// Dibuja las filas `rows` (de ancho `w`), que empiezan en la fila `first`.
    fn draw(
        &self,
        rows: &mut [Rgba8Pixel],
        w: usize,
        first: usize,
        camera: Camera,
        sheen: Option<f32>,
    ) {
        let Camera {
            step,
            tip,
            source_tip,
            scale,
        } = camera;
        for (y, row) in rows.chunks_exact_mut(w).enumerate() {
            let y = y + first;
            let sy = source_tip.1 + (y as f32 + 0.5 - tip.1) * step - 0.5;
            if sy < 0.0 || sy >= (self.height - 1) as f32 {
                continue;
            }
            let (y0, fy) = (sy as usize, sy.fract());
            let top = &self.pixels[y0 * self.width..][..self.width];
            let bottom = &self.pixels[(y0 + 1) * self.width..][..self.width];
            for (x, px) in row.iter_mut().enumerate() {
                let sx = source_tip.0 + (x as f32 + 0.5 - tip.0) * step - 0.5;
                if sx < 0.0 || sx >= (self.width - 1) as f32 {
                    continue;
                }
                let (x0, fx) = (sx as usize, sx.fract());
                let corners = [top[x0], top[x0 + 1], bottom[x0], bottom[x0 + 1]];
                if corners.iter().all(|c| c[3] == 0) {
                    continue;
                }
                let mut c = [0f32; 4];
                for (k, v) in c.iter_mut().enumerate() {
                    let a = corners[0][k] as f32 * (1.0 - fx) + corners[1][k] as f32 * fx;
                    let b = corners[2][k] as f32 * (1.0 - fx) + corners[3][k] as f32 * fx;
                    *v = a * (1.0 - fy) + b * fy;
                }
                if let Some(p) = sheen {
                    // Solo el vidrio, que es opaco; el resplandor no refleja.
                    let glass = ((c[3] - 190.0) / 60.0).clamp(0.0, 1.0);
                    if glass > 0.0 {
                        // De 0 (arriba a la izquierda de la V) a 1 (abajo a la derecha).
                        let d = ((x as f32 / scale - 170.0) + y as f32 / scale * 0.6) / 600.0;
                        let light = shine(d, p) * glass;
                        // Luz celeste que se suma: con blanco el vidrio se ve gris.
                        for (v, tint) in c.iter_mut().zip([0.45f32, 0.85, 1.0]) {
                            *v += (255.0 - *v) * light * tint;
                        }
                    }
                }
                let a = c[3].round();
                let byte = |v: f32| v.round().min(a) as u8;
                *px = Rgba8Pixel::new(byte(c[0]), byte(c[1]), byte(c[2]), a as u8);
            }
        }
    }
}

/// Dónde está la cámara en un cuadro: cuántos píxeles de la imagen hay en uno
/// de la ventana, y dónde cae la punta de la V en la ventana y en la imagen.
#[derive(Clone, Copy)]
struct Camera {
    step: f32,
    tip: (f32, f32),
    source_tip: (f32, f32),
    scale: f32,
}

/// Cuánta luz recibe un punto de la diagonal `d` cuando el destello va por
/// `progress`: un brillo ancho y suave con un filo más intenso adelante.
fn shine(d: f32, progress: f32) -> f32 {
    let dist = d - (-0.3 + 1.6 * progress);
    let wide = dist / 0.15;
    let edge = dist / 0.045;
    (-wide * wide).exp() * 0.28 + (-edge * edge).exp() * 0.34
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_v_en_primer_plano_termina_en_su_sitio() {
        let v = Closeup::load().expect("imagen válida");
        let still = v.frame(1.25, 1.0, None);
        assert_eq!((still.size().width, still.size().height), (1075, 675));
        let still = still.to_rgba8_premultiplied().expect("búfer válido");
        let at = |buf: &SharedPixelBuffer<Rgba8Pixel>, x: f32, y: f32| {
            buf.as_slice()[(y * 1.25) as usize * 1075 + (x * 1.25) as usize]
        };
        // Vidrio justo arriba de la punta; debajo, a lo sumo resplandor.
        assert_eq!(at(&still, 430.0, REST_TIP - 12.0).a, 255);
        assert!(at(&still, 430.0, REST_TIP + 8.0).a < 160);
        // Los brazos salen por arriba y las esquinas de abajo quedan libres.
        assert_eq!(at(&still, 200.0, 4.0).a, 255);
        assert_eq!(at(&still, 4.0, 536.0).a, 0);

        // El destello ilumina el vidrio y no toca lo transparente.
        let lit = v.frame(1.25, 1.0, Some(0.5));
        let lit = lit.to_rgba8_premultiplied().expect("búfer válido");
        let green = |b: &SharedPixelBuffer<Rgba8Pixel>| -> u64 {
            b.as_slice().iter().map(|p| p.g as u64).sum()
        };
        assert!(green(&lit) > green(&still));
        assert_eq!(at(&lit, 4.0, 536.0).a, 0);
    }
}
