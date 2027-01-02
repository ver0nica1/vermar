//! En los sistemas donde Vermar todavía no mueve ventanas: las mismas
//! funciones que `window.rs`, que no encuentran ninguna.

use crate::layout::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Window(pub isize);

#[allow(dead_code)]
impl Window {
    pub fn foreground() -> Option<Window> {
        None
    }

    pub fn is_movable(self) -> bool {
        false
    }

    pub fn allows_changes(self) -> bool {
        false
    }

    pub fn is_maximized(self) -> bool {
        false
    }

    pub fn is_minimized(self) -> bool {
        false
    }

    pub fn resizable(self) -> bool {
        false
    }

    pub fn visible_rect(self) -> Rect {
        Rect::new(0, 0, 0, 0)
    }

    pub fn unmaximize(self) {}

    pub fn set_visible_rect(self, _target: Rect) {}

    pub fn maximize(self) {}

    pub fn minimize(self) {}

    pub fn restore(self) {}

    pub fn is_topmost(self) -> bool {
        false
    }

    pub fn set_topmost(self, _on: bool) {}

    pub fn screen(self) -> Screen {
        Screen {
            work: Rect::new(0, 0, 0, 0),
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Screen {
    pub work: Rect,
    pub scale: f32,
}

impl Screen {
    pub fn all() -> Vec<Screen> {
        Vec::new()
    }

    pub fn same(&self, _other: &Screen) -> bool {
        true
    }
}
