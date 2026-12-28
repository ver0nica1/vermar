//! Lo que manda el puente: el árbol de la vista (List, List.Item, Action…) y
//! cómo se convierte en filas, íconos, colores y atajos de Vermar.

use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Map, Value};
use vermar_core::{Accessory, Action, ActionStyle, Icon, t};

use crate::images;

/// El tema es claro: los colores e imágenes con dos versiones usan esa.
static LIGHT: AtomicBool = AtomicBool::new(false);

pub fn set_light(light: bool) {
    LIGHT.store(light, Ordering::Relaxed);
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// De `{ light, dark }`, lo que va con el tema (o lo que haya).
fn themed(object: &Map<String, Value>) -> Option<&Value> {
    let (first, second) = if is_light() { ("light", "dark") } else { ("dark", "light") };
    object.get(first).or_else(|| object.get(second))
}

/// Un nodo de la vista, tal como lo manda el puente.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct Node {
    pub id: u64,
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default)]
    pub props: Map<String, Value>,
    /// Los eventos que escucha (`onAction`, `onSearchTextChange`…).
    #[serde(default)]
    pub on: Vec<String>,
    /// Lo que va aparte: `actions`, `detail`, `searchBarAccessory`…
    #[serde(default)]
    pub slots: HashMap<String, Node>,
    #[serde(default)]
    pub children: Vec<Node>,
}

impl Node {
    pub fn str(&self, key: &str) -> Option<&str> {
        self.props.get(key).and_then(Value::as_str)
    }

    /// Un texto aunque venga como número (`content={404}`).
    pub fn text(&self, key: &str) -> Option<String> {
        text_of(self.props.get(key)?)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.props.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn listens(&self, event: &str) -> bool {
        self.on.iter().any(|e| e == event)
    }

    pub fn slot(&self, name: &str) -> Option<&Node> {
        self.slots.get(name)
    }

    /// El nodo `id`, buscando en hijos y en lo que va aparte.
    pub fn find(&self, id: u64) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.children
            .iter()
            .chain(self.slots.values())
            .find_map(|c| c.find(id))
    }
}

/// Un texto de un valor: texto, número, o `{ value }` / `{ text }`.
pub fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Object(o) => o
            .get("value")
            .or_else(|| o.get("text"))
            .or_else(|| o.get("html"))
            .and_then(text_of),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Acciones
// ---------------------------------------------------------------------------

/// Una acción del panel, ya aplanada.
pub struct Item<'a> {
    pub node: &'a Node,
    /// El submenú donde va.
    pub submenu: Option<&'a Node>,
    /// En qué sección del panel va, y su título.
    pub group: u8,
    pub section: &'a str,
}

