//! Lo mismo que `icons/direct2d.rs`, para Linux: dibuja los emojis con la
//! fuente de emojis del sistema (Noto, en casi todos). Sin esto, los que
//! también están en una fuente normal salían en blanco y negro.

use std::process::{Command, Stdio};

use swash::scale::{Render, ScaleContext, Source, StrikeWith, image::Content};
use swash::shape::ShapeContext;
use swash::{FontRef, GlyphId};

use super::super::pixels::{Rgba, fit_square, trim};

pub struct Renderer {
    font: Vec<u8>,
    shape: ShapeContext,
    scale: ScaleContext,
}

/// El tamaño al que vienen dibujados los de Noto: a este no hay que
/// agrandarlos ni achicarlos, y de ahí salen los demás.
const NATIVE: f32 = 109.0;

impl Renderer {
    pub fn new() -> Option<Self> {
        let found = Command::new("fc-match")
            .args(["-f", "%{file}", "emoji"])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let file = String::from_utf8(found.stdout).ok()?;
        // Si no hay una, el sistema contesta con cualquier otra.
        if !file.to_lowercase().contains("emoji") {
            return None;
        }
        Some(Self {
            font: std::fs::read(file.trim()).ok()?,
            shape: ShapeContext::new(),
            scale: ScaleContext::new(),
        })
    }

    pub fn render(&mut self, emoji: &str, px: u32) -> Option<Rgba> {
        let font = FontRef::from_index(&self.font, 0)?;
        // Una bandera o una familia son varios caracteres y un solo dibujo.
        let mut glyphs: Vec<GlyphId> = Vec::new();
        let mut shaper = self.shape.builder(font).size(NATIVE).build();
        shaper.add_str(emoji);
        shaper.shape_with(|cluster| {
            glyphs.extend(cluster.glyphs.iter().filter(|g| g.advance > 0.0).map(|g| g.id));
        });
        let [glyph] = glyphs[..] else {
            return None; // la fuente no lo tiene entero
        };
        let mut scaler = self.scale.builder(font).size(NATIVE).build();
        let image = Render::new(&[Source::ColorBitmap(StrikeWith::BestFit), Source::ColorOutline(0)])
            .render(&mut scaler, glyph)?;
        if image.content != Content::Color {
            return None;
        }
        let image = Rgba {
            width: image.placement.width,
            height: image.placement.height,
            px: image.data,
        };
        Some(fit_square(&trim(&image)?, px))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dibuja_los_emojis_a_color() {
        let Some(mut renderer) = Renderer::new() else {
            return; // este equipo no tiene una fuente de emojis
        };
        for emoji in ["😀", "❤️", "🇨🇴", "👩🏽‍💻"] {
            let img = renderer.render(emoji, 48).unwrap_or_else(|| panic!("no dibuja {emoji}"));
            assert_eq!((img.width, img.height), (48, 48));
            let colored = img.px.as_chunks::<4>().0.iter().filter(|p| p[3] > 200 && p[0].abs_diff(p[2]) > 40);
            assert!(colored.count() > 50, "{emoji} sin color");
        }
    }
}
