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

use vermar_core::{
    Action, Icon, NamedAction, Outcome, Provider, Query, ResultItem, score, strip_prefix,
};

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
const FAVORITE: u32 = 5;
const UNFAVORITE: u32 = 6;
const MOVE_UP: u32 = 7;
const MOVE_DOWN: u32 = 8;
const OPEN_FAVORITES: u32 = 9;
const OPEN_CONVERT: u32 = 10;
const OPEN_NAMES: u32 = 11;

/// Las vistas dentro de `color `: la palabra que va después del prefijo.
const FAVORITES_WORD: &str = "favoritos";
const CONVERT_WORD: &str = "convertir";
const NAMES_WORD: &str = "nombres";

/// Los comandos de Colores, como los de la extensión de Raycast: clave,
/// título, acción, texto del botón y palabras para encontrarlo.
const COMMANDS: &[(&str, &str, u32, &str, &str)] = &[
    ("colors:pick", "Elegir color", PICK, "Elegir", "gotero cuentagotas pipeta pantalla tomar pick"),
    ("colors:organize", "Organizar colores", OPEN_MODE, "Abrir", "guardados historial paleta organizar organize"),
    ("colors:favorites", "Colores favoritos", OPEN_FAVORITES, "Abrir", "favoritos guardados favorite"),
    ("colors:convert", "Convertir color", OPEN_CONVERT, "Abrir", "convertir hex rgb hsl oklch lch p3 formato convert"),
    ("colors:names", "Nombres de colores", OPEN_NAMES, "Abrir", "nombres nombre css names"),
];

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

/// Los colores guardados: los favoritos (en el orden que elijas) y el
/// historial (el más reciente primero). Un color está en una sola de las dos.
#[derive(Default, Clone, Debug, PartialEq)]
struct Saved {
    favorites: Vec<u32>,
    history: Vec<u32>,
}

/// Dónde está un color guardado.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// En favoritos: si es el primero y si es el último (para subir y bajar).
    Favorite { first: bool, last: bool },
    History,
    /// No está guardado (un color escrito).
    None,
}

impl Saved {
    /// Lee el archivo: un HEX por línea; los favoritos llevan `*` adelante.
    fn parse(text: &str) -> Self {
        let mut saved = Saved::default();
        for line in text.lines() {
            let (favorite, hex) = match line.trim().strip_prefix('*') {
                Some(rest) => (true, rest),
                None => (false, line),
            };
            let Some(rgb) = parse_color(hex) else {
                continue;
            };
            if saved.favorites.contains(&rgb) || saved.history.contains(&rgb) {
                continue;
            }
            if favorite {
                saved.favorites.push(rgb);
            } else if saved.history.len() < MAX_HISTORY {
                saved.history.push(rgb);
            }
        }
        saved
    }

    /// El texto del archivo: primero los favoritos, después el historial.
    fn to_text(&self) -> String {
        let favorites = self.favorites.iter().map(|c| format!("*{}\n", hex(*c)));
        let history = self.history.iter().map(|c| hex(*c) + "\n");
        favorites.chain(history).collect()
    }

    fn place(&self, rgb: u32) -> Place {
        if let Some(i) = self.favorites.iter().position(|c| *c == rgb) {
            return Place::Favorite {
                first: i == 0,
                last: i + 1 == self.favorites.len(),
            };
        }
        if self.history.contains(&rgb) {
            Place::History
        } else {
            Place::None
        }
    }

    /// Un color elegido: primero en el historial (sin repetir). Si es
    /// favorito, se queda donde está.
    fn add(&mut self, rgb: u32) {
        if self.favorites.contains(&rgb) {
            return;
        }
        self.history.retain(|x| *x != rgb);
        self.history.insert(0, rgb);
        self.history.truncate(MAX_HISTORY);
    }

    /// A favoritos, al final (sale del historial).
    fn favorite(&mut self, rgb: u32) {
        if self.favorites.contains(&rgb) {
            return;
        }
        self.history.retain(|x| *x != rgb);
        self.favorites.push(rgb);
    }

    /// Sale de favoritos y vuelve al historial, primero.
    fn unfavorite(&mut self, rgb: u32) {
        if let Some(i) = self.favorites.iter().position(|c| *c == rgb) {
            self.favorites.remove(i);
            self.history.insert(0, rgb);
            self.history.truncate(MAX_HISTORY);
        }
    }

    /// Mueve un favorito un lugar hacia arriba (`up`) o hacia abajo.
    fn move_favorite(&mut self, rgb: u32, up: bool) {
        let Some(i) = self.favorites.iter().position(|c| *c == rgb) else {
            return;
        };
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        if let Some(j) = j.filter(|j| *j < self.favorites.len()) {
            self.favorites.swap(i, j);
        }
    }