/// Las acciones de un `ActionPanel`, en orden.
pub fn actions(panel: Option<&Node>) -> Vec<Item<'_>> {
    fn walk<'a>(node: &'a Node, submenu: Option<&'a Node>, section: &'a str, group: &mut u8, out: &mut Vec<Item<'a>>) {
        for child in &node.children {
            match child.ty.as_str() {
                "ActionPanel.Section" => {
                    *group = group.saturating_add(1);
                    walk(child, submenu, child.str("title").unwrap_or_default(), group, out);
                    *group = group.saturating_add(1);
                }
                // Dentro del submenú las secciones son suyas.
                "ActionPanel.Submenu" => walk(child, Some(child), "", &mut group.clone(), out),
                t if t.starts_with("Action") => out.push(Item { node: child, submenu, group: *group, section }),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Some(panel) = panel {
        walk(panel, None, "", &mut 0, &mut out);
    }
    out
}

/// El nombre de un submenú.
pub fn submenu_title(node: &Node) -> String {
    node.str("title").unwrap_or_else(|| t("Más", "More")).to_string()
}

/// Nombre y lo que hace una acción. Copiar, pegar y abrir los hace Vermar;
/// las demás le avisan a la extensión (`Custom(index)`).
pub fn action_of(node: &Node, index: usize) -> (String, Action) {
    let title = node.str("title").map(str::to_string);
    let named = |default: &str| title.clone().unwrap_or_else(|| default.to_string());
    let (label, action) = match node.ty.as_str() {
        "Action.CopyToClipboard" => (
            named(t("Copiar al portapapeles", "Copy to Clipboard")),
            Action::Copy(node.text("content").unwrap_or_default()),
        ),
        "Action.Paste" => (
            named(t("Pegar en la app activa", "Paste in Active App")),
            Action::Paste(node.text("content").unwrap_or_default()),
        ),
        "Action.OpenInBrowser" => (
            named(t("Abrir en el navegador", "Open in Browser")),
            Action::Open(node.text("url").unwrap_or_default()),
        ),
        "Action.Open" | "Action.OpenWith" => (
            named(t("Abrir", "Open")),
            Action::Open(
                node.text("target")
                    .or_else(|| node.text("path"))
                    .unwrap_or_default(),
            ),
        ),
        "Action.ShowInFinder" => {
            let path = node.text("path").unwrap_or_default();
            let folder = Path::new(&path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or(path);
            (
                named(t("Mostrar en el Explorador", "Show in Explorer")),
                Action::Open(folder),
            )
        }
        "Action.Trash" => (named(t("Mover a la papelera", "Move to Trash")), Action::Custom(index as u32)),
        "Action.ToggleQuickLook" => (named(t("Vista previa", "Quick Look")), Action::Custom(index as u32)),
        _ => (named(t("Acción", "Action")), Action::Custom(index as u32)),
    };
    // Si quiere enterarse, la acción pasa por la extensión.
    if node.on.is_empty() { (label, action) } else { (label, Action::Custom(index as u32)) }
}

/// Lo que se ve de una acción (o de un submenú) en el panel: su ícono, si es
/// peligrosa y en qué sección va.
pub fn action_style(node: &Node, group: u8, section: &str, assets: &Path) -> ActionStyle {
    let destructive = node
        .str("style")
        .is_some_and(|s| s.eq_ignore_ascii_case("destructive"));
    let ink = if destructive { "raycast-red" } else { "raycast-primary-text" };
    let own = match icon_in(node.props.get("icon"), assets, ink).0 {
        Icon::Image(source) => Some(intern(&source)),
        Icon::Text(emoji) => Some(intern(&format!("emoji:{emoji}"))),
        _ => None,
    };
    ActionStyle {
        icon: own.unwrap_or(match node.ty.as_str() {
            "Action.CopyToClipboard" | "Action.Paste" => "clipboard",
            "Action.OpenInBrowser" => "web",
            "Action.Open" | "Action.OpenWith" => "app",
            "Action.ShowInFinder" => "folder",
            "Action.Trash" => "trash",
            "Action.CreateQuicklink" => "link",
            "Action.ToggleQuickLook" => "eye",
            _ => "run",
        }),
        group,
        destructive,
        title: intern(section),
    }
}

/// Un texto que dura toda la vida del programa (los nombres y atajos de
/// Vermar son `&'static str`). Cada texto distinto se guarda una sola vez.
pub fn intern(text: &str) -> &'static str {
    static TEXTS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut texts = TEXTS.get_or_init(Default::default).lock().unwrap();
    if let Some(found) = texts.get(text) {
        return found;
    }
    let leaked: &'static str = Box::leak(text.to_string().into_boxed_str());
    texts.insert(leaked);
    leaked
}

/// El atajo de Raycast (`{ modifiers: ["cmd", "shift"], key: "c" }`, o uno
/// por sistema) como lo escribe Vermar: `Ctrl+Shift+C`.
pub fn shortcut(value: Option<&Value>) -> &'static str {
    let Some(value) = value.and_then(Value::as_object) else {
        return "";
    };
    let value = value
        .get("Windows")
        .or_else(|| value.get("windows"))
        .and_then(Value::as_object)
        .unwrap_or(value);
    let Some(key) = value.get("key").and_then(Value::as_str) else {
        return "";
    };
    let mods: Vec<&str> = value
        .get("modifiers")
        .and_then(Value::as_array)
        .map(|m| m.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let has = |names: &[&str]| mods.iter().any(|m| names.contains(m));
    let mut parts = Vec::new();
    if has(&["cmd", "ctrl"]) {
        parts.push("Ctrl".to_string());
    }
    if has(&["opt", "alt"]) {
        parts.push("Alt".to_string());
    }
    if has(&["shift"]) {
        parts.push("Shift".to_string());
    }
    let key = match key {
        "arrowUp" => "Up".to_string(),
        "arrowDown" => "Down".to_string(),
        "arrowLeft" => "Left".to_string(),
        "arrowRight" => "Right".to_string(),
        "return" | "enter" => "Enter".to_string(),
        "backspace" => "Backspace".to_string(),
        "deleteForward" | "delete" => "Delete".to_string(),
        "tab" => "Tab".to_string(),
        "space" => "Space".to_string(),
        "pageUp" => "PageUp".to_string(),
        "pageDown" => "PageDown".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "escape" => return "",
        k if k.chars().count() == 1 => k.to_uppercase(),
        k => {
            let mut c = k.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    };
    parts.push(key);
    let combo = parts.join("+");
    // Los que usa Vermar no se le quitan.
    if matches!(combo.as_str(), "Ctrl+K" | "Ctrl+P" | "Ctrl+," | "Enter") {
        return "";
    }
    intern(&combo)
}

// ---------------------------------------------------------------------------
// Colores e íconos
// ---------------------------------------------------------------------------

/// Un color de Raycast (`raycast-blue`, `#FF8800`, `{ light, dark }`).
pub fn color(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::String(s) => named_color(s).or_else(|| hex(s)).or_else(|| css_color(s)),
        Value::Object(o) => color(themed(o)),
        _ => None,
    }
}

fn named_color(name: &str) -> Option<u32> {
    let (dark, light) = match name {
        "raycast-blue" => (0x56C2FF, 0x138AF2),
        "raycast-green" => (0x59D499, 0x07A35A),
        "raycast-magenta" => (0xFF63C3, 0xF50AA3),
        "raycast-orange" => (0xFF8A4C, 0xF16A1C),
        "raycast-purple" => (0xB18CFF, 0x8A3FFC),
        "raycast-red" => (0xFF6363, 0xE5484D),
        "raycast-yellow" => (0xFFC531, 0xD98E00),
        "raycast-primary-text" => (0xF0F0F2, 0x202124),
        "raycast-secondary-text" => (0x9A9A9E, 0x75757A),
        _ => return None,
    };
    Some(if is_light() { light } else { dark })
}

/// Los colores que se escriben como en CSS: `rgb(…)`, `hsl(…)` o su nombre.
fn css_color(text: &str) -> Option<u32> {
    let text = text.trim().to_ascii_lowercase();
    if let Some((kind, rest)) = text.split_once('(') {
        let n: Vec<f32> = rest
            .trim_end_matches(')')
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.trim_end_matches(['%', 'd', 'e', 'g']).parse().ok())
            .collect();
        let [a, b, c, ..] = n[..] else { return None };
        let byte = |v: f32| v.round().clamp(0.0, 255.0) as u32;
        return match kind.trim_end_matches('a') {
            "rgb" => Some(byte(a) << 16 | byte(b) << 8 | byte(c)),
            "hsl" => {
                let (s, l) = (b / 100.0, c / 100.0);
                let channel = |n: f32| {
                    let k = (n + a / 30.0).rem_euclid(12.0);
                    byte(255.0 * (l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)))
                };
                Some(channel(0.0) << 16 | channel(8.0) << 8 | channel(4.0))
            }
            _ => None,
        };
    }
    Some(match text.as_str() {
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "green" => 0x008000,
        "blue" => 0x0000FF,
        "yellow" => 0xFFFF00,
        "orange" => 0xFFA500,
        "purple" => 0x800080,
        "pink" => 0xFFC0CB,
        "gray" | "grey" => 0x808080,
        "cyan" => 0x00FFFF,
        "magenta" => 0xFF00FF,
        "brown" => 0xA52A2A,
        _ => return None,
    })
}

