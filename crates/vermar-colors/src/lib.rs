//! Colores (como "Color Picker" de Raycast).
//!
//! - **Elegir color**: cubre la pantalla con una lupa (ver [`picker`]); al
//!   hacer clic copia el color en el formato elegido en Ajustes (HEX si no se
//!   eligió otro; ver [`Format`]) y lo guarda en el historial.
//! - `color ` (o `colores `) abre las vistas, armadas como las de Raycast (ver
//!   [`View`]): organizar, extraer de una imagen, favoritos, convertir,
//!   nombres y la rueda.
//! - En la búsqueda normal, un color que empieza con `#` sale con sus acciones.
//!
//! Los colores se guardan en `%LOCALAPPDATA%\vermar\colors.txt`, uno por
//! línea (ver `Saved`).

mod extract;
pub mod format;
mod groups;
mod names;
#[cfg_attr(not(windows), path = "nopicker.rs")]
pub mod picker;
pub mod wheel;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use vermar_core::{
    Action, ActionStyle, Confirm, Icon, Outcome, Provider, Query, ResultItem, i18n, score,
    strip_prefix, t,
};

use extract::{Extraction, Progress};
pub use format::Format;
pub use names::name_of;

pub const PREFIX: &str = "color";
const LONG_PREFIX: &str = "colores";
const EN_PREFIX: &str = "colors";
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
const OPEN_TITLE: u32 = 12;
const SAVE_TITLE: u32 = 13;
const CONVERT_COPY: u32 = 14;
const OPEN_EXTRACT: u32 = 15;
const OPEN_WHEEL: u32 = 16;
const PICK_WHEEL: u32 = 17;
const NEW_GROUP: u32 = 18;
const UNGROUP: u32 = 19;
const RENAME_GROUP: u32 = 20;
const DELETE_GROUP: u32 = 21;
const SAVE_GROUP: u32 = 22;
const TOGGLE: u32 = 23;
const SELECT_ALL: u32 = 24;
const CLEAR_SELECTION: u32 = 25;
/// Mover a un grupo: este número más su lugar en [`Saved::group_names`].
const MOVE_TO_GROUP: u32 = 1_000;

/// Las vistas dentro de `color `: la palabra que va después del prefijo.
const ORGANIZE_WORD: &str = "organizar";
const FAVORITES_WORD: &str = "favoritos";
const CONVERT_WORD: &str = "convertir";
const NAMES_WORD: &str = "nombres";
const EXTRACT_WORD: &str = "extraer";
const WHEEL_WORD: &str = "rueda";
const NEW_GROUP_WORD: &str = "grupo-nuevo";
const RENAME_GROUP_WORD: &str = "grupo-renombrar";
/// `color nombrar FF8800 Azul de la marca`: ponerle nombre a un color.
const TITLE_WORD: &str = "nombrar";

/// Los comandos de Colores, como los de la extensión de Raycast.
struct ColorCommand {
    key: &'static str,
    title_es: &'static str,
    title_en: &'static str,
    id: u32,
    label_es: &'static str,
    label_en: &'static str,
    icon: &'static str,
    words: &'static str,
}

const COMMANDS: &[ColorCommand] = &[
    ColorCommand {
        key: "colors:pick",
        title_es: "Elegir color",
        title_en: "Pick Color",
        id: PICK,
        label_es: "Elegir",
        label_en: "Pick",
        icon: "eyedropper",
        words: "gotero cuentagotas pipeta pantalla tomar pick eyedropper",
    },
    ColorCommand {
        key: "colors:extract",
        title_es: "Extraer colores de imagen",
        title_en: "Extract Colors from Image",
        id: OPEN_EXTRACT,
        label_es: "Abrir",
        label_en: "Open",
        icon: "app",
        words: "imagen foto paleta explorador archivo extract image",
    },
    ColorCommand {
        key: "colors:organize",
        title_es: "Organizar colores",
        title_en: "Organize Colors",
        id: OPEN_MODE,
        label_es: "Abrir",
        label_en: "Open",
        icon: "app",
        words: "guardados historial paleta organizar organize",
    },
    ColorCommand {
        key: "colors:favorites",
        title_es: "Colores favoritos",
        title_en: "Favorite Colors",
        id: OPEN_FAVORITES,
        label_es: "Abrir",
        label_en: "Open",
        icon: "app",
        words: "favoritos guardados favorite",
    },
    ColorCommand {
        key: "colors:convert",
        title_es: "Convertir color",
        title_en: "Convert Color",
        id: OPEN_CONVERT,
        label_es: "Abrir",
        label_en: "Open",
        icon: "app",
        words: "convertir hex rgb hsl oklch lch p3 formato convert",
    },
    ColorCommand {
        key: "colors:names",
        title_es: "Nombres de colores",
        title_en: "Color Names",
        id: OPEN_NAMES,
        label_es: "Abrir",
        label_en: "Open",
        icon: "app",
        words: "nombres nombre css names",
    },
    ColorCommand {
        key: "colors:wheel",
        title_es: "Rueda de colores",
        title_en: "Color Wheel",
        id: OPEN_WHEEL,
        label_es: "Abrir",
        label_en: "Open",
        icon: "app",
        words: "rueda circulo tonos wheel",
    },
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
        let [r, g, b] = [
            channel(&parts[0])?,
            channel(&parts[1])?,
            channel(&parts[2])?,
        ];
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
    if let Some(rgb) = format::parse_css(&t) {
        return Some(rgb);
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

/// Lo que pasa en otro hilo y la ventana tiene que saber.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Terminó "Extraer colores de imagen".
    Extracted,
    /// Se eligió un color de la rueda (ya está copiado).
    WheelPicked,
    /// Se cerró la lupa de la rueda (después del aviso, o si se canceló).
    WheelClosed { picked: bool },
}

/// Quien recibe los [`Event`] (la app).
type Listener = Arc<OnceLock<Box<dyn Fn(Event) + Send + Sync>>>;

/// Lo que se elige en Ajustes → Colores (las preferencias de la extensión de
/// Raycast).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// En qué formato se copian y se muestran los colores.
    pub format: Format,
    /// Enter pega el color en la app de antes, en vez de solo copiarlo.
    pub paste_first: bool,
    /// El aviso de «Elegir color» también dice cómo se llama.
    pub show_name: bool,
    /// Cuántos nombres por grupo en "Nombres de colores" (0: todos).
    pub names_per_group: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            format: Format::default(),
            paste_first: false,
            show_name: false,
            names_per_group: 5,
        }
    }
}

/// Para hablar con Colores desde la app: cambiar los ajustes sin rehacer el
/// proveedor, abrir la lupa y enterarse de lo que termina.
#[derive(Clone)]
pub struct ColorsControl {
    options: Arc<Mutex<Options>>,
    history: History,
    /// Ya hay una lupa abierta.
    picking: Arc<AtomicBool>,
    /// La lupa se abrió desde la rueda (ver [`wheel_open`](Self::wheel_open)).
    wheel: Arc<AtomicBool>,
    listener: Listener,
}

impl ColorsControl {
    fn new(history: History) -> Self {
        Self {
            options: Arc::default(),
            history,
            picking: Arc::default(),
            wheel: Arc::default(),
            listener: Arc::default(),
        }
    }

    /// Los ajustes nuevos, desde ya.
    pub fn set_options(&self, options: Options) {
        if let Ok(mut o) = self.options.lock() {
            *o = options;
        }
    }

    fn options(&self) -> Options {
        self.options.lock().map(|o| *o).unwrap_or_default()
    }

    /// `f` se llama (desde otro hilo) con cada [`Event`].
    pub fn on_event(&self, f: impl Fn(Event) + Send + Sync + 'static) {
        let _ = self.listener.set(Box::new(f));
    }

    /// Lo que va en el menú del ícono de la bandeja, como "Menu Bar Color
    /// Picker" de Raycast: hasta 9 favoritos y 9 recientes, cada uno con su
    /// color y su texto (el código y el nombre propio).
    pub fn tray_colors(&self) -> (TrayRows, TrayRows) {
        let saved = self.history.get();
        let format = self.options().format;
        let rows = |colors: &[u32]| {
            let row = |rgb: &u32| match saved.title(*rgb) {
                Some(title) => (*rgb, format!("{}  {title}", format.apply(*rgb))),
                None => (*rgb, format.apply(*rgb)),
            };
            colors.iter().take(9).map(row).collect::<Vec<_>>()
        };
        (rows(&saved.favorites), rows(&saved.history))
    }

    /// Copia un color del menú de la bandeja y muestra el aviso.
    pub fn copy_from_tray(&self, rgb: u32) {
        let Options {
            format, show_name, ..
        } = self.options();
        if vermar_clipboard::set_text(&format.apply(rgb)).is_ok() {
            let _ = std::thread::Builder::new()
                .name("color-toast".into())
                .spawn(move || picker::toast(format, show_name, rgb));
        }
    }

    /// Abre la lupa, como el comando «Elegir color».
    pub fn pick_now(&self) {
        let _ = self.pick(false);
    }

    /// Abre la lupa con la rueda a la vista. Devuelve si la abrió (no, si ya
    /// había otra).
    pub fn pick_from_wheel(&self) -> bool {
        self.pick(true).unwrap_or(false)
    }

    /// ¿La lupa está sobre la rueda? Mientras tanto el launcher no se oculta
    /// aunque pierda el foco.
    pub fn wheel_open(&self) -> bool {
        self.wheel.load(Ordering::SeqCst)
    }

    /// La app ya atendió el cierre de la lupa de la rueda.
    pub fn wheel_done(&self) {
        self.wheel.store(false, Ordering::SeqCst);
    }

    /// Abre la lupa en otro hilo; al elegir, copia el color y lo guarda en
    /// el historial. `Ok(false)` si ya había una abierta.
    fn pick(&self, from_wheel: bool) -> Result<bool, String> {
        if self.picking.swap(true, Ordering::SeqCst) {
            return Ok(false);
        }
        if from_wheel {
            self.wheel.store(true, Ordering::SeqCst);
        }
        let Options {
            format, show_name, ..
        } = self.options();
        let control = self.clone();
        std::thread::Builder::new()
            .name("color-picker".into())
            .spawn(move || {
                if !from_wheel {
                    std::thread::sleep(HIDE_DELAY);
                }
                let (history, listener) = (control.history.clone(), control.listener.clone());
                let picked = picker::pick(format, show_name, move |rgb| {
                    let _ = vermar_clipboard::set_text(&format.apply(rgb));
                    history.add(rgb);
                    if from_wheel {
                        notify(&listener, Event::WheelPicked);
                    }
                })
                .is_some();
                control.picking.store(false, Ordering::SeqCst);
                if from_wheel {
                    notify(&control.listener, Event::WheelClosed { picked });
                }
            })
            .map(|_| true)
            .map_err(|e| {
                self.picking.store(false, Ordering::SeqCst);
                self.wheel_done();
                e.to_string()
            })
    }
}

