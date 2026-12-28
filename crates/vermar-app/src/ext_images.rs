//! Las imágenes de las extensiones (íconos, fichas y capturas), ya a su
//! tamaño: la extensión manda su vista entera con cada cambio, y volver a
//! leerlas del disco cada vez se notaría.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use slint::Image;
use vermar_core::Icon;

/// Cuántas se guardan; al pasarse se empieza de nuevo.
const MAX: usize = 400;

thread_local! {
    static IMAGES: RefCell<HashMap<String, Option<Image>>> = RefCell::new(HashMap::new());
}

pub fn clear() {
    IMAGES.with_borrow_mut(HashMap::clear);
}

/// La imagen `key`, de `make` si todavía no está.
fn cached(key: String, make: impl FnOnce() -> Option<Image>) -> Option<Image> {
    if let Some(found) = IMAGES.with_borrow(|images| images.get(&key).cloned()) {
        return found;
    }
    let image = make();
    IMAGES.with_borrow_mut(|images| {
        if images.len() >= MAX {
            images.clear();
        }
        images.insert(key, image.clone());
    });
    image
}

/// El emoji de un ícono, o vacío si es otra cosa.
pub fn emoji(icon: &Icon) -> &str {
    match icon {
        Icon::Text(text) => text,
        _ => "",
    }
}

/// Un ícono de `side` píxeles lógicos.
pub fn icon(icon: &Icon, round: bool, side: f32, scale: f32) -> Option<Image> {
    let Icon::Image(path) = icon else {
        return None;
    };
    let px = (side * scale).round().max(1.0) as u32;
    cached(format!("{path}:{px}:{round}"), || {
        crate::icons::load_icon_image(Path::new(path), px, round, false)
    })
}

/// Una imagen de `path` sin achicar.
pub fn whole(path: &str) -> Option<Image> {
    cached(path.to_string(), || Image::load_from_path(Path::new(path)).ok())
}

/// La imagen llenando `w`×`h` píxeles físicos, con las esquinas redondeadas.
pub fn cover(path: &str, w: u32, h: u32, radius: f32) -> Option<Image> {
    cached(format!("{path}:{w}x{h}"), || {
        let image = match vermar_extensions::tree::icon_svg(path) {
            Some(_) => crate::icons::load_icon_image(Path::new(path), w.min(h), false, false)?,
            None => Image::load_from_path(Path::new(path)).ok()?,
        };
        Some(crate::imgscale::rounded_cover(&image, w, h, radius))
    })
}

/// La imagen entera dentro de `w`×`h` píxeles físicos, y lo que ocupa.
pub fn contain(path: &str, w: u32, h: u32) -> Option<(Image, f32, f32)> {
    let line_art = vermar_extensions::tree::icon_svg(path).is_some() || vermar_extensions::tree::tinted(path).is_some();
    let is_svg = path.to_lowercase().ends_with(".svg");
    let image = cached(format!("{path}:in:{w}x{h}"), || {
        if line_art {
            return crate::icons::load_icon_image(Path::new(path), w.min(h), false, false);
        }
        if is_svg && let Some(image) = crate::imgscale::render_svg_rect(Path::new(path), w, h) {
            return Some(image);
        }
        let image = Image::load_from_path(Path::new(path)).ok()?;
        Some(crate::imgscale::fit(&image, w, h, false))
    })?;
    let size = image.size();
    let (iw, ih) = (size.width.max(1) as f32, size.height.max(1) as f32);
    // Una más chica que el espacio crece hasta llenarlo, como en Raycast.
    let grow = (w as f32 / iw).min(h as f32 / ih);
    Some((image, iw * grow, ih * grow))
}
