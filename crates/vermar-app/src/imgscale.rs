//! Achicar imágenes con buena calidad.
//!
//! El renderizador por software de Slint achica tomando un píxel de cada
//! tantos: una carátula de 300 px mostrada a 90 se ve granulada. Aquí se
//! achica una vez, promediando todos los píxeles que caen en cada píxel nuevo
//! (filtro de área), al tamaño exacto en que se va a dibujar.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::PI;
use std::path::Path;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Rasteriza bytes SVG al tamaño físico exacto `side`×`side` (centrado y
/// respetando su relación de aspecto) usando `resvg`, para que el renderizador
/// por software de Slint lo copie píxel a píxel con total nitidez vectorial.
pub fn render_svg_bytes(data: &[u8], side: u32) -> Option<Image> {
    render_svg_rect_bytes(data, side, side)
}

/// Como [`render_svg_bytes`], pero en un rectángulo `w`×`h` (p. ej. el
/// nombre de una fuente, que es ancho): el dibujo se achica hasta caber,
/// centrado y sin deformarse.
pub fn render_svg_rect_bytes(data: &[u8], w: u32, h: u32) -> Option<Image> {
    let (w, h) = (w.clamp(8, 1024), h.clamp(8, 1024));
    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
    let sz = tree.size();
    let (tw, th) = (sz.width(), sz.height());
    if tw <= 0.0 || th <= 0.0 {
        return None;
    }
    let scale = (w as f32 / tw).min(h as f32 / th);
    let ox = (w as f32 - tw * scale) * 0.5;
    let oy = (h as f32 - th * scale) * 0.5;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(ox, oy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(Image::from_rgba8_premultiplied(SharedPixelBuffer::<
        Rgba8Pixel,
    >::clone_from_slice(
        pixmap.data(), w, h
    )))
}

/// Rasteriza un archivo SVG en disco dentro de un rectángulo `w`×`h` físico
/// (un cuadrado para los logos).
pub fn render_svg_rect(path: &Path, w: u32, h: u32) -> Option<Image> {
    let data = std::fs::read(path).ok()?;
    render_svg_rect_bytes(&data, w, h)
}

fn tile_svg_bytes(name: &str) -> &'static [u8] {
    match name {
        "calculator" => include_bytes!("../ui/icons/tiles/calculator.svg"),
        "currency" => include_bytes!("../ui/icons/tiles/currency.svg"),
        "translate" => include_bytes!("../ui/icons/tiles/translate.svg"),
        "eyedropper" => include_bytes!("../ui/icons/tiles/eyedropper.svg"),
        "process" => include_bytes!("../ui/icons/tiles/process.svg"),
        "code" => include_bytes!("../ui/icons/tiles/code.svg"),
        "svgl" => include_bytes!("../ui/icons/tiles/svgl.svg"),
        "fonts" => include_bytes!("../ui/icons/tiles/fonts.svg"),
        "web" => include_bytes!("../ui/icons/tiles/web.svg"),
        "link" => include_bytes!("../ui/icons/tiles/link.svg"),
        "lock" => include_bytes!("../ui/icons/tiles/lock.svg"),
        "vol" => include_bytes!("../ui/icons/tiles/vol.svg"),
        "vol-up" => include_bytes!("../ui/icons/tiles/vol-up.svg"),
        "vol-down" => include_bytes!("../ui/icons/tiles/vol-down.svg"),
        "vol-mute" => include_bytes!("../ui/icons/tiles/vol-mute.svg"),
        "moon" => include_bytes!("../ui/icons/tiles/moon.svg"),
        "power" => include_bytes!("../ui/icons/tiles/power.svg"),
        "store" => include_bytes!("../ui/icons/tiles/store.svg"),
        "restart" => include_bytes!("../ui/icons/tiles/restart.svg"),
        "logout" => include_bytes!("../ui/icons/tiles/logout.svg"),
        "trash" => include_bytes!("../ui/icons/tiles/trash.svg"),
        "clipboard" => include_bytes!("../ui/icons/tiles/clipboard.svg"),
        "image" => include_bytes!("../ui/icons/tiles/image.svg"),
        "search" => include_bytes!("../ui/icons/tiles/search.svg"),
        "file" => include_bytes!("../ui/icons/tiles/file.svg"),
        "folder" => include_bytes!("../ui/icons/tiles/folder.svg"),
        "text" => include_bytes!("../ui/icons/tiles/text.svg"),
        "emoji" => include_bytes!("../ui/icons/tiles/emoji.svg"),
        "note" => include_bytes!("../ui/icons/tiles/note.svg"),
        "music" => include_bytes!("../ui/icons/tiles/music.svg"),
        "play" => include_bytes!("../ui/icons/tiles/play.svg"),
        "pause" => include_bytes!("../ui/icons/tiles/pause.svg"),
        "next" => include_bytes!("../ui/icons/tiles/next.svg"),
        "previous" => include_bytes!("../ui/icons/tiles/previous.svg"),
        "shuffle" => include_bytes!("../ui/icons/tiles/shuffle.svg"),
        "repeat" => include_bytes!("../ui/icons/tiles/repeat.svg"),
        "script" => include_bytes!("../ui/icons/tiles/script.svg"),
        "sliders" => include_bytes!("../ui/icons/tiles/sliders.svg"),
        "info" => include_bytes!("../ui/icons/tiles/info.svg"),
        "close" => include_bytes!("../ui/icons/tiles/close.svg"),
        "window" => include_bytes!("../ui/icons/tiles/window.svg"),
        "zoom" => include_bytes!("../ui/icons/tiles/zoom.svg"),
        // Comandos de Spotify: el ícono de Spotify con una insignia de la función.
        "sp-play" => include_bytes!("../ui/icons/tiles/sp-play.svg"),
        "sp-next" => include_bytes!("../ui/icons/tiles/sp-next.svg"),
        "sp-previous" => include_bytes!("../ui/icons/tiles/sp-previous.svg"),
        "sp-shuffle" => include_bytes!("../ui/icons/tiles/sp-shuffle.svg"),
        "sp-repeat" => include_bytes!("../ui/icons/tiles/sp-repeat.svg"),
        "sp-restart" => include_bytes!("../ui/icons/tiles/sp-restart.svg"),
        "sp-forward" => include_bytes!("../ui/icons/tiles/sp-forward.svg"),
        "sp-back" => include_bytes!("../ui/icons/tiles/sp-back.svg"),
        "sp-volume" => include_bytes!("../ui/icons/tiles/sp-volume.svg"),
        "sp-volume-up" => include_bytes!("../ui/icons/tiles/sp-volume-up.svg"),
        "sp-volume-down" => include_bytes!("../ui/icons/tiles/sp-volume-down.svg"),
        "sp-mute" => include_bytes!("../ui/icons/tiles/sp-mute.svg"),
        "sp-link" => include_bytes!("../ui/icons/tiles/sp-link.svg"),
        "sp-copy" => include_bytes!("../ui/icons/tiles/sp-copy.svg"),
        "sp-like" => include_bytes!("../ui/icons/tiles/sp-like.svg"),
        "sp-unlike" => include_bytes!("../ui/icons/tiles/sp-unlike.svg"),
        "sp-add" => include_bytes!("../ui/icons/tiles/sp-add.svg"),
        "sp-remove" => include_bytes!("../ui/icons/tiles/sp-remove.svg"),
        "sp-radio" => include_bytes!("../ui/icons/tiles/sp-radio.svg"),
        "sp-dj" => include_bytes!("../ui/icons/tiles/sp-dj.svg"),
        "sp-embed" => include_bytes!("../ui/icons/tiles/sp-embed.svg"),
        "sp-search" => include_bytes!("../ui/icons/tiles/sp-search.svg"),
        "sp-library" => include_bytes!("../ui/icons/tiles/sp-library.svg"),
        "sp-queue" => include_bytes!("../ui/icons/tiles/sp-queue.svg"),
        "sp-devices" => include_bytes!("../ui/icons/tiles/sp-devices.svg"),
        "sp-lyrics" => include_bytes!("../ui/icons/tiles/sp-lyrics.svg"),
        _ => include_bytes!("../ui/icons/tiles/app.svg"),
    }
}

thread_local! {
    static TILE_CACHE: RefCell<HashMap<(&'static str, u32), Image>> = RefCell::new(HashMap::new());
}

fn canonical_tile_name(name: &str) -> &'static str {
    match name {
        "calculator" => "calculator",
        "currency" => "currency",
        "translate" => "translate",
        "eyedropper" => "eyedropper",
        "process" => "process",
        "code" => "code",
        "svgl" => "svgl",
        "fonts" => "fonts",
        "web" => "web",
        "link" => "link",
        "lock" => "lock",
        "vol" => "vol",
        "vol-up" => "vol-up",
        "vol-down" => "vol-down",
        "vol-mute" => "vol-mute",
        "moon" => "moon",
        "power" => "power",
        "store" => "store",
        "restart" => "restart",
        "logout" => "logout",
        "trash" => "trash",
        "clipboard" => "clipboard",
        "image" => "image",
        "search" => "search",
        "file" => "file",
        "folder" => "folder",
        "text" => "text",
        "emoji" => "emoji",
        "note" => "note",
        "music" => "music",
        "play" => "play",
        "pause" => "pause",
        "next" => "next",
        "previous" => "previous",
        "shuffle" => "shuffle",
        "repeat" => "repeat",
        "script" => "script",
        "sliders" => "sliders",
        "info" => "info",
        "close" => "close",
        "window" => "window",
        "zoom" => "zoom",
        "sp-play" => "sp-play",
        "sp-next" => "sp-next",
        "sp-previous" => "sp-previous",
        "sp-shuffle" => "sp-shuffle",
        "sp-repeat" => "sp-repeat",
        "sp-restart" => "sp-restart",
        "sp-forward" => "sp-forward",
        "sp-back" => "sp-back",
        "sp-volume" => "sp-volume",
        "sp-volume-up" => "sp-volume-up",
        "sp-volume-down" => "sp-volume-down",
        "sp-mute" => "sp-mute",
        "sp-link" => "sp-link",
        "sp-copy" => "sp-copy",
        "sp-like" => "sp-like",
        "sp-unlike" => "sp-unlike",
        "sp-add" => "sp-add",
        "sp-remove" => "sp-remove",
        "sp-radio" => "sp-radio",
        "sp-dj" => "sp-dj",
        "sp-embed" => "sp-embed",
        "sp-search" => "sp-search",
        "sp-library" => "sp-library",
        "sp-queue" => "sp-queue",
        "sp-devices" => "sp-devices",
        "sp-lyrics" => "sp-lyrics",
        _ => "app",
    }
}

/// El anillo que gira en los avisos: el paso `step` de 24 (una vuelta). El
/// renderizador por software no rota imágenes, así que se dibuja cada paso (la
/// primera vez) y se guardan los de la escala actual.
pub fn spinner(step: i32, scale: f32) -> Image {
    const STEPS: i32 = 24;
    thread_local! {
        static FRAMES: std::cell::RefCell<(u32, Vec<Option<Image>>)> =
            const { std::cell::RefCell::new((0, Vec::new())) };
    }
    let side = (16.0 * scale).round().max(1.0) as u32;
    let step = step.rem_euclid(STEPS) as usize;
    FRAMES.with(|f| {
        let mut f = f.borrow_mut();
        if f.0 != side {
            *f = (side, vec![None; STEPS as usize]);
        }
        f.1[step]
            .get_or_insert_with(|| {
                // Un cuarto del círculo (radio 6: 37,7 de largo) sobre el anillo tenue.
                let svg = format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.8"><circle cx="8" cy="8" r="6" stroke-opacity="0.22"/><circle cx="8" cy="8" r="6" stroke-linecap="round" stroke-dasharray="9.4 28.3" transform="rotate({} 8 8)"/></svg>"##,
                    step as i32 * 360 / STEPS
                );
                render_svg_bytes(svg.as_bytes(), side).unwrap_or_default()
            })
            .clone()
    })
}