fn hex(text: &str) -> Option<u32> {
    let h = text.trim().strip_prefix('#')?;
    let full: String = match h.len() {
        3 | 4 => h.chars().take(3).flat_map(|c| [c, c]).collect(),
        6 | 8 => h[..6].to_string(),
        _ => return None,
    };
    u32::from_str_radix(&full, 16).ok()
}

/// Los íconos de Raycast: `nombre <dibujo>` por renglón, con `@` donde va el color.
fn drawings() -> &'static HashMap<&'static str, &'static str> {
    static ICONS: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    ICONS.get_or_init(|| include_str!("../data/icons.txt").lines().filter_map(|l| l.split_once(' ')).collect())
}

/// El SVG de un ícono de Raycast ya pintado, si `source` es uno
/// (`rc:heart#FF6363`, como los arma [`icon`]).
pub fn icon_svg(source: &str) -> Option<String> {
    let (name, color) = source.strip_prefix("rc:")?.split_once('#')?;
    let drawing = drawings().get(name)?.replace('@', &format!("#{color}"));
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{drawing}</svg>"
    ))
}

/// Una imagen de la extensión que se pinta de un color: `(color, archivo)`.
pub fn tinted(source: &str) -> Option<(u32, &str)> {
    let (color, path) = source.strip_prefix("tint:")?.split_once(':')?;
    Some((u32::from_str_radix(color, 16).ok()?, path))
}

