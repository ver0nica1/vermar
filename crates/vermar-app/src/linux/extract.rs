//! Lo mismo que `icons/extract.rs`, para Linux: el ícono de una app, del tema
//! de íconos del escritorio.

use super::pixels::{Rgba, decode_png, unpremultiply};

pub fn shell_icon(source: &str, target_px: u32) -> Option<Rgba> {
    // Más grande de lo que se va a mostrar: después se recorta y se achica.
    let px = (target_px * 3).clamp(96, 256);
    let file = vermar_apps::icon_file(source, px)?;
    let bytes = std::fs::read(&file).ok()?;
    if file.extension().is_some_and(|e| e == "svg") {
        return render_svg(&bytes, px);
    }
    let (width, height, px) = decode_png(&bytes)?;
    Some(Rgba { width, height, px })
}

fn render_svg(bytes: &[u8], px: u32) -> Option<Rgba> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).ok()?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let scale = px as f32 / w.max(h);
    let (width, height) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    let mut pixmap = tiny_skia::Pixmap::new(width.max(1), height.max(1))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let (width, height) = (pixmap.width(), pixmap.height());
    let mut px = pixmap.take();
    unpremultiply(&mut px);
    Some(Rgba { width, height, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dibuja_un_svg_al_tamano_pedido() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="5"><rect width="10" height="5" fill="#ff0000" opacity="0.5"/></svg>"##;
        let img = render_svg(svg, 100).unwrap();
        assert_eq!((img.width, img.height), (100, 50));
        let middle = &img.px[(25 * 100 + 50) * 4..][..4];
        assert!(middle[0] > 250 && middle[1] == 0 && (126..=129).contains(&middle[3]), "{middle:?}");
    }
}