/// Ícono propio estilo Apple/Raycast rasterizado con `resvg` al tamaño físico
/// exacto (`logical × scale`), evitando el reescalado borroso de Slint software.
pub fn tile_icon(name: &str, logical: f32, scale: f32) -> Image {
    let px = (logical * scale.clamp(0.5, 4.0)).round().clamp(8.0, 512.0) as u32;
    let key = (canonical_tile_name(name), px);
    TILE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(img) = cache.get(&key) {
            return img.clone();
        }
        let img = render_svg_bytes(tile_svg_bytes(key.0), px).unwrap_or_default();
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(key, img.clone());
        img
    })
}

/// Bases PNG del logo de Vermar (con su squircle oscuro) para preparar el
/// tamaño físico exacto en cada escala de pantalla (100 %, 125 %, 150 %…).
const LOGO_SMALL_PNG: &[u8] = include_bytes!("../ui/icons/vermar-app-small-128.png");
const LOGO_LARGE_PNG: &[u8] = include_bytes!("../ui/icons/vermar-app-256.png");

thread_local! {
    static LOGO_CACHE: RefCell<Vec<((bool, u32), Image)>> = const { RefCell::new(Vec::new()) };
}

/// Logo de Vermar con su fondo squircle al tamaño físico exacto `px`×`px`.
///
/// Al coincidir píxel a píxel con el tamaño en pantalla, el renderizador por
/// software de Slint lo copia tal cual sin aplicar escalado por vecino cercano.
pub fn vermar_logo(logical: f32, scale: f32, small: bool) -> Image {
    let px = (logical * scale.clamp(0.5, 4.0)).round().max(1.0) as u32;
    LOGO_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, img)) = cache.iter().find(|(k, _)| *k == (small, px)) {
            return img.clone();
        }
        let png = if small {
            LOGO_SMALL_PNG
        } else {
            LOGO_LARGE_PNG
        };
        let Some((w, h, straight)) = crate::icons::pixels::decode_png(png) else {
            return Image::default();
        };
        let img = resize_logo_lanczos(&straight, w, h, px);
        if cache.len() >= 24 {
            cache.remove(0);
        }
        cache.push(((small, px), img.clone()));
        img
    })
}