/// Lo que se ve de un ícono de Raycast: `(ícono, redondo)`.
pub fn icon(value: Option<&Value>, assets: &Path) -> (Icon, bool) {
    icon_in(value, assets, "raycast-primary-text")
}

/// Como [`icon`], con el color de los que no traen uno.
pub fn icon_in(value: Option<&Value>, assets: &Path, ink: &str) -> (Icon, bool) {
    let object = match value {
        Some(Value::String(s)) => return (painted(s, None, assets, ink), false),
        Some(Value::Object(o)) => o,
        _ => return (Icon::None, false),
    };
    if let Some(file) = object.get("fileIcon").and_then(Value::as_str) {
        let folder = Path::new(file).is_dir();
        return (Icon::File { path: file.to_string(), folder }, false);
    }
    // `{ value: ícono, tooltip }`, y en las cuadrículas `{ color }`.
    if let Some(inner) = object.get("value").filter(|v| !v.is_null()) {
        return icon_in(Some(inner), assets, ink);
    }
    let round = object.get("mask").and_then(Value::as_str) == Some("circle");
    let tint = color(object.get("tintColor"));
    let pick = |value: Option<&Value>| match value? {
        Value::Object(o) => themed(o).and_then(Value::as_str).map(str::to_string),
        other => other.as_str().map(str::to_string),
    };
    let source = match object.get("source") {
        Some(source) => pick(Some(source)),
        // `{ light, dark }` sin `source`.
        None => themed(object).and_then(Value::as_str).map(str::to_string),
    };
    let found = source.map_or(Icon::None, |s| painted(&s, tint, assets, ink));
    // Mientras baja (o si no está), lo que la extensión pone en su lugar.
    if matches!(found, Icon::None | Icon::Builtin(_))
        && let Some(fallback) = pick(object.get("fallback"))
    {
        return (painted(&fallback, tint, assets, ink), round);
    }
    (found, round)
}

fn painted(source: &str, tint: Option<u32>, assets: &Path, ink: &str) -> Icon {
    let name = source.strip_suffix("-16").unwrap_or(source);
    if drawings().contains_key(name) {
        let color = tint.or_else(|| named_color(ink)).unwrap_or_default();
        return Icon::Image(format!("rc:{name}#{color:06X}"));
    }
    match (icon_source(source, assets), tint) {
        (Icon::Image(path), Some(color)) => Icon::Image(format!("tint:{color:06X}:{path}")),
        (icon, _) => icon,
    }
}

