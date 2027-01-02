//! Píxeles de íconos: reescalado Lanczos3 en luz lineal, alfa y archivos PNG.
//!
//! La imagen se mantiene en RGBA de 8 bits con alfa "recto" (no premultiplicado).
//! Al reducir, cada píxel se pasa a **luz lineal premultiplicada** para que los
//! bordes semitransparentes y trazos finos no se oscurezcan ni generen halos, y
//! al final vuelve a sRGB.

use std::f32::consts::PI;
use std::sync::OnceLock;

/// Imagen RGBA de 8 bits (alfa "recto").
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub px: Vec<u8>,
}

/// Convierte RGBA premultiplicado → alfa "recto" (para DIBs premultiplicados de Windows).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn unpremultiply(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a == 0 {
            p[..3].fill(0);
        } else if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

fn srgb_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let s = i as f32 / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

#[inline]
fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

#[inline]
fn sinc(x: f32) -> f32 {
    if x.abs() < 1e-6 {
        1.0
    } else {
        let pix = PI * x;
        pix.sin() / pix
    }
}

#[inline]
fn lanczos3(x: f32) -> f32 {
    if x.abs() >= 3.0 {
        0.0
    } else {
        sinc(x) * sinc(x / 3.0)
    }
}

/// Pesos para reescalar un eje de `src` a `dst` píxeles.
///
/// Al achicar se usa **Lanczos3** (`a = 3`), que conserva bordes nítidos sin
/// suavizado excesivo. Al agrandar (solo si se llama directamente), bilineal.
fn axis_weights(src: u32, dst: u32) -> Vec<Vec<(usize, f32)>> {
    let scale = src as f32 / dst as f32;
    (0..dst)
        .map(|d| {
            if scale >= 1.0 {
                let center = (d as f32 + 0.5) * scale - 0.5;
                let radius = 3.0 * scale;
                let first = (center - radius).floor().max(0.0) as usize;
                let last = ((center + radius).ceil() as usize).min(src as usize - 1);
                let mut weights = Vec::with_capacity(last - first + 1);
                let mut sum = 0.0f32;
                for s in first..=last {
                    let w = lanczos3((s as f32 - center) / scale);
                    if w != 0.0 {
                        weights.push((s, w));
                        sum += w;
                    }
                }
                if sum.abs() > 1e-6 {
                    for (_, w) in &mut weights {
                        *w /= sum;
                    }
                }
                weights
            } else {
                let center = ((d as f32 + 0.5) * scale - 0.5).max(0.0);
                let s0 = center.floor() as usize;
                let s1 = (s0 + 1).min(src as usize - 1);
                let t = center - s0 as f32;
                if s0 == s1 {
                    vec![(s0, 1.0)]
                } else {
                    vec![(s0, 1.0 - t), (s1, t)]
                }
            }
        })
        .collect()
}

