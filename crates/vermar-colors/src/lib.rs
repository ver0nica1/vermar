//! Colores (como "Color Picker" de Raycast).
//!
//! - **Elegir color**: cubre la pantalla con una lupa (ver [`picker`]); al
//!   hacer clic copia el color en el formato elegido en Ajustes (HEX si no se
//!   eligió otro; ver [`Format`]) y lo guarda en el historial.
//!   Ctrl+K → «Colores guardados» abre la lista de abajo.
//! - `color ` (o `colores `) muestra el historial, el más reciente primero, con
//!   una muestra y el nombre de cada color. Enter copia en el formato elegido;
//!   Ctrl+K: pegarlo, copiarlo en cualquier otro formato o con su nombre,
//!   borrarlo o borrar todo el historial.
//! - Escribir un color (`#ff8800`, `rgb(255 136 0)`, `hsl(32 100% 50%)`,
//!   `coral`, `azul acero`) lo convierte: una fila por formato. En la búsqueda
//!   normal también, si empieza con `#`.
//!
//! El historial se guarda en `%LOCALAPPDATA%\vermar\colors.txt` (un HEX por línea).

pub mod format;
mod names;
pub mod picker;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vermar_core::{Action, Icon, Outcome, Provider, Query, ResultItem, score, strip_prefix};

pub use format::Format;
pub use names::name_of;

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
    Format::Hex.apply(rgb)
}

/// Un color escrito: `#f80`, `#ff8800`, `ff8800`, `rgb(255, 136, 0)`,
/// `rgb(255 136 0)`, `rgba(…)`, `hsl(32, 100%, 50%)`, `hsla(…)` o un nombre
/// (`coral`, `azul acero`). `None` si no es un color. La transparencia se
/// ignora.
pub fn parse_color(text: &str) -> Option<u32> {
    let t = text.trim().to_lowercase();
    let args = |name: &str| -> Option<Vec<String>> {
        let inner = t
            .strip_prefix(&format!("{name}a"))
            .or_else(|| t.strip_prefix(name))?
            .trim_start()
            .strip_prefix('(')?
            .strip_suffix(')')?;
        let parts: Vec<String> = inner
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect();
        // Tres valores, o cuatro con la transparencia (que no se usa).
        matches!(parts.len(), 3 | 4).then_some(parts)
    };
    if let Some(parts) = args("rgb") {
        let channel = |p: &str| -> Option<u32> {
            match p.strip_suffix('%') {
                Some(pct) => pct
                    .parse::<f64>()
                    .ok()
                    .filter(|v| (0.0..=100.0).contains(v))
                    .map(|v| (v * 2.55).round() as u32),
                None => p.parse().ok().filter(|v| *v <= 255),
            }
        };
        let [r, g, b] = [channel(&parts[0])?, channel(&parts[1])?, channel(&parts[2])?];
        return Some(r << 16 | g << 8 | b);
    }
    if let Some(parts) = args("hsl") {
        let h: f64 = parts[0].trim_end_matches("deg").parse().ok()?;
        let pct = |p: &str| -> Option<f64> {
            p.trim_end_matches('%')
                .parse::<f64>()
                .ok()
                .filter(|v| (0.0..=100.0).contains(v))
                .map(|v| v / 100.0)
        };
        return Some(from_hsl(h, pct(&parts[1])?, pct(&parts[2])?));
    }
    let digits = t.strip_prefix('#').unwrap_or(&t);
    if digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return match digits.len() {
            6 => u32::from_str_radix(digits, 16).ok(),
            3 => {
                let v = u32::from_str_radix(digits, 16).ok()?;
                let (r, g, b) = (v >> 8 & 0xF, v >> 4 & 0xF, v & 0xF);
                Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
            }
            _ => None,
        };
    }
    names::by_name(&t)
}

