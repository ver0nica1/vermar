//! Colores (como "Color Picker" de Raycast).
//!
//! - **Elegir color**: cubre la pantalla con una lupa (ver [`picker`]); al
//!   hacer clic copia el código HEX (`#A1B2C3`) y lo guarda en el historial.
//! - `color ` (o `colores `) muestra el historial, el más reciente primero, con
//!   una muestra de cada color. Enter copia el HEX; Ctrl+K: copiar RGB o HSL,
//!   pegarlo, borrarlo o borrar todo el historial.
//! - Escribir un color (`#ff8800`, `rgb(255 136 0)`) muestra sus formatos,
//!   también en la búsqueda normal si empieza con `#`.
//!
//! El historial se guarda en `%LOCALAPPDATA%\vermar\colors.txt` (un HEX por línea).

pub mod picker;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vermar_core::{Action, Icon, Outcome, Provider, Query, ResultItem, score, strip_prefix};

pub const PREFIX: &str = "color";
const LONG_PREFIX: &str = "colores";
/// Cuántos colores guarda el historial.
const MAX_HISTORY: usize = 50;
/// Espera antes de capturar la pantalla, para que el launcher ya se haya ido.
const HIDE_DELAY: Duration = Duration::from_millis(180);

const PICK: u32 = 0;
const OPEN_MODE: u32 = 1;
const DELETE: u32 = 2;
const CLEAR: u32 = 3;
const NOTHING: u32 = 4;

/// 0xRRGGBB → "#RRGGBB".
pub fn hex(rgb: u32) -> String {
    format!("#{rgb:06X}")
}

/// 0xRRGGBB → "rgb(161, 178, 195)".
pub fn rgb_text(rgb: u32) -> String {
    format!(
        "rgb({}, {}, {})",
        rgb >> 16 & 0xFF,
        rgb >> 8 & 0xFF,
        rgb & 0xFF
    )
}

/// 0xRRGGBB → (tono 0–360, saturación 0–100, luminosidad 0–100).
pub fn hsl(rgb: u32) -> (u32, u32, u32) {
    let [r, g, b] = [rgb >> 16 & 0xFF, rgb >> 8 & 0xFF, rgb & 0xFF].map(|c| c as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < f32::EPSILON {
        return (0, 0, (l * 100.0).round() as u32);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (
        h.round() as u32 % 360,
        (s * 100.0).round() as u32,
        (l * 100.0).round() as u32,
    )
}

pub fn hsl_text(rgb: u32) -> String {
    let (h, s, l) = hsl(rgb);
    format!("hsl({h}, {s}%, {l}%)")
}

/// Un color escrito: `#f80`, `#ff8800`, `ff8800`, `rgb(255, 136, 0)` o
/// `rgb(255 136 0)`. `None` si no es un color.
pub fn parse_color(text: &str) -> Option<u32> {
    let t = text.trim().to_lowercase();
    if let Some(inner) = t.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<u32> = inner
            .split([',', ' '])
            .filter(|p| !p.is_empty())
            .map(|p| p.parse().ok().filter(|v| *v <= 255))
            .collect::<Option<_>>()?;
        let [r, g, b] = parts[..] else { return None };
        return Some(r << 16 | g << 8 | b);
    }
    let digits = t.strip_prefix('#').unwrap_or(&t);
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        6 => u32::from_str_radix(digits, 16).ok(),
        3 => {
            let v = u32::from_str_radix(digits, 16).ok()?;
            let (r, g, b) = (v >> 8 & 0xF, v >> 4 & 0xF, v & 0xF);
            Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
        }
        _ => None,
    }
}

/// El historial, compartido con el hilo de la capa (que agrega al elegir).
#[derive(Clone)]
struct History {
    colors: Arc<Mutex<Vec<u32>>>,
    file: Option<PathBuf>,
}

impl History {
    fn load(file: Option<PathBuf>) -> Self {
        let colors = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|text| {
                text.lines()
                    .filter_map(parse_color)
                    .take(MAX_HISTORY)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            colors: Arc::new(Mutex::new(colors)),
            file,
        }
    }