/// Logo de Vermar a tamaño físico exacto con un haz de luz diagonal vítreo
/// recorriéndolo de la esquina superior izquierda (`progress = 0.0`) a la
/// esquina inferior derecha (`progress = 1.0`), recortado exactamente a su
/// silueta squircle.
pub fn vermar_logo_sheen(logical: f32, scale: f32, progress: f32) -> Image {
    let base = vermar_logo(logical, scale, false);
    if progress <= 0.0 || progress >= 1.0 {
        return base;
    }
    let Some(buf) = base.to_rgba8_premultiplied() else {
        return base;
    };
    let (w, h) = (buf.width(), buf.height());
    if w < 2 || h < 2 {
        return base;
    }
    let src = buf.as_bytes();
    let mut out = vec![0u8; src.len()];
    let inv_w = 1.0 / (w - 1) as f32;
    let inv_h = 1.0 / (h - 1) as f32;
    let center = -0.28 + 1.56 * progress;
    let tint = [240.0f32, 247.0, 255.0];

    for y in 0..h {
        let ny = y as f32 * inv_h;
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let a_u8 = src[i + 3];
            if a_u8 == 0 {
                continue;
            }
            let d = (x as f32 * inv_w + ny) * 0.5;
            let dist = d - center;
            let s1 = dist / 0.135;
            let s2 = dist / 0.044;
            let s3 = (dist + 0.085) / 0.026;
            let intensity =
                ((-s1 * s1).exp() * 0.36 + (-s2 * s2).exp() * 0.46 + (-s3 * s3).exp() * 0.18)
                    .clamp(0.0, 0.88);
            if intensity < 0.004 {
                out[i..i + 4].copy_from_slice(&src[i..i + 4]);
                continue;
            }
            let a = a_u8 as f32 / 255.0;
            for c in 0..3 {
                // `src` está premultiplicado: recuperamos el canal recto, aplicamos
                // el brillo vítreo y volvemos a premultiplicar.
                let straight = (src[i + c] as f32 / a).min(255.0);
                let lifted =
                    straight + (tint[c] - straight) * intensity * 0.78 + tint[c] * intensity * 0.14;
                out[i + c] = (lifted.clamp(0.0, 255.0) * a).round().clamp(0.0, 255.0) as u8;
            }
            out[i + 3] = a_u8;
        }
    }
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &out, w, h,
    ))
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