/// Reescala a `dw`×`dh` en luz lineal premultiplicada (horizontal, luego vertical).
fn resize(img: &Rgba, dw: u32, dh: u32) -> Rgba {
    let (sw, sh) = (img.width as usize, img.height as usize);
    let lut = srgb_lut();
    let xw = axis_weights(img.width, dw);
    let yw = axis_weights(img.height, dh);

    // Horizontal: sRGB recto u8 → lineal premultiplicado f32.
    let mut tmp = vec![0f32; dw as usize * sh * 4];
    for y in 0..sh {
        for (dx, weights) in xw.iter().enumerate() {
            let mut acc = [0f32; 4];
            for &(sx, w) in weights {
                let i = (y * sw + sx) * 4;
                let a = img.px[i + 3] as f32 / 255.0;
                let aw = a * w;
                acc[0] += lut[img.px[i] as usize] * aw;
                acc[1] += lut[img.px[i + 1] as usize] * aw;
                acc[2] += lut[img.px[i + 2] as usize] * aw;
                acc[3] += aw;
            }
            tmp[(y * dw as usize + dx) * 4..][..4].copy_from_slice(&acc);
        }
    }
    // Vertical: lineal premultiplicado f32 → sRGB recto u8.
    let mut px = vec![0u8; dw as usize * dh as usize * 4];
    for (dy, weights) in yw.iter().enumerate() {
        for dx in 0..dw as usize {
            let mut acc = [0f32; 4];
            for &(sy, w) in weights {
                let i = (sy * dw as usize + dx) * 4;
                for c in 0..4 {
                    acc[c] += tmp[i + c] * w;
                }
            }
            let a = acc[3].clamp(0.0, 1.0);
            let o = (dy * dw as usize + dx) * 4;
            if a <= 1e-6 {
                px[o..o + 4].fill(0);
            } else {
                // Acotar colores a [0, a] evita halos por sobreimpulso de Lanczos.
                for c in 0..3 {
                    let lin = acc[c].clamp(0.0, a) / a;
                    px[o + c] = linear_to_srgb(lin);
                }
                px[o + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Rgba {
        width: dw,
        height: dh,
        px,
    }
}

/// Encaja la imagen en un cuadrado de `size` px (sin deformarla, centrada).
pub fn fit_square(img: &Rgba, size: u32) -> Rgba {
    let longest = img.width.max(img.height).max(1) as f32;
    let factor = size as f32 / longest;
    let w = ((img.width as f32 * factor).round() as u32).clamp(1, size);
    let h = ((img.height as f32 * factor).round() as u32).clamp(1, size);
    let scaled = if (w, h) == (img.width, img.height) {
        Rgba {
            width: w,
            height: h,
            px: img.px.clone(),
        }
    } else {
        resize(img, w, h)
    };
    center_in(scaled, size)
}

/// El cuadrado del centro: para que una foto alargada llene su círculo.
pub fn center_square(img: Rgba) -> Rgba {
    let side = img.width.min(img.height);
    if img.width == img.height || side == 0 {
        return img;
    }
    let (ox, oy) = ((img.width - side) / 2, (img.height - side) / 2);
    let px = (0..side)
        .flat_map(|y| {
            let start = (((y + oy) * img.width + ox) * 4) as usize;
            &img.px[start..start + (side * 4) as usize]
        })
        .copied()
        .collect();
    Rgba { width: side, height: side, px }
}

/// Centra `img` (de lado ≤ `size`) dentro de un lienzo transparente `size`×`size`.
fn center_in(img: Rgba, size: u32) -> Rgba {
    if img.width == size && img.height == size {
        return img;
    }
    let mut px = vec![0u8; (size * size * 4) as usize];
    let (ox, oy) = ((size - img.width) / 2, (size - img.height) / 2);
    for y in 0..img.height {
        let src = (y * img.width * 4) as usize;
        let dst = (((y + oy) * size + ox) * 4) as usize;
        px[dst..dst + (img.width * 4) as usize]
            .copy_from_slice(&img.px[src..src + (img.width * 4) as usize]);
    }
    Rgba {
        width: size,
        height: size,
        px,
    }
}

/// Recorta los bordes transparentes (alfa ≤ 1): devuelve solo el dibujo sin
/// cortar suavizados ni sombras tenues. `None` si la imagen es toda transparente.
pub fn trim(img: &Rgba) -> Option<Rgba> {
    let (w, h) = (img.width as usize, img.height as usize);
    let visible = |x: usize, y: usize| img.px[(y * w + x) * 4 + 3] > 1;
    let rows: Vec<usize> = (0..h).filter(|&y| (0..w).any(|x| visible(x, y))).collect();
    let cols: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| visible(x, y))).collect();
    let (&top, &bottom) = (rows.first()?, rows.last()?);
    let (&left, &right) = (cols.first()?, cols.last()?);
    let (cw, ch) = (right - left + 1, bottom - top + 1);
    let mut px = Vec::with_capacity(cw * ch * 4);
    for y in top..=bottom {
        px.extend_from_slice(&img.px[(y * w + left) * 4..(y * w + right + 1) * 4]);
    }
    Some(Rgba {
        width: cw as u32,
        height: ch as u32,
        px,
    })
}

/// Deja el ícono listo para dibujar en `size`×`size`: el dibujo (sin sus
/// bordes transparentes) centrado y con un margen uniforme alrededor.
///
/// Si el ícono extraído es más pequeño que el área útil (`inner`), se centra
/// sin estirarlo para no pixelarlo ni emborronarlo.
pub fn normalize(img: &Rgba, size: u32) -> Rgba {
    let margin = if size >= 34 { 2 } else { 1 };
    let inner = size.saturating_sub(2 * margin).max(1);
    let Some(content) = trim(img) else {
        return Rgba {
            width: size,
            height: size,
            px: vec![0; (size * size * 4) as usize],
        };
    };
    let fitted = if content.width <= inner && content.height <= inner {
        center_in(content, inner)
    } else {
        fit_square(&content, inner)
    };
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..inner {
        let src = (y * inner * 4) as usize;
        let dst = (((y + margin) * size + margin) * 4) as usize;
        px[dst..dst + (inner * 4) as usize]
            .copy_from_slice(&fitted.px[src..src + (inner * 4) as usize]);
    }
    Rgba {
        width: size,
        height: size,
        px,
    }
}

/// PNG RGBA de 8 bits a partir de píxeles con alfa "recto".
pub fn encode_png(width: u32, height: u32, straight: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(straight).ok()?;
    }
    Some(out)
}

/// Lee un PNG de cualquier tipo de color y lo devuelve como RGBA "recto".
pub fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // Paletas, grises y 16 bits → 8 bits por canal.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let data = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None, // normalize_to_color8 ya las expande
    };
    Some((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, p: [u8; 4]) -> Rgba {
        Rgba {
            width: w,
            height: h,
            px: p.repeat((w * h) as usize),
        }
    }

    #[test]
    fn el_cuadrado_del_centro() {
        // 1×3: queda la fila del medio.
        let tall = Rgba { width: 1, height: 3, px: vec![1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3] };
        let square = center_square(tall);
        assert_eq!((square.width, square.height, square.px), (1, 1, vec![2; 4]));
        assert_eq!(center_square(solid(4, 2, [5; 4])).px, [5; 16]);
    }

    #[test]
    fn achicar_con_lanczos_sin_halo() {
        // Mitad izquierda opaca y mitad derecha transparente → ~50 % alfa.
        let mut img = solid(4, 4, [0, 0, 0, 0]);
        for y in 0..4 {
            for x in 0..2 {
                img.px[(y * 4 + x) * 4..][..4].copy_from_slice(&[200, 50, 50, 255]);
            }
        }
        let small = resize(&img, 1, 1);
        assert!((126..=129).contains(&small.px[3]), "alfa={}", small.px[3]);
        // El color en el borde no se oscurece con los píxeles transparentes.
        assert!(small.px[0] >= 198 && small.px[1] >= 48 && small.px[2] >= 48);

        // Un color sólido se mantiene igual a cualquier tamaño (sin halo).
        let red = fit_square(&solid(80, 80, [200, 0, 0, 255]), 28);
        assert_eq!((red.width, red.height), (28, 28));
        assert!(
            red.px
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [200, 0, 0, 255])
        );
    }

    #[test]
    fn encaja_imagenes_no_cuadradas_centradas() {
        let wide = fit_square(&solid(64, 32, [0, 0, 255, 255]), 20);
        assert_eq!((wide.width, wide.height), (20, 20));
        assert_eq!(wide.px[3], 0); // arriba queda transparente
        assert_eq!(wide.px[(10 * 20 + 10) * 4 + 3], 255); // el centro tiene la imagen
    }

    /// Caja que ocupa el dibujo (alfa > 1): (izq, arriba, der, abajo).
    fn bbox(img: &Rgba) -> (u32, u32, u32, u32) {
        let t = trim(img).unwrap();
        let w = img.width;
        let first = img
            .px
            .as_chunks::<4>()
            .0
            .iter()
            .position(|p| p[3] > 1)
            .unwrap() as u32;
        let top = first / w;
        let left = (0..w)
            .find(|&x| (0..img.height).any(|y| img.px[((y * w + x) * 4 + 3) as usize] > 1))
            .unwrap();
        (left, top, left + t.width - 1, top + t.height - 1)
    }

    /// Un círculo que llena su cuadro de borde a borde.
    fn circle(size: u32) -> Rgba {
        let mut px = vec![0u8; (size * size * 4) as usize];
        let c = size as f32 / 2.0;
        for y in 0..size {
            for x in 0..size {
                let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
                if dx * dx + dy * dy <= c * c {
                    px[((y * size + x) * 4) as usize..][..4].copy_from_slice(&[200, 40, 40, 255]);
                }
            }
        }
        Rgba {
            width: size,
            height: size,
            px,
        }
    }

    #[test]
    fn ningun_icono_toca_el_borde_y_todos_quedan_centrados() {
        // Redondo de borde a borde (como Chrome), a 30 px (escala 125 %).
        let round = normalize(&circle(256), 30);
        let (l, t, r, b) = bbox(&round);
        assert!(
            l >= 1 && t >= 1 && r <= 28 && b <= 28,
            "círculo: {:?}",
            (l, t, r, b)
        );
        assert_eq!((l, t), (29 - r, 29 - b), "centrado");

        // Rectangular y descentrado (dibujo pegado arriba a la izquierda).
        let mut wide = Rgba {
            width: 100,
            height: 100,
            px: vec![0; 100 * 100 * 4],
        };
        for y in 0..30 {
            for x in 0..80 {
                wide.px[(y * 100 + x) * 4 + 3] = 255;
            }
        }
        let fixed = normalize(&wide, 30);
        let (l, t, r, b) = bbox(&fixed);
        assert!(
            l >= 1 && r <= 28,
            "rectángulo dentro del margen: {:?}",
            (l, t, r, b)
        );
        assert!(
            (l as i32 - (29 - r) as i32).abs() <= 1,
            "centrado en horizontal"
        );
        assert!(
            (t as i32 - (29 - b) as i32).abs() <= 1,
            "centrado en vertical"
        );

        // Ícono pequeño (16×16): se centra sin estirarlo.
        let small = Rgba {
            width: 64,
            height: 64,
            px: {
                let mut px = vec![0u8; 64 * 64 * 4];
                for y in 24..40 {
                    for x in 24..40 {
                        px[(y * 64 + x) * 4 + 3] = 255;
                    }
                }
                px
            },
        };
        assert_eq!(bbox(&normalize(&small, 30)), (7, 7, 22, 22));

        // Todo transparente: no falla.
        let empty = Rgba {
            width: 8,
            height: 8,
            px: vec![0; 8 * 8 * 4],
        };
        assert!(trim(&normalize(&empty, 30)).is_none());
    }

    #[test]
    fn des_premultiplicar_y_png() {
        let mut px = vec![100, 50, 25, 128];
        unpremultiply(&mut px);
        assert_eq!(px, [199, 100, 50, 128]);

        let straight = [10, 20, 30, 40, 50, 60, 70, 255];
        let png = encode_png(2, 1, &straight).unwrap();
        assert_eq!(decode_png(&png).unwrap(), (2, 1, straight.to_vec()));
    }
}