/// Colores para el menú de la bandeja: cada uno con su texto.
pub type TrayRows = Vec<(u32, String)>;

fn notify(listener: &Listener, event: Event) {
    if let Some(f) = listener.get() {
        f(event);
    }
}

/// Los colores guardados: los favoritos (en el orden que elijas) y el
/// historial (el más reciente primero). Un color está en una sola de las dos.
/// Cualquiera puede tener un nombre propio ("Azul de la marca").
#[derive(Default, Clone, Debug, PartialEq)]
struct Saved {
    favorites: Vec<u32>,
    history: Vec<u32>,
    titles: HashMap<u32, String>,
    /// Cuándo se eligió cada color (segundos desde 1970).
    dates: HashMap<u32, u64>,
    /// El grupo de cada color ("Trabajo/Calendario"), si está en uno.
    groups: HashMap<u32, String>,
}

/// Dónde está un color guardado.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// En favoritos: si es el primero y si es el último (para subir y bajar).
    Favorite {
        first: bool,
        last: bool,
    },
    History,
    /// No está guardado (un color escrito).
    None,
}

impl Saved {
    /// Lee el archivo: un HEX por línea (los favoritos con `*` adelante) y,
    /// separados por tabuladores, la fecha en que se eligió, el nombre propio
    /// y el grupo.
    fn parse(text: &str) -> Self {
        let mut saved = Saved::default();
        for line in text.lines() {
            let mut fields = line.trim().split('\t');
            let first = fields.next().unwrap_or("");
            let (favorite, hex) = match first.strip_prefix('*') {
                Some(rest) => (true, rest),
                None => (false, first),
            };
            let Some(rgb) = parse_color(hex) else {
                continue;
            };
            if saved.favorites.contains(&rgb) || saved.history.contains(&rgb) {
                continue;
            }
            if let Some(date) = fields.next().and_then(|d| d.trim().parse().ok()) {
                saved.dates.insert(rgb, date);
            }
            if let Some(title) = fields.next().map(clean_title).filter(|t| !t.is_empty()) {
                saved.titles.insert(rgb, title);
            }
            if let Some(group) = fields
                .next()
                .map(groups::normalize)
                .filter(|g| !g.is_empty())
            {
                saved.groups.insert(rgb, group);
            }
            if favorite {
                saved.favorites.push(rgb);
            } else {
                saved.history.push(rgb);
            }
        }
        saved.tidy();
        saved
    }

    /// El texto del archivo: primero los favoritos, después el historial.
    fn to_text(&self) -> String {
        let line = |rgb: u32, star: &str| {
            let date = self.dates.get(&rgb).map(u64::to_string).unwrap_or_default();
            let title = self.title(rgb).unwrap_or("");
            let group = self.group(rgb).unwrap_or("");
            let line = format!("{star}{}\t{date}\t{title}\t{group}", hex(rgb));
            format!("{}\n", line.trim_end_matches('\t'))
        };
        let favorites = self.favorites.iter().map(|c| line(*c, "*"));
        let history = self.history.iter().map(|c| line(*c, ""));
        favorites.chain(history).collect()
    }

    fn place(&self, rgb: u32) -> Place {
        if self.favorites.contains(&rgb) {
            // Como en Raycast, solo se ordenan los que no están en un grupo.
            let loose = |c: &&u32| !self.groups.contains_key(*c);
            let grouped = self.groups.contains_key(&rgb);
            return Place::Favorite {
                first: grouped || self.favorites.iter().find(loose) == Some(&rgb),
                last: grouped || self.favorites.iter().rfind(loose) == Some(&rgb),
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
        self.dates.insert(rgb, now());
        if self.favorites.contains(&rgb) {
            return;
        }
        self.history.retain(|x| *x != rgb);
        self.history.insert(0, rgb);
        // El historial se llena con los sueltos; los de un grupo se quedan.
        let mut loose = 0;
        let groups = &self.groups;
        self.history.retain(|c| {
            let grouped = groups.contains_key(c);
            loose += usize::from(!grouped);
            grouped || loose <= MAX_HISTORY
        });
        self.tidy();
    }

    /// A favoritos, al final (sale del historial).
    fn favorite(&mut self, rgb: u32) {
        if self.favorites.contains(&rgb) {
            return;
        }
        self.history.retain(|x| *x != rgb);
        self.favorites.push(rgb);
        self.dates.entry(rgb).or_insert_with(now);
    }

    /// Sale de favoritos y vuelve al historial, primero.
    fn unfavorite(&mut self, rgb: u32) {
        if let Some(i) = self.favorites.iter().position(|c| *c == rgb) {
            self.favorites.remove(i);
            self.history.insert(0, rgb);
        }
    }

    /// Mueve un favorito un lugar hacia arriba (`up`) o hacia abajo.
    fn move_favorite(&mut self, rgb: u32, up: bool) {
        let Some(i) = self.favorites.iter().position(|c| *c == rgb) else {
            return;
        };
        // El vecino que se ve al lado (los que están en un grupo no cuentan).
        let visible = |j: &usize| !self.groups.contains_key(&self.favorites[*j]);
        let j = if up {
            (0..i).rev().find(visible)
        } else {
            (i + 1..self.favorites.len()).find(visible)
        };
        if let Some(j) = j {
            // Se corre hasta ahí, sin tocar el orden de los demás.
            let color = self.favorites.remove(i);
            self.favorites.insert(j, color);
        }
    }

    /// Lo borra de donde esté.
    fn remove(&mut self, rgb: u32) {
        self.favorites.retain(|x| *x != rgb);
        self.history.retain(|x| *x != rgb);
        self.tidy();
    }

    /// El nombre propio de un color, si tiene.
    fn title(&self, rgb: u32) -> Option<&str> {
        self.titles.get(&rgb).map(String::as_str)
    }

    /// Le pone un nombre propio (vacío: se lo quita). Solo a los guardados.
    fn set_title(&mut self, rgb: u32, title: &str) {
        let title = clean_title(title);
        if title.is_empty() {
            self.titles.remove(&rgb);
        } else if self.place(rgb) != Place::None {
            self.titles.insert(rgb, title);
        }
    }

    /// El grupo de un color, si está en uno.
    fn group(&self, rgb: u32) -> Option<&str> {
        self.groups.get(&rgb).map(String::as_str)
    }

    /// Los grupos que hay, de la A a la Z.
    fn group_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.groups.values().cloned().collect();
        names.sort_by(|a, b| groups::compare(a, b));
        names.dedup();
        names
    }

    /// Todos los colores, en el orden en que se ven: favoritos, grupos e
    /// historial, con el título de cada sección (vacías, no salen).
    fn sections(&self) -> Vec<(String, Vec<u32>)> {
        let loose = |list: &[u32]| -> Vec<u32> {
            list.iter()
                .copied()
                .filter(|c| !self.groups.contains_key(c))
                .collect()
        };
        let mut sections = vec![(
            t("Favoritos", "Favorites").to_string(),
            loose(&self.favorites),
        )];
        for name in self.group_names() {
            let all = self.favorites.iter().chain(&self.history).copied();
            let colors = all.filter(|c| self.group(*c) == Some(&name)).collect();
            sections.push((groups::shown(&name), colors));
        }
        sections.push((t("Historial", "History").into(), loose(&self.history)));
        sections.retain(|(_, colors)| !colors.is_empty());
        sections
    }

    /// Los pasa a un grupo, o los saca del suyo (`None`). Solo a los guardados.
    fn set_group(&mut self, colors: &[u32], group: Option<&str>) {
        for rgb in colors {
            match group {
                Some(group) if self.place(*rgb) != Place::None => {
                    self.groups.insert(*rgb, group.to_string());
                }
                _ => {
                    self.groups.remove(rgb);
                }
            }
        }
    }

    /// Le cambia el nombre a un grupo (y a los que tiene adentro).
    fn rename_group(&mut self, from: &str, to: &str) {
        for group in self
            .groups
            .values_mut()
            .filter(|g| groups::is_inside(g, from))
        {
            *group = format!("{to}{}", &group[from.len()..]);
        }
    }

    /// Deshace un grupo (y los que tiene adentro); sus colores se quedan.
    fn delete_group(&mut self, name: &str) {
        self.groups.retain(|_, g| !groups::is_inside(g, name));
    }

    /// Olvida los datos de los colores que ya no están guardados.
    fn tidy(&mut self) {
        let (favorites, history) = (&self.favorites, &self.history);
        let kept = |rgb: &u32| favorites.contains(rgb) || history.contains(rgb);
        self.titles.retain(|rgb, _| kept(rgb));
        self.dates.retain(|rgb, _| kept(rgb));
        self.groups.retain(|rgb, _| kept(rgb));
    }

    /// Borra todos los colores (también los favoritos), como Raycast.
    fn clear(&mut self) {
        self.favorites.clear();
        self.history.clear();
        self.tidy();
    }

    /// Hace cuánto se eligió el color ("hace 3 días" / "3 days ago").
    fn ago(&self, rgb: u32) -> Option<String> {
        self.dates
            .get(&rgb)
            .map(|unix| i18n::ago_compact(*unix, now()))
    }

    /// Cuándo se eligió el color, en hora local ("3/05/2026, 9:37 p. m.").
    fn date(&self, rgb: u32) -> Option<String> {
        self.dates.get(&rgb).and_then(|unix| local_date(*unix))
    }
}

/// Los segundos desde 1970.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Una fecha (segundos desde 1970) en hora local, como la muestra Raycast:
/// "3/05/2026, 9:37 p. m." en español o "5/03/2026, 9:37 PM" en inglés.
fn local_date(unix: u64) -> Option<String> {
    let (year, month, day, hour, minute) = local_time(unix)?;
    let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
    if i18n::is_en() {
        Some(format!(
            "{}/{:02}/{}, {}:{:02} {}",
            month,
            day,
            year,
            hour12,
            minute,
            if hour < 12 { "AM" } else { "PM" },
        ))
    } else {
        Some(format!(
            "{}/{:02}/{}, {}:{:02} {}",
            day,
            month,
            year,
            hour12,
            minute,
            if hour < 12 { "a. m." } else { "p. m." },
        ))
    }
}

/// Año, mes, día, hora y minuto de `unix` en hora local.
#[cfg(windows)]
fn local_time(unix: u64) -> Option<(i64, i64, i64, i64, i64)> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // FILETIME cuenta de a 100 ns desde 1601.
    let ticks = unix.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: solo convierten fechas entre estructuras que les pasamos.
    unsafe {
        FileTimeToSystemTime(&file_time, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some((
        i64::from(local.wYear),
        i64::from(local.wMonth),
        i64::from(local.wDay),
        i64::from(local.wHour),
        i64::from(local.wMinute),
    ))
}

#[cfg(not(windows))]
fn local_time(unix: u64) -> Option<(i64, i64, i64, i64, i64)> {
    Some(vermar_core::os::local_time(Some(unix as i64)))
}

/// Un nombre propio en una sola línea, sin tabuladores y sin espacios de sobra.
fn clean_title(text: &str) -> String {
    text.split(char::is_control)
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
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
        saved.tidy();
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
    control: ColorsControl,
    extraction: Extraction,
    /// Al abrir Vermar, lo que estaba adelante era el escritorio.
    from_desktop: bool,
    /// Los marcados en "Selección múltiple".
    selected: HashSet<u32>,
    /// Los que esperan el nombre de su grupo nuevo ("Nuevo grupo").
    moving: Vec<u32>,
    /// El grupo que se está renombrando.
    renaming: String,
    /// El último formato copiado en "Convertir color" (sale primero, como en
    /// Raycast) y dónde se guarda.
    last_converted: Option<Format>,
    convert_file: Option<PathBuf>,
}

impl ColorsProvider {
    /// `file`: dónde guardar el historial.
    pub fn new(file: Option<PathBuf>) -> Self {
        let convert_file = file
            .as_ref()
            .map(|f| f.with_file_name("colors-convert.txt"));
        let last_converted = convert_file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|id| Format::from_id(&id));
        let history = History::load(file);
        Self {
            control: ColorsControl::new(history.clone()),
            history,
            extraction: Extraction::default(),
            from_desktop: false,
            selected: HashSet::new(),
            moving: Vec::new(),
            renaming: String::new(),
            last_converted,
            convert_file,
        }
    }

    /// Para cambiar el formato después (desde Ajustes).
    pub fn control(&self) -> ColorsControl {
        self.control.clone()
    }
}

/// El comando de clave `key`.
fn command_item(key: &str) -> Option<ResultItem> {
    let c = COMMANDS.iter().find(|c| c.key == key)?;
    Some(
        ResultItem::new(c.key, t(c.title_es, c.title_en), Action::Custom(c.id))
            .alt_title(t(c.title_en, c.title_es))
            .subtitle(t("Colores", "Colors"))
            .icon(Icon::Builtin("eyedropper"))
            .kind(t("Comando", "Command"))
            .command()
            .primary_label(t(c.label_es, c.label_en))
            .primary_style(ActionStyle::new(c.icon, 0)),
    )
}

/// Un aviso en una vista (no hace nada al presionar Enter).
fn notice(key: &str, title: &str, subtitle: &str) -> ResultItem {
    ResultItem::new(key, title, Action::Custom(NOTHING))
        .subtitle(subtitle)
        .icon(Icon::Builtin("info"))
        .kind(t("Colores", "Colors"))
        .no_usage()
        .score(score::TOP)
}

/// Las vistas de Colores. El launcher las abre con la flecha para volver y
/// deja en la barra solo lo que se escribe; el prefijo va por dentro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// "Organizar colores": los favoritos y el historial, en cuadrícula.
    Organize,
    /// "Colores favoritos": solo los favoritos, en lista.
    Favorites,
    /// "Convertir color": el color escrito en cada formato.
    Convert,
    /// "Nombres de colores": los 140 colores con nombre.
    Names,
    /// "Ponerle nombre" a un color guardado.
    Title(u32),
    /// "Extraer colores de imagen": la elegida en el Explorador.
    Extract,
    /// "Rueda de colores": todos los tonos, para elegir uno con la lupa.
    Wheel,
    /// "Nuevo grupo", con los colores que se van a pasar.
    NewGroup,
    /// "Renombrar grupo".
    RenameGroup,
}