fn lanczos_weights(src: u32, dst: u32) -> Vec<Vec<(usize, f32)>> {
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

/// Reduce con Lanczos3 premultiplicado en sRGB (sin halos oscuros alrededor de
/// trazos claros sobre fondo oscuro) y un leve enfoque en tamaños chicos.
fn resize_logo_lanczos(straight: &[u8], sw: u32, sh: u32, dst: u32) -> Image {
    let (sw_u, sh_u, dst_u) = (sw as usize, sh as usize, dst as usize);
    let xw = lanczos_weights(sw, dst);
    let yw = lanczos_weights(sh, dst);

    // Pasada horizontal en sRGB premultiplicado.
    let mut mid = vec![0f32; dst_u * sh_u * 4];
    for y in 0..sh_u {
        for (dx, weights) in xw.iter().enumerate() {
            let mut acc = [0f32; 4];
            for &(sx, w) in weights {
                let i = (y * sw_u + sx) * 4;
                let a = straight[i + 3] as f32 / 255.0;
                let aw = a * w;
                acc[0] += straight[i] as f32 * aw;
                acc[1] += straight[i + 1] as f32 * aw;
                acc[2] += straight[i + 2] as f32 * aw;
                acc[3] += straight[i + 3] as f32 * w;
            }
            mid[(y * dst_u + dx) * 4..][..4].copy_from_slice(&acc);
        }
    }

    // Pasada vertical → RGBA recto en f32 para poder aplicar enfoque sin afectar el alfa.
    let mut rgb = vec![0f32; dst_u * dst_u * 3];
    let mut alpha = vec![0f32; dst_u * dst_u];
    for (dy, weights) in yw.iter().enumerate() {
        for dx in 0..dst_u {
            let mut acc = [0f32; 4];
            for &(sy, w) in weights {
                let i = (sy * dst_u + dx) * 4;
                for c in 0..4 {
                    acc[c] += mid[i + c] * w;
                }
            }
            let a = acc[3].clamp(0.0, 255.0);
            let idx = dy * dst_u + dx;
            alpha[idx] = a;
            if a > 0.5 {
                let inv = 255.0 / a;
                for c in 0..3 {
                    rgb[idx * 3 + c] = (acc[c] * inv).clamp(0.0, 255.0);
                }
            }
        }
    }

    // Un enfoque sutil recupera la nitidez de la V en tamaños pequeños y medianos.
    // El desenfoque se pondera por el alfa: así lo transparente de afuera
    // (que no tiene color) no cuenta como negro, y el borde del squircle no
    // se aclara (antes quedaba un halo claro y esquinas como recortadas).
    // Solo se enfoca lo opaco; el borde suavizado queda como salió.
    if (8..=128).contains(&dst) {
        let premul: Vec<f32> = rgb
            .iter()
            .enumerate()
            .map(|(i, v)| v * alpha[i / 3] / 255.0)
            .collect();
        let alpha3: Vec<f32> = alpha.iter().flat_map(|&a| [a, a, a]).collect();
        let blurred_premul = blur_3x3(&premul, dst_u);
        let blurred_alpha = blur_3x3(&alpha3, dst_u);
        let amount = if dst <= 40 {
            0.28f32
        } else if dst <= 80 {
            0.18f32
        } else {
            0.12f32
        };
        let threshold = 2.0f32;
        for i in 0..rgb.len() {
            if alpha[i / 3] < 250.0 || blurred_alpha[i] < 0.5 {
                continue;
            }
            let blurred = blurred_premul[i] * 255.0 / blurred_alpha[i];
            let diff = rgb[i] - blurred;
            if diff.abs() > threshold {
                rgb[i] = (rgb[i] + diff * amount).clamp(0.0, 255.0);
            }
        }
    }

    // Slint compone directamente búferes con alfa premultiplicado.
    let mut out = vec![0u8; dst_u * dst_u * 4];
    for i in 0..(dst_u * dst_u) {
        let a_u8 = alpha[i].round().clamp(0.0, 255.0) as u8;
        let a = a_u8 as f32 / 255.0;
        let o = i * 4;
        out[o] = (rgb[i * 3] * a).round().clamp(0.0, 255.0) as u8;
        out[o + 1] = (rgb[i * 3 + 1] * a).round().clamp(0.0, 255.0) as u8;
        out[o + 2] = (rgb[i * 3 + 2] * a).round().clamp(0.0, 255.0) as u8;
        out[o + 3] = a_u8;
    }
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &out, dst, dst,
    ))
}