    fn list(&self) -> Vec<u32> {
        self.colors.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Lo pone primero (sin repetir) y guarda.
    fn add(&self, rgb: u32) {
        self.change(|c| {
            c.retain(|x| *x != rgb);
            c.insert(0, rgb);
            c.truncate(MAX_HISTORY);
        });
    }

    fn change(&self, edit: impl FnOnce(&mut Vec<u32>)) {
        let Ok(mut colors) = self.colors.lock() else {
            return;
        };
        edit(&mut colors);
        if let Some(file) = &self.file {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let text: String = colors.iter().map(|c| hex(*c) + "\n").collect();
            let _ = std::fs::write(file, text);
        }
    }
}

pub struct ColorsProvider {
    history: History,
    picking: Arc<AtomicBool>,
    /// "Borrar todo" espera confirmación.
    confirm_clear: bool,
}

impl ColorsProvider {
    /// `file`: dónde guardar el historial.
    pub fn new(file: Option<PathBuf>) -> Self {
        Self {
            history: History::load(file),
            picking: Arc::new(AtomicBool::new(false)),
            confirm_clear: false,
        }
    }
}

fn pick_item() -> ResultItem {
    ResultItem::new("colors:pick", "Elegir color", Action::Custom(PICK))
        .icon(Icon::Builtin("eyedropper"))
        .kind("Comando")
        .primary_label("Elegir")
}

fn open_item() -> ResultItem {
    ResultItem::new(
        "colors:open",
        "Colores guardados",
        Action::Custom(OPEN_MODE),
    )
    .icon(Icon::Builtin("eyedropper"))
    .kind("Comando")
    .primary_label("Abrir")
}

/// Un color con sus formatos y acciones. `saved`: si está en el historial.
fn color_item(rgb: u32, saved: bool) -> ResultItem {
    let item = ResultItem::new(format!("color:{rgb:06X}"), hex(rgb), Action::Copy(hex(rgb)))
        .subtitle(format!("{} · {}", rgb_text(rgb), hsl_text(rgb)))
        .icon(Icon::Color(rgb))
        .kind("Color")
        .no_usage()
        .extra("Copiar RGB", Action::Copy(rgb_text(rgb)))
        .extra("Copiar HSL", Action::Copy(hsl_text(rgb)))
        .extra("Pegar HEX", Action::Paste(hex(rgb)));
    if saved {
        item.extra("Borrar del historial", Action::Custom(DELETE))
            .extra("Borrar todo el historial", Action::Custom(CLEAR))
    } else {
        item
    }
}

fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

impl Provider for ColorsProvider {
    fn name(&self) -> &'static str {
        "colors"
    }