impl View {
    /// El prefijo que el launcher agrega por dentro (`color favoritos`).
    pub fn prefix(self) -> String {
        match self {
            View::Organize => format!("{PREFIX} {ORGANIZE_WORD}"),
            View::Favorites => format!("{PREFIX} {FAVORITES_WORD}"),
            View::Convert => format!("{PREFIX} {CONVERT_WORD}"),
            View::Names => format!("{PREFIX} {NAMES_WORD}"),
            View::Title(rgb) => format!("{PREFIX} {TITLE_WORD} {rgb:06X}"),
            View::Extract => format!("{PREFIX} {EXTRACT_WORD}"),
            View::Wheel => format!("{PREFIX} {WHEEL_WORD}"),
            View::NewGroup => format!("{PREFIX} {NEW_GROUP_WORD}"),
            View::RenameGroup => format!("{PREFIX} {RENAME_GROUP_WORD}"),
        }
    }

    /// El nombre de la vista (abajo a la izquierda).
    pub fn title(self) -> &'static str {
        match self {
            View::Organize => t("Organizar colores", "Organize Colors"),
            View::Favorites => t("Colores favoritos", "Favorite Colors"),
            View::Convert => t("Convertir color", "Convert Color"),
            View::Names => t("Nombres de colores", "Color Names"),
            View::Title(_) => t("Editar nombre", "Edit Title"),
            View::Extract => t("Extraer colores de imagen", "Extract Colors from Image"),
            View::Wheel => t("Rueda de colores", "Color Wheel"),
            View::NewGroup => t("Nuevo grupo", "New Group"),
            View::RenameGroup => t("Renombrar grupo", "Rename Group"),
        }
    }

    /// Las opciones del selector de arriba a la derecha: (nombre, ícono).
    pub fn filters(self) -> &'static [(&'static str, &'static str)] {
        match self {
            View::Names => {
                if i18n::is_en() {
                    &[
                        ("Sort by Group", "groups"),
                        ("Sort by Similarity", "similar"),
                    ]
                } else {
                    &[
                        ("Ordenar por grupo", "groups"),
                        ("Ordenar por parecido", "similar"),
                    ]
                }
            }
            View::Organize => {
                if i18n::is_en() {
                    &[
                        ("Single Selection", "single"),
                        ("Multi-Selection", "multiple"),
                    ]
                } else {
                    &[
                        ("Selección única", "single"),
                        ("Selección múltiple", "multiple"),
                    ]
                }
            }
            View::Extract => {
                if i18n::is_en() {
                    &[
                        ("Large", "size-large"),
                        ("Medium", "size-medium"),
                        ("Small", "size-small"),
                    ]
                } else {
                    &[
                        ("Grande", "size-large"),
                        ("Mediano", "size-medium"),
                        ("Pequeño", "size-small"),
                    ]
                }
            }
            _ => &[],
        }
    }

    /// La opción elegida del selector.
    pub fn filter(self) -> usize {
        match self {
            View::Names => NAMES_SORT.load(Ordering::Relaxed),
            View::Extract => EXTRACT_SIZE.load(Ordering::Relaxed),
            View::Organize => SELECT_MODE.load(Ordering::Relaxed),
            _ => 0,
        }
    }

    pub fn set_filter(self, index: usize) {
        match self {
            View::Names => NAMES_SORT.store(index, Ordering::Relaxed),
            View::Extract => EXTRACT_SIZE.store(index, Ordering::Relaxed),
            View::Organize => SELECT_MODE.store(index, Ordering::Relaxed),
            _ => {}
        }
    }

    /// El texto de ayuda de la barra vacía.
    pub fn placeholder(self) -> &'static str {
        match self {
            View::Organize => t("Buscar…", "Search…"),
            View::Favorites => t("Buscar colores favoritos", "Search favorite colors"),
            View::Convert => t("Escribe o pega un color…", "Type or paste a color…"),
            View::Names => t("Buscar HEX (#00ff00)", "Search HEX (#00ff00)"),
            View::Title(_) => t("Color de la marca", "Brand color"),
            View::Extract => t("Buscar…", "Search…"),
            View::Wheel => t("Elige un color de la rueda", "Pick a color from the wheel"),
            View::NewGroup | View::RenameGroup => {
                t("Calendario o Trabajo/Calendario", "Calendar or Work/Calendar")
            }
        }
    }

    /// Si se muestra como cuadrícula de muestras (como en Raycast).
    pub fn grid(self) -> bool {
        match self {
            View::Organize => !multi_select(),
            View::Extract => true,
            _ => false,
        }
    }

    /// Si es para escribir un nombre, como los formularios de Raycast: al
    /// salir se vuelve a "Organizar colores".
    pub fn is_form(self) -> bool {
        matches!(self, View::Title(_) | View::NewGroup | View::RenameGroup)
    }

    /// Cuántas muestras por fila, en las que son cuadrícula.
    pub fn columns(self) -> usize {
        match self {
            // Grande, mediano y pequeño, como en Raycast.
            View::Extract => [4, 6, 8][self.filter().min(2)],
            _ => 5,
        }
    }
}

/// Cómo se ordenan los nombres en "Nombres de colores" (0: por grupo, 1: por
/// parecido). Como en Raycast, se recuerda (mientras Vermar siga abierto).
static NAMES_SORT: AtomicUsize = AtomicUsize::new(0);

/// "Organizar colores" (0: selección única, 1: múltiple).
static SELECT_MODE: AtomicUsize = AtomicUsize::new(0);

fn multi_select() -> bool {
    SELECT_MODE.load(Ordering::Relaxed) == 1
}

/// El tamaño de las muestras en "Extraer colores" (0: grande… 2: pequeño).
static EXTRACT_SIZE: AtomicUsize = AtomicUsize::new(0);