/// Desenfoque gaussiano 3×3 separable ([1, 2, 1] / 4) sobre RGB f32.
fn blur_3x3(src: &[f32], side: usize) -> Vec<f32> {
    let mut tmp = vec![0f32; src.len()];
    for y in 0..side {
        for x in 0..side {
            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(side - 1);
            let dst = (y * side + x) * 3;
            for c in 0..3 {
                tmp[dst + c] = 0.25 * src[(y * side + xm) * 3 + c]
                    + 0.5 * src[(y * side + x) * 3 + c]
                    + 0.25 * src[(y * side + xp) * 3 + c];
            }
        }
    }
    let mut out = vec![0f32; src.len()];
    for y in 0..side {
        let ym = y.saturating_sub(1);
        let yp = (y + 1).min(side - 1);
        for x in 0..side {
            let dst = (y * side + x) * 3;
            for c in 0..3 {
                out[dst + c] = 0.25 * tmp[(ym * side + x) * 3 + c]
                    + 0.5 * tmp[(y * side + x) * 3 + c]
                    + 0.25 * tmp[(yp * side + x) * 3 + c];
            }
        }
    }
    out
}

/// La misma silueta, de un solo color (`0xRRGGBB`).
pub fn tint(image: &Image, rgb: u32) -> Image {
    let Some(mut buffer) = image.to_rgba8_premultiplied() else {
        return image.clone();
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    for px in buffer.make_mut_slice() {
        let part = |c: u8| (c as u16 * px.a as u16 / 255) as u8;
        *px = Rgba8Pixel { r: part(r), g: part(g), b: part(b), a: px.a };
    }
    Image::from_rgba8_premultiplied(buffer)
}

/// La imagen achicada para caber en `max_w`×`max_h` píxeles físicos
/// (`cover`: para cubrir ese recuadro, como `image-fit: cover`). Si ya es
/// chica, o es un SVG, se devuelve igual.
pub fn fit(image: &Image, max_w: u32, max_h: u32, cover: bool) -> Image {
    let size = image.size();
    let (w, h) = (size.width, size.height);
    if w == 0 || h == 0 || max_w == 0 || max_h == 0 {
        return image.clone();
    }
    let sx = max_w as f32 / w as f32;
    let sy = max_h as f32 / h as f32;
    let scale = if cover { sx.max(sy) } else { sx.min(sy) };
    if scale >= 0.95 {
        return image.clone();
    }
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    // Con alfa premultiplicado, los bordes transparentes no se oscurecen.
    let Some(buffer) = image.to_rgba8_premultiplied() else {
        return image.clone();
    };
    let out = resize(
        buffer.as_bytes(),
        w as usize,
        h as usize,
        tw as usize,
        th as usize,
    );
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &out, tw, th,
    ))
}

