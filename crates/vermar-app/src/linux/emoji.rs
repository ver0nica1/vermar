//! Lo mismo que `icons/direct2d.rs`, para Linux: todavía no se dibujan.

use super::super::pixels::Rgba;

pub struct Renderer;

impl Renderer {
    pub fn new() -> Option<Self> {
        None
    }

    pub fn render(&mut self, _emoji: &str, _px: u32) -> Option<Rgba> {
        None
    }
}