/// La vista de `color …` y lo que se escribió después: "color favoritos
/// coral" → (Favoritos, "coral"); `color coral` → (Organizar, "coral").
pub fn view_of(raw: &str) -> Option<(View, &str)> {
    let filter = filter_of(raw)?;
    for (word, view) in [
        (ORGANIZE_WORD, View::Organize),
        ("organize", View::Organize),
        (FAVORITES_WORD, View::Favorites),
        ("favorites", View::Favorites),
        (CONVERT_WORD, View::Convert),
        ("convert", View::Convert),
        (NAMES_WORD, View::Names),
        ("names", View::Names),
        (TITLE_WORD, View::Title(0)),
        ("title", View::Title(0)),
        (EXTRACT_WORD, View::Extract),
        ("extract", View::Extract),
        (WHEEL_WORD, View::Wheel),
        ("wheel", View::Wheel),
        (NEW_GROUP_WORD, View::NewGroup),
        (RENAME_GROUP_WORD, View::RenameGroup),
    ] {
        let head = filter.get(..word.len());
        let rest = filter.get(word.len()..).unwrap_or("");
        if !head.is_some_and(|h| h.eq_ignore_ascii_case(word))
            || !(rest.is_empty() || rest.starts_with(' '))
        {
            continue;
        }
        let rest = rest.trim();
        if view != View::Title(0) {
            return Some((view, rest));
        }
        // `nombrar FF8800 Azul de la marca`
        let (code, name) = rest.split_once(' ').unwrap_or((rest, ""));
        return match u32::from_str_radix(code, 16) {
            Ok(rgb) if code.len() == 6 => Some((View::Title(rgb), name.trim())),
            _ => Some((View::Organize, "")),
        };
    }
    Some((View::Organize, filter))
}

/// Un color con lo que se puede hacer con cualquiera: copiarlo, pegarlo (lo
/// primero que hace Enter se elige en Ajustes) y copiarlo en otro formato.
fn plain_color(rgb: u32, title: String, options: Options) -> ResultItem {
    let text = options.format.apply(rgb);
    let copy = (
        t("Copiar al portapapeles", "Copy to Clipboard"),
        Action::Copy(text.clone()),
    );
    let paste = (
        t("Pegar en la app activa", "Paste in Active App"),
        Action::Paste(text),
    );
    let (first, second) = if options.paste_first {
        (paste, copy)
    } else {
        (copy, paste)
    };
    let clip = ActionStyle::new("clipboard", 1);
    ResultItem::new(format!("color:{rgb:06X}"), title, first.1)
        .icon(Icon::Color(rgb))
        .round_icon(true)
        .kind("Color")
        .no_usage()
        .primary_label(first.0)
        .primary_style(clip)
        .extra_styled(second.0, second.1, clip)
        .submenu_styled(
            t("Copiar como", "Copy As"),
            "Ctrl+Shift+C",
            clip,
            Format::ALL.map(|f| {
                (
                    f.label().to_string(),
                    Action::Copy(f.apply(rgb)),
                    ActionStyle::default(),
                )
            }),
        )
}

/// Las formas de copiar varios colores, para un submenú.
fn copy_actions(colors: &[u32], format: Format) -> Vec<(String, Action, ActionStyle)> {
    groups::copies(colors, format)
        .into_iter()
        .map(|(label, text)| (label, Action::Copy(text), ActionStyle::default()))
        .collect()
}

/// Un color con las acciones de "Organizar colores" de Raycast, en su orden:
/// copiar, pegar, copiar como…, editar nombre, favoritos, selección, borrar
/// y grupos. Como en Raycast: "#122A44 Azul de la marca" y debajo cuándo se
/// eligió (o su nombre, si es de antes de guardar las fechas o no está
/// guardado). `selected`: los marcados, en "Selección múltiple".
fn color_item(
    rgb: u32,
    options: Options,
    saved: &Saved,
    selected: Option<&HashSet<u32>>,
) -> ResultItem {
    let text = options.format.apply(rgb);
    let place = saved.place(rgb);
    let group = saved.group(rgb);
    let favorite = matches!(place, Place::Favorite { .. });
    let marked = selected.is_some_and(|s| s.contains(&rgb));
    let mut shown = String::new();
    if marked {
        shown.push_str("✓ ");
    }
    // En su grupo no se ve que es favorito: lo dice la estrella.
    if favorite && group.is_some() {
        shown.push_str("★ ");
    }
    shown.push_str(&text);
    if let Some(title) = saved.title(rgb) {
        shown.push(' ');
        shown.push_str(title);
    }
    let subtitle = saved.date(rgb).unwrap_or_else(|| name_of(rgb).to_string());
    let mut item = plain_color(rgb, shown, options).subtitle(subtitle);
    if place == Place::None {
        return item.extra_key_styled(
            t("Agregar a favoritos", "Add to Favorites"),
            Action::Custom(FAVORITE),
            "Ctrl+Shift+F",
            ActionStyle::new("star", 19),
        );
    }
    item = item.extra_key_styled(
        t("Editar nombre", "Edit Title"),
        Action::Custom(OPEN_TITLE),
        "Ctrl+E",
        ActionStyle::new("pencil", 1),
    );
    match place {
        Place::Favorite { first, last } => {
            item = item.extra_key_styled(
                t("Quitar de favoritos", "Remove from Favorites"),
                Action::Custom(UNFAVORITE),
                "Ctrl+Shift+F",
                ActionStyle::new("star-off", 19),
            );
            if !first {
                item = item.extra_key_styled(
                    t("Subir favorito", "Move Favorite Up"),
                    Action::Custom(MOVE_UP),
                    "Ctrl+Shift+Up",
                    ActionStyle::new("arrow-up", 19),
                );
            }
            if !last {
                item = item.extra_key_styled(
                    t("Bajar favorito", "Move Favorite Down"),
                    Action::Custom(MOVE_DOWN),
                    "Ctrl+Shift+Down",
                    ActionStyle::new("arrow-down", 19),
                );
            }
        }
        _ => {
            item = item.extra_key_styled(
                t("Agregar a favoritos", "Add to Favorites"),
                Action::Custom(FAVORITE),
                "Ctrl+Shift+F",
                ActionStyle::new("star", 19),
            )
        }
    }
    let sections = saved.sections();
    let targets = targets(&sections, rgb, selected);
    if let Some(selected) = selected {
        item = item.kind("");
        if !selected.is_empty() {
            item = item.submenu_styled(
                t("Copiar seleccionados", "Copy Selected"),
                "Ctrl+Shift+Enter",
                ActionStyle::new("clipboard", 20),
                copy_actions(&marked_in(&sections, selected), options.format),
            );
        }
        let (toggle, toggle_icon) = if marked {
            (t("Quitar de la selección", "Deselect"), "close")
        } else {
            (t("Seleccionar", "Select"), "check")
        };
        item = item.extra_key_styled(
            format!("{toggle} {text}"),
            Action::Custom(TOGGLE),
            "Ctrl+S",
            ActionStyle::new(toggle_icon, 20),
        );
        if selected.len() < saved.favorites.len() + saved.history.len() {
            item = item.extra_key_styled(
                t("Seleccionar todos los colores", "Select All Colors"),
                Action::Custom(SELECT_ALL),
                "Ctrl+Shift+A",
                ActionStyle::new("check", 20),
            );
        }
        if !selected.is_empty() {
            item = item.extra_key_styled(
                t("Limpiar la selección", "Clear Selection"),
                Action::Custom(CLEAR_SELECTION),
                "Ctrl+Shift+Z",
                ActionStyle::new("close", 20),
            );
        }
    }
    item = item
        .extra_key_styled(
            t("Borrar color", "Delete Color"),
            Action::Custom(DELETE),
            "Ctrl+X",
            ActionStyle::danger("trash", 3),
        )
        .extra_key_styled(
            t("Borrar todos los colores", "Delete All Colors"),
            Action::Custom(CLEAR),
            "Ctrl+Shift+X",
            ActionStyle::danger("trash", 3),
        );
    // Los grupos a los que se puede pasar (no, si ya están todos ahí).
    let (move_title, remove_title) = match targets.len() {
        1 => (
            t("Mover color a un grupo", "Move Color to Group").to_string(),
            t("Sacar color del grupo", "Remove Color from Group").to_string(),
        ),
        n if i18n::is_en() => (
            format!("Move {n} Colors to Group"),
            format!("Remove {n} Colors from Group"),
        ),
        n => (
            format!("Mover {n} colores a un grupo"),
            format!("Sacar {n} colores de su grupo"),
        ),
    };
    let moves = saved
        .group_names()
        .into_iter()
        .enumerate()
        .filter(|(_, name)| targets.iter().any(|c| saved.group(*c) != Some(name)))
        .map(|(i, name)| {
            (
                groups::shown(&name),
                Action::Custom(MOVE_TO_GROUP + i as u32),
                ActionStyle::default(),
            )
        })
        .chain([(
            t("Nuevo grupo…", "New Group…").to_string(),
            Action::Custom(NEW_GROUP),
            ActionStyle::new("plus", 21),
        )]);
    item = item.submenu_styled(
        move_title,
        "Ctrl+Shift+M",
        ActionStyle::new("folder", 21),
        moves,
    );
    if targets.iter().any(|c| saved.group(*c).is_some()) {
        item = item.extra_styled(
            remove_title,
            Action::Custom(UNGROUP),
            ActionStyle::new("close", 21),
        );
    }
    if let Some(group) = group {
        let group_colors: Vec<u32> = saved
            .favorites
            .iter()
            .chain(&saved.history)
            .copied()
            .filter(|c| saved.group(*c) == Some(group))
            .collect();
        item = item
            .submenu_styled(
                t("Copiar grupo", "Copy Group"),
                "",
                ActionStyle::new("clipboard", 21),
                copy_actions(&group_colors, options.format),
            )
            .extra_styled(
                t("Renombrar grupo", "Rename Group"),
                Action::Custom(RENAME_GROUP),
                ActionStyle::new("pencil", 21),
            )
            .extra_styled(
                t("Borrar grupo", "Delete Group"),
                Action::Custom(DELETE_GROUP),
                ActionStyle::danger("trash", 21),
            );
    }
    item
}

/// Los marcados, en el orden en que se ven.
fn marked_in(sections: &[(String, Vec<u32>)], selected: &HashSet<u32>) -> Vec<u32> {
    let all = sections.iter().flat_map(|(_, colors)| colors);
    all.copied().filter(|c| selected.contains(c)).collect()
}

/// A cuáles se les hace lo de los grupos: los marcados o, si no hay, este.
fn targets(sections: &[(String, Vec<u32>)], rgb: u32, selected: Option<&HashSet<u32>>) -> Vec<u32> {
    match selected {
        Some(selected) if !selected.is_empty() => marked_in(sections, selected),
        _ => vec![rgb],
    }
}