    fn claims(&self, raw: &str) -> bool {
        filter_of(raw).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let Some(filter) = filter_of(query.raw) else {
            if query.text.is_empty() {
                return;
            }
            for (item, words) in [
                (
                    pick_item(),
                    "color picker gotero cuentagotas pipeta elegir color pantalla hex",
                ),
                (open_item(), "colores guardados historial paleta"),
            ] {
                if let Some(s) = query.fuzzy.best_score([item.title.as_str(), words]) {
                    out.push(item.subtitle("Colores").score(score::FUZZY_BASE + s));
                }
            }
            // "#ff8800" en la búsqueda normal: sus formatos.
            if query.text.starts_with('#')
                && let Some(rgb) = parse_color(query.text)
            {
                out.push(color_item(rgb, false).score(score::TOP));
            }
            return;
        };
        let history = self.history.list();
        // Un color escrito va primero.
        if let Some(rgb) = parse_color(filter) {
            out.push(color_item(rgb, history.contains(&rgb)).score(score::TOP + 1000));
        }
        out.push(
            pick_item()
                .subtitle("Toma un color de la pantalla")
                .no_usage()
                .score(score::TOP + 500),
        );
        let needle = filter.trim().trim_start_matches('#').to_uppercase();
        let total = history.len() as u32;
        for (i, rgb) in history.into_iter().enumerate() {
            if !needle.is_empty() && !format!("{rgb:06X}").contains(&needle) {
                continue;
            }
            out.push(color_item(rgb, true).score(score::TOP + total - i as u32));
        }
        if total == 0 {
            out.push(
                ResultItem::new(
                    "colors:empty",
                    "Todavía no hay colores guardados",
                    Action::Custom(NOTHING),
                )
                .subtitle("Los que elijas con «Elegir color» aparecen aquí")
                .icon(Icon::Builtin("info"))
                .kind("Colores")
                .no_usage()
                .score(score::TOP),
            );
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(pick_item().subtitle("Colores"));
        out.push(open_item().subtitle("Colores"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        match key {
            "colors:pick" => Some(pick_item().subtitle("Colores")),
            "colors:open" => Some(open_item().subtitle("Colores")),
            _ => None,
        }
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        if id != CLEAR {
            self.confirm_clear = false;
        }
        match id {
            PICK => {
                if self.picking.swap(true, Ordering::SeqCst) {
                    return Ok(Outcome::Hide); // ya hay una capa abierta
                }
                let history = self.history.clone();
                let picking = self.picking.clone();
                std::thread::Builder::new()
                    .name("color-picker".into())
                    .spawn(move || {
                        std::thread::sleep(HIDE_DELAY);
                        if let Some(rgb) = picker::pick() {
                            let _ = vermar_clipboard::set_text(&hex(rgb));
                            history.add(rgb);
                        }
                        picking.store(false, Ordering::SeqCst);
                    })
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::Hide)
            }
            OPEN_MODE => Ok(Outcome::SetQuery(format!("{PREFIX} "))),
            DELETE => {
                if let Some(rgb) = item.key.strip_prefix("color:").and_then(parse_color) {
                    self.history.change(|c| c.retain(|x| *x != rgb));
                }
                Ok(Outcome::Message(format!(
                    "{} se borró del historial",
                    item.title
                )))
            }
            CLEAR => {
                if !self.confirm_clear {
                    self.confirm_clear = true;
                    return Ok(Outcome::Message(
                        "Otra vez para borrar todo el historial de colores".into(),
                    ));
                }
                self.confirm_clear = false;
                self.history.change(Vec::clear);
                Ok(Outcome::Message("Se borró el historial de colores".into()))
            }
            _ => Ok(Outcome::Message(String::new())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_colores_escritos() {
        assert_eq!(parse_color("#ff8800"), Some(0xFF8800));
        assert_eq!(parse_color("FF8800"), Some(0xFF8800));
        assert_eq!(parse_color("#f80"), Some(0xFF8800));
        assert_eq!(parse_color("rgb(255, 136, 0)"), Some(0xFF8800));
        assert_eq!(parse_color("rgb(255 136 0)"), Some(0xFF8800));
        assert_eq!(parse_color("rgb(300, 0, 0)"), None);
        assert_eq!(parse_color("#ff88"), None);
        assert_eq!(parse_color("hola"), None);
    }

    #[test]
    fn formatos() {
        assert_eq!(hex(0x0A0B0C), "#0A0B0C");
        assert_eq!(rgb_text(0xFF8800), "rgb(255, 136, 0)");
        assert_eq!(hsl(0xFF8800), (32, 100, 50));
        assert_eq!(hsl(0xFFFFFF), (0, 0, 100));
        assert_eq!(hsl(0x1E1E2E), (240, 21, 15));
        assert_eq!(hsl_text(0x00FF00), "hsl(120, 100%, 50%)");
    }

    #[test]
    fn el_historial_no_repite_y_se_guarda() {
        let file = std::env::temp_dir().join(format!("vermar-colors-{}.txt", std::process::id()));
        let h = History::load(Some(file.clone()));
        h.add(0x111111);
        h.add(0x222222);
        h.add(0x111111);
        assert_eq!(h.list(), [0x111111, 0x222222]);
        let again = History::load(Some(file.clone()));
        assert_eq!(again.list(), [0x111111, 0x222222]);
        let _ = std::fs::remove_file(file);
    }
}