pub fn icon_source(source: &str, assets: &Path) -> Icon {
    if source.starts_with("http://") || source.starts_with("https://") {
        return match images::remote(source) {
            Some(path) => Icon::Image(path.to_string_lossy().into_owned()),
            None => Icon::Builtin("image"),
        };
    }
    if source.starts_with("data:") {
        return match images::data_uri(source) {
            Some(path) => Icon::Image(path.to_string_lossy().into_owned()),
            None => Icon::Builtin("image"),
        };
    }
    if source.is_empty() {
        return Icon::None;
    }
    // Un archivo de `assets` (con su versión oscura si tiene).
    let file = assets.join(source);
    let dark = file.with_file_name(format!(
        "{}@dark.{}",
        file.file_stem().unwrap_or_default().to_string_lossy(),
        file.extension().unwrap_or_default().to_string_lossy()
    ));
    if !is_light() && dark.is_file() {
        return Icon::Image(dark.to_string_lossy().into_owned());
    }
    if file.is_file() {
        return Icon::Image(file.to_string_lossy().into_owned());
    }
    let absolute = Path::new(source);
    if absolute.is_absolute() && absolute.exists() {
        return Icon::Image(source.to_string());
    }
    if let Some(path) = source.strip_prefix("file://") {
        return icon_source(path.trim_start_matches('/'), assets);
    }
    // Un emoji (algunos son varios caracteres unidos: banderas, familias…).
    if source.chars().count() <= 8 && !source.is_ascii() {
        return Icon::Text(source.to_string());
    }
    Icon::None
}

/// Los accesorios de una fila: lo que va a la derecha.
pub fn accessories(value: Option<&Value>, assets: &Path) -> Vec<Accessory> {
    let mut out = Vec::new();
    for acc in value.and_then(Value::as_array).into_iter().flatten() {
        let Some(acc) = acc.as_object() else {
            continue;
        };
        let part = ["tag", "date", "text"].into_iter().find_map(|k| acc.get(k).filter(|v| !v.is_null()).map(|v| (k, v)));
        let own = part.and_then(|(_, v)| v.as_object()).and_then(|o| color(o.get("color")));
        let mut text = part.and_then(|(_, v)| text_of(v)).unwrap_or_default();
        let mut tooltip = acc.get("tooltip").and_then(text_of).unwrap_or_default();
        if let Some(when) = date(&text) {
            if tooltip.is_empty() {
                tooltip = text.get(..16).unwrap_or(&text).replace('T', " ");
            }
            text = ago(when);
        }
        let (icon, round) = icon_in(acc.get("icon"), assets, "raycast-secondary-text");
        if text.is_empty() && icon == Icon::None {
            continue;
        }
        let tag = matches!(part, Some(("tag", _)));
        out.push(Accessory { icon, round, text, color: own, tag, tooltip });
    }
    out
}

/// Una fecha como la manda el puente (`2026-12-28T10:30:00.000Z`), en
/// segundos desde 1970.
pub fn date(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 24 || b[4] != b'-' || b[10] != b'T' || b[23] != b'Z' {
        return None;
    }
    let n = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Días desde 1970 (el año empieza en marzo, así febrero queda de último).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + n(11, 13)? * 3_600 + n(14, 16)? * 60 + n(17, 19)?)
}

/// Hace cuánto (o cuánto falta), corto como en Raycast: `5m`, `3h`, `2d`…
fn ago(when: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    short_span(now - when)
}

fn short_span(seconds: i64) -> String {
    let s = seconds.abs();
    let text = match s {
        ..60 => return t("ahora", "now").into(),
        60..3_600 => format!("{}m", s / 60),
        3_600..86_400 => format!("{}h", s / 3_600),
        86_400..604_800 => format!("{}d", s / 86_400),
        604_800..2_592_000 => format!("{}{}", s / 604_800, t("sem", "w")),
        2_592_000..31_536_000 => format!("{}{}", s / 2_592_000, t("mes", "mo")),
        _ => format!("{}{}", s / 31_536_000, t("a", "y")),
    };
    if seconds < 0 { format!("{} {text}", t("en", "in")) } else { text }
}

/// Una opción de un selector.
#[derive(Debug, Clone)]
pub struct Choice {
    pub title: String,
    pub value: Value,
    pub icon: Icon,
    pub round: bool,
    /// El título de su sección.
    pub section: String,
}

/// Las opciones de un selector (`List.Dropdown`, `Form.Dropdown`, `Form.TagPicker`).
pub fn choices(node: &Node, assets: &Path) -> Vec<Choice> {
    let mut out = Vec::new();
    for child in &node.children {
        if child.ty.ends_with("Dropdown.Section") {
            let section = child.str("title").unwrap_or_default();
            out.extend(choices(child, assets).into_iter().map(|c| Choice { section: section.to_string(), ..c }));
        } else if child.ty.ends_with("Dropdown.Item") || child.ty.ends_with("TagPicker.Item") {
            let (icon, round) = icon(child.props.get("icon"), assets);
            out.push(Choice {
                title: child.text("title").unwrap_or_default(),
                value: child.props.get("value").cloned().unwrap_or(Value::Null),
                icon,
                round,
                section: String::new(),
            });
        }
    }
    out
}