/// Una miniatura cuadrada de `side`×`side` píxeles físicos exactos (recorta
/// el centro si no es cuadrada), achicada con filtro de área para que Slint
/// la copie píxel a píxel sin granulado, con las esquinas redondeadas
/// (`radius`, en píxeles físicos; la mitad del lado es un círculo, `0.0` sin
/// redondeo), sin depender del `clip` de Slint, que en el renderizador por
/// software deja el borde dentado. Los SVG se devuelven igual.
pub fn thumb(image: &Image, side: u32, radius: f32) -> Image {
    let size = image.size();
    let (w, h) = (size.width as usize, size.height as usize);
    if w == 0 || h == 0 || side == 0 {
        return image.clone();
    }
    let Some(buffer) = image.to_rgba8_premultiplied() else {
        return image.clone();
    };
    let src = buffer.as_bytes();
    // Centro cuadrado.
    let s = w.min(h);
    let (x0, y0) = ((w - s) / 2, (h - s) / 2);
    let mut square = Vec::with_capacity(s * s * 4);
    for y in y0..y0 + s {
        let row = (y * w + x0) * 4;
        square.extend_from_slice(&src[row..row + s * 4]);
    }
    let side_u = side as usize;
    let mut out = if s == side_u {
        square
    } else {
        resize(&square, s, s, side_u, side_u)
    };
    if radius > 0.0 {
        let half = side as f32 / 2.0;
        // Cuánto entra en la esquina (0 en los lados rectos).
        let corner = |v: usize| ((v as f32 + 0.5 - half).abs() - (half - radius)).max(0.0);
        for y in 0..side_u {
            for x in 0..side_u {
                let distance = corner(x).hypot(corner(y));
                let coverage = (radius - distance + 0.5).clamp(0.0, 1.0);
                if coverage < 1.0 {
                    let i = (y * side_u + x) * 4;
                    for c in 0..4 {
                        out[i + c] = (out[i + c] as f32 * coverage).round() as u8;
                    }
                }
            }
        }
    }
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &out, side, side,
    ))
}

