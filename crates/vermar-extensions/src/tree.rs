//! Lo que manda el puente: el árbol de la vista (List, List.Item, Action…) y
//! cómo se convierte en filas, íconos, colores y atajos de Vermar.

use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;
use serde_json::{Map, Value};
use vermar_core::{Action, ActionStyle, Icon, t};

use crate::images;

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

/// Una acción del panel, ya aplanada (las secciones se juntan y los
/// submenús quedan marcados).
pub struct Item<'a> {
    pub node: &'a Node,
    pub submenu: Option<String>,
}

/// Las acciones de un `ActionPanel`, en orden.
pub fn actions(panel: Option<&Node>) -> Vec<Item<'_>> {
    fn walk<'a>(node: &'a Node, submenu: Option<&str>, out: &mut Vec<Item<'a>>) {
        for child in &node.children {
            match child.ty.as_str() {
                "ActionPanel.Section" => walk(child, submenu, out),
                "ActionPanel.Submenu" => {
                    let title = child.str("title").unwrap_or_else(|| t("Más", "More")).to_string();
                    walk(child, Some(&title), out);
                }
                t if t.starts_with("Action") => out.push(Item {
                    node: child,
                    submenu: submenu.map(str::to_string),
                }),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Some(panel) = panel {
        walk(panel, None, &mut out);
    }
    out
}

/// Nombre y lo que hace una acción. Copiar, pegar y abrir los hace Vermar;
/// las demás le avisan a la extensión (`Custom(index)`).
pub fn action_of(node: &Node, index: usize) -> (String, Action) {
    let title = node.str("title").map(str::to_string);
    let named = |default: &str| title.clone().unwrap_or_else(|| default.to_string());
    match node.ty.as_str() {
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
        _ => (named(t("Acción", "Action")), Action::Custom(index as u32)),
    }
}

/// Estilo visual (ícono, grupo y tono destructivo) de una acción del árbol.
pub fn action_style(node: &Node, primary: bool) -> ActionStyle {
    let destructive = node
        .str("style")
        .is_some_and(|s| s.eq_ignore_ascii_case("destructive"));
    let (icon, extra_group) = match node.ty.as_str() {
        "Action.CopyToClipboard" | "Action.Paste" => ("clipboard", 1),
        "Action.OpenInBrowser" => ("web", 2),
        "Action.Open" | "Action.OpenWith" => ("app", 1),
        "Action.ShowInFinder" => ("folder", 2),
        _ => ("run", 1),
    };
    if destructive {
        ActionStyle::danger(icon, 3)
    } else {
        ActionStyle::new(icon, if primary { 0 } else { extra_group })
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
        Value::String(s) => named_color(s).or_else(|| hex(s)),
        Value::Object(o) => color(o.get("dark").or_else(|| o.get("light"))),
        _ => None,
    }
}

fn named_color(name: &str) -> Option<u32> {
    Some(match name {
        "raycast-blue" => 0x56C2FF,
        "raycast-green" => 0x59D499,
        "raycast-magenta" => 0xFF63C3,
        "raycast-orange" => 0xFF8A4C,
        "raycast-purple" => 0xB18CFF,
        "raycast-red" => 0xFF6363,
        "raycast-yellow" => 0xFFC531,
        "raycast-primary-text" => 0xF5F5F7,
        "raycast-secondary-text" => 0x9A9A9E,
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

/// El ícono propio de Vermar más parecido a uno de Raycast (`link-16`).
fn builtin(name: &str) -> Option<&'static str> {
    let base = name.strip_suffix("-16").unwrap_or(name);
    Some(match base {
        "link" | "chain" => "link",
        "globe" | "globe-01" => "web",
        "magnifying-glass" | "search" => "search",
        "trash" | "trash-can" => "trash",
        "star" | "star-filled" => "star",
        "star-disabled" => "star-off",
        "clipboard" | "copy-clipboard" | "copy" => "clipboard",
        "pencil" | "edit" | "pencil-square" => "pencil",
        "plus" | "plus-circle" | "plus-square" | "new-document" => "plus",
        "minus" | "minus-circle" => "minus",
        "arrow-clockwise" | "rotate-clockwise" | "repeat" => "refresh",
        "info" | "info-01" | "info-circle" | "question-mark-circle" => "info",
        "folder" | "finder" => "folder",
        "music" | "music-note" => "music",
        "eye" => "eye",
        "eye-disabled" | "eye-slash" => "eye-off",
        "person" | "person-circle" | "people" | "add-person" => "person",
        "play" | "play-filled" => "play",
        "pause" | "pause-filled" => "pause",
        "forward" | "forward-filled" => "next",
        "rewind" | "rewind-filled" => "previous",
        "shuffle" => "shuffle",
        "heart" | "heart-filled" => "heart",
        "heart-disabled" => "heart-off",
        "code" | "code-block" | "terminal" => "code",
        "text" | "text-cursor" | "document" | "blank-document" | "text-input" => "text",
        "list" | "bullet-points" => "list",
        "app-window-grid-3x3" | "app-window-grid-2x2" | "app-window-grid" | "grid" => "grid",
        "download" | "arrow-down-circle" => "download",
        "shield" | "lock" | "lock-unlocked" | "key" => "shield",
        "arrow-ne" | "arrow-top-right" | "upper-right-square" => "external",
        "check" | "checkmark" | "check-circle" | "check-rosette" | "checklist" => "check",
        "xmark" | "xmark-circle" | "multiply" | "x-mark-circle" => "close",
        "gear" | "cog" | "switch" | "sliders" => "sliders",
        "arrow-up" | "chevron-up" | "arrow-up-circle" => "arrow-up",
        "arrow-down" | "chevron-down" => "arrow-down",
        "pin" => "pin",
        "pin-disabled" => "pin-off",
        "speaker-on" | "speaker-high" => "volume",
        "devices" | "mobile" | "monitor" | "desktop" => "devices",
        "book" | "books" => "library",
        "logout" | "exit" => "logout",
        "store" | "cart" => "store",
        "layers" | "sidebar-left" | "sidebar-right" => "layout",
        "dot" | "circle" | "circle-filled" | "circle-progress" => "@dot",
        "message" | "bubble" | "speech-bubble" | "speech-bubble-active" => "note",
        "calendar" | "clock" | "alarm" | "stopwatch" => "list",
        "image" | "camera" | "photo" => "image",
        "envelope" | "at-symbol" => "text",
        "bookmark" | "tag" | "hashtag" => "pin",
        "bolt" | "lightning" | "rocket" | "flag" => "store",
        _ => return None,
    })
}

/// Lo que se ve de un ícono de Raycast: `(ícono, redondo)`.
pub fn icon(value: Option<&Value>, assets: &Path) -> (Icon, bool) {
    let Some(value) = value else {
        return (Icon::None, false);
    };
    match value {
        Value::String(s) => (icon_source(s, assets), false),
        Value::Object(o) => {
            if let Some(file) = o.get("fileIcon").and_then(Value::as_str) {
                let folder = Path::new(file).is_dir();
                return (
                    Icon::File {
                        path: file.to_string(),
                        folder,
                    },
                    false,
                );
            }
            let round = o.get("mask").and_then(Value::as_str) == Some("circle");
            let source = match o.get("source") {
                Some(Value::Object(s)) => s.get("dark").or_else(|| s.get("light")),
                Some(s) => Some(s),
                // `{ light, dark }` sin `source`.
                None => o.get("dark").or_else(|| o.get("light")),
            };
            let Some(source) = source.and_then(Value::as_str) else {
                return (Icon::None, false);
            };
            // Un punto o círculo pintado: la muestra de color redonda.
            let base = source.strip_suffix("-16").unwrap_or(source);
            if let Some(rgb) = color(o.get("tintColor"))
                && matches!(base, "dot" | "circle" | "circle-filled" | "circle-progress" | "square" | "square-filled")
            {
                return (Icon::Color(rgb), true);
            }
            (icon_source(source, assets), round)
        }
        _ => (Icon::None, false),
    }
}

fn icon_source(source: &str, assets: &Path) -> Icon {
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
    if let Some(name) = builtin(source) {
        return Icon::Builtin(name);
    }
    if source.ends_with("-16") {
        // Uno de Raycast que Vermar no tiene: un punto discreto.
        return Icon::Builtin("@dot");
    }
    // Un archivo de `assets` (con su versión oscura si tiene).
    let file = assets.join(source);
    let dark = file.with_file_name(format!(
        "{}@dark.{}",
        file.file_stem().unwrap_or_default().to_string_lossy(),
        file.extension().unwrap_or_default().to_string_lossy()
    ));
    if dark.is_file() {
        return Icon::Image(dark.to_string_lossy().into_owned());
    }
    if file.is_file() {
        return Icon::Image(file.to_string_lossy().into_owned());
    }
    let absolute = Path::new(source);
    if absolute.is_absolute() && absolute.exists() {
        return Icon::Image(source.to_string());
    }
    // Un emoji o una letra.
    if source.chars().count() <= 4 && !source.is_ascii() {
        return Icon::Text(source.to_string());
    }
    Icon::None
}

/// Los accesorios de una fila (lo de la derecha): el texto gris y la
/// etiqueta de color, si hay.
pub fn accessories(value: Option<&Value>) -> (String, Option<(String, u32)>) {
    let mut texts = Vec::new();
    let mut tag = None;
    for acc in value.and_then(Value::as_array).into_iter().flatten() {
        let Some(acc) = acc.as_object() else {
            continue;
        };
        if let Some(t) = acc.get("tag") {
            if tag.is_none()
                && let Some(text) = text_of(t)
            {
                let rgb = t
                    .as_object()
                    .and_then(|o| color(o.get("color")))
                    .unwrap_or(0x9A9A9E);
                tag = Some((text, rgb));
            }
        } else if let Some(t) = acc.get("text").and_then(text_of) {
            texts.push(t);
        } else if let Some(d) = acc.get("date").and_then(Value::as_str) {
            texts.push(d.get(..10).unwrap_or(d).to_string());
        }
    }
    (texts.join("   "), tag)
}

/// Las opciones de un selector (`List.Dropdown`): `(título, valor, ícono)`.
pub fn dropdown_items(node: &Node) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for child in &node.children {
        if child.ty.ends_with("Dropdown.Section") {
            out.extend(dropdown_items(child));
        } else if child.ty.ends_with("Dropdown.Item") {
            let title = child.str("title").unwrap_or_default().to_string();
            let value = child.props.get("value").cloned().unwrap_or(Value::Null);
            out.push((title, value));
        }
    }
    out
}

/// El texto de un markdown sin sus marcas, renglón por renglón (para la
/// vista de detalle).
pub fn markdown_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_code = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("![") || trimmed.starts_with("<img") {
            continue;
        }
        if in_code {
            out.push(line.to_string());
            continue;
        }
        let clean = trimmed
            .trim_start_matches('#')
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .trim_start_matches("> ")
            .replace("**", "")
            .replace('`', "");
        out.push(links(&clean).trim().to_string());
    }
    out
}