    /// Lo borra de donde esté.
    fn remove(&mut self, rgb: u32) {
        self.favorites.retain(|x| *x != rgb);
        self.history.retain(|x| *x != rgb);
    }
}

/// Los colores guardados, compartidos con el hilo de la capa (que agrega al
/// elegir). Cada cambio se guarda en el archivo.
#[derive(Clone)]
struct History {
    saved: Arc<Mutex<Saved>>,
    file: Option<PathBuf>,
}

impl History {
    fn load(file: Option<PathBuf>) -> Self {
        let saved = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|text| Saved::parse(&text))
            .unwrap_or_default();
        Self {
            saved: Arc::new(Mutex::new(saved)),
            file,
        }
    }

    fn get(&self) -> Saved {
        self.saved.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn add(&self, rgb: u32) {
        self.change(|s| s.add(rgb));
    }

    fn change(&self, edit: impl FnOnce(&mut Saved)) {
        let Ok(mut saved) = self.saved.lock() else {
            return;
        };
        edit(&mut saved);
        if let Some(file) = &self.file {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, saved.to_text());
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

/// El comando de clave `key`.
fn command_item(key: &str) -> Option<ResultItem> {
    let (key, title, id, label, _) = COMMANDS.iter().find(|c| c.0 == key)?;
    Some(
        ResultItem::new(*key, *title, Action::Custom(*id))
            .subtitle("Colores")
            .icon(Icon::Builtin("eyedropper"))
            .kind("Comando")
            .primary_label(label),
    )
}

/// Un aviso en una vista (no hace nada al presionar Enter).
fn notice(key: &str, title: &str, subtitle: &str) -> ResultItem {
    ResultItem::new(key, title, Action::Custom(NOTHING))
        .subtitle(subtitle)
        .icon(Icon::Builtin("info"))
        .kind("Colores")
        .no_usage()
        .score(score::TOP)
}

/// La vista de `color …` y lo que se escribió después: "favoritos coral" →
/// (Favoritos, "coral"); cualquier otra cosa es "Organizar colores".
fn view_of(filter: &str) -> (Option<&'static str>, &str) {
    for word in [FAVORITES_WORD, CONVERT_WORD, NAMES_WORD] {
        let head = filter.get(..word.len());
        let rest = filter.get(word.len()..).unwrap_or("");
        if head.is_some_and(|h| h.eq_ignore_ascii_case(word))
            && (rest.is_empty() || rest.starts_with(' '))
        {
            return (Some(word), rest.trim());
        }
    }
    (None, filter)
}

/// Un color en el formato `format`, con su nombre y sus acciones. `place`:
/// dónde está guardado (cambia lo que hay en Ctrl+K).
fn color_item(rgb: u32, format: Format, place: Place) -> ResultItem {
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
    match place {
        Place::Favorite { first, last } => {
            item = item.extra_key("Quitar de favoritos", Action::Custom(UNFAVORITE), "Ctrl+Shift+F");
            if !first {
                item = item.extra_key("Subir", Action::Custom(MOVE_UP), "Ctrl+Shift+Up");
            }
            if !last {
                item = item.extra_key("Bajar", Action::Custom(MOVE_DOWN), "Ctrl+Shift+Down");
            }
            item.extra("Borrar", Action::Custom(DELETE))
        }
        Place::History => item
            .extra_key("Agregar a favoritos", Action::Custom(FAVORITE), "Ctrl+Shift+F")
            .extra("Borrar del historial", Action::Custom(DELETE))
            .extra("Borrar todo el historial", Action::Custom(CLEAR)),
        Place::None => {
            item.extra_key("Agregar a favoritos", Action::Custom(FAVORITE), "Ctrl+Shift+F")
        }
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

/// "Organizar colores" (`color `): elegir uno, los favoritos y el historial.
/// Si se escribe un color, ese color y sus formatos.
fn organize_view(saved: &Saved, filter: &str, format: Format, out: &mut Vec<ResultItem>) {
    let written = parse_color(filter);
    if let Some(rgb) = written {
        out.push(color_item(rgb, format, saved.place(rgb)).score(score::TOP + 100_000));
        conversions(rgb, format, score::TOP + 90_000, out);
    }
    if let Some(pick) = command_item("colors:pick") {
        out.push(
            pick.subtitle("Toma un color de la pantalla")
                .no_usage()
                .score(score::TOP + 50_000),
        );
    }
    if written.is_some() {
        return;
    }
    for (i, rgb) in saved.favorites.iter().copied().enumerate() {
        if matches_saved(rgb, filter) {
            out.push(
                color_item(rgb, format, saved.place(rgb))
                    .section("Favoritos")
                    .score(score::TOP + 40_000 - i as u32),
            );
        }
    }
    for (i, rgb) in saved.history.iter().copied().enumerate() {
        if matches_saved(rgb, filter) {
            out.push(
                color_item(rgb, format, Place::History)
                    .section("Historial")
                    .score(score::TOP + 20_000 - i as u32),
            );
        }
    }
    if saved.favorites.is_empty() && saved.history.is_empty() {
        out.push(notice(
            "colors:empty",
            "Todavía no hay colores guardados",
            "Los que elijas con «Elegir color» aparecen aquí",
        ));
    }
}

/// "Colores favoritos" (`color favoritos `): solo los favoritos, en su orden.
fn favorites_view(saved: &Saved, filter: &str, format: Format, out: &mut Vec<ResultItem>) {
    if saved.favorites.is_empty() {
        out.push(notice(
            "colors:no-favorites",
            "Todavía no hay favoritos",
            "En «Organizar colores», Ctrl+Shift+F agrega un color a favoritos",
        ));
        return;
    }
    for (i, rgb) in saved.favorites.iter().copied().enumerate() {
        if matches_saved(rgb, filter) {
            out.push(
                color_item(rgb, format, saved.place(rgb))
                    .section("Favoritos")
                    .score(score::TOP + 40_000 - i as u32),
            );
        }
    }
}

/// "Convertir color" (`color convertir `): el color escrito en cada formato.
fn convert_view(saved: &Saved, filter: &str, format: Format, out: &mut Vec<ResultItem>) {
    const EXAMPLES: &str = "Por ejemplo: #ff8800, rgb(255 136 0), hsl(32 100% 50%) o coral";
    if filter.is_empty() {
        out.push(notice("colors:convert-empty", "Escribe un color para convertirlo", EXAMPLES));
        return;
    }
    let Some(rgb) = parse_color(filter) else {
        out.push(notice("colors:convert-invalid", "Eso no se reconoce como color", EXAMPLES));
        return;
    };
    out.push(color_item(rgb, format, saved.place(rgb)).score(score::TOP + 100_000));
    conversions(rgb, format, score::TOP + 90_000, out);
}

/// "Nombres de colores" (`color nombres `): los colores con nombre. Si se
/// escribe un color (`#ff8800`), los nombres más parecidos a él.
fn names_view(saved: &Saved, filter: &str, format: Format, out: &mut Vec<ResultItem>) {
    let found = names::search(filter);
    let (list, section) = match parse_color(filter) {
        Some(rgb) if found.is_empty() || filter.starts_with('#') => {
            (names::nearest(rgb, 10), "Los más parecidos")
        }
        _ => (found, "Nombres de colores"),
    };
    for (i, (rgb, name, css)) in list.into_iter().enumerate() {
        let mut item = color_item(rgb, format, saved.place(rgb));
        let value = format.apply(rgb);
        item.title = name.to_string();
        item.subtitle = format!("{css} · {value}");
        item.action = Action::Copy(name.to_string());
        item.primary_label = Some("Copiar el nombre");
        // En vez de "Copiar el nombre" (ya es Enter): el valor y el nombre CSS.
        item.extra_actions.retain(|a| a.label != "Copiar el nombre");
        let copy = |label: String, text: String| NamedAction {
            label,
            action: Action::Copy(text),
            shortcut: "",
        };
        item.extra_actions.splice(
            0..0,
            [
                copy(format!("Copiar {}", format.label()), value),
                copy("Copiar el nombre CSS".into(), css.to_string()),
            ],
        );
        out.push(item.section(section).score(score::TOP + 40_000 - i as u32));
    }
}

/// Si un color guardado coincide con lo escrito (por código o por nombre).
fn matches_saved(rgb: u32, filter: &str) -> bool {
    let needle = filter.trim().trim_start_matches('#').to_lowercase();
    needle.is_empty()
        || format!("{rgb:06x}").contains(&needle)
        || name_of(rgb).to_lowercase().contains(&needle)
}

/// El color de una fila (`color:RRGGBB`).
fn item_color(item: &ResultItem) -> Option<u32> {
    item.key
        .strip_prefix("color:")
        .filter(|hex| hex.len() == 6)
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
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
            // Los comandos (como en Raycast, "color" o "colores" los trae todos).
            for (i, (key, title, _, _, words)) in COMMANDS.iter().enumerate() {
                let words = format!("color colores picker {words}");
                if let Some(s) = query.fuzzy.best_score([*title, words.as_str()])
                    && let Some(item) = command_item(key)
                {
                    let order = (COMMANDS.len() - i) as u32;
                    out.push(item.score(score::FUZZY_BASE + s + order));
                }
            }
            // "#ff8800" en la búsqueda normal: el color (Ctrl+K: sus formatos).
            if query.text.starts_with('#')
                && let Some(rgb) = parse_color(query.text)
            {
                let place = self.history.get().place(rgb);
                out.push(color_item(rgb, format, place).score(score::TOP));
            }
            return;
        };
        let saved = self.history.get();
        match view_of(filter) {
            (Some(FAVORITES_WORD), text) => favorites_view(&saved, text, format, out),
            (Some(CONVERT_WORD), text) => convert_view(&saved, text, format, out),
            (Some(NAMES_WORD), text) => names_view(&saved, text, format, out),
            _ => organize_view(&saved, filter, format, out),
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(COMMANDS.iter().filter_map(|c| command_item(c.0)));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        command_item(key)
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
            OPEN_FAVORITES => Ok(Outcome::SetQuery(format!("{PREFIX} {FAVORITES_WORD} "))),
            OPEN_CONVERT => Ok(Outcome::SetQuery(format!("{PREFIX} {CONVERT_WORD} "))),
            OPEN_NAMES => Ok(Outcome::SetQuery(format!("{PREFIX} {NAMES_WORD} "))),
            DELETE => {
                let Some(rgb) = item_color(item) else {
                    return Ok(Outcome::Message(String::new()));
                };
                let favorite = matches!(self.history.get().place(rgb), Place::Favorite { .. });
                self.history.change(|s| s.remove(rgb));
                Ok(Outcome::Refresh(if favorite {
                    format!("{} se borró", item.title)
                } else {
                    format!("{} se borró del historial", item.title)
                }))
            }
            CLEAR => {
                if !self.confirm_clear {
                    self.confirm_clear = true;
                    return Ok(Outcome::Message(
                        "Otra vez para borrar todo el historial (los favoritos se quedan)".into(),
                    ));
                }
                self.confirm_clear = false;
                self.history.change(|s| s.history.clear());
                Ok(Outcome::Refresh("Se borró el historial de colores".into()))
            }
            FAVORITE | UNFAVORITE | MOVE_UP | MOVE_DOWN => {
                let Some(rgb) = item_color(item) else {
                    return Ok(Outcome::Message(String::new()));
                };
                self.history.change(|s| match id {
                    FAVORITE => s.favorite(rgb),
                    UNFAVORITE => s.unfavorite(rgb),
                    up_or_down => s.move_favorite(rgb, up_or_down == MOVE_UP),
                });
                Ok(Outcome::Refresh(match id {
                    FAVORITE => format!("{} está en favoritos", item.title),
                    UNFAVORITE => format!("{} salió de favoritos", item.title),
                    _ => String::new(),
                }))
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
        assert_eq!(h.get().history, [0x111111, 0x222222]);
        h.change(|s| s.favorite(0x222222));
        let again = History::load(Some(file.clone()));
        assert_eq!(again.get().favorites, [0x222222]);
        assert_eq!(again.get().history, [0x111111]);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn vistas_y_comandos() {
        assert_eq!(view_of("favoritos coral"), (Some(FAVORITES_WORD), "coral"));
        assert_eq!(view_of("Convertir"), (Some(CONVERT_WORD), ""));
        assert_eq!(view_of("nombres #ff8800"), (Some(NAMES_WORD), "#ff8800"));
        assert_eq!(view_of("favoritoss"), (None, "favoritoss"));
        assert_eq!(view_of("coral"), (None, "coral"));
        for (key, ..) in COMMANDS {
            assert!(command_item(key).is_some());
        }
    }

    #[test]
    fn favoritos() {
        // Un archivo de antes (solo HEX) se lee como historial.
        let mut s = Saved::parse("#111111\n#222222\n#333333\n");
        assert_eq!(s.history, [0x111111, 0x222222, 0x333333]);
        s.favorite(0x222222);
        s.favorite(0x333333);
        assert_eq!(s.favorites, [0x222222, 0x333333]);
        assert_eq!(s.history, [0x111111]);
        assert_eq!(s.place(0x222222), Place::Favorite { first: true, last: false });
        // Elegir un favorito no lo mueve ni lo repite en el historial.
        s.add(0x222222);
        assert_eq!(s.history, [0x111111]);
        s.move_favorite(0x333333, true);
        assert_eq!(s.favorites, [0x333333, 0x222222]);
        s.move_favorite(0x333333, true); // ya es el primero
        assert_eq!(s.favorites, [0x333333, 0x222222]);
        s.unfavorite(0x333333);
        assert_eq!(s.history, [0x333333, 0x111111]);
        assert_eq!(s.place(0x333333), Place::History);
        s.remove(0x222222);
        assert_eq!(s.place(0x222222), Place::None);
        // Se guarda y se vuelve a leer igual.
        s.favorite(0x111111);
        assert_eq!(Saved::parse(&s.to_text()), s);
    }

}