/// Recorta y achica `image` para llenar un rectángulo `tw`×`th` píxeles físicos
/// exactos (como `image-fit: cover`), con las esquinas redondeadas con
/// suavizado (`radius` en píxeles físicos). Ideal para las capturas de la Tienda.
pub fn rounded_cover(image: &Image, tw: u32, th: u32, radius: f32) -> Image {
    let size = image.size();
    let (w, h) = (size.width as usize, size.height as usize);
    if w == 0 || h == 0 || tw == 0 || th == 0 {
        return image.clone();
    }
    let Some(buffer) = image.to_rgba8_premultiplied() else {
        return image.clone();
    };
    let src = buffer.as_bytes();
    let target_aspect = tw as f32 / th as f32;
    let src_aspect = w as f32 / h as f32;
    let (cw, ch, x0, y0) = if src_aspect > target_aspect {
        let cw = ((h as f32 * target_aspect).round() as usize).clamp(1, w);
        (cw, h, (w - cw) / 2, 0)
    } else {
        let ch = ((w as f32 / target_aspect).round() as usize).clamp(1, h);
        (w, ch, 0, (h - ch) / 2)
    };
    let mut cropped = Vec::with_capacity(cw * ch * 4);
    for y in y0..y0 + ch {
        let row = (y * w + x0) * 4;
        cropped.extend_from_slice(&src[row..row + cw * 4]);
    }
    let (tw_u, th_u) = (tw as usize, th as usize);
    let mut out = if (cw, ch) == (tw_u, th_u) {
        cropped
    } else {
        resize(&cropped, cw, ch, tw_u, th_u)
    };
    if radius > 0.0 {
        let hw = tw as f32 / 2.0;
        let hh = th as f32 / 2.0;
        let r = radius.min(hw).min(hh);
        let cx = |x: usize| ((x as f32 + 0.5 - hw).abs() - (hw - r)).max(0.0);
        let cy = |y: usize| ((y as f32 + 0.5 - hh).abs() - (hh - r)).max(0.0);
        for y in 0..th_u {
            let dy = cy(y);
            if dy <= 0.0 {
                continue;
            }
            for x in 0..tw_u {
                let dx = cx(x);
                if dx <= 0.0 {
                    continue;
                }
                let distance = dx.hypot(dy);
                let coverage = (r - distance + 0.5).clamp(0.0, 1.0);
                if coverage < 1.0 {
                    let i = (y * tw_u + x) * 4;
                    for c in 0..4 {
                        out[i + c] = (out[i + c] as f32 * coverage).round() as u8;
                    }
                }
            }
        }
    }
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &out, tw, th,
    ))
}

/// Para cada píxel nuevo de un eje: qué píxeles viejos caen en él y cuánto.
fn spans(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let ratio = src as f32 / dst as f32;
    (0..dst)
        .map(|d| {
            let start = d as f32 * ratio;
            let end = (start + ratio).min(src as f32);
            let mut list = Vec::new();
            let mut s = start.floor() as usize;
            while (s as f32) < end && s < src {
                let covered = (end.min(s as f32 + 1.0) - start.max(s as f32)).max(0.0);
                if covered > 0.0 {
                    list.push((s, covered / ratio));
                }
                s += 1;
            }
            list
        })
        .collect()
}

