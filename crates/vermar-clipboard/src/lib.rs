//! Historial del portapapeles.
//!
//! Un hilo escucha cada copia (Ctrl+C) y la guarda. En el launcher, `cb`
//! muestra lo copiado (lo más reciente primero) y `cb texto` lo filtra.
//! Enter pega en la ventana donde estabas; Ctrl+K da más opciones.
//!
//! No se guarda lo que copian los gestores de contraseñas: respetamos las
//! mismas marcas que el historial de Windows (Win+V).

mod history;
#[cfg_attr(not(windows), path = "x11clip.rs")]
mod winclip;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vermar_core::{
    Action, ActionStyle, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, i18n, score,
    strip_prefix, t,
};

use history::{Data, Entry, History};
pub use winclip::{Pasted, read_for_paste, set_file, set_text};

/// El texto que hay ahora en el portapapeles (si hay texto).
pub fn read_text() -> Option<String> {
    match winclip::read(MAX_TEXT_BYTES, 0) {
        Some(winclip::Content::Text(text)) => Some(text),
        _ => None,
    }
}

/// Hasta cuándo no se guardan las copias (ver [`pause_history`]).
static PAUSED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// Durante `time`, lo que se copie no entra al historial (p. ej. al copiar
/// por dentro lo seleccionado para traducirlo).
pub fn pause_history(time: Duration) {
    *PAUSED_UNTIL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + time);
}

fn history_paused() -> bool {
    PAUSED_UNTIL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|until| Instant::now() < until)
}

/// El texto seleccionado en la ventana que tiene el foco: `send_copy` manda
/// Ctrl+C, se lee lo copiado y el portapapeles vuelve a quedar como estaba
/// (sin que nada de esto entre al historial). `None` si no había texto
/// seleccionado. Espera un poco: no llamar desde la interfaz.
#[cfg(windows)]
pub fn copy_selection(send_copy: impl FnOnce()) -> Option<String> {
    pause_history(Duration::from_millis(2000));
    let before = winclip::sequence_number();
    let saved = winclip::read(MAX_TEXT_BYTES, MAX_IMAGE_BYTES);
    send_copy();
    let start = Instant::now();
    while winclip::sequence_number() == before && start.elapsed() < Duration::from_millis(600) {
        std::thread::sleep(Duration::from_millis(15));
    }
    if winclip::sequence_number() == before {
        pause_history(Duration::ZERO);
        return None; // nada seleccionado: el programa no copió nada
    }
    // Algunos programas escriben el texto en dos pasos.
    std::thread::sleep(Duration::from_millis(40));
    let text = read_text();
    let _ = match saved {
        Some(winclip::Content::Text(old)) => set_text(&old),
        Some(winclip::Content::Image(dib)) => winclip::set_image(&dib),
        None => Ok(()),
    };
    // El aviso del cambio llega un instante después: que tampoco se guarde.
    pause_history(Duration::from_millis(500));
    text.filter(|t| !t.trim().is_empty())
}

/// El texto seleccionado en la ventana que tiene el foco.
#[cfg(not(windows))]
pub fn copy_selection(_send_copy: impl FnOnce()) -> Option<String> {
    winclip::read_selection(MAX_TEXT_BYTES).filter(|t| !t.trim().is_empty())
}

/// Prefijo que activa el historial en la barra de búsqueda.
pub const PREFIX: &str = "cb";

/// Textos más grandes que esto (en UTF-16) no se guardan: suelen ser
/// volcados enormes que nadie quiere volver a pegar desde un historial.
const MAX_TEXT_BYTES: usize = 512 * 1024;
/// Imágenes más grandes que esto no se guardan (una captura 4K pesa ~33 MB).
const MAX_IMAGE_BYTES: usize = 40 * 1024 * 1024;
/// Solo se busca en el inicio de cada texto: el matcher difuso es lento con
/// textos largos y se ejecuta en cada tecla.
const SEARCH_CHARS: usize = 300;

const OPEN: u32 = 0;
const PASTE: u32 = 1;
const COPY: u32 = 2;
const DELETE: u32 = 3;
const CLEAR: u32 = 4;
const NOTHING: u32 = 5;

/// Ajustes del historial (de config.toml).
#[derive(Debug, Clone, PartialEq)]
pub struct ClipboardSettings {
    pub enabled: bool,
    pub max_items: usize,
    /// Ejecutables cuyas copias no se guardan (`KeePass.exe`…).
    pub ignore_apps: Vec<String>,
}