/// `[texto](url)` → `texto`.
pub fn links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|i| open + i) else {
            break;
        };
        let Some(end) = rest[close..].find(')').map(|i| close + i) else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn atajos() {
        let s = |v: Value| shortcut(Some(&v));
        assert_eq!(s(json!({"modifiers": ["cmd", "shift"], "key": "c"})), "Ctrl+Shift+C");
        assert_eq!(s(json!({"modifiers": ["opt"], "key": "arrowDown"})), "Alt+Down");
        assert_eq!(
            s(json!({"macOS": {"modifiers": ["cmd"], "key": "o"}, "Windows": {"modifiers": ["ctrl", "alt"], "key": "o"}})),
            "Ctrl+Alt+O"
        );
        assert_eq!(s(json!({"modifiers": ["cmd"], "key": "k"})), "");
    }

    #[test]
    fn colores_e_iconos() {
        assert_eq!(color(Some(&json!("raycast-green"))), Some(0x59D499));
        assert_eq!(color(Some(&json!("#f80"))), Some(0xFF8800));
        assert_eq!(color(Some(&json!({"light": "#000000", "dark": "#FFFFFF"}))), Some(0xFFFFFF));
        let assets = Path::new("no-existe");
        assert_eq!(
            icon(Some(&json!({"source": "dot-16", "tintColor": "raycast-blue"})), assets).0,
            Icon::Image("rc:dot#56C2FF".into())
        );
        let link = icon(Some(&json!("link-16")), assets).0;
        assert_eq!(link, Icon::Image("rc:link#F0F0F2".into()));
        let svg = icon_svg("rc:link#F0F0F2").unwrap();
        assert!(svg.contains("stroke=\"#F0F0F2\"") && !svg.contains('@'));
        // Mientras baja la imagen, la de reemplazo.
        assert_eq!(
            icon(Some(&json!({"source": "no-esta.png", "fallback": "heart-16"})), assets).0,
            Icon::Image("rc:heart#F0F0F2".into())
        );
        assert_eq!(color(Some(&json!("rgb(255, 136, 0)"))), Some(0xFF8800));
        assert_eq!(color(Some(&json!("hsl(120, 100%, 50%)"))), Some(0x00FF00));
        assert_eq!(icon(Some(&json!("🍕")), assets).0, Icon::Text("🍕".into()));
    }

    #[test]
    fn accesorios() {
        let list = accessories(
            Some(&json!([
                {"text": "12 pts", "icon": "star-16", "tooltip": "Puntos"},
                {"tag": {"value": "Nuevo", "color": "raycast-red"}},
                {"text": {"value": "3 h", "color": "#ffffff"}},
                {"date": "2020-01-01T00:00:00.000Z"},
                {"text": null}, {}
            ])),
            Path::new("."),
        );
        assert_eq!(list.len(), 4);
        assert_eq!((list[0].text.as_str(), list[0].tooltip.as_str()), ("12 pts", "Puntos"));
        assert_eq!(list[0].icon, Icon::Image("rc:star#9A9A9E".into()));
        assert!(list[1].tag && list[1].color == Some(0xFF6363));
        assert_eq!(list[2].color, Some(0xFFFFFF));
        assert_eq!(list[3].tooltip, "2020-01-01 00:00");
    }

    #[test]
    fn fechas() {
        assert_eq!(date("1970-01-02T00:00:01.000Z"), Some(86_401));
        assert_eq!(date("2024-02-29T12:30:00.000Z"), Some(1_709_209_800));
        assert_eq!(date("2024-02-29"), None);
        vermar_core::i18n::with_lang(vermar_core::Lang::En, || {
            assert_eq!(short_span(30), "now");
            assert_eq!(short_span(7_200), "2h");
            assert_eq!(short_span(-3 * 86_400), "in 3d");
            assert_eq!(short_span(70 * 86_400), "2mo");
        });
    }

    #[test]
    fn acciones() {
        let panel: Node = serde_json::from_value(json!({
            "id": 1, "type": "ActionPanel", "children": [
                {"id": 2, "type": "Action.OpenInBrowser", "props": {"url": "https://a.b"}},
                {"id": 3, "type": "ActionPanel.Section", "props": {"title": "Copiar"}, "children": [
                    {"id": 4, "type": "Action.CopyToClipboard", "props": {"title": "Copy Code", "content": 404}}
                ]},
                {"id": 5, "type": "ActionPanel.Submenu", "props": {"title": "Más"}, "children": [
                    {"id": 6, "type": "Action", "props": {"title": "Hola"}, "on": ["onAction"]}
                ]}
            ]
        }))
        .unwrap();
        let list = actions(Some(&panel));
        assert_eq!(list.len(), 3);
        assert_eq!(action_of(list[0].node, 0).1, Action::Open("https://a.b".into()));
        assert_eq!(action_of(list[1].node, 1), ("Copy Code".into(), Action::Copy("404".into())));
        assert_eq!((list[0].group, list[1].group, list[1].section), (0, 1, "Copiar"));
        assert_eq!(list[2].submenu.map(submenu_title).as_deref(), Some("Más"));
        assert_eq!(action_of(list[2].node, 2).1, Action::Custom(2));
    }

    #[test]
    fn acciones_por_defecto_y_estilos() {
        let panel: Node = serde_json::from_value(json!({
            "id": 1, "type": "ActionPanel", "children": [
                {"id": 2, "type": "Action.OpenInBrowser", "props": {"url": "https://a.b"}},
                {"id": 3, "type": "Action.CopyToClipboard", "props": {"content": "ok"}},
                {"id": 4, "type": "Action.Paste", "props": {"content": "ok"}},
                {"id": 5, "type": "Action.Open", "props": {"target": "notepad"}},
                {"id": 6, "type": "Action.ShowInFinder", "props": {"path": "C:\\a\\b.txt"}},
                {"id": 7, "type": "ActionPanel.Submenu", "children": [
                    {"id": 8, "type": "Action", "props": {"style": "destructive"}, "on": ["onAction"]}
                ]}
            ]
        }))
        .unwrap();

        vermar_core::i18n::with_lang(vermar_core::Lang::Es, || {
            let list = actions(Some(&panel));
            assert_eq!(action_of(list[0].node, 0).0, "Abrir en el navegador");
            assert_eq!(action_of(list[1].node, 1).0, "Copiar al portapapeles");
            assert_eq!(action_of(list[2].node, 2).0, "Pegar en la app activa");
            assert_eq!(action_of(list[3].node, 3).0, "Abrir");
            assert_eq!(action_of(list[4].node, 4).0, "Mostrar en el Explorador");
            assert_eq!(list[5].submenu.map(submenu_title).as_deref(), Some("Más"));
            assert_eq!(action_of(list[5].node, 5).0, "Acción");
        });

        vermar_core::i18n::with_lang(vermar_core::Lang::En, || {
            let list = actions(Some(&panel));
            assert_eq!(action_of(list[0].node, 0).0, "Open in Browser");
            assert_eq!(action_of(list[1].node, 1).0, "Copy to Clipboard");
            assert_eq!(action_of(list[2].node, 2).0, "Paste in Active App");
            assert_eq!(action_of(list[3].node, 3).0, "Open");
            assert_eq!(action_of(list[4].node, 4).0, "Show in Explorer");
            assert_eq!(list[5].submenu.map(submenu_title).as_deref(), Some("More"));
            assert_eq!(action_of(list[5].node, 5).0, "Action");

            let style = |node: &Node| action_style(node, 1, "", Path::new("."));
            assert_eq!(style(list[0].node), ActionStyle::new("web", 1));
            assert_eq!(style(list[1].node), ActionStyle::new("clipboard", 1));
            assert_eq!(style(list[4].node), ActionStyle::new("folder", 1));
            assert_eq!(style(list[5].node), ActionStyle::danger("run", 1));
            let own: Node = serde_json::from_value(json!({"id": 1, "type": "Action", "props": {"icon": "heart-16"}})).unwrap();
            assert_eq!(style(&own).icon, "rc:heart#F0F0F2");
        });
    }
}