/// Filtro de área en dos pasadas (horizontal y vertical), RGBA de 8 bits.
fn resize(src: &[u8], w: usize, h: usize, tw: usize, th: usize) -> Vec<u8> {
    let xs = spans(w, tw);
    let ys = spans(h, th);
    // Pasada horizontal: h filas de tw píxeles.
    let mut mid = vec![0f32; tw * h * 4];
    for y in 0..h {
        let row = &src[y * w * 4..(y + 1) * w * 4];
        for (x, span) in xs.iter().enumerate() {
            let mut acc = [0f32; 4];
            for &(s, weight) in span {
                for c in 0..4 {
                    acc[c] += row[s * 4 + c] as f32 * weight;
                }
            }
            mid[(y * tw + x) * 4..(y * tw + x) * 4 + 4].copy_from_slice(&acc);
        }
    }
    // Pasada vertical.
    let mut out = vec![0u8; tw * th * 4];
    for (y, span) in ys.iter().enumerate() {
        for x in 0..tw {
            let mut acc = [0f32; 4];
            for &(s, weight) in span {
                for c in 0..4 {
                    acc[c] += mid[(s * tw + x) * 4 + c] * weight;
                }
            }
            for c in 0..4 {
                out[(y * tw + x) * 4 + c] = acc[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promedia_bloques() {
        // 4×2 → 2×1: cada píxel nuevo es el promedio de un bloque de 2×2.
        let mut src = Vec::new();
        for v in [0u8, 100, 200, 255, 0, 100, 200, 255] {
            src.extend_from_slice(&[v, v, v, 255]);
        }
        let out = resize(&src, 4, 2, 2, 1);
        assert_eq!(out, vec![50, 50, 50, 255, 228, 228, 228, 255]);
    }

    #[test]
    fn miniatura_cuadrada_y_redonda() {
        // Foto de 160×120 (no cuadrada) → 30×30 exactos.
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(160, 120);
        for px in buf.make_mut_slice() {
            *px = Rgba8Pixel {
                r: 200,
                g: 100,
                b: 50,
                a: 255,
            };
        }
        let img = Image::from_rgba8(buf);
        let sq = thumb(&img, 30, 0.0);
        assert_eq!((sq.size().width, sq.size().height), (30, 30));
        let b = sq.to_rgba8_premultiplied().unwrap();
        assert_eq!(b.as_bytes()[3], 255);
        let round = thumb(&img, 30, 15.0);
        let b = round.to_rgba8_premultiplied().unwrap();
        // Esquina transparente, centro opaco.
        assert_eq!(b.as_bytes()[3], 0);
        assert_eq!(b.as_bytes()[(15 * 30 + 15) * 4 + 3], 255);
    }

    #[test]
    fn pesos_suman_uno() {
        for (src, dst) in [(300, 90), (1920, 517), (7, 3)] {
            for span in spans(src, dst) {
                let total: f32 = span.iter().map(|(_, w)| w).sum();
                assert!((total - 1.0).abs() < 1e-3, "{src}->{dst}: {total}");
            }
        }
    }

    #[test]
    fn logo_tamano_exacto_por_escala() {
        let img30 = vermar_logo(24.0, 1.25, true);
        assert_eq!((img30.size().width, img30.size().height), (30, 30));
        let buf = img30.to_rgba8_premultiplied().expect("búfer válido");
        // Esquina exterior transparente (squircle redondeado) y centro opaco.
        let bytes = buf.as_bytes();
        assert_eq!(bytes[3], 0);
        assert_eq!(bytes[(15 * 30 + 15) * 4 + 3], 255);

        let img70 = vermar_logo(56.0, 1.25, false);
        assert_eq!((img70.size().width, img70.size().height), (70, 70));

        // Destello diagonal: esquina transparente intacta y centro más luminoso en p=0.5.
        let base84 = vermar_logo(84.0, 1.25, false);
        let sheen84 = vermar_logo_sheen(84.0, 1.25, 0.5);
        assert_eq!(base84.size(), sheen84.size());
        let b = base84.to_rgba8_premultiplied().unwrap();
        let s = sheen84.to_rgba8_premultiplied().unwrap();
        assert_eq!(s.as_bytes()[3], 0);
        let mid = ((52 * 105 + 52) * 4) as usize;
        assert!(s.as_bytes()[mid] > b.as_bytes()[mid]);
    }

    #[test]
    fn rasteriza_svg_al_tamano_exacto() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/icons/tiles/svgl.svg");
        let img = render_svg_rect(&path, 63, 63).expect("svg válido");
        assert_eq!((img.size().width, img.size().height), (63, 63));
        let buf = img.to_rgba8_premultiplied().expect("búfer válido");
        // Centro opaco del squircle.
        assert_eq!(buf.as_bytes()[((31 * 63 + 31) * 4 + 3) as usize], 255);
    }
}