/// Para la ventana de ajustes y los cambios en vivo.
#[derive(Clone)]
pub struct ClipboardControl {
    history: Arc<Mutex<History>>,
    settings: Arc<Mutex<ClipboardSettings>>,
}

impl ClipboardControl {
    pub fn set_settings(&self, settings: ClipboardSettings) {
        lock(&self.history).set_max_items(settings.max_items);
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    }

    /// Cuántas entradas hay guardadas.
    pub fn count(&self) -> usize {
        lock(&self.history).len()
    }
}

pub struct ClipboardProvider {
    /// Compartido con el hilo que escucha el portapapeles.
    history: Arc<Mutex<History>>,
    settings: Arc<Mutex<ClipboardSettings>>,
    /// Matcher propio: filtramos con el texto *después* del prefijo.
    fuzzy: Fuzzy,
    /// "Borrar todo" pide elegirse dos veces seguidas.
    clear_requested: Option<Instant>,
}

impl ClipboardProvider {
    /// Empieza a escuchar el portapapeles y carga el historial de `dir` en un
    /// hilo aparte de baja prioridad para no frenar el arranque.
    pub fn start(dir: Option<PathBuf>, settings: ClipboardSettings) -> Self {
        let max_items = settings.max_items;
        let history = Arc::new(Mutex::new(History::empty(dir.clone(), max_items)));
        if let Some(load_dir) = dir {
            let shared = history.clone();
            let _ = std::thread::Builder::new()
                .name("clipboard-load".into())
                .spawn(move || {
                    // SAFETY: solo baja la prioridad de este mismo hilo.
                    #[cfg(windows)]
                    unsafe {
                        use windows::Win32::System::Threading::{
                            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                        };
                        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                    let loaded = History::load(Some(load_dir), max_items);
                    lock(&shared).merge_loaded(loaded);
                });
        }
        let settings = Arc::new(Mutex::new(settings));
        let shared = history.clone();
        let shared_settings = settings.clone();
        winclip::spawn_monitor(move || {
            {
                let s = shared_settings.lock().unwrap_or_else(|e| e.into_inner());
                if !s.enabled || history_paused() {
                    return;
                }
                // Copias de apps ignoradas (gestores de contraseñas…): no se guardan.
                if let Some(exe) = winclip::owner_exe()
                    && s.ignore_apps
                        .iter()
                        .any(|a| a.trim().eq_ignore_ascii_case(&exe))
                {
                    return;
                }
            }
            let content = winclip::read(MAX_TEXT_BYTES, MAX_IMAGE_BYTES);
            let mut history = lock(&shared);
            match content {
                Some(winclip::Content::Text(text)) => history.push_text(text),
                Some(winclip::Content::Image(dib)) => history.push_image(dib),
                None => {}
            }
        });
        Self {
            history,
            settings,
            fuzzy: Fuzzy::new(),
            clear_requested: None,
        }
    }

    /// Control para la ventana de ajustes.
    pub fn control(&self) -> ClipboardControl {
        ClipboardControl {
            history: self.history.clone(),
            settings: self.settings.clone(),
        }
    }

    fn enabled(&self) -> bool {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .enabled
    }

    fn entry_item(entry: &Entry, rank: usize) -> ResultItem {
        let icon = match entry.data {
            Data::Text { .. } => "text",
            Data::Image { .. } => "image",
        };
        let (title, detail) = match &entry.data {
            Data::Text { text } => (one_line(text, 90), describe_text(text)),
            Data::Image { width, height, .. } => (
                format!("{} {width}×{height}", t("Imagen", "Image")),
                t("imagen", "image").to_string(),
            ),
        };
        ResultItem::new(format!("clip:{}", entry.id), title, Action::Custom(PASTE))
            .subtitle(format!("{} · {detail}", i18n::ago(entry.at, history::now())))
            .icon(Icon::Builtin(icon))
            .kind(t("Portapapeles", "Clipboard"))
            .primary_label(t("Pegar", "Paste"))
            .primary_style(ActionStyle::new("clipboard", 0))
            .no_usage()
            // Lo más reciente arriba.
            .score(score::TOP - rank as u32)
            .extra_styled(
                t("Copiar", "Copy"),
                Action::Custom(COPY),
                ActionStyle::new("clipboard", 1),
            )
            .extra_styled(
                t("Borrar del historial", "Delete from History"),
                Action::Custom(DELETE),
                ActionStyle::danger("trash", 3),
            )
            .extra_styled(
                t("Borrar todo el historial", "Clear History"),
                Action::Custom(CLEAR),
                ActionStyle::danger("trash", 3),
            )
    }
}

/// Toma el candado del historial. Si otro hilo entró en pánico con el
/// candado tomado, seguimos con los datos tal como quedaron.
fn lock(history: &Mutex<History>) -> MutexGuard<'_, History> {
    history.lock().unwrap_or_else(|e| e.into_inner())
}

