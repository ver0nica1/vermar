//! Lo mismo que `hotkey.rs`, para Linux. En Wayland un programa no puede
//! quedarse con una tecla: el atajo lo registra GNOME, igual que los que se
//! crean a mano en Configuración > Teclado, y ejecuta `vermar --toggle` (ver
//! `single.rs`).

use std::collections::BTreeMap;
use std::process::{Command as Program, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use vermar_core::t;

use crate::win::{single, x11};

/// Lo que se le avisa al resto de la app.
pub enum Event {
    Hotkey(Instant),
    Item(String),
    ForegroundChanged(isize),
    MainRegistered(Result<(), String>),
}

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

    /// Como lo escribe GNOME: `<Control><Alt>k`.
    fn accelerator(&self) -> String {
        let mut out = String::new();
        for (bit, name) in [(CTRL, "<Control>"), (ALT, "<Alt>"), (SHIFT, "<Shift>"), (SUPER, "<Super>")] {
            if self.modifiers & bit != 0 {
                out.push_str(name);
            }
        }
        match self.key {
            Key::Named(name) => out.push_str(name),
            Key::Function(n) => out.push_str(&format!("F{n}")),
            Key::Char(c) => match SYMBOLS.iter().find(|(s, _)| *s == c) {
                Some((_, name)) => out.push_str(name),
                None if c.is_ascii() => out.push(c),
                None => out.push_str(&format!("U{:04X}", c as u32)),
            },
        }
        out
    }

    /// Al revés: entiende un atajo de GNOME (para saber si está ocupado).
    fn from_accelerator(text: &str) -> Option<Self> {
        let mut modifiers = 0;
        let mut rest = text;
        while let Some((name, after)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
            modifiers |= match name.to_lowercase().as_str() {
                "control" | "ctrl" | "ctl" | "primary" => CTRL,
                "alt" | "mod1" => ALT,
                "shift" | "shft" => SHIFT,
                "super" | "mod4" => SUPER,
                _ => return None,
            };
            rest = after;
        }
        let key = match SYMBOLS.iter().find(|(_, name)| *name == rest) {
            Some((c, _)) => Key::Char(*c),
            None => {
                let name = match rest {
                    "Return" => "enter",
                    "Page_Up" => "pageup",
                    "Page_Down" => "pagedown",
                    other => other,
                };
                Hotkey::parse(name).ok()?.key
            }
        };
        Some(Self { modifiers, key })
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
    if h.is_win_alone() {
        return Err(t(
            "la tecla Súper sola la usa el escritorio",
            "the Super key alone is used by the desktop",
        )
        .into());
    }
    if !h.has_modifier() && !h.is_function_key() {
        return Err("El atajo necesita Ctrl, Alt o Súper (salvo las teclas F1–F24)".into());
    }
    Ok(h)
}

/// Los símbolos del teclado, como los llama X11.
const SYMBOLS: [(char, &str); 31] = [
    ('|', "bar"),
    ('+', "plus"),
    ('-', "minus"),
    ('*', "asterisk"),
    ('/', "slash"),
    ('\\', "backslash"),
    ('.', "period"),
    (',', "comma"),
    (';', "semicolon"),
    (':', "colon"),
    ('\'', "apostrophe"),
    ('"', "quotedbl"),
    ('`', "grave"),
    ('<', "less"),
    ('>', "greater"),
    ('=', "equal"),
    ('?', "question"),
    ('¿', "questiondown"),
    ('!', "exclam"),
    ('¡', "exclamdown"),
    ('@', "at"),
    ('#', "numbersign"),
    ('(', "parenleft"),
    (')', "parenright"),
    ('[', "bracketleft"),
    (']', "bracketright"),
    ('{', "braceleft"),
    ('}', "braceright"),
    ('_', "underscore"),
    ('ñ', "ntilde"),
    ('ç', "ccedilla"),
];

const MEDIA_KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const LIST: &str = "custom-keybindings";
const FOLDER: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/";

fn gsettings(args: &[&str]) -> Option<String> {
    let out = Program::new("gsettings").args(args).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Los textos entre comillas de un valor de GNOME: `['a', 'b']`.
fn quoted(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = value.chars();
    while let Some(open) = chars.next() {
        if open != '\'' && open != '"' {
            continue;
        }
        let mut text = String::new();
        while let Some(c) = chars.next().filter(|c| *c != open) {
            text.extend(if c == '\\' { chars.next() } else { Some(c) });
        }
        out.push(text);
    }
    out
}

/// Un texto como lo escribe GNOME.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
}

/// Una palabra de un comando, aunque tenga espacios o comillas.
fn shell_word(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn is_ours(path: &str) -> bool {
    path.strip_prefix(FOLDER).is_some_and(|p| p.starts_with("vermar"))
}

/// Un atajo para GNOME.
#[derive(Debug, Clone, PartialEq)]
struct Binding {
    name: String,
    command: String,
    keys: String,
}

/// Deja en GNOME estos atajos de Vermar (por carpeta) y quita los que sobren.
/// Los que haya creado la persona no se tocan.
fn apply(wanted: &BTreeMap<String, Binding>) -> Result<(), String> {
    let failed = || -> String {
        t(
            "No se pudo registrar el atajo en el escritorio",
            "Couldn't register the hotkey on the desktop",
        )
        .into()
    };
    let current = quoted(&gsettings(&["get", MEDIA_KEYS, LIST]).ok_or_else(unsupported)?);
    for (path, b) in wanted {
        let schema = format!("{MEDIA_KEYS}.custom-keybinding:{path}");
        for (key, value) in [("name", &b.name), ("command", &b.command), ("binding", &b.keys)] {
            let value = quote(value);
            if gsettings(&["get", &schema, key]).as_deref() != Some(&value) {
                gsettings(&["set", &schema, key, &value]).ok_or_else(failed)?;
            }
        }
    }
    let mut list: Vec<String> = current.iter().filter(|p| !is_ours(p)).cloned().collect();
    list.extend(wanted.keys().cloned());
    if list != current {
        let text: Vec<String> = list.iter().map(|p| quote(p)).collect();
        gsettings(&["set", MEDIA_KEYS, LIST, &format!("[{}]", text.join(", "))]).ok_or_else(failed)?;
    }
    for gone in current.iter().filter(|p| is_ours(p) && !wanted.contains_key(*p)) {
        gsettings(&["reset-recursively", &format!("{MEDIA_KEYS}.custom-keybinding:{gone}")]);
    }
    Ok(())
}

fn unsupported() -> String {
    t(
        "Este escritorio no deja registrar el atajo: crea uno que ejecute «vermar --toggle»",
        "This desktop can't register the hotkey: create one that runs “vermar --toggle”",
    )
    .into()
}

fn supported() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    desktop.split(':').any(|d| d.eq_ignore_ascii_case("gnome"))
        && gsettings(&["writable", MEDIA_KEYS, LIST]).as_deref() == Some("true")
}

fn main_binding(h: &Hotkey) -> Option<(String, Binding)> {
    Some((
        format!("{FOLDER}vermar/"),
        Binding {
            name: "Vermar".into(),
            command: format!("{} --toggle", shell_word(&single::program()?.to_string_lossy())),
            keys: h.accelerator(),
        },
    ))
}

fn item_bindings(items: &[(Hotkey, String)]) -> Vec<(String, Binding)> {
    let Some(program) = single::program() else {
        return Vec::new();
    };
    let program = shell_word(&program.to_string_lossy());
    items
        .iter()
        .enumerate()
        .map(|(i, (h, key))| {
            let binding = Binding {
                name: format!("Vermar: {key}"),
                command: format!("{program} --run {}", shell_word(key)),
                keys: h.accelerator(),
            };
            (format!("{FOLDER}vermar-{i}/"), binding)
        })
        .collect()
}

/// ¿Está libre? No lo está si ya lo usa GNOME o lo creó la persona.
pub fn is_available(h: &Hotkey) -> bool {
    let mut lists: Vec<String> = [
        "org.gnome.desktop.wm.keybindings",
        "org.gnome.shell.keybindings",
        "org.gnome.mutter.keybindings",
        "org.gnome.mutter.wayland.keybindings",
        MEDIA_KEYS,
    ]
    .iter()
    .filter_map(|schema| gsettings(&["list-recursively", schema]))
    .collect();
    let custom = gsettings(&["get", MEDIA_KEYS, LIST]).unwrap_or_default();
    lists.extend(
        quoted(&custom)
            .iter()
            .filter(|p| !is_ours(p))
            .filter_map(|p| gsettings(&["get", &format!("{MEDIA_KEYS}.custom-keybinding:{p}"), "binding"])),
    );
    !lists.iter().flat_map(|l| quoted(l)).any(|a| Hotkey::from_accelerator(&a) == Some(*h))
}

static COMMANDS: Mutex<Option<Sender<Command>>> = Mutex::new(None);

/// Le pide algo al hilo de los atajos.
pub fn send(command: Command) {
    if let Some(tx) = &*COMMANDS.lock().unwrap() {
        let _ = tx.send(command);
    }
}

/// Registra el atajo y empieza a avisar. Los avisos llegan aunque el atajo no
/// se haya podido registrar: la persona puede crear el suyo.
pub fn spawn(hotkey: Hotkey, sink: impl Fn(Event) + Send + Sync + 'static) -> Result<(), String> {
    let sink = Arc::new(sink);
    let on_message = sink.clone();
    single::listen(move |message| match message {
        single::Message::Toggle => on_message(Event::Hotkey(Instant::now())),
        single::Message::Run(key) => on_message(Event::Item(key)),
        other => crate::tray::on_message(other),
    });
    let on_focus = sink.clone();
    // Una ventana que no es de X11 no tiene número: -1.
    x11::watch_active(move |w| {
        on_focus(Event::ForegroundChanged(if w == 0 { -1 } else { w as isize }));
    });
    if !supported() {
        return Err(unsupported());
    }
    // Mientras tanto se pueden haber pedido los de los resultados.
    let (tx, rx) = channel();
    *COMMANDS.lock().unwrap() = Some(tx);
    let mut wanted: BTreeMap<String, Binding> = main_binding(&hotkey).into_iter().collect();
    let result = apply(&wanted);
    let _ = std::thread::Builder::new().name("atajos".into()).spawn(move || {
        serve(&rx, &mut wanted, &*sink);
    });
    if let Some(app) = crate::APP.with(|a| a.borrow().clone()) {
        let items = crate::live::item_hotkeys(&app.config.borrow().items);
        send(Command::SetItems(items));
    }
    result
}

fn serve(rx: &Receiver<Command>, wanted: &mut BTreeMap<String, Binding>, sink: &dyn Fn(Event)) {
    while let Ok(command) = rx.recv() {
        match command {
            Command::SetMain(None) => {
                wanted.remove(&format!("{FOLDER}vermar/"));
                let _ = apply(wanted);
            }
            Command::SetMain(Some(h)) => {
                wanted.extend(main_binding(&h));
                sink(Event::MainRegistered(apply(wanted)));
            }
            Command::SetItems(items) => {
                let main = format!("{FOLDER}vermar/");
                wanted.retain(|path, _| *path == main);
                wanted.extend(item_bindings(&items));
                let _ = apply(wanted);
            }
        }
    }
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
        assert!(validate("Win").is_err());
    }

    #[test]
    fn escribe_y_entiende_los_de_gnome() {
        for (text, gnome) in [
            ("Ctrl+Space", "<Control>space"),
            ("Ctrl+Alt+K", "<Control><Alt>k"),
            ("Shift+Win+F9", "<Shift><Super>F9"),
            ("Alt+|", "<Alt>bar"),
            ("Ctrl++", "<Control>plus"),
            ("Ctrl+Ñ", "<Control>ntilde"),
            ("Alt+PageUp", "<Alt>Page_Up"),
        ] {
            let h = Hotkey::parse(text).unwrap();
            assert_eq!(h.accelerator(), gnome);
            assert_eq!(Hotkey::from_accelerator(gnome), Some(h), "{gnome}");
        }
        let same = Hotkey::parse("Ctrl+K").ok();
        assert_eq!(Hotkey::from_accelerator("<Primary>K"), same);
        assert_eq!(Hotkey::from_accelerator(""), None);
        assert_eq!(Hotkey::from_accelerator("['algo"), None);
    }

    #[test]
    fn lee_y_escribe_los_valores_de_gnome() {
        assert_eq!(quoted("@as []"), Vec::<String>::new());
        assert_eq!(quoted("['/a/', '/b/']"), ["/a/", "/b/"]);
        for text in ["normal", "con 'comillas'", r"con \ barra"] {
            assert_eq!(quoted(&quote(text)), [text]);
        }
        assert_eq!(shell_word("a b"), "'a b'");
        assert!(is_ours(&format!("{FOLDER}vermar-3/")) && is_ours(&format!("{FOLDER}vermar/")));
        assert!(!is_ours(&format!("{FOLDER}custom0/")));
    }
}