/// HSL (tono en grados, saturación y luminosidad de 0 a 1) → 0xRRGGBB.
fn from_hsl(h: f64, s: f64, l: f64) -> u32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// Para cambiar el formato desde la app (Ajustes) sin rehacer el proveedor.
#[derive(Clone, Default)]
pub struct ColorsControl {
    /// Índice en [`Format::ALL`].
    format: Arc<AtomicUsize>,
}

impl ColorsControl {
    /// El formato en que se copian los colores (Enter y Elegir color).
    pub fn set_format(&self, format: Format) {
        let index = Format::ALL.iter().position(|f| *f == format).unwrap_or(0);
        self.format.store(index, Ordering::Relaxed);
    }

    fn format(&self) -> Format {
        Format::ALL[self.format.load(Ordering::Relaxed).min(Format::ALL.len() - 1)]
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
    control: ColorsControl,
    /// "Borrar todo" espera confirmación.
    confirm_clear: bool,
}

impl ColorsProvider {
    /// `file`: dónde guardar el historial.
    pub fn new(file: Option<PathBuf>) -> Self {
        Self {
            history: History::load(file),
            picking: Arc::new(AtomicBool::new(false)),
            control: ColorsControl::default(),
            confirm_clear: false,
        }
    }

    /// Para cambiar el formato después (desde Ajustes).
    pub fn control(&self) -> ColorsControl {
        self.control.clone()
    }
}

/// El único comando de Colores: Enter elige un color de la pantalla; los
/// guardados (y el convertidor) están en Ctrl+K o con el prefijo `color `.
fn pick_item() -> ResultItem {
    ResultItem::new("colors:pick", "Elegir color", Action::Custom(PICK))
        .icon(Icon::Builtin("eyedropper"))
        .kind("Comando")
        .primary_label("Elegir")
        .extra("Colores guardados", Action::Custom(OPEN_MODE))
}

/// Un color en el formato `format`, con su nombre y sus acciones. `saved`:
/// si está en el historial.
fn color_item(rgb: u32, format: Format, saved: bool) -> ResultItem {
    let text = format.apply(rgb);
    let name = name_of(rgb);
    let mut item = ResultItem::new(format!("color:{rgb:06X}"), text.clone(), Action::Copy(text.clone()))
        .subtitle(name)
        .icon(Icon::Color(rgb))
        .kind("Color")
        .no_usage()
        .extra(format!("Pegar {}", format.label()), Action::Paste(text));
    for other in Format::ALL.into_iter().filter(|f| *f != format) {
        item = item.extra(format!("Copiar {}", other.label()), Action::Copy(other.apply(rgb)));
    }
    item = item.extra("Copiar el nombre", Action::Copy(name.to_string()));
    if saved {
        item.extra("Borrar del historial", Action::Custom(DELETE))
            .extra("Borrar todo el historial", Action::Custom(CLEAR))
    } else {
        item
    }
}

/// Las filas del convertidor: el color en cada formato (menos `skip`, que ya
/// está arriba), de mayor a menor puntaje desde `top`.
fn conversions(rgb: u32, skip: Format, top: u32, out: &mut Vec<ResultItem>) {
    for (i, f) in Format::ALL.into_iter().filter(|f| *f != skip).enumerate() {
        let text = f.apply(rgb);
        out.push(
            ResultItem::new(
                format!("color:{rgb:06X}:{}", f.id()),
                text.clone(),
                Action::Copy(text.clone()),
            )
            .subtitle(f.label())
            .icon(Icon::Color(rgb))
            .kind("Formato")
            .no_usage()
            .extra(format!("Pegar {}", f.label()), Action::Paste(text))
            .score(top - i as u32),
        );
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
        let format = self.control.format();
        let Some(filter) = filter_of(query.raw) else {
            if query.text.is_empty() {
                return;
            }
            if let Some(s) = query.fuzzy.best_score([
                "Elegir color",
                "color colores picker gotero cuentagotas pipeta pantalla hex guardados historial paleta convertir",
            ]) {
                out.push(pick_item().subtitle("Colores").score(score::FUZZY_BASE + s));
            }
            // "#ff8800" en la búsqueda normal: el color (Ctrl+K: sus formatos).
            if query.text.starts_with('#')
                && let Some(rgb) = parse_color(query.text)
            {
                out.push(color_item(rgb, format, false).score(score::TOP));
            }
            return;
        };
        let history = self.history.list();
        // Un color escrito va primero, con una fila por formato debajo.
        let written = parse_color(filter);
        if let Some(rgb) = written {
            out.push(color_item(rgb, format, history.contains(&rgb)).score(score::TOP + 1000));
            conversions(rgb, format, score::TOP + 900, out);
        }
        out.push(
            pick_item()
                .subtitle("Toma un color de la pantalla")
                .no_usage()
                .score(score::TOP + 500),
        );
        if written.is_some() {
            return;
        }
        // El historial, filtrado por código o por nombre.
        let needle = filter.trim().trim_start_matches('#').to_lowercase();
        let total = history.len() as u32;
        for (i, rgb) in history.into_iter().enumerate() {
            if !needle.is_empty()
                && !format!("{rgb:06x}").contains(&needle)
                && !name_of(rgb).to_lowercase().contains(&needle)
            {
                continue;
            }
            out.push(color_item(rgb, format, true).score(score::TOP + total - i as u32));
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
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "colors:pick").then(|| pick_item().subtitle("Colores"))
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
                let format = self.control.format();
                std::thread::Builder::new()
                    .name("color-picker".into())
                    .spawn(move || {
                        std::thread::sleep(HIDE_DELAY);
                        if let Some(rgb) = picker::pick(format) {
                            let _ = vermar_clipboard::set_text(&format.apply(rgb));
                            history.add(rgb);
                        }
                        picking.store(false, Ordering::SeqCst);
                    })
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::Hide)
            }
            OPEN_MODE => Ok(Outcome::SetQuery(format!("{PREFIX} "))),
            DELETE => {
                let rgb = item
                    .key
                    .strip_prefix("color:")
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok());
                if let Some(rgb) = rgb {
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
        assert_eq!(parse_color("rgba(255, 136, 0, 0.5)"), Some(0xFF8800));
        assert_eq!(parse_color("rgb(100% 53.33% 0%)"), Some(0xFF8800));
        assert_eq!(parse_color("hsl(32, 100%, 50%)"), Some(0xFF8800));
        assert_eq!(parse_color("hsla(120deg 100% 50% / 1)"), Some(0x00FF00));
        assert_eq!(parse_color("coral"), Some(0xFF7F50));
        assert_eq!(parse_color("Azul acero"), Some(0x4682B4));
        assert_eq!(parse_color("rgb(300, 0, 0)"), None);
        assert_eq!(parse_color("rgb(1, 2)"), None);
        assert_eq!(parse_color("#ff88"), None);
        assert_eq!(parse_color("hola"), None);
    }

    #[test]
    fn hsl_ida_y_vuelta() {
        for c in [0xFF8800, 0x1E1E2E, 0x00FF00, 0x808080, 0xFFFFFF, 0x000000] {
            let (h, s, l) = format::hsl(c);
            let back = from_hsl(h as f64, s as f64 / 100.0, l as f64 / 100.0);
            // El HSL se redondea a enteros: puede moverse un poquito.
            let diff = |shift: u32| ((c >> shift & 0xFF) as i32 - (back >> shift & 0xFF) as i32).abs();
            assert!(diff(16) <= 3 && diff(8) <= 3 && diff(0) <= 3, "{c:06X} → {back:06X}");
        }
    }

    #[test]
    fn el_formato_se_cambia_desde_afuera() {
        let provider = ColorsProvider::new(None);
        let control = provider.control();
        assert_eq!(control.format(), Format::Hex);
        control.set_format(Format::Oklch);
        assert_eq!(provider.control.format(), Format::Oklch);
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