impl Provider for ClipboardProvider {
    fn name(&self) -> &'static str {
        "clipboard"
    }

    fn claims(&self, raw: &str) -> bool {
        self.enabled() && strip_prefix(raw, PREFIX).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if !self.enabled() {
            return;
        }
        let Some(filter) = strip_prefix(query.raw, PREFIX) else {
            // Fuera del modo historial solo ofrecemos el comando para entrar.
            if !query.text.is_empty()
                && let Some(s) = query.fuzzy.best_score([
                    "Historial del portapapeles",
                    "Clipboard History",
                    "clipboard history copiado copied paste pegar",
                ])
            {
                out.push(
                    open_item()
                        .subtitle(t("Lo que has copiado", "Everything you've copied"))
                        .score(score::FUZZY_BASE + s),
                );
            }
            return;
        };

        let history = lock(&self.history);
        if history.entries().is_empty() {
            out.push(
                ResultItem::new(
                    "clipboard:empty",
                    t("El historial está vacío", "Clipboard history is empty"),
                    Action::Custom(NOTHING),
                )
                .subtitle(t(
                    "Copia algo con Ctrl+C y aparecerá aquí",
                    "Copy something with Ctrl+C and it will appear here",
                ))
                .icon(Icon::Builtin("info"))
                .kind(t("Portapapeles", "Clipboard"))
                .no_usage()
                .score(score::TOP),
            );
            return;
        }
        self.fuzzy.set_query(filter);
        for (rank, entry) in history.entries().iter().enumerate() {
            let matches = filter.is_empty()
                || match &entry.data {
                    Data::Text { text } => self.fuzzy.score(head(text, SEARCH_CHARS)).is_some(),
                    Data::Image { .. } => self.fuzzy.score("imagen image").is_some(),
                };
            if matches {
                out.push(Self::entry_item(entry, rank));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        if self.enabled() {
            out.push(open_item().subtitle(t("Portapapeles", "Clipboard")));
        }
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "clipboard:open" && self.enabled())
            .then(|| open_item().subtitle(t("Portapapeles", "Clipboard")))
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        let entry_id = item
            .key
            .strip_prefix("clip:")
            .and_then(|n| n.parse::<u64>().ok());
        match (id, entry_id) {
            (OPEN, _) => Ok(Outcome::SetQuery(format!("{PREFIX} "))),
            (PASTE | COPY, Some(entry_id)) => {
                // Copiamos los datos y soltamos el candado antes de tocar el
                // portapapeles: el hilo monitor lo necesitará al enterarse.
                let (data, image) = {
                    let history = lock(&self.history);
                    let entry = history
                        .get(entry_id)
                        .ok_or(t("ya no está en el historial", "no longer in history"))?;
                    let image = match entry.data {
                        Data::Image { .. } => history.image_bytes(entry_id),
                        Data::Text { .. } => None,
                    };
                    (entry.data.clone(), image)
                };
                match data {
                    Data::Text { text } => winclip::set_text(&text)?,
                    Data::Image { .. } => winclip::set_image(&image.ok_or(t(
                        "no se encontró el archivo de la imagen",
                        "image file not found",
                    ))?)?,
                }
                Ok(if id == PASTE {
                    Outcome::Paste
                } else {
                    Outcome::Hide
                })
            }
            (DELETE, Some(entry_id)) => {
                lock(&self.history).remove(entry_id);
                Ok(Outcome::SetQuery(format!("{PREFIX} ")))
            }
            (CLEAR, _) => {
                let confirmed = self
                    .clear_requested
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(8));
                if confirmed {
                    self.clear_requested = None;
                    lock(&self.history).clear();
                    Ok(Outcome::SetQuery(format!("{PREFIX} ")))
                } else {
                    self.clear_requested = Some(Instant::now());
                    Ok(Outcome::Warn(
                        t(
                            "Elige «Borrar todo el historial» otra vez para confirmar",
                            "Choose \"Clear History\" again to confirm",
                        )
                        .into(),
                    ))
                }
            }
            _ => Ok(Outcome::Message(String::new())),
        }
    }
}