/// `[texto](url)` → `texto`.
fn links(text: &str) -> String {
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
            icon(Some(&json!({"source": "dot-16", "tintColor": "raycast-blue"})), assets),
            (Icon::Color(0x56C2FF), true)
        );
        assert_eq!(icon(Some(&json!("link-16")), assets).0, Icon::Builtin("link"));
        assert_eq!(icon(Some(&json!("🍕")), assets).0, Icon::Text("🍕".into()));
    }

    #[test]
    fn accesorios_y_markdown() {
        let (text, tag) = accessories(Some(&json!([
            {"text": "12 pts"},
            {"tag": {"value": "Nuevo", "color": "raycast-red"}},
            {"text": {"value": "3 h"}}
        ])));
        assert_eq!(text, "12 pts   3 h");
        assert_eq!(tag, Some(("Nuevo".into(), 0xFF6363)));
        assert_eq!(
            markdown_lines("# Título\n\nUn [enlace](http://x) y **negrita**\n![img](a.png)"),
            vec!["Título", "Un enlace y negrita"]
        );
    }

    #[test]
    fn acciones() {
        let panel: Node = serde_json::from_value(json!({
            "id": 1, "type": "ActionPanel", "children": [
                {"id": 2, "type": "Action.OpenInBrowser", "props": {"url": "https://a.b"}},
                {"id": 3, "type": "ActionPanel.Section", "children": [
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
        assert_eq!(list[2].submenu.as_deref(), Some("Más"));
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
            assert_eq!(list[5].submenu.as_deref(), Some("Más"));
            assert_eq!(action_of(list[5].node, 5).0, "Acción");
        });

        vermar_core::i18n::with_lang(vermar_core::Lang::En, || {
            let list = actions(Some(&panel));
            assert_eq!(action_of(list[0].node, 0).0, "Open in Browser");
            assert_eq!(action_of(list[1].node, 1).0, "Copy to Clipboard");
            assert_eq!(action_of(list[2].node, 2).0, "Paste in Active App");
            assert_eq!(action_of(list[3].node, 3).0, "Open");
            assert_eq!(action_of(list[4].node, 4).0, "Show in Explorer");
            assert_eq!(list[5].submenu.as_deref(), Some("More"));
            assert_eq!(action_of(list[5].node, 5).0, "Action");

            assert_eq!(action_style(list[0].node, true), ActionStyle::new("web", 0));
            assert_eq!(action_style(list[0].node, false), ActionStyle::new("web", 2));
            assert_eq!(action_style(list[1].node, false), ActionStyle::new("clipboard", 1));
            assert_eq!(action_style(list[3].node, false), ActionStyle::new("app", 1));
            assert_eq!(action_style(list[4].node, false), ActionStyle::new("folder", 2));
            assert_eq!(action_style(list[5].node, false), ActionStyle::danger("run", 3));
        });
    }
}