/// "Organizar colores" (`color `): los favoritos, los grupos y el historial,
/// filtrados por lo escrito. En cuadrícula, o en lista para elegir varios.
fn organize_view(
    saved: &Saved,
    filter: &str,
    options: Options,
    selected: Option<&HashSet<u32>>,
    out: &mut Vec<ResultItem>,
) {
    if saved.favorites.is_empty() && saved.history.is_empty() {
        // Como en Raycast, Enter en la vista vacía abre la lupa.
        out.push(
            ResultItem::new(
                "colors:empty",
                t(
                    "Todavía no elegiste colores ¯\\_(ツ)_/¯",
                    "No colors picked yet ¯\\_(ツ)_/¯",
                ),
                Action::Custom(PICK),
            )
            .subtitle(t(
                "Usa «Elegir color» para elegir algunos",
                "Use “Pick Color” to pick some",
            ))
            .icon(Icon::Builtin("eyedropper"))
            .primary_label(t("Elegir color", "Pick Color"))
            .primary_style(ActionStyle::new("eyedropper", 0))
            .no_usage()
            .score(score::TOP),
        );
        return;
    }
    let mut order = score::TOP + 100_000;
    for (title, colors) in saved.sections() {
        for rgb in colors {
            if matches_saved(saved, rgb, filter) {
                order -= 1;
                out.push(
                    color_item(rgb, options, saved, selected)
                        .section(title.clone())
                        .score(order),
                );
            }
        }
    }
}

/// "Extraer colores de imagen" (`color extraer `): los de la imagen
/// elegida en el Explorador, del más usado al menos usado.
fn extract_view(
    progress: Progress,
    saved: &Saved,
    filter: &str,
    options: Options,
    out: &mut Vec<ResultItem>,
) {
    let colors = match progress {
        Progress::Idle | Progress::Working => {
            out.push(notice(
                "colors:extracting",
                t("Extrayendo colores…", "Extracting colors…"),
                "",
            ));
            return;
        }
        Progress::NoSelection => {
            out.push(notice(
                "colors:no-image",
                t("Ninguna imagen seleccionada", "No image selected"),
                t(
                    "Selecciona una imagen en el Explorador de archivos y vuelve a abrir este comando",
                    "Select an image in File Explorer and reopen this command",
                ),
            ));
            return;
        }
        Progress::NotAnImage { file } => {
            let detail = if i18n::is_en() {
                format!("“{file}” is not an image Windows can open")
            } else {
                format!("«{file}» no es una imagen que Windows pueda abrir")
            };
            out.push(notice(
                "colors:not-image",
                t(
                    "No se pudieron extraer los colores",
                    "Could not extract colors",
                ),
                &detail,
            ));
            return;
        }
        Progress::Done { colors, .. } => colors,
    };
    for (i, rgb) in colors.into_iter().enumerate() {
        if !matches_saved(saved, rgb, filter) {
            continue;
        }
        let item = plain_color(rgb, options.format.apply(rgb), options);
        let item = match saved.place(rgb) {
            Place::Favorite { .. } => item.extra_key_styled(
                t("Quitar de favoritos", "Remove from Favorites"),
                Action::Custom(UNFAVORITE),
                "Ctrl+Shift+F",
                ActionStyle::new("star-off", 19),
            ),
            _ => item.extra_key_styled(
                t("Agregar a favoritos", "Add to Favorites"),
                Action::Custom(FAVORITE),
                "Ctrl+Shift+F",
                ActionStyle::new("star", 19),
            ),
        };
        out.push(item.score(score::TOP + 1_000 - i as u32));
    }
}

/// "Colores favoritos" (`color favoritos `): una lista como la de Raycast,
/// con el código, tu nombre al lado y hace cuánto lo elegiste a la derecha.
fn favorites_view(saved: &Saved, filter: &str, options: Options, out: &mut Vec<ResultItem>) {
    if saved.favorites.is_empty() {
        out.push(
            ResultItem::new(
                "colors:no-favorites",
                t("No hay colores favoritos", "No favorite colors"),
                Action::Custom(OPEN_MODE),
            )
            .subtitle(t(
                "Agrega colores a favoritos desde Organizar colores",
                "Add favorite colors from Organize Colors",
            ))
            .icon(Icon::Builtin("heart"))
            .primary_label(t("Abrir Organizar colores", "Open Organize Colors"))
            .primary_style(ActionStyle::new("app", 0))
            .no_usage()
            .score(score::TOP),
        );
        return;
    }
    for (i, rgb) in saved.favorites.iter().copied().enumerate() {
        if !matches_saved(saved, rgb, filter) {
            continue;
        }
        let text = options.format.apply(rgb);
        // Su grupo y hace cuánto se eligió, a la derecha.
        let group = saved.group(rgb).map(groups::shown);
        let right: Vec<String> = group.into_iter().chain(saved.ago(rgb)).collect();
        out.push(
            ResultItem::new(format!("color:{rgb:06X}"), text.clone(), Action::Copy(text))
                .subtitle(saved.title(rgb).unwrap_or(""))
                .accessory(right.join("   "))
                .icon(Icon::Color(rgb))
                .round_icon(true)
                .no_usage()
                .primary_label(t("Copiar al portapapeles", "Copy to Clipboard"))
                .primary_style(ActionStyle::new("clipboard", 1))
                .extra_styled(
                    t("Quitar de favoritos", "Remove from Favorites"),
                    Action::Custom(UNFAVORITE),
                    ActionStyle::new("star-off", 19),
                )
                .extra_styled(
                    t("Abrir Organizar colores", "Open Organize Colors"),
                    Action::Custom(OPEN_MODE),
                    ActionStyle::new("app", 1),
                )
                .score(score::TOP + 40_000 - i as u32),
        );
    }
}

/// "Convertir color" (`color convertir `): como en Raycast, una fila por
/// formato con su nombre y el valor al lado; el último que copiaste va
/// primero.
fn convert_view(filter: &str, last: Option<Format>, out: &mut Vec<ResultItem>) {
    let help = t(
        "Escribe o pega un color de CSS, como #FF6363, rgb(255 99 99) o color(display-p3 1 0 0)",
        "Type or paste a CSS color, like #FF6363, rgb(255 99 99), or color(display-p3 1 0 0)",
    );
    if filter.is_empty() {
        out.push(notice(
            "colors:convert-empty",
            t("Escribe un color", "Enter a color"),
            help,
        ));
        return;
    }
    let Some(rgb) = parse_color(filter) else {
        out.push(notice(
            "colors:convert-invalid",
            t("Color no válido", "Invalid color"),
            help,
        ));
        return;
    };
    let order = last
        .into_iter()
        .chain(Format::ALL.into_iter().filter(|f| Some(*f) != last));
    for (i, f) in order.enumerate() {
        out.push(
            ResultItem::new(
                format!("colors:convert:{}:{rgb:06X}", f.id()),
                f.label(),
                Action::Custom(CONVERT_COPY),
            )
            .subtitle(f.apply(rgb))
            .icon(Icon::Builtin("none"))
            .primary_label(t("Copiar color convertido", "Copy Converted Color"))
            .primary_style(ActionStyle::new("clipboard", 1))
            .no_usage()
            .score(score::TOP + 100 - i as u32),
        );
    }
}

/// "Nombres de colores" (`color nombres `): como en Raycast, los nombres
/// más parecidos al color escrito, por grupo ("Básicos" y "HTML") o todos
/// por parecido. Cada uno con un círculo de su color y el código a la
/// derecha en una etiqueta de ese color.
fn names_view(filter: &str, per_group: usize, out: &mut Vec<ResultItem>) {
    let per_group = if per_group == 0 {
        usize::MAX
    } else {
        per_group
    };
    if filter.is_empty() {
        out.push(notice(
            "colors:names-empty",
            t(
                "Escribe un color para ver sus nombres",
                "Enter a color to see its names",
            ),
            "",
        ));
        return;
    }
    let mut rows: Vec<(&'static str, &'static str, names::Named)> = Vec::new();
    match parse_color(filter) {
        Some(rgb) if View::Names.filter() == 1 => {
            let all = names::all();
            rows.extend(
                names::nearest_in(&all, rgb, all.len())
                    .into_iter()
                    .map(|n| ("", "", n)),
            );
        }
        Some(rgb) => {
            let mut groups = [
                ("basic", t("Básicos", "Basic"), names::basic()),
                ("html", "HTML", names::all()),
            ]
            .map(|(id, title, list)| (id, title, names::nearest_in(&list, rgb, per_group)));
            // Como en Raycast: primero el grupo que tiene el color exacto.
            groups.sort_by_key(|(_, _, list)| list.first().is_none_or(|n| n.0 != rgb));
            for (id, title, list) in groups {
                rows.extend(list.into_iter().map(|n| (id, title, n)));
            }
        }
        // Un nombre a medio escribir ("azul" / "blue"): los que lo contienen.
        None => {
            let title = t("Nombres que coinciden", "Matching Names");
            rows.extend(names::search(filter).into_iter().map(|n| ("match", title, n)));
        }
    }
    if rows.is_empty() {
        out.push(notice(
            "colors:names-none",
            t("No se encontraron colores", "No colors found"),
            "",
        ));
        return;
    }
    let clip = ActionStyle::new("clipboard", 1);
    for (i, (sec_id, section, (rgb, name, css))) in rows.into_iter().enumerate() {
        out.push(
            ResultItem::new(
                format!("colors:name:{sec_id}:{css}"),
                name,
                Action::Copy(name.into()),
            )
            .subtitle(css)
            .tag(hex(rgb), rgb)
            .icon(Icon::Color(rgb))
            .round_icon(true)
            .no_usage()
            .primary_label(t("Copiar nombre", "Copy Name"))
            .primary_style(clip)
            .extra_styled(t("Copiar HEX", "Copy HEX"), Action::Copy(hex(rgb)), clip)
            .extra_styled(
                t("Copiar nombre CSS", "Copy CSS Name"),
                Action::Copy(css.into()),
                clip,
            )
            .section(section)
            .score(score::TOP + 1_000 - i as u32),
        );
    }
}

/// Si un color guardado coincide con lo escrito (por código, por su nombre
/// en español/inglés/CSS o por su nombre propio).
fn matches_saved(saved: &Saved, rgb: u32, filter: &str) -> bool {
    let needle = i18n::fold(filter.trim().trim_start_matches('#'));
    if needle.is_empty() {
        return true;
    }
    let (es, en, css) = names::names_of(rgb);
    format!("{rgb:06x}").contains(&needle)
        || i18n::fold(es).contains(&needle)
        || i18n::fold(en).contains(&needle)
        || css.contains(&needle)
        || saved
            .title(rgb)
            .is_some_and(|t| i18n::fold(t).contains(&needle))
}

