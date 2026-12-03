//! Ícono de una app o archivo pedido al shell de Windows
//! (`IShellItemImageFactory`, lo mismo que usa el Explorador).

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::core::HSTRING;

use super::pixels::{Rgba, unpremultiply};

/// El ícono de `source` (ruta o `shell:AppsFolder\…`) para renderizar a
/// `target_px`×`target_px`. Devuelve alfa "recto" en sRGB.
///
/// `SIIGBF_ICONONLY`: el ícono, no una miniatura del contenido (más rápido y
/// coherente para fotos y PDF). `SIIGBF_BIGGERSIZEOK`: si el ícono existe en
/// un tamaño mayor, se entrega así en vez de reescalarlo Windows (nosotros lo
/// reducimos con Lanczos3).
///
/// Cuando un ejecutable viejo solo trae ícono de 32×32 o 16×16 y se pide
/// grande (96/256), el Explorador lo mete dentro de un recuadro gris de 1 px.
/// Si detectamos ese recuadro, pedimos el tamaño nativo pequeño (32 o 16) para
/// obtener el dibujo limpio sin marco.
pub fn shell_icon(source: &str, target_px: u32) -> Option<Rgba> {
    // SAFETY: llamadas COM/GDI estándar en un hilo con COM iniciado.
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(source), None).ok()?;
        let want = (target_px * 3).clamp(96, 128);
        let img = fetch_bitmap(&factory, want)?;
        if !has_thumbnail_frame(&img) {
            return Some(img);
        }
        if let Some(small) = fetch_bitmap(&factory, 32) {
            if !has_thumbnail_frame(&small) {
                return Some(small);
            }
            if let Some(tiny) = fetch_bitmap(&factory, 16) {
                return Some(tiny);
            }
            return Some(small);
        }
        Some(img)
    }
}

unsafe fn fetch_bitmap(factory: &IShellItemImageFactory, size: u32) -> Option<Rgba> {
    // SAFETY: el HBITMAP y el DC se liberan antes de devolver el resultado.
    unsafe {
        let side = size as i32;
        let bitmap = factory
            .GetImage(
                SIZE { cx: side, cy: side },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let mut bm = BITMAP::default();
        GetObjectW(
            HGDIOBJ(bitmap.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast()),
        );
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 1024 || h > 1024 {
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            return None;
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // negativo = filas de arriba hacia abajo
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            Some(px.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        if lines != h {
            return None;
        }
        Some(from_bgra(w as u32, h as u32, px))
    }
}

/// Detecta el marco gris semitransparente que dibuja Windows alrededor de un
/// ícono pequeño centrado en un lienzo grande (con un anillo interior vacío).
fn has_thumbnail_frame(img: &Rgba) -> bool {
    let (w, h) = (img.width as usize, img.height as usize);
    if w < 48 || h < 48 {
        return false;
    }
    let alpha = |x: usize, y: usize| img.px[(y * w + x) * 4 + 3];
    let mut border_hits = 0usize;
    let perimeter = 2 * w + 2 * h;
    for x in 0..w {
        if (1..160).contains(&alpha(x, 0)) {
            border_hits += 1;
        }
        if (1..160).contains(&alpha(x, h - 1)) {
            border_hits += 1;
        }
    }
    for y in 0..h {
        if (1..160).contains(&alpha(0, y)) {
            border_hits += 1;
        }
        if (1..160).contains(&alpha(w - 1, y)) {
            border_hits += 1;
        }
    }
    if border_hits * 10 < perimeter * 7 {
        return false;
    }
    let inset = (w.min(h) / 8).max(4);
    for x in inset..w - inset {
        if alpha(x, inset) > 8 || alpha(x, h - 1 - inset) > 8 {
            return false;
        }
    }
    for y in inset..h - inset {
        if alpha(inset, y) > 8 || alpha(w - 1 - inset, y) > 8 {
            return false;
        }
    }
    true
}

/// BGRA de Windows → RGBA con alfa "recto" en sRGB.
///
/// Windows a veces lo entrega premultiplicado y a veces recto; si algún color
/// supera a su alfa, es recto. Los íconos viejos sin canal alfa (todo en 0) se
/// toman como opacos, porque si no serían invisibles.
pub fn from_bgra(width: u32, height: u32, mut px: Vec<u8>) -> Rgba {
    let any_alpha = px.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    let mut straight = false;
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        if !any_alpha {
            p[3] = 255;
        } else if p[0] > p[3] || p[1] > p[3] || p[2] > p[3] {
            straight = true;
        }
    }
    if any_alpha && !straight {
        unpremultiply(&mut px);
    }
    Rgba { width, height, px }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convierte_bgra_y_detecta_el_tipo_de_alfa() {
        // Sin alfa: opaco.
        assert_eq!(from_bgra(1, 1, vec![10, 20, 30, 0]).px, [30, 20, 10, 255]);
        // Alfa "recto" (un color mayor que el alfa): se conserva recto.
        assert_eq!(from_bgra(1, 1, vec![0, 0, 200, 100]).px, [200, 0, 0, 100]);
        // Premultiplicado: se des-premultiplica a alfa recto.
        assert_eq!(from_bgra(1, 1, vec![0, 0, 80, 100]).px, [204, 0, 0, 100]);
    }

    #[test]
    fn detecta_el_marco_gris_de_miniatura() {
        let mut img = Rgba {
            width: 64,
            height: 64,
            px: vec![0; 64 * 64 * 4],
        };
        for x in 0..64 {
            img.px[x * 4 + 3] = 60;
            img.px[((63 * 64) + x) * 4 + 3] = 60;
        }
        for y in 0..64 {
            img.px[(y * 64) * 4 + 3] = 60;
            img.px[(y * 64 + 63) * 4 + 3] = 60;
        }
        assert!(has_thumbnail_frame(&img));
    }
}
