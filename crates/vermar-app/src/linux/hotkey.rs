//! Lo mismo que `hotkey.rs`, para Linux: entiende los atajos, pero todavía no
//! los registra en el escritorio.

use std::time::Instant;

/// Lo que se le avisa al resto de la app.
#[allow(dead_code)]
pub enum Event {
    Hotkey(Instant),
    Item(String),
    ForegroundChanged(isize),
    MainRegistered(Result<(), String>),
}

#[allow(dead_code)]
pub enum Command {
    SetMain(Option<Hotkey>),
    SetItems(Vec<(Hotkey, String)>),
}

const ALT: u8 = 1;
const CTRL: u8 = 2;
const SHIFT: u8 = 4;
const SUPER: u8 = 8;

/// Un atajo: los modificadores y el nombre de la tecla, como la llaman los
/// escritorios de Linux (`space`, `F9`, `k`…).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    modifiers: u8,
    key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Named(&'static str),
    Function(u8),
    Char(char),
}

impl Hotkey {
    /// Convierte un texto como `"Alt+|"` o `"Ctrl+Shift+Space"` en un atajo.
    pub fn parse(text: &str) -> Result<Self, String> {
        // `rsplit_once` separa la última tecla: así "Ctrl++" funciona.
        let (mods, key) = match text.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None => text.rsplit_once('+').unwrap_or(("", text)),
        };
        let mut modifiers = 0;
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            modifiers |= match m.trim().to_lowercase().as_str() {
                "alt" => ALT,
                "ctrl" | "control" => CTRL,
                "shift" | "mayús" => SHIFT,
                "win" | "super" => SUPER,
                other => return Err(format!("modificador desconocido: {other}")),
            };
        }
        let key = key.trim();
        let lower = key.to_lowercase();
        let named = match lower.as_str() {
            "space" | "espacio" => Some("space"),
            "enter" => Some("Return"),
            "tab" => Some("Tab"),
            "esc" | "escape" => Some("Escape"),
            "backspace" => Some("BackSpace"),
            "delete" | "supr" => Some("Delete"),
            "insert" => Some("Insert"),
            "home" | "inicio" => Some("Home"),
            "end" | "fin" => Some("End"),
            "pageup" | "repág" => Some("Page_Up"),
            "pagedown" | "avpág" => Some("Page_Down"),
            "up" => Some("Up"),
            "down" => Some("Down"),
            "left" => Some("Left"),
            "right" => Some("Right"),
            "win" | "super" if modifiers == 0 => Some("Super_L"),
            _ => None,
        };
        let function = lower
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .filter(|n| (1..=24).contains(n));
        let mut chars = lower.chars();
        let key = match (named, function, chars.next(), chars.next()) {
            (Some(name), ..) => Key::Named(name),
            (None, Some(n), ..) => Key::Function(n),
            (None, None, Some(c), None) => Key::Char(c),
            _ => return Err(format!("tecla desconocida: {key}")),
        };
        Ok(Self { modifiers, key })
    }

    /// ¿Es la tecla Windows (Súper) sola?
    pub fn is_win_alone(&self) -> bool {
        self.key == Key::Named("Super_L")
    }

    /// ¿Es una tecla de función (F1–F24)? Esas pueden usarse sin modificador.
    pub fn is_function_key(&self) -> bool {
        matches!(self.key, Key::Function(_))
    }

    /// ¿Tiene Ctrl, Alt o Súper? (Shift solo no basta: chocaría al escribir.)
    pub fn has_modifier(&self) -> bool {
        self.modifiers & (ALT | CTRL | SUPER) != 0
    }
}

/// Valida un atajo escrito por el usuario. Devuelve el mensaje de error.
pub fn validate(text: &str) -> Result<Hotkey, String> {
    let h = Hotkey::parse(text)?;
    if !h.has_modifier() && !h.is_function_key() && !h.is_win_alone() {
        return Err("El atajo necesita Ctrl, Alt o Súper (salvo las teclas F1–F24)".into());
    }
    Ok(h)
}

pub fn is_available(_h: &Hotkey) -> bool {
    true
}

pub fn send(_command: Command) {}

pub fn spawn(_hotkey: Hotkey, _sink: impl Fn(Event) + Send + Sync + 'static) -> Result<(), String> {
    Err(vermar_core::t(
        "El atajo todavía no está disponible en este sistema",
        "The hotkey is not available on this system yet",
    )
    .into())
}

pub fn install_window_fallback() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_atajos() {
        let h = Hotkey::parse("Ctrl+Shift+Space").unwrap();
        assert_eq!((h.modifiers, h.key), (CTRL | SHIFT, Key::Named("space")));
        assert_eq!(Hotkey::parse("F9").unwrap().key, Key::Function(9));
        assert_eq!(Hotkey::parse("Ctrl+F").unwrap().key, Key::Char('f'));
        assert_eq!(Hotkey::parse("Ctrl++").unwrap().key, Key::Char('+'));
        assert!(Hotkey::parse("Ctrl+Patata").is_err());
        assert!(Hotkey::parse("Hiper+K").is_err());
        assert!(Hotkey::parse("Win").unwrap().is_win_alone());
        assert!(!Hotkey::parse("Win+K").unwrap().is_win_alone());
    }

    #[test]
    fn valida_que_tenga_modificador() {
        assert!(validate("K").is_err());
        assert!(validate("Shift+K").is_err());
        assert!(validate("F9").is_ok());
        assert!(validate("Ctrl+Alt+K").is_ok());
        assert!(validate("Win").is_ok());
    }
}