/// "Ponerle nombre" (`color nombrar FF8800 Azul de la marca`): una fila que
/// guarda el nombre escrito con Enter.
fn title_view(saved: &Saved, rgb: u32, text: &str, out: &mut Vec<ResultItem>) {
    let name = clean_title(text);
    if saved.place(rgb) == Place::None {
        out.push(notice(
            "colors:title-missing",
            t("Ese color no está guardado", "That color is not saved"),
            t(
                "Solo se les pone nombre a los colores de «Organizar colores»",
                "Only colors in “Organize Colors” can be named",
            ),
        ));
        return;
    }
    let current = saved.title(rgb);
    let title = match (name.is_empty(), current) {
        (false, _) if i18n::is_en() => format!("Save title “{name}”"),
        (false, _) => format!("Guardar el nombre «{name}»"),
        (true, Some(_)) => t("Quitar el nombre", "Remove title").to_string(),
        (true, None) if i18n::is_en() => format!("Enter a title for {}", hex(rgb)),
        (true, None) => format!("Escribe un nombre para {}", hex(rgb)),
    };
    let subtitle = match current {
        Some(current) if i18n::is_en() => format!("Currently named “{current}”"),
        Some(current) => format!("Ahora se llama «{current}»"),
        None => format!("{} · {}", hex(rgb), name_of(rgb)),
    };
    out.push(
        ResultItem::new(
            format!("colors:title:{rgb:06X}:{name}"),
            title,
            Action::Custom(SAVE_TITLE),
        )
        .subtitle(subtitle)
        .icon(Icon::Color(rgb))
        .kind("Color")
        .primary_label(t("Guardar", "Save"))
        .primary_style(ActionStyle::new("download", 0))
        .no_usage()
        .score(score::TOP),
    );
}

/// "Nuevo grupo" y "Renombrar grupo": una fila que guarda el nombre escrito.
/// `renaming`: el grupo que se renombra (vacío: es uno nuevo).
fn group_view(
    saved: &Saved,
    colors: &[u32],
    renaming: &str,
    text: &str,
    out: &mut Vec<ResultItem>,
) {
    let names = saved.group_names();
    let name = groups::normalize(text);
    let shown = groups::shown(&name);
    let (title, subtitle) = if renaming.is_empty() {
        if colors.is_empty() {
            let help = t(
                "En «Organizar colores», Ctrl+K → Mover color a un grupo",
                "In “Organize Colors”, Ctrl+K → Move Color to Group",
            );
            out.push(notice(
                "colors:group-missing",
                t("Elige primero un color", "Choose a color first"),
                help,
            ));
            return;
        }
        let what = match colors {
            [one] => hex(*one),
            many if i18n::is_en() => format!("{} colors", many.len()),
            many => format!("{} colores", many.len()),
        };
        let title = if i18n::is_en() {
            format!("Move to “{shown}”")
        } else {
            format!("Mover a «{shown}»")
        };
        (title, what)
    } else if i18n::is_en() {
        (
            format!("Rename to “{shown}”"),
            format!("Currently named “{}”", groups::shown(renaming)),
        )
    } else {
        (
            format!("Renombrar a «{shown}»"),
            format!("Ahora se llama «{}»", groups::shown(renaming)),
        )
    };
    if name.is_empty() {
        let help = t(
            "Con / queda dentro de otro: Trabajo/Calendario",
            "Use / to nest inside another: Work/Calendar",
        );
        out.push(notice(
            "colors:group-empty",
            t("Escribe el nombre del grupo", "Enter a group name"),
            help,
        ));
        return;
    }
    if !renaming.is_empty() && groups::rename_taken(&names, renaming, &name) {
        out.push(notice(
            "colors:group-taken",
            t(
                "Ya hay un grupo con ese nombre",
                "A group with that name already exists",
            ),
            &shown,
        ));
        return;
    }
    let (primary_label, primary_style) = if renaming.is_empty() {
        (
            t("Mover al grupo", "Move to Group"),
            ActionStyle::new("folder", 21),
        )
    } else {
        (
            t("Renombrar grupo", "Rename Group"),
            ActionStyle::new("pencil", 21),
        )
    };
    out.push(
        ResultItem::new(
            format!("colors:group:{name}"),
            title,
            Action::Custom(SAVE_GROUP),
        )
        .subtitle(subtitle)
        .icon(Icon::Builtin("eyedropper"))
        .primary_label(primary_label)
        .primary_style(primary_style)
        .no_usage()
        .score(score::TOP),
    );
}

/// El color de una fila (`color:RRGGBB`).
fn item_color(item: &ResultItem) -> Option<u32> {
    item.key
        .strip_prefix("color:")
        .filter(|hex| hex.len() == 6)
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
}

fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX)
        .or_else(|| strip_prefix(raw, EN_PREFIX))
        .or_else(|| strip_prefix(raw, PREFIX))
}

/// A "Organizar colores" con la barra vacía.
fn back_to_organize() -> Outcome {
    Outcome::SetQuery(format!("{} ", View::Organize.prefix()))
}