/// El comando "Historial del portapapeles" (escribe `cb ` en la barra).
fn open_item() -> ResultItem {
    ResultItem::new(
        "clipboard:open",
        t("Historial del portapapeles", "Clipboard History"),
        Action::Custom(OPEN),
    )
    .alt_title(t("Clipboard History", "Historial del portapapeles"))
    .icon(Icon::Builtin("clipboard"))
    .command()
    .primary_label(t("Abrir", "Open"))
    .primary_icon("app")
}

/// Primer renglón con texto, con los espacios compactados y recortado a `max` caracteres.
fn one_line(text: &str, max: usize) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let compact: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() > max {
        let cut: String = compact.chars().take(max - 1).collect();
        format!("{cut}…")
    } else {
        compact
    }
}

/// Los primeros `n` caracteres, sin partir una letra por la mitad.
fn head(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

fn describe_text(text: &str) -> String {
    let lines = text.trim_end().lines().count();
    if lines > 1 {
        if i18n::is_en() {
            format!("{lines} lines")
        } else {
            format!("{lines} líneas")
        }
    } else {
        let chars = text.chars().count();
        if i18n::is_en() {
            if chars == 1 {
                "1 character".into()
            } else {
                format!("{chars} characters")
            }
        } else if chars == 1 {
            "1 carácter".into()
        } else {
            format!("{chars} caracteres")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vermar_core::Lang;

    #[test]
    fn titulo_de_una_linea() {
        assert_eq!(one_line("\n  hola   mundo \notra", 90), "hola mundo");
        assert_eq!(one_line("abcdef", 4), "abc…");
        assert_eq!(head("canción", 5), "canci");
        i18n::with_lang(Lang::Es, || {
            assert_eq!(describe_text("a\nb\n"), "2 líneas");
            assert_eq!(describe_text("a"), "1 carácter");
            assert_eq!(describe_text("hola"), "4 caracteres");
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(describe_text("a\nb\n"), "2 lines");
            assert_eq!(describe_text("a"), "1 character");
            assert_eq!(describe_text("hola"), "4 characters");
        });
    }

    #[test]
    fn items_y_estilos_en_ingles() {
        let text_entry = Entry {
            id: 7,
            at: history::now(),
            data: Data::Text {
                text: "hello\nworld".into(),
            },
        };
        let img_entry = Entry {
            id: 8,
            at: history::now(),
            data: Data::Image {
                width: 800,
                height: 600,
                hash: 1,
            },
        };

        i18n::with_lang(Lang::En, || {
            let cmd = open_item();
            assert_eq!(cmd.title, "Clipboard History");
            assert_eq!(cmd.alt_title.as_deref(), Some("Historial del portapapeles"));
            assert!(cmd.is_command);
            assert_eq!(cmd.kind, "Command");
            assert_eq!(cmd.primary_label, Some("Open"));
            assert_eq!(cmd.primary_style, ActionStyle::icon("app"));

            let item = ClipboardProvider::entry_item(&text_entry, 0);
            assert_eq!(item.title, "hello");
            assert!(item.subtitle.contains("just now"));
            assert!(item.subtitle.ends_with("2 lines"));
            assert_eq!(item.kind, "Clipboard");
            assert_eq!(item.primary_label, Some("Paste"));
            assert_eq!(item.primary_style, ActionStyle::new("clipboard", 0));
            assert_eq!(item.extra_actions.len(), 3);
            assert_eq!(item.extra_actions[0].label, "Copy");
            assert_eq!(
                item.extra_actions[0].style,
                ActionStyle::new("clipboard", 1)
            );
            assert_eq!(item.extra_actions[1].label, "Delete from History");
            assert_eq!(
                item.extra_actions[1].style,
                ActionStyle::danger("trash", 3)
            );
            assert_eq!(item.extra_actions[2].label, "Clear History");
            assert_eq!(
                item.extra_actions[2].style,
                ActionStyle::danger("trash", 3)
            );

            let img = ClipboardProvider::entry_item(&img_entry, 1);
            assert_eq!(img.title, "Image 800×600");
            assert!(img.subtitle.ends_with("image"));
        });
    }
}