impl Provider for ColorsProvider {
    fn name(&self) -> &'static str {
        "colors"
    }

    fn claims(&self, raw: &str) -> bool {
        filter_of(raw).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let options = self.control.options();
        let Some(filter) = filter_of(query.raw) else {
            if query.text.is_empty() {
                return;
            }
            // Los comandos (como en Raycast, "color" o "colores" los trae todos).
            for (i, c) in COMMANDS.iter().enumerate() {
                let words = format!("color colores colors picker {}", c.words);
                if let Some(s) = query
                    .fuzzy
                    .best_score([c.title_es, c.title_en, words.as_str()])
                    && let Some(item) = command_item(c.key)
                {
                    let order = (COMMANDS.len() - i) as u32;
                    out.push(item.score(score::FUZZY_BASE + s + order));
                }
            }
            // "#ff8800" en la búsqueda normal: el color (Ctrl+K: sus formatos).
            if query.text.starts_with('#')
                && let Some(rgb) = parse_color(query.text)
            {
                out.push(color_item(rgb, options, &self.history.get(), None).score(score::TOP));
            }
            return;
        };
        let saved = self.history.get();
        match view_of(query.raw).unwrap_or((View::Organize, filter)) {
            (View::Organize, text) => {
                // Los que ya no están (p. ej. se borraron) dejan de estar marcados.
                self.selected.retain(|c| saved.place(*c) != Place::None);
                let selected = multi_select().then_some(&self.selected);
                organize_view(&saved, text, options, selected, out);
            }
            (View::NewGroup, text) => group_view(&saved, &self.moving, "", text, out),
            (View::RenameGroup, text) => group_view(&saved, &[], &self.renaming, text, out),
            (View::Favorites, text) => favorites_view(&saved, text, options, out),
            (View::Convert, text) => convert_view(text, self.last_converted, out),
            (View::Names, text) => names_view(text, options.names_per_group, out),
            (View::Title(rgb), text) => title_view(&saved, rgb, text, out),
            (View::Extract, text) => {
                let listener = self.control.listener.clone();
                self.extraction.start(self.from_desktop, move || {
                    notify(&listener, Event::Extracted);
                });
                extract_view(self.extraction.get(), &saved, text, options, out);
            }
            // La rueda la dibuja el launcher; esta fila es lo que hace Enter.
            (View::Wheel, _) => out.push(
                ResultItem::new(
                    "colors:wheel-pick",
                    t("Elegir color", "Pick Color"),
                    Action::Custom(PICK_WHEEL),
                )
                .primary_label(t("Elegir color", "Pick Color"))
                .primary_style(ActionStyle::new("eyedropper", 0))
                .no_usage()
                .score(score::TOP),
            ),
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(COMMANDS.iter().filter_map(|c| command_item(c.key)));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        command_item(key)
    }

    fn on_show(&mut self) {
        // Todavía no tenemos el foco: se ve de dónde venía la persona.
        self.from_desktop = extract::desktop_in_front();
        self.extraction.reset();
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            PICK => self.control.pick(false).map(|_| Outcome::Hide),
            PICK_WHEEL => self
                .control
                .pick(true)
                .map(|_| Outcome::Message(String::new())),
            OPEN_EXTRACT => {
                self.extraction.reset();
                Ok(Outcome::SetQuery(format!("{} ", View::Extract.prefix())))
            }
            OPEN_WHEEL => Ok(Outcome::SetQuery(format!("{} ", View::Wheel.prefix()))),
            OPEN_MODE => {
                // Desde el comando se empieza eligiendo de a uno, como en Raycast.
                View::Organize.set_filter(0);
                self.selected.clear();
                Ok(back_to_organize())
            }
            OPEN_FAVORITES => Ok(Outcome::SetQuery(format!("{} ", View::Favorites.prefix()))),
            OPEN_CONVERT => Ok(Outcome::SetQuery(format!("{} ", View::Convert.prefix()))),
            OPEN_NAMES => Ok(Outcome::SetQuery(format!("{} ", View::Names.prefix()))),
            OPEN_TITLE => {
                let Some(rgb) = item_color(item) else {
                    return Ok(Outcome::Message(String::new()));
                };
                // Con el nombre de ahora ya escrito, para corregirlo.
                let current = self.history.get().title(rgb).unwrap_or("").to_string();
                Ok(Outcome::SetQuery(format!(
                    "{} {current}",
                    View::Title(rgb).prefix()
                )))
            }
            SAVE_TITLE => {
                let parsed = item.key.strip_prefix("colors:title:").and_then(|rest| {
                    let (code, name) = rest.split_once(':')?;
                    Some((u32::from_str_radix(code, 16).ok()?, name.to_string()))
                });
                let Some((rgb, name)) = parsed else {
                    return Ok(Outcome::Message(String::new()));
                };
                if name.is_empty() && self.history.get().title(rgb).is_none() {
                    return Ok(Outcome::Warn(
                        t(
                            "Escribe el nombre y presiona Enter",
                            "Enter a title and press Enter",
                        )
                        .into(),
                    ));
                }
                self.history.change(|s| s.set_title(rgb, &name));
                Ok(back_to_organize())
            }
            TOGGLE | SELECT_ALL | CLEAR_SELECTION => {
                match (id, item_color(item)) {
                    (TOGGLE, Some(rgb)) => {
                        if !self.selected.remove(&rgb) {
                            self.selected.insert(rgb);
                        }
                    }
                    (SELECT_ALL, _) => {
                        let saved = self.history.get();
                        self.selected
                            .extend(saved.favorites.iter().chain(&saved.history));
                    }
                    _ => self.selected.clear(),
                }
                Ok(Outcome::Refresh(match self.selected.len() {
                    0 => t("Ningún color seleccionado", "No colors selected").into(),
                    1 => t("1 color seleccionado", "1 color selected").into(),
                    n if i18n::is_en() => format!("{n} colors selected"),
                    n => format!("{n} colores seleccionados"),
                }))
            }
            NEW_GROUP | UNGROUP | RENAME_GROUP | DELETE_GROUP | MOVE_TO_GROUP.. => {
                let Some(rgb) = item_color(item) else {
                    return Ok(Outcome::Message(String::new()));
                };
                let saved = self.history.get();
                let selected = multi_select().then_some(&self.selected);
                let colors = targets(&saved.sections(), rgb, selected);
                let group = saved.group(rgb).unwrap_or("").to_string();
                let names = saved.group_names();
                match id {
                    NEW_GROUP => {
                        self.moving = colors;
                        self.renaming.clear();
                        Ok(Outcome::SetQuery(format!("{} ", View::NewGroup.prefix())))
                    }
                    UNGROUP => {
                        self.history.change(|s| s.set_group(&colors, None));
                        Ok(Outcome::Refresh(
                            t("Se sacó del grupo", "Removed from group").into(),
                        ))
                    }
                    // Con el nombre de ahora ya escrito, para corregirlo.
                    RENAME_GROUP => {
                        let query = format!("{} {group}", View::RenameGroup.prefix());
                        self.renaming = group;
                        Ok(Outcome::SetQuery(query))
                    }
                    DELETE_GROUP => {
                        let nested = names
                            .iter()
                            .any(|g| *g != group && groups::is_inside(g, &group));
                        let message = if i18n::is_en() {
                            format!(
                                "Delete “{}”{}? Colors remain in your history.",
                                groups::shown(&group),
                                if nested { " and its nested groups" } else { "" }
                            )
                        } else {
                            format!(
                                "¿Quieres borrar «{}»{}? Los colores siguen en tu historial.",
                                groups::shown(&group),
                                if nested {
                                    " y los grupos que tiene adentro"
                                } else {
                                    ""
                                }
                            )
                        };
                        Ok(Outcome::Confirm(Confirm {
                            title: t("Borrar grupo", "Delete Group").into(),
                            message,
                            button: t("Borrar", "Delete").into(),
                            icon: "trash",
                        }))
                    }
                    _ => {
                        let Some(name) = names.get((id - MOVE_TO_GROUP) as usize) else {
                            return Ok(Outcome::Message(String::new()));
                        };
                        self.history.change(|s| s.set_group(&colors, Some(name)));
                        let message = if i18n::is_en() {
                            format!("Moved to {}", groups::shown(name))
                        } else {
                            format!("Se movió a {}", groups::shown(name))
                        };
                        Ok(Outcome::Refresh(message))
                    }
                }
            }
            SAVE_GROUP => {
                let Some(name) = item.key.strip_prefix("colors:group:") else {
                    return Ok(Outcome::Message(String::new()));
                };
                if self.renaming.is_empty() {
                    let colors = std::mem::take(&mut self.moving);
                    self.history.change(|s| s.set_group(&colors, Some(name)));
                } else {
                    let from = std::mem::take(&mut self.renaming);
                    self.history.change(|s| s.rename_group(&from, name));
                }
                Ok(back_to_organize())
            }
            // Como en Raycast, borrar pregunta antes.
            DELETE => Ok(Outcome::Confirm(Confirm {
                title: t("Borrar color", "Delete Color").into(),
                message: t(
                    "¿Quieres borrar el color de tu historial?",
                    "Delete this color from your history?",
                )
                .into(),
                button: t("Borrar", "Delete").into(),
                icon: "trash",
            })),
            CLEAR => Ok(Outcome::Confirm(Confirm {
                title: t("Borrar todos los colores", "Delete All Colors").into(),
                message: t(
                    "¿Quieres borrar todos los colores de tu historial?",
                    "Delete all colors from your history?",
                )
                .into(),
                button: t("Borrar todo", "Delete All").into(),
                icon: "trash",
            })),
            CONVERT_COPY => {
                let parsed = item.key.strip_prefix("colors:convert:").and_then(|rest| {
                    let (id, code) = rest.split_once(':')?;
                    Some((Format::from_id(id)?, u32::from_str_radix(code, 16).ok()?))
                });
                let Some((format, rgb)) = parsed else {
                    return Ok(Outcome::Message(String::new()));
                };
                vermar_clipboard::set_text(&format.apply(rgb))?;
                self.last_converted = Some(format);
                if let Some(file) = &self.convert_file {
                    let _ = std::fs::write(file, format.id());
                }
                Ok(Outcome::Hide)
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
                Ok(Outcome::Refresh(
                    match id {
                        FAVORITE => t("Se agregó a favoritos", "Added to favorites"),
                        UNFAVORITE => t("Se quitó de favoritos", "Removed from favorites"),
                        MOVE_UP => t("Se subió el favorito", "Moved favorite up"),
                        _ => t("Se bajó el favorito", "Moved favorite down"),
                    }
                    .into(),
                ))
            }
            _ => Ok(Outcome::Message(String::new())),
        }
    }

    fn run_confirmed(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            DELETE => {
                if let Some(rgb) = item_color(item) {
                    self.history.change(|s| s.remove(rgb));
                }
                Ok(Outcome::Refresh(
                    t("Se borró el color", "Color deleted").into(),
                ))
            }
            DELETE_GROUP => {
                let saved = self.history.get();
                if let Some(group) = item_color(item).and_then(|rgb| saved.group(rgb)) {
                    self.history.change(|s| s.delete_group(group));
                }
                Ok(Outcome::Refresh(
                    t("Se borró el grupo", "Group deleted").into(),
                ))
            }
            CLEAR => {
                self.history.change(Saved::clear);
                Ok(Outcome::Refresh(
                    t("Se borraron todos los colores", "All colors deleted").into(),
                ))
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
            let diff =
                |shift: u32| ((c >> shift & 0xFF) as i32 - (back >> shift & 0xFF) as i32).abs();
            assert!(
                diff(16) <= 3 && diff(8) <= 3 && diff(0) <= 3,
                "{c:06X} → {back:06X}"
            );
        }
    }

    #[test]
    fn el_formato_se_cambia_desde_afuera() {
        use vermar_core::Lang;
        let provider = ColorsProvider::new(None);
        let control = provider.control();
        assert_eq!(control.options(), Options::default());
        let options = Options {
            format: Format::Oklch,
            paste_first: true,
            ..Options::default()
        };
        control.set_options(options);
        assert_eq!(provider.control.options(), options);
        // Enter pega y copiar queda de segunda.
        i18n::with_lang(Lang::Es, || {
            let item = color_item(0xFF8800, options, &Saved::default(), None);
            assert!(matches!(item.action, Action::Paste(_)));
            assert_eq!(item.extra_actions[0].label, "Copiar al portapapeles");
        });
        i18n::with_lang(Lang::En, || {
            let item = color_item(0xFF8800, options, &Saved::default(), None);
            assert!(matches!(item.action, Action::Paste(_)));
            assert_eq!(item.extra_actions[0].label, "Copy to Clipboard");
        });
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
        assert_eq!(
            view_of("color favoritos coral"),
            Some((View::Favorites, "coral"))
        );
        assert_eq!(
            view_of("colors favorites coral"),
            Some((View::Favorites, "coral"))
        );
        assert_eq!(view_of("colores Convertir"), Some((View::Convert, "")));
        assert_eq!(view_of("colors convert #fff"), Some((View::Convert, "#fff")));
        assert_eq!(
            view_of("color nombres #ff8800"),
            Some((View::Names, "#ff8800"))
        );
        assert_eq!(
            view_of("color names #ff8800"),
            Some((View::Names, "#ff8800"))
        );
        assert_eq!(
            view_of("color favoritoss"),
            Some((View::Organize, "favoritoss"))
        );
        assert_eq!(view_of("color coral"), Some((View::Organize, "coral")));
        assert_eq!(view_of("color "), Some((View::Organize, "")));
        assert_eq!(view_of("color"), None);
        assert_eq!(view_of("coral"), None);
        for view in [
            View::Organize,
            View::Favorites,
            View::Convert,
            View::Names,
            View::Title(0xFF8800),
            View::Extract,
            View::Wheel,
            View::NewGroup,
            View::RenameGroup,
        ] {
            let raw = format!("{} hola", view.prefix());
            assert_eq!(view_of(&raw), Some((view, "hola")));
        }
        for c in COMMANDS {
            assert!(command_item(c.key).is_some());
        }
    }

    #[test]
    fn extraer_y_agregar_a_favoritos() {
        let mut saved = Saved::default();
        let done = Progress::Done {
            file: "foto.png".into(),
            colors: vec![0xFF8800, 0x112233],
        };
        let mut out = Vec::new();
        extract_view(done.clone(), &saved, "", Options::default(), &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(
            (out[0].title.as_str(), item_color(&out[0])),
            ("#FF8800", Some(0xFF8800))
        );
        assert!(out[0].score > out[1].score);
        assert!(
            out[0]
                .extra_actions
                .iter()
                .any(|a| a.label == "Agregar a favoritos")
        );
        // Se agrega aunque no estuviera en el historial, con su fecha.
        saved.favorite(0xFF8800);
        assert!(saved.dates.contains_key(&0xFF8800));
        out.clear();
        extract_view(done, &saved, "ff88", Options::default(), &mut out);
        assert_eq!(out.len(), 1);
        assert!(
            out[0]
                .extra_actions
                .iter()
                .any(|a| a.label == "Quitar de favoritos")
        );
        out.clear();
        extract_view(
            Progress::NoSelection,
            &saved,
            "",
            Options::default(),
            &mut out,
        );
        assert_eq!(out[0].title, "Ninguna imagen seleccionada");
    }

    #[test]
    fn grupos() {
        let mut s = Saved::parse("*#111111\n*#222222\n*#333333\n#444444\n#555555\n");
        s.set_group(&[0x222222, 0x444444], Some("Trabajo/Web"));
        s.set_group(&[0x555555], Some("Casa"));
        s.set_group(&[0x999999], Some("Casa")); // no está guardado
        assert_eq!(s.group(0x999999), None);
        assert_eq!(
            s.sections(),
            [
                ("Favoritos".to_string(), vec![0x111111, 0x333333]),
                ("Casa".into(), vec![0x555555]),
                ("Trabajo / Web".into(), vec![0x222222, 0x444444]),
            ]
        );
        // Los favoritos se ordenan saltando los que están en un grupo.
        assert_eq!(
            s.place(0x111111),
            Place::Favorite {
                first: true,
                last: false
            }
        );
        assert_eq!(
            s.place(0x333333),
            Place::Favorite {
                first: false,
                last: true
            }
        );
        s.move_favorite(0x333333, true);
        assert_eq!(s.sections()[0].1, [0x333333, 0x111111]);
        // Se guarda y se vuelve a leer igual.
        assert_eq!(Saved::parse(&s.to_text()), s);
        s.rename_group("Trabajo", "Oficina");
        assert_eq!(s.group(0x444444), Some("Oficina/Web"));
        s.delete_group("Oficina");
        assert_eq!(s.group(0x444444), None);
        assert_eq!(s.place(0x444444), Place::History);
        // Con el historial lleno, los de un grupo se quedan.
        for i in 0..60 {
            s.add(0xA00000 + i);
        }
        assert_eq!(s.group(0x555555), Some("Casa"));
        assert_eq!(s.place(0x444444), Place::None);
        assert_eq!(s.history.len(), MAX_HISTORY + 1);
    }

    #[test]
    fn acciones_de_grupos_y_seleccion() {
        use vermar_core::Lang;
        let labels = |item: &ResultItem| -> Vec<String> {
            item.extra_actions
                .iter()
                .map(|a| match &a.submenu {
                    Some(m) => format!("{} › {}", m.title, a.label),
                    None => a.label.clone(),
                })
                .collect()
        };
        let mut s = Saved::parse("#111111\n#222222\n#333333\n");
        s.set_group(&[0x111111], Some("Casa"));
        s.favorite(0x111111);
        i18n::with_lang(Lang::Es, || {
            let item = color_item(0x111111, Options::default(), &s, None);
            assert_eq!(item.title, "★ #111111");
            let all = labels(&item);
            assert!(all.contains(&"Copiar como › OKLCH".to_string()));
            assert!(all.contains(&"Copiar grupo › Copiar colores como JSON".into()));
            assert!(all.contains(&"Renombrar grupo".into()));
            // Ya está en "Casa": solo puede ir a uno nuevo.
            assert!(!all.contains(&"Mover color a un grupo › Casa".into()));
            assert!(all.contains(&"Mover color a un grupo › Nuevo grupo…".into()));

            let selected = HashSet::from([0x222222, 0x333333]);
            let item = color_item(0x222222, Options::default(), &s, Some(&selected));
            assert_eq!(item.title, "✓ #222222");
            let all = labels(&item);
            assert!(all.contains(&"Mover 2 colores a un grupo › Casa".into()));
            assert!(all.contains(&"Quitar de la selección #222222".into()));
            assert!(all.contains(&"Seleccionar todos los colores".into()));
            let copy = item.extra_actions.iter().find(|a| {
                a.submenu
                    .as_ref()
                    .is_some_and(|m| m.title.contains("seleccionados"))
            });
            assert!(matches!(&copy.unwrap().action, Action::Copy(t) if t == "#222222;#333333"));
        });
        i18n::with_lang(Lang::En, || {
            let item = color_item(0x111111, Options::default(), &s, None);
            let all = labels(&item);
            assert!(all.contains(&"Copy As › OKLCH".to_string()));
            assert!(all.contains(&"Copy Group › Copy Colors as JSON".into()));
            assert!(all.contains(&"Rename Group".into()));
            assert!(all.contains(&"Move Color to Group › New Group…".into()));
            // Un grupo llamado "Favorites" no choca con la sección "Favorites".
            let mut s2 = Saved::parse("*#AAAAAA\n#BBBBBB\n");
            s2.set_group(&[0xBBBBBB], Some("Favorites"));
            let item2 = color_item(0xBBBBBB, Options::default(), &s2, None);
            let copy_group = item2.extra_actions.iter().find(|a| {
                a.submenu
                    .as_ref()
                    .is_some_and(|m| m.title == "Copy Group")
            });
            assert!(matches!(&copy_group.unwrap().action, Action::Copy(t) if t == "#BBBBBB"));
        });
    }

    #[test]
    fn colores_de_la_bandeja() {
        let provider = ColorsProvider::new(None);
        for i in 0..12 {
            provider.history.add(i);
        }
        provider.history.change(|s| {
            s.favorite(5);
            s.set_title(5, "Azul");
        });
        let (favorites, recent) = provider.control().tray_colors();
        assert_eq!(favorites, [(5, "#000005  Azul".to_string())]);
        assert_eq!(recent.len(), 9);
        assert_eq!(recent[0], (11, "#00000B".to_string()));
    }

    #[test]
    fn nombre_de_grupo() {
        let s = Saved::parse("#111111\t\t\tCasa\n#222222\t\t\tTrabajo\n");
        assert_eq!(s.group(0x222222), Some("Trabajo"));
        let row = |colors: &[u32], renaming: &str, text: &str| {
            let mut out = Vec::new();
            group_view(&s, colors, renaming, text, &mut out);
            (out[0].key.clone(), out[0].title.clone())
        };
        assert_eq!(row(&[], "", "Nuevo").0, "colors:group-missing");
        assert_eq!(row(&[0x111111], "", " / ").0, "colors:group-empty");
        assert_eq!(
            row(&[0x111111], "", "Trabajo / Web").0,
            "colors:group:Trabajo/Web"
        );
        assert_eq!(row(&[], "Casa", "Trabajo").0, "colors:group-taken");
        assert_eq!(row(&[], "Casa", "Hogar").1, "Renombrar a «Hogar»");
    }

    #[test]
    fn hace_cuanto() {
        use vermar_core::Lang;
        i18n::with_lang(Lang::Es, || {
            assert_eq!(i18n::ago_compact(100, 110), "ahora");
            assert_eq!(i18n::ago_compact(0, 125), "hace 2 min");
            assert_eq!(i18n::ago_compact(0, 86_400), "hace 1 día");
            assert_eq!(i18n::ago_compact(0, 3 * 86_400 + 5), "hace 3 días");
            assert_eq!(i18n::ago_compact(0, 40_000_000), "hace 1 año");
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(i18n::ago_compact(100, 110), "now");
            assert_eq!(i18n::ago_compact(0, 125), "2 min ago");
            assert_eq!(i18n::ago_compact(0, 86_400), "1 day ago");
            assert_eq!(i18n::ago_compact(0, 3 * 86_400 + 5), "3 days ago");
            assert_eq!(i18n::ago_compact(0, 40_000_000), "1 year ago");
        });
    }

    #[test]
    fn nombres_y_convertir_como_raycast() {
        use vermar_core::Lang;
        i18n::with_lang(Lang::Es, || {
            let mut out = Vec::new();
            names_view("#000000", 5, &mut out);
            // Por grupo: 5 de "Básicos" (que tiene el negro exacto) y 5 de "HTML".
            assert_eq!(out.len(), 10);
            assert_eq!(out[0].section, "Básicos");
            assert_eq!(out[0].key, "colors:name:basic:black");
            assert_eq!(out[0].subtitle, "black");
            assert_eq!(out[0].tag, Some(("#000000".into(), 0)));
            out.clear();
            convert_view("#ff8800", Some(Format::Oklch), &mut out);
            assert_eq!(out.len(), Format::ALL.len());
            assert_eq!(out[0].title, "OKLCH");
            assert_eq!(out[1].title, "HEX");
            assert_eq!(out[1].subtitle, "#FF8800");
        });
        i18n::with_lang(Lang::En, || {
            let mut out = Vec::new();
            names_view("#000000", 5, &mut out);
            assert_eq!(out.len(), 10);
            assert_eq!(out[0].section, "Basic");
            assert_eq!(out[0].key, "colors:name:basic:black");
            assert_eq!(out[0].title, "Black");
        });
    }

    #[test]
    fn fechas() {
        use vermar_core::Lang;
        let mut s = Saved::parse("*#111111\t1700000000\n#222222\t\tGris\n#333333\n");
        assert_eq!(s.dates.get(&0x111111), Some(&1_700_000_000));
        assert_eq!(s.title(0x222222), Some("Gris"));
        assert_eq!(s.dates.get(&0x222222), None);
        s.add(0x333333);
        assert!(s.dates.get(&0x333333).is_some_and(|d| *d > 1_700_000_000));
        assert_eq!(Saved::parse(&s.to_text()), s);
        // 14/11/2023 22:13 UTC: en cualquier zona horaria cae el 14 o el 15.
        i18n::with_lang(Lang::Es, || {
            let date = local_date(1_700_000_000).unwrap();
            assert!(date.contains("/11/2023, "), "{date}");
            assert!(date.ends_with(" m."), "{date}");
        });
        i18n::with_lang(Lang::En, || {
            let date = local_date(1_700_000_000).unwrap();
            assert!(date.starts_with("11/"), "{date}");
            assert!(date.contains("/2023, "), "{date}");
            assert!(date.ends_with("AM") || date.ends_with("PM"), "{date}");
        });
    }

    #[test]
    fn nombres_propios() {
        let mut s = Saved::parse("*#111111\t\tAzul de la marca\n#222222\n");
        assert_eq!(s.title(0x111111), Some("Azul de la marca"));
        s.set_title(0x222222, "  Gris\tdel   fondo \n");
        assert_eq!(s.title(0x222222), Some("Gris del fondo"));
        // A uno que no está guardado no se le pone nombre.
        s.set_title(0x333333, "Nada");
        assert_eq!(s.title(0x333333), None);
        // Se guarda y se vuelve a leer igual.
        assert_eq!(Saved::parse(&s.to_text()), s);
        s.set_title(0x111111, "");
        assert_eq!(s.title(0x111111), None);
        // Al borrar el color se olvida su nombre.
        s.remove(0x222222);
        s.tidy();
        assert!(s.titles.is_empty());
        assert_eq!(
            view_of("color nombrar FF8800 Azul de la marca"),
            Some((View::Title(0xFF8800), "Azul de la marca"))
        );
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
        assert_eq!(
            s.place(0x222222),
            Place::Favorite {
                first: true,
                last: false
            }
        );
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
