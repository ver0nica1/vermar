//! Ventana de notas flotantes (como Raycast Notes).
//!
//! - Se crea al abrirla y se destruye al cerrarla: mientras no se usa no
//!   ocupa memoria.
//! - El editor es una lista de bloques ([`vermar_notes::blocks`]). Rust tiene
//!   la lista de verdad (`Editor::blocks`) y la copia al modelo de Slint; cada
//!   tecla especial (Enter, Backspace al inicio, flechas entre bloques,
//!   formatos) llega aquí y devuelve dónde queda el cursor.
//! - La nota se guarda sola un momento después de cada cambio, y al cambiar de
//!   nota o cerrar la ventana.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, SharedString, StyledText, VecModel};
use vermar_core::Fuzzy;
use vermar_notes::blocks::{self, Block, Kind};
use vermar_notes::highlight::{self, Token};
use vermar_notes::marks::{self, MarkKind};
use vermar_notes::{NoteInfo, Store, images};

use crate::{
    APP, LangRow, MarkSpan, NoteAction, NoteBlock, NoteRow, NotesWindow, actions, config, theme,
    win,
};

/// Qué mostrar al abrir la ventana.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// La última nota que tenías abierta.
    Current,
    /// Una nota nueva.
    New,
    /// La última nota, con el buscador de notas abierto.
    Browse,
}

thread_local! {
    static EDITOR: RefCell<Option<Rc<Editor>>> = const { RefCell::new(None) };
    /// Tema oscuro (los colores del texto y del código cambian con el tema).
    static DARK: Cell<bool> = const { Cell::new(true) };
    /// La ventana donde estabas antes de abrir las notas: recibe el foco al cerrarlas.
    static PREVIOUS: Cell<Option<win::HWND>> = const { Cell::new(None) };
    /// Imágenes de internet: la caché sobrevive a cerrar la ventana.
    static REMOTE: images::Remote =
        images::Remote::new(config::cache_dir().map(|d| d.join("notes-images")));
}

fn editor() -> Option<Rc<Editor>> {
    EDITOR.with(|e| e.borrow().clone())
}

/// Ancho y alto con que se abre la primera vez (píxeles lógicos, proporción compacta tipo Raycast).
const DEFAULT_WIDTH: f32 = 436.0;
// Igual que el min-width de la ventana (notes.slint): la barra de formato
// compacta cabe entera a partir de 400 px.
const MIN_WIDTH: f32 = 400.0;
const DEFAULT_HEIGHT: f32 = 360.0;
const MIN_HEIGHT: f32 = 150.0;

/// Preferencias de la ventana (`%LOCALAPPDATA%\vermar\notes-window.txt`).
#[derive(Clone)]
struct Prefs {
    /// x, y, ancho, alto en píxeles físicos.
    geometry: Option<(i32, i32, u32, u32)>,
    on_top: bool,
    toolbar: bool,
    /// El alto sigue a la nota (hasta que cambias el alto a mano).
    auto_height: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            geometry: None,
            on_top: true,
            // Visible de entrada, como en Raycast (se oculta con ⊗ o Ctrl+Shift+T).
            toolbar: true,
            auto_height: true,
        }
    }
}

fn prefs_file() -> Option<PathBuf> {
    config::cache_dir().map(|d| d.join("notes-window.txt"))
}

fn load_prefs() -> Prefs {
    let Some(text) = prefs_file().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return Prefs::default();
    };
    let n: Vec<i64> = text
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    let mut prefs = Prefs::default();
    if let &[x, y, w, h, on_top, toolbar, auto, ref rest @ ..] = n.as_slice() {
        if (200..=10_000).contains(&w) && (100..=10_000).contains(&h) {
            // Versión 2: las ventanas guardadas con el antiguo mínimo de 480 px
            // pasan una vez al nuevo ancho compacto estilo Raycast.
            let ver = rest.first().copied().unwrap_or(1);
            let width = if ver < 2 {
                (DEFAULT_WIDTH * win::monitor_scale_at(x as i32, y as i32)).round() as u32
            } else {
                w as u32
            };
            prefs.geometry = Some((x as i32, y as i32, width, h as u32));
        }
        prefs.on_top = on_top != 0;
        prefs.toolbar = toolbar != 0;
        prefs.auto_height = auto != 0;
    }
    prefs
}

/// Una acción del panel Ctrl+K.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    CopyMarkdown,
    CopyText,
    New,
    Browse,
    Duplicate,
    Pin,
    OpenLink,
    Toolbar,
    OnTop,
    AutoHeight,
    Folder,
    Delete,
}

/// Un estado guardado para Deshacer (`Ctrl+Z`) / Rehacer (`Ctrl+Y` / `Ctrl+Shift+Z`).
#[derive(Clone, PartialEq)]
struct Snapshot {
    blocks: Vec<Block>,
    active: usize,
    anchor: usize,
    cursor: usize,
}

const MAX_UNDO: usize = 100;

struct Editor {
    window: NotesWindow,
    store: RefCell<Store>,
    /// Id de la nota abierta.
    id: RefCell<String>,
    blocks: RefCell<Vec<Block>>,
    model: Rc<VecModel<NoteBlock>>,
    /// Imágenes ya cargadas, por ruta (None = no se pudo).
    images: RefCell<HashMap<PathBuf, Option<slint::Image>>>,
    dirty: Cell<bool>,
    save_timer: slint::Timer,
    poll_timer: slint::Timer,
    toast_timer: slint::Timer,
    prefs: RefCell<Prefs>,
    /// Todas las notas (al abrir el buscador) y las que se muestran.
    all_notes: RefCell<Vec<NoteInfo>>,
    shown_notes: RefCell<Vec<NoteInfo>>,
    browse_filter: RefCell<String>,
    pending_delete: RefCell<Option<String>>,
    shown_actions: RefCell<Vec<Act>>,
    actions_filter: RefCell<String>,
    confirm_delete: Cell<bool>,
    /// Para no pedirle a Windows el mismo alto dos veces.
    last_height: Cell<f32>,
    /// Pilas de Deshacer y Rehacer de la nota abierta.
    undo_stack: RefCell<Vec<Snapshot>>,
    redo_stack: RefCell<Vec<Snapshot>>,
    last_typing: Cell<Option<(usize, Instant)>>,
}

// ---------------------------------------------------------------------------
// Abrir y cerrar
// ---------------------------------------------------------------------------

/// La ventana de notas, si está abierta.
pub fn hwnd() -> Option<win::HWND> {
    editor().and_then(|ed| win::hwnd_of(ed.window.window()))
}

/// Colores del tema en la ventana (si está abierta).
pub fn set_colors(colors: theme::Colors) {
    if let Some(ed) = editor() {
        theme::set_colors!(ed.window, colors);
    }
}

/// Cambió el tema: el texto de color y el código se vuelven a pintar con
/// los tonos del tema nuevo.
pub fn set_dark(dark: bool) {
    if DARK.with(|d| d.replace(dark)) == dark {
        return;
    }
    if let Some(ed) = editor() {
        let n = ed.blocks.borrow().len();
        for i in 0..n {
            ed.sync(i);
        }
    }
}

/// Actualiza el idioma en la ventana de notas si está abierta.
pub fn set_lang() {
    if let Some(ed) = editor() {
        crate::i18n::apply!(ed.window);
        if ed.window.get_browse_open() {
            let f = ed.browse_filter.borrow().clone();
            ed.filter_browse(&f);
        }
        if ed.window.get_actions_open() {
            let f = ed.actions_filter.borrow().clone();
            ed.filter_actions(&f);
        }
    }
}

/// El comando «Notas»: abre la ventana o, si ya está al frente, la cierra.
pub fn toggle() {
    if let (Some(h), Some(fg)) = (hwnd(), win::foreground_window())
        && h == fg
    {
        close();
        return;
    }
    open(Mode::Current);
}

/// Recuerda la ventana que tenía el foco antes de las notas. Si era el
/// launcher (se abrió con «Notas»), la de antes del launcher.
fn remember_previous() {
    let Some(fg) = win::foreground_window() else {
        return;
    };
    if Some(fg) == hwnd() {
        return;
    }
    let launcher = APP.with(|a| {
        a.borrow()
            .as_ref()
            .map(|app| (*app.hwnd.borrow(), *app.previous.borrow()))
    });
    let previous = match launcher {
        Some((Some(l), before)) if l == fg => before,
        _ => Some(fg),
    };
    PREVIOUS.with(|p| p.set(previous));
}

/// Abre la ventana (o la trae al frente) en el modo pedido.
pub fn open(mode: Mode) {
    remember_previous();
    if let Some(ed) = editor() {
        let _ = ed.window.show();
        if let Some(h) = win::hwnd_of(ed.window.window()) {
            win::focus(h);
        }
        ed.apply_mode(mode);
        return;
    }
    // VERMAR_NOTES_DIR: otra carpeta (para las pruebas, sin tocar tus notas).
    let dir = std::env::var_os("VERMAR_NOTES_DIR")
        .map(PathBuf::from)
        .or_else(|| config::config_dir().map(|d| d.join("notes")));
    let Some(dir) = dir else {
        return;
    };
    let Ok(window) = NotesWindow::new() else {
        return;
    };
    let prefs = load_prefs();
    window.set_on_top(prefs.on_top);
    window.set_show_toolbar(prefs.toolbar);
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        theme::set_colors!(window, app.colors.get());
    }
    crate::i18n::apply!(window);
    let model = Rc::new(VecModel::default());
    window.set_blocks(ModelRc::from(model.clone()));
    let ed = Rc::new(Editor {
        window: window.clone_strong(),
        store: RefCell::new(Store::open(dir)),
        id: RefCell::new(String::new()),
        blocks: RefCell::new(Vec::new()),
        model,
        images: RefCell::new(HashMap::new()),
        dirty: Cell::new(false),
        save_timer: slint::Timer::default(),
        poll_timer: slint::Timer::default(),
        toast_timer: slint::Timer::default(),
        prefs: RefCell::new(prefs.clone()),
        all_notes: RefCell::new(Vec::new()),
        shown_notes: RefCell::new(Vec::new()),
        browse_filter: RefCell::new(String::new()),
        pending_delete: RefCell::new(None),
        shown_actions: RefCell::new(Vec::new()),
        actions_filter: RefCell::new(String::new()),
        confirm_delete: Cell::new(false),
        last_height: Cell::new(0.0),
        undo_stack: RefCell::new(Vec::new()),
        redo_stack: RefCell::new(Vec::new()),
        last_typing: Cell::new(None),
    });
    EDITOR.with(|e| *e.borrow_mut() = Some(ed.clone()));
    wire(&window);

    // Donde la dejaste (si sigue en alguna pantalla); si no, centrada en la
    // pantalla del mouse.
    let saved = prefs
        .geometry
        .filter(|&(x, y, w, _)| win::rect_on_screen(x, y, w as i32));
    match saved {
        Some((x, y, w, h)) => {
            window
                .window()
                .set_position(slint::PhysicalPosition::new(x, y));
            // Las guardadas antes del ancho mínimo pueden ser más angostas.
            let min_w = (MIN_WIDTH * win::monitor_scale_at(x, y)).ceil() as u32;
            window
                .window()
                .set_size(slint::PhysicalSize::new(w.max(min_w), h));
        }
        None => {
            let (x, y, _) = win::placement_near_cursor(DEFAULT_WIDTH, DEFAULT_HEIGHT);
            window
                .window()
                .set_position(slint::PhysicalPosition::new(x, y));
            window
                .window()
                .set_size(slint::LogicalSize::new(DEFAULT_WIDTH, DEFAULT_HEIGHT));
        }
    }
    ed.apply_mode(if mode == Mode::Browse {
        Mode::Current
    } else {
        mode
    });
    let _ = window.show();
    finish_when_ready(0, mode == Mode::Browse);
}

/// Bordes redondeados y foco en cuanto Windows creó la ventana.
fn finish_when_ready(attempt: u32, browse: bool) {
    match hwnd() {
        Some(h) => {
            win::style_rounded(h);
            // Fondo translúcido y desenfocado, como el de Raycast.
            win::set_acrylic(h, DARK.with(Cell::get));
            win::set_window_icon(h);
            win::focus(h);
            if let Some(ed) = editor() {
                let height = ed.window.get_desired_height();
                ed.wants_height(height);
                if browse {
                    ed.window.invoke_open_browse_panel();
                }
            }
        }
        None if attempt < 20 => {
            slint::Timer::single_shot(Duration::from_millis(5), move || {
                finish_when_ready(attempt + 1, browse)
            });
        }
        None => {}
    }
}

/// Guarda, cierra y destruye la ventana.
pub fn close() {
    let Some(ed) = editor() else {
        return;
    };
    ed.flush();
    let id = ed.id.borrow().clone();
    ed.store.borrow_mut().discard_empty(&id);
    ed.save_prefs();
    let had_focus = hwnd().is_some() && hwnd() == win::foreground_window();
    let _ = ed.window.hide();
    // Que el foco vuelva a donde estabas (y no al launcher invisible).
    if had_focus && let Some(previous) = PREVIOUS.with(|p| p.take()) {
        win::restore_focus(previous);
    }
    // Se destruye después de este evento (estamos dentro de uno de sus callbacks).
    slint::Timer::single_shot(Duration::ZERO, || {
        EDITOR.with(|e| e.borrow_mut().take());
    });
}

/// Antes de salir de Vermar: que no se pierda lo último que escribiste.
pub fn save_before_exit() {
    if let Some(ed) = editor() {
        ed.flush();
        ed.save_prefs();
    }
}

// ---------------------------------------------------------------------------
// Callbacks de la ventana
// ---------------------------------------------------------------------------

fn wire(w: &NotesWindow) {
    fn idx(i: i32) -> usize {
        i.max(0) as usize
    }
    w.on_edited(|i, text, cursor| {
        if let Some(ed) = editor() {
            ed.edited(idx(i), &text, idx(cursor));
        }
    });
    w.on_focused(|i| {
        if let Some(ed) = editor() {
            ed.focused(idx(i));
        }
    });
    w.on_enter(|i, text, a, c| editor().is_some_and(|ed| ed.enter(idx(i), &text, idx(a), idx(c))));
    w.on_backspace(|i, text, a, c| {
        editor().is_some_and(|ed| ed.backspace(idx(i), &text, idx(a), idx(c)))
    });
    w.on_delete_forward(|i, text, a, c| {
        editor().is_some_and(|ed| ed.delete_forward(idx(i), &text, idx(a), idx(c)))
    });
    w.on_go_right(|i, text, c| editor().is_some_and(|ed| ed.go_right(idx(i), &text, idx(c))));
    w.on_paste(|i, text, a, c| editor().is_some_and(|ed| ed.paste(idx(i), &text, idx(a), idx(c))));
    w.on_select_all(|i, text, a, c| {
        editor().is_some_and(|ed| ed.select_all(idx(i), &text, idx(a), idx(c)))
    });
    w.on_indent(|i, delta, text, a, c| {
        if let Some(ed) = editor() {
            ed.indent(idx(i), delta, &text, idx(a), idx(c));
        }
    });
    w.on_go_up(|i| {
        if let Some(ed) = editor() {
            ed.go_up(idx(i));
        }
    });
    w.on_go_down(|i| {
        if let Some(ed) = editor() {
            ed.go_down(idx(i));
        }
    });
    w.on_go_left(|i| {
        if let Some(ed) = editor() {
            ed.go_left(idx(i));
        }
    });
    w.on_format(|i, kind, text, a, c| {
        if let Some(ed) = editor() {
            ed.format(idx(i), &kind, &text, idx(a), idx(c));
        }
    });
    w.on_set_lang(|i, lang| {
        if let Some(ed) = editor() {
            ed.set_lang(idx(i), &lang);
        }
    });
    w.on_copy_code(|i| {
        if let Some(ed) = editor() {
            ed.copy_code(idx(i));
        }
    });
    w.on_lang_filter_edited(|text| {
        if let Some(ed) = editor() {
            ed.filter_langs(&text);
        }
    });
    w.on_toggle_task(|i| {
        if let Some(ed) = editor() {
            ed.toggle_task(idx(i));
        }
    });
    w.on_link_clicked(|url| {
        let _ = actions::open(&url);
    });
    w.on_click_empty(|| {
        if let Some(ed) = editor() {
            ed.click_empty();
        }
    });
    w.on_start_drag(|| {
        if let Some(ed) = editor() {
            ed.start_drag(None);
        }
    });
    w.on_start_resize(|edge| {
        if let Some(ed) = editor() {
            ed.start_drag(Some(edge.clamp(1, 8) as u8));
        }
    });
    w.on_close_window(close);
    w.window().on_close_requested(|| {
        close();
        slint::CloseRequestResponse::KeepWindowShown
    });
    w.on_new_note(|| {
        if let Some(ed) = editor() {
            ed.new_note();
        }
    });
    w.on_toggle_toolbar(|| {
        if let Some(ed) = editor() {
            ed.toggle_toolbar();
        }
    });
    w.on_copy_all(|| {
        if let Some(ed) = editor() {
            ed.copy(false);
            ed.window.set_all_selected(false);
        }
    });
    w.on_cut_all(|| {
        if let Some(ed) = editor() {
            ed.copy(false);
            ed.clear_all();
        }
    });
    w.on_clear_all(|| {
        if let Some(ed) = editor() {
            ed.clear_all();
        }
    });
    w.on_browse_opened(|| {
        if let Some(ed) = editor() {
            ed.browse_opened();
        }
    });
    w.on_browse_filter_edited(|text| {
        if let Some(ed) = editor() {
            ed.filter_browse(&text);
        }
    });
    w.on_browse_activate(|j| {
        if let Some(ed) = editor() {
            ed.browse_activate(idx(j));
        }
    });
    w.on_browse_pin(|j| {
        if let Some(ed) = editor() {
            ed.browse_pin(idx(j));
        }
    });
    w.on_browse_delete(|j| {
        if let Some(ed) = editor() {
            ed.browse_delete(idx(j));
        }
    });
    w.on_actions_opened(|| {
        if let Some(ed) = editor() {
            ed.confirm_delete.set(false);
            ed.filter_actions("");
        }
    });
    w.on_actions_filter_edited(|text| {
        if let Some(ed) = editor() {
            ed.filter_actions(&text);
        }
    });
    w.on_run_action(|j| {
        if let Some(ed) = editor() {
            ed.run_action(idx(j));
        }
    });
    w.on_pin_current(|| {
        if let Some(ed) = editor() {
            ed.toggle_pin_current();
        }
    });
    w.on_undo(|i, a, c| {
        if let Some(ed) = editor() {
            ed.undo(idx(i), idx(a), idx(c));
        }
    });
    w.on_redo(|i, a, c| {
        if let Some(ed) = editor() {
            ed.redo(idx(i), idx(a), idx(c));
        }
    });
    w.on_wants_height(|h| {
        if let Some(ed) = editor() {
            ed.wants_height(h);
        }
    });
}

// ---------------------------------------------------------------------------
// El editor
// ---------------------------------------------------------------------------

/// El color de cada parte del código: más claros sobre fondo oscuro, más
/// oscuros sobre fondo claro (como los temas One Dark / One Light).
pub(crate) fn token_color(token: Token, dark: bool) -> Option<&'static str> {
    let (on_dark, on_light) = match token {
        Token::Keyword => ("#c678dd", "#a626a4"),
        Token::String => ("#98c379", "#50a14f"),
        Token::Comment => ("#7f848e", "#a0a1a7"),
        Token::Number => ("#d19a66", "#986801"),
        Token::Type => ("#e5c07b", "#c18401"),
        Token::Function => ("#61afef", "#4078f2"),
        Token::Tag => ("#e06c75", "#e45649"),
        Token::Attribute => ("#d19a66", "#986801"),
        Token::Inserted => ("#98c379", "#2b8a3e"),
        Token::Deleted => ("#e06c75", "#c92a2a"),
    };
    Some(if dark { on_dark } else { on_light })
}

/// El texto con formato de un bloque (se usa tanto en vista como al editar en vivo).
fn rendered(b: &Block) -> StyledText {
    let dark = DARK.with(Cell::get);
    match b.kind {
        Kind::Code => {
            let md = highlight::to_markdown(&b.text, &b.lang, |t| token_color(t, dark));
            StyledText::from_markdown(&md).unwrap_or_else(|_| StyledText::from_plain_text(&b.text))
        }
        Kind::Divider | Kind::Image => StyledText::from_plain_text(&b.text),
        _ => {
            // Todas las marcas excepto el resaltador (que se dibuja aparte detrás del texto).
            let mut inline: Vec<marks::Mark> = b
                .marks
                .iter()
                .filter(|m| m.kind != MarkKind::Highlight)
                .cloned()
                .collect();
            if matches!(b.kind, Kind::Heading1 | Kind::Heading2 | Kind::Heading3)
                && !b.text.is_empty()
            {
                marks::set(&mut inline, 0, b.text.len(), MarkKind::Bold, Some(""));
            }
            if b.kind == Kind::Task && b.checked && !b.text.is_empty() {
                marks::set(&mut inline, 0, b.text.len(), MarkKind::Strike, Some(""));
            }
            let tagged = blocks::display_markdown(&marks::apply(&b.text, &inline));
            let resolved = blocks::resolve_colors(&tagged, dark);
            StyledText::from_markdown(&resolved)
                .unwrap_or_else(|_| StyledText::from_plain_text(&b.text))
        }
    }
}

/// Las marcas de un bloque para dibujarlas (resaltador detrás del texto y
/// color de letra mientras se escribe en líneas con enlace Markdown).
fn mark_spans(b: &Block, dark: bool) -> (SharedString, Vec<MarkSpan>, Vec<MarkSpan>) {
    let has_paint = b
        .marks
        .iter()
        .any(|m| matches!(m.kind, MarkKind::Highlight | MarkKind::Color));
    if !has_paint || b.kind == Kind::Code || !b.kind.has_text() {
        return (SharedString::new(), Vec::new(), Vec::new());
    }
    let (view, map) = blocks::view_map(&b.text);
    let at = |p: usize| map.get(p.min(b.text.len())).copied().unwrap_or(view.len()) as i32;
    let (mut highlights, mut colors) = (Vec::new(), Vec::new());
    for m in &b.marks {
        let tint = match m.kind {
            MarkKind::Highlight => {
                let (r, g, bl, a) = blocks::highlight_rgba(&m.color, dark);
                slint::Color::from_argb_u8(a, r, g, bl)
            }
            MarkKind::Color => {
                let hex = blocks::color_hex(&m.color, dark).unwrap_or("#888888");
                let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0x888888);
                slint::Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)
            }
            _ => continue,
        };
        let span = MarkSpan {
            start: m.start as i32,
            end: m.end as i32,
            view_start: at(m.start),
            view_end: at(m.end),
            tint,
        };
        match m.kind {
            MarkKind::Highlight => highlights.push(span),
            MarkKind::Color => colors.push(span),
            _ => {}
        }
    }
    (view.into(), highlights, colors)
}

fn chars_label(n: usize) -> String {
    if vermar_core::i18n::is_en() {
        if n == 1 {
            "1 character".into()
        } else {
            format!("{n} characters")
        }
    } else if n == 1 {
        "1 carácter".into()
    } else {
        format!("{n} caracteres")
    }
}

/// ¿Parece una URL? (Para usar lo copiado como destino de un enlace.)
fn looks_like_url(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with("https://") || t.starts_with("http://") || t.starts_with("mailto:"))
        && !t.contains(char::is_whitespace)
}

/// El enlace en la posición `cursor` (o el primero de la línea): `[x](url)`
/// o una URL suelta.
fn link_at(text: &str, cursor: usize) -> Option<String> {
    let mut found: Vec<(usize, usize, String)> = Vec::new();
    let mut rest = 0;
    while let Some(start) = text[rest..].find("](") {
        let open = rest + start + 2;
        let Some(len) = text[open..].find(')') else {
            break;
        };
        let label_start = text[..rest + start].rfind('[').unwrap_or(rest + start);
        found.push((
            label_start,
            open + len + 1,
            text[open..open + len].to_string(),
        ));
        rest = open + len;
    }
    for word in text.split_whitespace() {
        if looks_like_url(word) {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            found.push((start, start + word.len(), word.to_string()));
        }
    }
    found
        .iter()
        .find(|(a, b, _)| (*a..=*b).contains(&cursor))
        .or(found.first())
        .map(|(_, _, url)| url.clone())
}

impl Editor {
    // --- Modelo ---

    fn row(&self, b: &Block, number: u32) -> NoteBlock {
        let (image, has_image, note) = if b.kind == Kind::Image {
            self.image_for(&b.src)
        } else {
            (slint::Image::default(), false, String::new())
        };
        let (view_text, highlights, colors) = mark_spans(b, DARK.with(Cell::get));
        NoteBlock {
            kind: b.kind.name().into(),
            text: b.text.as_str().into(),
            rendered: rendered(b),
            view_text,
            highlights: ModelRc::new(VecModel::from(highlights)),
            colors: ModelRc::new(VecModel::from(colors)),
            has_link: b.text.contains("]("),
            indent: b.indent as i32,
            number: number as i32,
            checked: b.checked,
            image,
            has_image,
            image_note: note.into(),
            lang_label: if b.kind == Kind::Code {
                highlight::label(&b.lang).into()
            } else {
                SharedString::new()
            },
        }
    }

    /// La imagen de un bloque (de disco, de la caché o pidiéndola a internet).
    fn image_for(&self, src: &str) -> (slint::Image, bool, String) {
        let path = if images::is_remote(src) {
            match REMOTE.with(|r| r.get(src)) {
                Some(path) => path,
                None => {
                    let failed = REMOTE.with(|r| r.failed(src));
                    if !failed {
                        self.start_polling();
                    }
                    let note = if failed {
                        vermar_core::t("No se pudo bajar la imagen", "Couldn't download image")
                    } else {
                        vermar_core::t("Bajando la imagen…", "Downloading image…")
                    };
                    return (slint::Image::default(), false, note.into());
                }
            }
        } else {
            images::local_path(self.store.borrow().dir(), src)
        };
        // Achicada (con buena calidad) al ancho de la nota.
        let window = self.window.window();
        let width = (window.size().width as f32 - 36.0 * window.scale_factor()).max(200.0) as u32;
        let mut cache = self.images.borrow_mut();
        let image = cache
            .entry(path.clone())
            .or_insert_with(|| {
                slint::Image::load_from_path(&path)
                    .ok()
                    .map(|image| crate::imgscale::fit(&image, width, u32::MAX / 2, false))
            })
            .clone();
        match image {
            Some(image) => (image, true, String::new()),
            None => (
                slint::Image::default(),
                false,
                vermar_core::t("No se encontró la imagen", "Image not found").into(),
            ),
        }
    }

    /// Mientras bajan imágenes de internet, revisa cada tanto si llegaron.
    fn start_polling(&self) {
        if self.poll_timer.running() {
            return;
        }
        self.poll_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(300),
            || {
                let Some(ed) = editor() else {
                    return;
                };
                if REMOTE.with(|r| r.take_changed()) {
                    let remote: Vec<usize> = ed
                        .blocks
                        .borrow()
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| b.kind == Kind::Image && images::is_remote(&b.src))
                        .map(|(i, _)| i)
                        .collect();
                    for i in remote {
                        ed.sync(i);
                    }
                }
                if !REMOTE.with(|r| r.busy()) {
                    ed.poll_timer.stop();
                }
            },
        );
    }

    /// Copia el bloque `i` al modelo de Slint.
    fn sync(&self, i: usize) {
        let row = {
            let blocks = self.blocks.borrow();
            let Some(b) = blocks.get(i) else {
                return;
            };
            let number = if b.kind == Kind::Numbered {
                blocks::numbers(&blocks)[i]
            } else {
                0
            };
            self.row(b, number)
        };
        if i < self.model.row_count() {
            self.model.set_row_data(i, row);
        }
    }

    /// Agrega al modelo las filas `at..at + n` (ya insertadas en `blocks`).
    fn insert_rows(&self, at: usize, n: usize) {
        let rows: Vec<NoteBlock> = {
            let blocks = self.blocks.borrow();
            (at..at + n)
                .filter_map(|i| blocks.get(i).map(|b| self.row(b, 0)))
                .collect()
        };
        for (k, row) in rows.into_iter().enumerate() {
            self.model.insert(at + k, row);
        }
    }

    fn remove_rows(&self, at: usize, n: usize) {
        for _ in 0..n {
            if at < self.model.row_count() {
                self.model.remove(at);
            }
        }
    }

    /// Vuelve a numerar las listas numeradas (tras agregar, quitar o cambiar
    /// bloques).
    fn renumber(&self) {
        let numbers = blocks::numbers(&self.blocks.borrow());
        for (i, n) in numbers.into_iter().enumerate() {
            if let Some(mut row) = self.model.row_data(i)
                && row.number != n as i32
            {
                row.number = n as i32;
                self.model.set_row_data(i, row);
            }
        }
    }

    /// Rearma todo el modelo (al abrir una nota).
    fn rebuild(&self) {
        let rows: Vec<NoteBlock> = {
            let blocks = self.blocks.borrow();
            let numbers = blocks::numbers(&blocks);
            blocks
                .iter()
                .zip(numbers)
                .map(|(b, n)| self.row(b, n))
                .collect()
        };
        self.model.set_vec(rows);
    }

    fn len(&self) -> usize {
        self.blocks.borrow().len()
    }

    fn text_len(&self, i: usize) -> usize {
        self.blocks.borrow().get(i).map_or(0, |b| b.text.len())
    }

    /// Pone el cursor en el bloque `i` con la selección (ancla, cursor).
    fn focus(&self, i: usize, anchor: usize, cursor: usize) {
        let i = i.min(self.len().saturating_sub(1));
        let kind = self
            .blocks
            .borrow()
            .get(i)
            .map(|b| b.kind)
            .unwrap_or_default();
        self.window.set_active(i as i32);
        self.window.set_active_kind(kind.name().into());
        self.window
            .invoke_focus_block(i as i32, anchor as i32, cursor as i32);
    }

    fn focus_end(&self, i: usize) {
        let len = self.text_len(i);
        self.focus(i, len, len);
    }

    /// Algo cambió: título, conteo y guardado en un momento.
    fn changed(&self) {
        {
            let blocks = self.blocks.borrow();
            self.window.set_note_title(blocks::title(&blocks).into());
        }
        self.dirty.set(true);
        self.save_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(600),
            || {
                if let Some(ed) = editor() {
                    ed.flush();
                }
            },
        );
    }

    /// Guarda ya si hay cambios pendientes.
    fn flush(&self) {
        self.save_timer.stop();
        if !self.dirty.replace(false) {
            return;
        }
        let markdown = blocks::serialize(&self.blocks.borrow());
        let id = self.id.borrow().clone();
        if id.is_empty() {
            return;
        }
        if let Err(e) = self.store.borrow().save(&id, &markdown) {
            self.toast(&e);
        }
    }

    fn toast(&self, message: &str) {
        self.window.set_toast(message.into());
        self.toast_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(1800),
            || {
                if let Some(ed) = editor() {
                    ed.window.set_toast(SharedString::new());
                }
            },
        );
    }

    // --- Notas ---

    fn apply_mode(&self, mode: Mode) {
        match mode {
            Mode::New => self.new_note(),
            Mode::Current => {
                if self.id.borrow().is_empty() {
                    let current = {
                        let store = self.store.borrow();
                        store
                            .current()
                            .or_else(|| store.list().first().map(|n| n.id.clone()))
                    };
                    match current {
                        Some(id) => self.load(&id),
                        None => self.new_note(),
                    }
                }
            }
            Mode::Browse => {
                if self.id.borrow().is_empty() {
                    self.apply_mode(Mode::Current);
                }
                self.window.invoke_open_browse_panel();
            }
        }
    }

    /// Abre la nota `id` (guardando la de antes).
    fn load(&self, id: &str) {
        self.flush();
        let previous = self.id.borrow().clone();
        if !previous.is_empty() && previous != id {
            self.store.borrow_mut().discard_empty(&previous);
        }
        let text = self.store.borrow().load(id);
        let mut list = blocks::parse(&text);
        if list.is_empty() {
            list.push(Block::paragraph(""));
        }
        *self.blocks.borrow_mut() = list;
        *self.id.borrow_mut() = id.to_string();
        self.clear_history();
        self.store.borrow_mut().set_current(id);
        self.images.borrow_mut().clear();
        self.rebuild();
        self.changed();
        self.dirty.set(false);
        self.save_timer.stop();
        self.window.set_all_selected(false);
        let last = self.len() - 1;
        self.focus_end(last);
    }

    fn new_note(&self) {
        self.window.set_browse_open(false);
        self.window.set_actions_open(false);
        // Si la nota actual está vacía, no hace falta otra.
        let empty = {
            let blocks = self.blocks.borrow();
            !self.id.borrow().is_empty()
                && blocks.len() <= 1
                && blocks
                    .iter()
                    .all(|b| b.kind.has_text() && b.text.is_empty())
        };
        if empty {
            self.focus(0, 0, 0);
            return;
        }
        self.flush();
        let previous = self.id.borrow().clone();
        if !previous.is_empty() {
            self.store.borrow_mut().discard_empty(&previous);
        }
        let id = self.store.borrow_mut().create();
        *self.blocks.borrow_mut() = vec![Block::paragraph("")];
        *self.id.borrow_mut() = id.clone();
        self.clear_history();
        self.store.borrow_mut().set_current(&id);
        self.rebuild();
        self.changed();
        self.dirty.set(false);
        self.save_timer.stop();
        self.focus(0, 0, 0);
    }

    // --- Deshacer / Rehacer ---

    fn clear_history(&self) {
        self.undo_stack.borrow_mut().clear();
        self.redo_stack.borrow_mut().clear();
        self.last_typing.set(None);
    }

    fn snapshot(&self, active: usize, anchor: usize, cursor: usize) -> Snapshot {
        let blocks = self.blocks.borrow().clone();
        let active = active.min(blocks.len().saturating_sub(1));
        let max_len = blocks.get(active).map_or(0, |b| b.text.len());
        Snapshot {
            blocks,
            active,
            anchor: anchor.min(max_len),
            cursor: cursor.min(max_len),
        }
    }

    fn push_undo(&self, active: usize, anchor: usize, cursor: usize) {
        self.last_typing.set(None);
        let snap = self.snapshot(active, anchor, cursor);
        let mut stack = self.undo_stack.borrow_mut();
        if stack.last().is_some_and(|top| top.blocks == snap.blocks) {
            return;
        }
        if stack.len() >= MAX_UNDO {
            stack.remove(0);
        }
        stack.push(snap);
        self.redo_stack.borrow_mut().clear();
    }

    /// Agrupa tecleo continuo en ráfagas cortas (corta al cambiar de bloque,
    /// pausar > 800 ms, pegar/borrar varios caracteres o iniciar nueva palabra).
    fn push_typing_undo(&self, i: usize, old_text: &str, new_text: &str, new_cursor: usize) {
        if old_text == new_text {
            return;
        }
        let now = Instant::now();
        let delta = new_text.chars().count().abs_diff(old_text.chars().count());
        let typed_space = new_text.len() > old_text.len()
            && new_cursor > 0
            && new_text[..new_cursor].ends_with(' ');
        let should_push = match self.last_typing.get() {
            None => true,
            Some((prev_i, at)) => {
                prev_i != i
                    || now.duration_since(at) > Duration::from_millis(800)
                    || delta > 1
                    || typed_space
            }
        };
        if should_push {
            // Posición aproximada del cursor antes de este cambio.
            let old_cursor = if new_text.len() >= old_text.len() {
                new_cursor.saturating_sub(new_text.len() - old_text.len())
            } else {
                (new_cursor + (old_text.len() - new_text.len())).min(old_text.len())
            };
            let old_cursor = blocks::floor_char(old_text, old_cursor);
            let snap = self.snapshot(i, old_cursor, old_cursor);
            let mut stack = self.undo_stack.borrow_mut();
            if stack.last().is_none_or(|top| top.blocks != snap.blocks) {
                if stack.len() >= MAX_UNDO {
                    stack.remove(0);
                }
                stack.push(snap);
            }
            self.redo_stack.borrow_mut().clear();
        }
        self.last_typing.set(Some((i, now)));
    }

    fn undo(&self, i: usize, a: usize, c: usize) {
        let Some(prev) = self.undo_stack.borrow_mut().pop() else {
            return;
        };
        self.last_typing.set(None);
        let current = self.snapshot(i, a, c);
        {
            let mut redo = self.redo_stack.borrow_mut();
            if redo.len() >= MAX_UNDO {
                redo.remove(0);
            }
            redo.push(current);
        }
        *self.blocks.borrow_mut() = prev.blocks;
        self.window.set_all_selected(false);
        self.rebuild();
        self.focus(prev.active, prev.anchor, prev.cursor);
        self.changed();
    }

    fn redo(&self, i: usize, a: usize, c: usize) {
        let Some(next) = self.redo_stack.borrow_mut().pop() else {
            return;
        };
        self.last_typing.set(None);
        let current = self.snapshot(i, a, c);
        {
            let mut undo = self.undo_stack.borrow_mut();
            if undo.len() >= MAX_UNDO {
                undo.remove(0);
            }
            undo.push(current);
        }
        *self.blocks.borrow_mut() = next.blocks;
        self.window.set_all_selected(false);
        self.rebuild();
        self.focus(next.active, next.anchor, next.cursor);
        self.changed();
    }

    // --- Edición ---

    fn focused(&self, i: usize) {
        let kind = self
            .blocks
            .borrow()
            .get(i)
            .map(|b| b.kind)
            .unwrap_or_default();
        self.window.set_active_kind(kind.name().into());
    }

    fn edited(&self, i: usize, text: &str, cursor: usize) {
        let cursor = blocks::floor_char(text, cursor);
        let Some((old_kind, old_text)) = self
            .blocks
            .borrow()
            .get(i)
            .filter(|b| b.kind.has_text())
            .map(|b| (b.kind, b.text.clone()))
        else {
            return;
        };
        let pasted_block = old_kind == Kind::Paragraph
            && old_text.is_empty()
            && text.len() > 1
            && blocks::looks_like_block(text);
        if old_kind != Kind::Code && (text.contains('\n') || pasted_block) {
            self.push_undo(i, old_text.len(), old_text.len());
        } else {
            self.push_typing_undo(i, &old_text, text, cursor);
        }

        let mut list = self.blocks.borrow_mut();
        let Some(b) = list.get_mut(i) else {
            return;
        };

        // Se pegaron varias líneas (o Markdown en un párrafo vacío): bloques.
        if b.kind != Kind::Code && (text.contains('\n') || pasted_block) {
            let tail = text.len() - cursor;
            let mut new = if b.kind == Kind::Paragraph {
                blocks::parse(text)
            } else {
                let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
                let mut head = b.clone();
                head.set_text(first.trim_end_matches('\r'));
                let mut new = vec![head];
                new.extend(blocks::parse(rest));
                new
            };
            if new.is_empty() {
                new.push(Block::paragraph(""));
            }
            let n = new.len();
            let last_len = new[n - 1].text.len();
            list.splice(i..=i, new);
            drop(list);
            self.sync(i);
            self.insert_rows(i + 1, n - 1);
            self.renumber();
            let pos = blocks::floor_char(
                &self.blocks.borrow()[i + n - 1].text,
                last_len.saturating_sub(tail),
            );
            self.focus(i + n - 1, pos, pos);
            self.changed();
            return;
        }

        b.set_text(text);
        // Atajos de Markdown al inicio: "# ", "- ", "1. ", "[] ", "> ", "```", "---".
        let conversion = match b.kind {
            Kind::Paragraph => blocks::shortcut(text, cursor),
            Kind::Bullet => ["[ ] ", "[] ", "[x] "]
                .into_iter()
                .find(|m| text.starts_with(m) && cursor == m.len())
                .map(|m| (Kind::Task, m.len(), m.contains('x'))),
            _ => None,
        };
        let Some((kind, len, checked)) = conversion else {
            drop(list);
            self.sync(i);
            self.changed();
            return;
        };
        let rest = text[len..].to_string();
        if kind == Kind::Divider {
            b.kind = Kind::Divider;
            b.set_text("");
            list.insert(i + 1, Block::paragraph(rest));
            drop(list);
            self.sync(i);
            self.insert_rows(i + 1, 1);
            self.renumber();
            self.focus(i + 1, 0, 0);
        } else {
            b.kind = kind;
            b.checked = checked;
            b.set_text(rest);
            drop(list);
            self.sync(i);
            self.renumber();
            let pos = cursor - len;
            self.focus(i, pos, pos);
        }
        self.changed();
    }

    fn enter(&self, i: usize, text: &str, a: usize, c: usize) -> bool {
        let (a, c) = (
            blocks::floor_char(text, a.min(c)),
            blocks::floor_char(text, a.max(c)),
        );
        let Some(b) = self.blocks.borrow().get(i).cloned() else {
            return true;
        };
        match b.kind {
            Kind::Code => {
                // Enter en una línea vacía al final: salir del bloque de código.
                if a == c && c == text.len() && text.ends_with('\n') {
                    self.push_undo(i, a, c);
                    {
                        let mut list = self.blocks.borrow_mut();
                        list[i].set_text(&text[..text.len() - 1]);
                        list.insert(i + 1, Block::paragraph(""));
                    }
                    self.sync(i);
                    self.insert_rows(i + 1, 1);
                    self.focus(i + 1, 0, 0);
                    self.changed();
                    return true;
                }
                // Si no, el campo de texto agrega el salto de línea.
                return false;
            }
            Kind::Divider | Kind::Image => {
                self.push_undo(i, 0, 0);
                self.blocks.borrow_mut().insert(i + 1, Block::paragraph(""));
                self.insert_rows(i + 1, 1);
                self.renumber();
                self.focus(i + 1, 0, 0);
                self.changed();
                return true;
            }
            _ => {}
        }
        self.push_undo(i, a, c);
        // Enter en un elemento de lista vacío: subir de nivel o salir de la lista.
        if text.is_empty() && (b.kind.is_list() || b.kind == Kind::Quote) {
            {
                let mut list = self.blocks.borrow_mut();
                let nb = &mut list[i];
                if nb.kind.is_list() && nb.indent > 0 {
                    nb.indent -= 1;
                } else {
                    nb.kind = Kind::Paragraph;
                    nb.indent = 0;
                    nb.checked = false;
                }
            }
            self.sync(i);
            self.renumber();
            self.focus(i, 0, 0);
            self.changed();
            return true;
        }
        let continues = b.kind.is_list() || b.kind == Kind::Quote;
        let mut next = Block {
            kind: if continues { b.kind } else { Kind::Paragraph },
            indent: if b.kind.is_list() { b.indent } else { 0 },
            text: text[c..].to_string(),
            ..Default::default()
        };
        // Enter al inicio de un bloque con texto: renglón nuevo arriba.
        if a == 0 && c == 0 && !text.is_empty() {
            next.text.clear();
            self.blocks.borrow_mut().insert(i, next);
            self.insert_rows(i, 1);
            self.renumber();
            self.focus(i + 1, 0, 0);
            self.changed();
            return true;
        }
        {
            let mut list = self.blocks.borrow_mut();
            list[i].set_text(text);
            next.marks = marks::split(&mut list[i].marks, a, c - a);
            list[i].text = text[..a].to_string();
            list.insert(i + 1, next);
        }
        self.sync(i);
        self.insert_rows(i + 1, 1);
        self.renumber();
        self.focus(i + 1, 0, 0);
        self.changed();
        true
    }

    /// Quita el bloque `i` (un separador o una imagen) y deja el cursor cerca.
    fn remove_block(&self, i: usize, focus_previous: bool) {
        self.push_undo(i, 0, 0);
        let only = self.len() <= 1;
        if only {
            self.blocks.borrow_mut()[0] = Block::paragraph("");
            self.sync(0);
            self.focus(0, 0, 0);
        } else {
            self.blocks.borrow_mut().remove(i);
            self.remove_rows(i, 1);
            self.renumber();
            if focus_previous && i > 0 {
                self.focus_end(i - 1);
            } else {
                self.focus(i.min(self.len() - 1), 0, 0);
            }
        }
        self.changed();
    }

    fn backspace(&self, i: usize, text: &str, a: usize, c: usize) -> bool {
        let Some(b) = self.blocks.borrow().get(i).cloned() else {
            return true;
        };
        if !b.kind.has_text() {
            self.remove_block(i, true);
            return true;
        }
        if a != c || c != 0 {
            return false;
        }
        // Al inicio de un bloque especial: vuelve a ser párrafo.
        if b.kind != Kind::Paragraph {
            if b.kind == Kind::Code && !text.is_empty() {
                return true;
            }
            self.push_undo(i, 0, 0);
            {
                let mut list = self.blocks.borrow_mut();
                let nb = &mut list[i];
                nb.kind = Kind::Paragraph;
                nb.indent = 0;
                nb.checked = false;
            }
            self.sync(i);
            self.renumber();
            self.focus(i, 0, 0);
            self.changed();
            return true;
        }
        if i == 0 {
            return true;
        }
        let prev = self.blocks.borrow()[i - 1].clone();
        if !prev.kind.has_text() || prev.kind == Kind::Code {
            if text.is_empty() {
                self.push_undo(i, 0, 0);
                // Renglón vacío después de una imagen: se va y queda elegida la imagen.
                self.blocks.borrow_mut().remove(i);
                self.remove_rows(i, 1);
                self.renumber();
                self.changed();
            }
            self.focus_end(i - 1);
            return true;
        }
        self.push_undo(i, 0, 0);
        // Unir con el bloque de arriba.
        let pos = prev.text.len();
        {
            let mut list = self.blocks.borrow_mut();
            list[i].set_text(text);
            let moved = std::mem::take(&mut list[i].marks);
            marks::join(&mut list[i - 1].marks, pos, &moved);
            list[i - 1].text.push_str(text);
            list.remove(i);
        }
        self.sync(i - 1);
        self.remove_rows(i, 1);
        self.renumber();
        self.focus(i - 1, pos, pos);
        self.changed();
        true
    }

    fn delete_forward(&self, i: usize, text: &str, a: usize, c: usize) -> bool {
        let Some(b) = self.blocks.borrow().get(i).cloned() else {
            return true;
        };
        if !b.kind.has_text() {
            self.remove_block(i, false);
            return true;
        }
        if a != c || c != text.len() {
            return false;
        }
        let Some(next) = self.blocks.borrow().get(i + 1).cloned() else {
            return true;
        };
        if b.kind == Kind::Code || next.kind == Kind::Code {
            return true;
        }
        if !next.kind.has_text() {
            self.push_undo(i, a, c);
            self.blocks.borrow_mut().remove(i + 1);
            self.remove_rows(i + 1, 1);
            self.renumber();
            self.changed();
            return true;
        }
        self.push_undo(i, a, c);
        let pos = text.len();
        {
            let mut list = self.blocks.borrow_mut();
            list[i].set_text(text);
            marks::join(&mut list[i].marks, pos, &next.marks);
            list[i].text = format!("{text}{}", next.text);
            list.remove(i + 1);
        }
        self.sync(i);
        self.remove_rows(i + 1, 1);
        self.renumber();
        self.focus(i, pos, pos);
        self.changed();
        true
    }

    fn go_up(&self, i: usize) {
        if i > 0 {
            self.focus_end(i - 1);
        } else {
            self.focus(0, 0, 0);
        }
    }

    fn go_down(&self, i: usize) {
        if i + 1 < self.len() {
            self.focus(i + 1, 0, 0);
        } else {
            self.focus_end(i);
        }
    }

    fn go_left(&self, i: usize) {
        if i > 0 {
            self.focus_end(i - 1);
        }
    }

    fn go_right(&self, i: usize, text: &str, c: usize) -> bool {
        if c >= text.len() && i + 1 < self.len() {
            self.focus(i + 1, 0, 0);
            return true;
        }
        false
    }

    fn indent(&self, i: usize, delta: i32, text: &str, a: usize, c: usize) {
        let Some(b) = self.blocks.borrow().get(i).cloned() else {
            return;
        };
        if b.kind == Kind::Code {
            // Tab en código: cuatro espacios (Shift+Tab no hace nada).
            if delta > 0 {
                self.push_undo(i, a, c);
                let (a, c) = (
                    blocks::floor_char(text, a.min(c)),
                    blocks::floor_char(text, a.max(c)),
                );
                let new = format!("{}    {}", &text[..a], &text[c..]);
                self.blocks.borrow_mut()[i].set_text(new);
                self.sync(i);
                self.focus(i, a + 4, a + 4);
                self.changed();
            }
            return;
        }
        if !b.kind.is_list() {
            return;
        }
        let max = if i > 0 {
            let prev = &self.blocks.borrow()[i - 1];
            if prev.kind.is_list() {
                prev.indent + 1
            } else {
                0
            }
        } else {
            0
        }
        .min(blocks::MAX_INDENT);
        let new = (b.indent as i32 + delta).clamp(0, max as i32) as u8;
        if new == b.indent {
            return;
        }
        self.push_undo(i, a, c);
        self.blocks.borrow_mut()[i].indent = new;
        self.sync(i);
        self.renumber();
        self.focus(i, a, c);
        self.changed();
    }

    fn toggle_task(&self, i: usize) {
        self.push_undo(i, 0, 0);
        {
            let mut list = self.blocks.borrow_mut();
            let Some(b) = list.get_mut(i) else {
                return;
            };
            b.checked = !b.checked;
        }
        self.sync(i);
        self.changed();
    }

    fn click_empty(&self) {
        let last = self.len() - 1;
        let needs_line = {
            let list = self.blocks.borrow();
            !(list[last].kind == Kind::Paragraph && list[last].text.is_empty())
                && !list[last].kind.has_text()
        };
        // Después de una imagen o un separador, un renglón nuevo para escribir.
        if needs_line {
            self.blocks.borrow_mut().push(Block::paragraph(""));
            self.insert_rows(last + 1, 1);
            self.focus(last + 1, 0, 0);
            self.changed();
        } else {
            self.focus_end(last);
        }
    }

    fn select_all(&self, i: usize, text: &str, a: usize, c: usize) -> bool {
        let kind = self
            .blocks
            .borrow()
            .get(i)
            .map(|b| b.kind)
            .unwrap_or_default();
        let whole = a.min(c) == 0 && a.max(c) >= text.len();
        if whole || text.is_empty() || !kind.has_text() {
            self.window.set_all_selected(true);
            return true;
        }
        false
    }

    fn clear_all(&self) {
        self.push_undo(0, 0, 0);
        *self.blocks.borrow_mut() = vec![Block::paragraph("")];
        self.window.set_all_selected(false);
        self.rebuild();
        self.focus(0, 0, 0);
        self.changed();
    }

    /// Pega una imagen o archivos copiados. `false`: es texto (lo pega el campo).
    fn paste(&self, i: usize, text: &str, a: usize, c: usize) -> bool {
        if self
            .blocks
            .borrow()
            .get(i)
            .is_none_or(|b| b.kind == Kind::Code)
        {
            return false;
        }
        let assets = self.store.borrow().assets_dir();
        match vermar_clipboard::read_for_paste(64 * 1024 * 1024) {
            Some(vermar_clipboard::Pasted::Image(dib)) => {
                match images::dib_to_png(&dib)
                    .ok_or_else(|| "Esa imagen no se puede pegar".to_string())
                    .and_then(|png| images::save_png(&assets, &png))
                {
                    Ok(src) => self.insert_images(i, text, a, c, vec![src]),
                    Err(e) => self.toast(&e),
                }
                true
            }
            Some(vermar_clipboard::Pasted::Files(files)) => {
                let (pictures, others): (Vec<String>, Vec<String>) =
                    files.into_iter().partition(|f| {
                        let ext = std::path::Path::new(f)
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        images::EXTENSIONS.contains(&ext.as_str())
                    });
                let srcs: Vec<String> = pictures
                    .iter()
                    .filter_map(|f| images::import_file(&assets, std::path::Path::new(f)).ok())
                    .collect();
                if !srcs.is_empty() {
                    self.insert_images(i, text, a, c, srcs);
                } else if !others.is_empty() {
                    // Otros archivos: su ruta como texto.
                    self.push_undo(i, a, c);
                    let (a, c) = (
                        blocks::floor_char(text, a.min(c)),
                        blocks::floor_char(text, a.max(c)),
                    );
                    let paths = others.join(" ");
                    let new = format!("{}{paths}{}", &text[..a], &text[c..]);
                    self.blocks.borrow_mut()[i].set_text(new);
                    self.sync(i);
                    let pos = a + paths.len();
                    self.focus(i, pos, pos);
                    self.changed();
                }
                true
            }
            None => false,
        }
    }

    /// Inserta imágenes donde está el cursor: lo de antes queda arriba y lo
    /// de después pasa a un renglón debajo de las imágenes.
    fn insert_images(&self, i: usize, text: &str, a: usize, c: usize, srcs: Vec<String>) {
        let (a, c) = (
            blocks::floor_char(text, a.min(c)),
            blocks::floor_char(text, a.max(c)),
        );
        let Some(b) = self.blocks.borrow().get(i).cloned() else {
            return;
        };
        self.push_undo(i, a, c);
        let head = text[..a].to_string();
        let tail = text[c..].to_string();
        let mut synced = b.clone();
        synced.set_text(text);
        let tail_marks = marks::split(&mut synced.marks, a, c - a);
        let mut new: Vec<Block> = srcs.into_iter().map(|s| Block::image(s, "")).collect();
        let after = Block {
            kind: if tail.is_empty() {
                Kind::Paragraph
            } else {
                b.kind
            },
            indent: if tail.is_empty() { 0 } else { b.indent },
            text: tail,
            marks: tail_marks,
            ..Default::default()
        };
        new.push(after);
        let replace = head.is_empty() && b.kind == Kind::Paragraph;
        let n = new.len();
        let start = if replace {
            {
                let mut list = self.blocks.borrow_mut();
                list.splice(i..=i, new);
            }
            self.sync(i);
            self.insert_rows(i + 1, n - 1);
            i
        } else {
            {
                let mut list = self.blocks.borrow_mut();
                list[i].marks = synced.marks;
                list[i].text = head;
                for (k, block) in new.into_iter().enumerate() {
                    list.insert(i + 1 + k, block);
                }
            }
            self.sync(i);
            self.insert_rows(i + 1, n);
            i + 1
        };
        self.renumber();
        self.focus(start + n - 1, 0, 0);
        self.changed();
    }

    /// Ctrl+B, Ctrl+I… y los botones de la barra de formato.
    /// Los estilos en línea se guardan como marcas (sin `<u>`, `**`, `~~`… en el texto).
    fn format(&self, i: usize, kind: &str, text: &str, a: usize, c: usize) {
        let Some(b) = self.blocks.borrow().get(i).cloned() else {
            return;
        };
        let inline_kind = match kind {
            "bold" => Some(MarkKind::Bold),
            "italic" => Some(MarkKind::Italic),
            "strike" => Some(MarkKind::Strike),
            "underline" => Some(MarkKind::Underline),
            "code" => Some(MarkKind::Code),
            _ => None,
        };
        if let Some(mark_kind) = inline_kind {
            if !b.kind.has_text() || b.kind == Kind::Code {
                return;
            }
            let (from, to) = if a != c {
                (
                    blocks::floor_char(text, a.min(c)),
                    blocks::floor_char(text, a.max(c)),
                )
            } else if let Some(bounds) = word_bounds(text, blocks::floor_char(text, c)) {
                bounds
            } else {
                self.toast("Selecciona texto para aplicar formato");
                return;
            };
            self.push_undo(i, a, c);
            {
                let mut list = self.blocks.borrow_mut();
                list[i].set_text(text);
                marks::toggle(&mut list[i].marks, from, to, mark_kind);
            }
            self.sync(i);
            self.focus(i, a, c);
            self.changed();
            return;
        }
        // Color: "color:rojo", resaltador: "ucolor:rojo", sin color: "color:".
        if let Some((mode, id)) = kind.split_once(':')
            && (mode == "color" || mode == "ucolor")
        {
            if !b.kind.has_text() || b.kind == Kind::Code {
                return;
            }
            let (from, to) = if a != c {
                (
                    blocks::floor_char(text, a.min(c)),
                    blocks::floor_char(text, a.max(c)),
                )
            } else if let Some(bounds) = word_bounds(text, blocks::floor_char(text, c)) {
                bounds
            } else {
                self.toast("Selecciona el texto que quieres pintar o resaltar");
                return;
            };
            let color = (!id.is_empty()).then_some(id);
            let kind = if mode == "ucolor" {
                MarkKind::Highlight
            } else {
                MarkKind::Color
            };
            self.push_undo(i, a, c);
            {
                let mut list = self.blocks.borrow_mut();
                list[i].set_text(text);
                marks::set(&mut list[i].marks, from, to, kind, color);
            }
            self.sync(i);
            self.focus(i, a, c);
            self.changed();
            return;
        }
        match kind {
            "link" => {
                if !b.kind.has_text() || b.kind == Kind::Code {
                    return;
                }
                self.push_undo(i, a, c);
                let url = vermar_clipboard_text().filter(|t| looks_like_url(t));
                let (new, anchor, cursor) =
                    blocks::insert_link(text, a, c, url.as_deref().map(str::trim));
                self.set_text(i, new, anchor, cursor);
            }
            "open-link" => match link_at(text, c) {
                Some(url) => {
                    let _ = actions::open(&url);
                }
                None => self.toast(vermar_core::t(
                    "No hay ningún enlace en esta línea",
                    "No link on this line",
                )),
            },
            "image" => {
                // El diálogo de Windows tiene su propio bucle de mensajes: mejor
                // abrirlo fuera de este evento.
                let text = text.to_string();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    let Some(ed) = editor() else {
                        return;
                    };
                    let owner = win::hwnd_of(ed.window.window());
                    win::pick_image_then(owner, move |file| {
                        let Some(ed) = editor() else {
                            return;
                        };
                        let assets = ed.store.borrow().assets_dir();
                        match images::import_file(&assets, std::path::Path::new(&file)) {
                            Ok(src) => ed.insert_images(i, &text, a, c, vec![src]),
                            Err(e) => ed.toast(&e),
                        }
                    });
                });
            }
            "h1" | "h2" | "h3" | "p" | "bullet" | "number" | "task" | "quote" | "codeblock" => {
                let target = match kind {
                    "codeblock" => Kind::Code,
                    k => Kind::from_name(k),
                };
                // El mismo tipo otra vez: vuelve a ser párrafo.
                let next = if b.kind == target {
                    Kind::Paragraph
                } else {
                    target
                };
                self.set_kind(i, next, a, c);
            }
            _ => {}
        }
    }

    fn set_text(&self, i: usize, text: String, anchor: usize, cursor: usize) {
        self.blocks.borrow_mut()[i].set_text(text);
        self.sync(i);
        self.focus(i, anchor, cursor);
        self.changed();
    }

    fn set_kind(&self, i: usize, kind: Kind, a: usize, c: usize) {
        if self
            .blocks
            .borrow()
            .get(i)
            .is_none_or(|b| !b.kind.has_text() || b.kind == kind)
        {
            return;
        }
        self.push_undo(i, a, c);
        {
            let mut list = self.blocks.borrow_mut();
            let b = &mut list[i];
            if !b.kind.has_text() {
                return;
            }
            if !kind.is_list() {
                b.indent = 0;
            }
            if kind != Kind::Task {
                b.checked = false;
            }
            b.kind = kind;
        }
        self.sync(i);
        self.renumber();
        self.focus(i, a, c);
        self.changed();
    }

    // --- Ventana ---

    fn start_drag(&self, edge: Option<u8>) {
        let Some(h) = win::hwnd_of(self.window.window()) else {
            return;
        };
        // Cambiar el alto a mano apaga el alto automático.
        if edge.is_some_and(|e| e >= 3) {
            self.prefs.borrow_mut().auto_height = false;
        }
        // Slint vio el botón apretado y "agarra" el mouse al terminar este
        // evento; Windows se queda con el resto del arrastre. Justo después le
        // avisamos a Slint que se soltó (si no, el próximo clic iría a la
        // barra de título) y le pasamos el arrastre a Windows.
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(ed) = editor() {
                ed.window
                    .window()
                    .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                        position: slint::LogicalPosition::new(-1.0, -1.0),
                        button: slint::platform::PointerEventButton::Left,
                    });
            }
            #[cfg(windows)]
            win::start_window_drag(h, edge);
            #[cfg(not(windows))]
            if let Some(ed) = editor() {
                let _ = h;
                win::start_window_drag(ed.window.window(), edge);
            }
        });
    }

    /// El alto que pide la nota (con alto automático).
    fn wants_height(&self, height: f32) {
        if !self.prefs.borrow().auto_height {
            return;
        }
        let Some(h) = win::hwnd_of(self.window.window()) else {
            return;
        };
        let max = (win::work_area_height(h) * 0.8).max(MIN_HEIGHT);
        let target = height.clamp(MIN_HEIGHT, max).round();
        if (target - self.last_height.get()).abs() < 0.5 {
            return;
        }
        self.last_height.set(target);
        let scale = self.window.window().scale_factor();
        let width = self.window.window().size().width as f32 / scale;
        self.window
            .window()
            .set_size(slint::LogicalSize::new(width, target));
    }

    fn save_prefs(&self) {
        let Some(path) = prefs_file() else {
            return;
        };
        let mut prefs = self.prefs.borrow_mut();
        if let Some(h) = win::hwnd_of(self.window.window())
            && let Some((x, y, _, _)) = win::outer_rect(h)
        {
            let size = self.window.window().size();
            prefs.geometry = Some((x, y, size.width, size.height));
        }
        let (x, y, w, h) = prefs.geometry.unwrap_or((0, 0, 0, 0));
        let _ = std::fs::write(
            path,
            format!(
                "{x} {y} {w} {h} {} {} {} 2",
                prefs.on_top as u8, prefs.toolbar as u8, prefs.auto_height as u8
            ),
        );
    }

    fn toggle_toolbar(&self) {
        let on = !self.prefs.borrow().toolbar;
        self.prefs.borrow_mut().toolbar = on;
        self.window.set_show_toolbar(on);
        self.save_prefs();
    }

    fn copy(&self, plain: bool) {
        let blocks = self.blocks.borrow();
        let text = if plain {
            blocks::plain_text(&blocks)
        } else {
            blocks::serialize(&blocks)
        };
        drop(blocks);
        match vermar_clipboard::set_text(&text) {
            Ok(()) => self.toast(if plain {
                vermar_core::t("Copiada como texto", "Copied as plain text")
            } else {
                vermar_core::t("Nota copiada", "Note copied")
            }),
            Err(e) => self.toast(&e),
        }
    }

    // --- Bloques de código ---

    /// Cambia el lenguaje del bloque de código `i` (`""` = Auto).
    fn set_lang(&self, i: usize, lang: &str) {
        self.push_undo(i, 0, 0);
        {
            let mut list = self.blocks.borrow_mut();
            let Some(b) = list.get_mut(i).filter(|b| b.kind == Kind::Code) else {
                return;
            };
            b.lang = lang.to_string();
        }
        self.sync(i);
        self.changed();
    }

    /// Copia el código del bloque `i`.
    fn copy_code(&self, i: usize) {
        let Some(code) = self.blocks.borrow().get(i).map(|b| b.text.clone()) else {
            return;
        };
        match vermar_clipboard::set_text(&code) {
            Ok(()) => self.toast(vermar_core::t("Código copiado", "Code copied")),
            Err(e) => self.toast(&e),
        }
    }

    /// Los lenguajes del selector que coinciden con `filter`.
    fn filter_langs(&self, filter: &str) {
        let f = filter.trim().to_lowercase();
        let rows: Vec<LangRow> = highlight::LANGUAGES
            .iter()
            .filter(|(id, label)| {
                f.is_empty() || label.to_lowercase().contains(&f) || id.contains(&f)
            })
            .map(|(id, label)| LangRow {
                id: (*id).into(),
                label: (*label).into(),
            })
            .collect();
        self.window
            .set_lang_rows(ModelRc::new(VecModel::from(rows)));
    }

    // --- Buscador de notas (Ctrl+P) ---

    fn browse_opened(&self) {
        self.flush();
        *self.all_notes.borrow_mut() = self.store.borrow().list();
        self.filter_browse("");
    }

    fn filter_browse(&self, query: &str) {
        *self.browse_filter.borrow_mut() = query.to_string();
        self.pending_delete.borrow_mut().take();
        self.window.set_browse_hint(SharedString::new());
        let query = query.trim();
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(query);
        let shown: Vec<NoteInfo> = self
            .all_notes
            .borrow()
            .iter()
            .filter(|n| {
                query.is_empty()
                    || fuzzy.score(&n.title).is_some()
                    || n.text.to_lowercase().contains(&query.to_lowercase())
            })
            .cloned()
            .collect();
        let now = vermar_notes::now();
        let current = self.id.borrow().clone();
        let rows: Vec<NoteRow> = shown
            .iter()
            .map(|n| NoteRow {
                title: if n.title.is_empty() {
                    vermar_core::t("Sin título", "Untitled").into()
                } else {
                    n.title.as_str().into()
                },
                // Como en Raycast: "Actual · 0 caracteres" o "Abierta hace 4 h · …".
                subtitle: if n.id == current {
                    format!(
                        "{} · {}",
                        vermar_core::t("Actual", "Current"),
                        chars_label(n.chars)
                    )
                } else {
                    format!(
                        "{} {} · {}",
                        vermar_core::t("Abierta", "Opened"),
                        vermar_notes::ago(n.opened, now),
                        chars_label(n.chars)
                    )
                }
                .into(),
                pinned: n.pinned,
                current: n.id == current,
            })
            .collect();
        *self.shown_notes.borrow_mut() = shown;
        self.window
            .set_note_rows(ModelRc::new(VecModel::from(rows)));
    }

    fn browse_activate(&self, j: usize) {
        let Some(id) = self.shown_notes.borrow().get(j).map(|n| n.id.clone()) else {
            return;
        };
        self.window.set_browse_open(false);
        if id == *self.id.borrow() {
            self.window
                .invoke_focus_block(self.window.get_active(), -1, -1);
            return;
        }
        self.load(&id);
    }

    /// Vuelve a leer las notas sin perder el filtro y deja elegida `id`.
    fn reload_browse(&self, select: Option<&str>) {
        *self.all_notes.borrow_mut() = self.store.borrow().list();
        let filter = self.browse_filter.borrow().clone();
        self.filter_browse(&filter);
        if let Some(id) = select
            && let Some(j) = self.shown_notes.borrow().iter().position(|n| n.id == id)
        {
            self.window.set_browse_selected(j as i32);
        }
    }

    fn browse_pin(&self, j: usize) {
        let Some(note) = self.shown_notes.borrow().get(j).cloned() else {
            return;
        };
        self.store.borrow_mut().set_pinned(&note.id, !note.pinned);
        self.reload_browse(Some(&note.id));
    }

    fn browse_delete(&self, j: usize) {
        let Some(note) = self.shown_notes.borrow().get(j).cloned() else {
            return;
        };
        let confirmed = self.pending_delete.borrow().as_deref() == Some(note.id.as_str());
        if !confirmed {
            let title = if note.title.is_empty() {
                vermar_core::t("Sin título", "Untitled")
            } else {
                &note.title
            };
            let hint = if vermar_core::i18n::is_en() {
                format!("Press Ctrl+Shift+D again to delete “{title}”")
            } else {
                format!("Ctrl+Shift+D otra vez para borrar «{title}»")
            };
            self.window.set_browse_hint(hint.into());
            *self.pending_delete.borrow_mut() = Some(note.id);
            return;
        }
        self.delete_note(&note.id);
        self.reload_browse(None);
        let count = self.shown_notes.borrow().len() as i32;
        self.window
            .set_browse_selected(j.min(count.max(1) as usize - 1) as i32);
        self.window.set_browse_hint(
            vermar_core::t(
                "Nota borrada (está en la papelera)",
                "Note deleted (moved to trash)",
            )
            .into(),
        );
    }

    /// Borra una nota (a la papelera). Si era la abierta, abre otra.
    fn delete_note(&self, id: &str) {
        let is_current = *self.id.borrow() == id;
        if is_current {
            self.dirty.set(false);
            self.save_timer.stop();
        }
        if let Err(e) = self.store.borrow_mut().delete(id) {
            self.toast(&e);
            return;
        }
        if is_current {
            self.id.borrow_mut().clear();
            let next = self.store.borrow().list().first().map(|n| n.id.clone());
            match next {
                Some(next) => self.load(&next),
                None => self.new_note(),
            }
        }
    }

    // --- Acciones (Ctrl+K) ---

    fn action_list(&self) -> Vec<(String, &'static str, Vec<&'static str>, u8, bool, Act)> {
        let prefs = self.prefs.borrow().clone();
        let pinned = self.store.borrow().is_pinned(&self.id.borrow());
        let active = self.window.get_active().max(0) as usize;
        let has_link = self
            .blocks
            .borrow()
            .get(active)
            .is_some_and(|b| link_at(&b.text, 0).is_some());
        use vermar_core::t;
        // (etiqueta, ícono, teclas, grupo, destructiva, acción)
        let mut list = vec![
            (
                if pinned {
                    t("Desfijar nota", "Unpin Note")
                } else {
                    t("Fijar nota", "Pin Note")
                }
                .to_string(),
                "pin",
                vec!["Ctrl", "Shift", "P"],
                0,
                false,
                Act::Pin,
            ),
            (
                t("Buscar notas", "Browse Notes").to_string(),
                "notes-list",
                vec!["Ctrl", "P"],
                0,
                false,
                Act::Browse,
            ),
            (
                t("Nueva nota", "New Note").to_string(),
                "plus",
                vec!["Ctrl", "N"],
                0,
                false,
                Act::New,
            ),
            (
                t("Copiar nota (Markdown)", "Copy Note (Markdown)").to_string(),
                "clipboard",
                vec!["Ctrl", "Shift", "C"],
                1,
                false,
                Act::CopyMarkdown,
            ),
            (
                t("Copiar como texto", "Copy as Plain Text").to_string(),
                "paragraph",
                vec![],
                1,
                false,
                Act::CopyText,
            ),
            (
                t("Duplicar nota", "Duplicate Note").to_string(),
                "note",
                vec![],
                1,
                false,
                Act::Duplicate,
            ),
        ];
        if has_link {
            list.push((
                t("Abrir enlace", "Open Link").to_string(),
                "link",
                vec!["Ctrl", "↵"],
                1,
                false,
                Act::OpenLink,
            ));
        }
        list.extend([
            (
                if prefs.toolbar {
                    t("Ocultar barra de formato", "Hide Formatting Toolbar")
                } else {
                    t("Mostrar barra de formato", "Show Formatting Toolbar")
                }
                .to_string(),
                "text",
                vec!["Ctrl", "Shift", "T"],
                2,
                false,
                Act::Toolbar,
            ),
            (
                if prefs.on_top {
                    t("Dejar de mostrar siempre encima", "Disable Always on Top")
                } else {
                    t("Mostrar siempre encima", "Keep Always on Top")
                }
                .to_string(),
                "app",
                vec![],
                2,
                false,
                Act::OnTop,
            ),
        ]);
        if !prefs.auto_height {
            list.push((
                t("Ajustar el alto a la nota", "Fit Height to Note").to_string(),
                "reset",
                vec![],
                2,
                false,
                Act::AutoHeight,
            ));
        }
        list.push((
            t("Abrir la carpeta de notas", "Open Notes Folder").to_string(),
            "folder",
            vec![],
            2,
            false,
            Act::Folder,
        ));
        list.push((
            if self.confirm_delete.get() {
                t(
                    "Borrar nota: Enter otra vez para confirmar",
                    "Delete Note: Press Enter again to confirm",
                )
                .to_string()
            } else {
                t("Borrar nota", "Delete Note").to_string()
            },
            "trash",
            vec![],
            3,
            true,
            Act::Delete,
        ));
        list
    }

    fn toggle_pin_current(&self) {
        let id = self.id.borrow().clone();
        self.flush();
        let pinned = !self.store.borrow().is_pinned(&id);
        self.store.borrow_mut().set_pinned(&id, pinned);
        self.toast(if pinned {
            vermar_core::t("Nota fijada", "Note pinned")
        } else {
            vermar_core::t("Nota desfijada", "Note unpinned")
        });
    }

    fn filter_actions(&self, query: &str) {
        *self.actions_filter.borrow_mut() = query.to_string();
        let query = query.trim();
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(query);
        let mut last_group: Option<u8> = None;
        let (rows, acts): (Vec<NoteAction>, Vec<Act>) = self
            .action_list()
            .into_iter()
            .filter(|(label, _, _, _, _, _)| query.is_empty() || fuzzy.score(label).is_some())
            .map(|(label, icon, keys, group, destructive, act)| {
                let separator_before = last_group.is_some_and(|g| g != group);
                last_group = Some(group);
                let keys: Vec<SharedString> = keys.into_iter().map(Into::into).collect();
                (
                    NoteAction {
                        label: label.into(),
                        icon: icon.into(),
                        keys: ModelRc::new(VecModel::from(keys)),
                        separator_before,
                        destructive,
                    },
                    act,
                )
            })
            .unzip();
        *self.shown_actions.borrow_mut() = acts;
        self.window.set_actions(ModelRc::new(VecModel::from(rows)));
    }

    fn run_action(&self, j: usize) {
        let Some(act) = self.shown_actions.borrow().get(j).copied() else {
            return;
        };
        if act == Act::Delete && !self.confirm_delete.get() {
            self.confirm_delete.set(true);
            let filter = self.actions_filter.borrow().clone();
            self.filter_actions(&filter);
            if let Some(k) = self
                .shown_actions
                .borrow()
                .iter()
                .position(|a| *a == Act::Delete)
            {
                self.window.set_action_selected(k as i32);
            }
            return;
        }
        self.window.set_actions_open(false);
        let active = self.window.get_active().max(0) as usize;
        let refocus = |ed: &Editor| ed.window.invoke_focus_block(active as i32, -1, -1);
        match act {
            Act::CopyMarkdown => {
                self.copy(false);
                refocus(self);
            }
            Act::CopyText => {
                self.copy(true);
                refocus(self);
            }
            Act::New => self.new_note(),
            Act::Browse => self.window.invoke_open_browse_panel(),
            Act::Duplicate => {
                self.flush();
                let id = self.id.borrow().clone();
                let result = self.store.borrow_mut().duplicate(&id);
                match result {
                    Ok(new) => {
                        self.load(&new);
                        self.toast(vermar_core::t("Nota duplicada", "Note duplicated"));
                    }
                    Err(e) => self.toast(&e),
                }
            }
            Act::Pin => {
                let id = self.id.borrow().clone();
                self.flush();
                let pinned = !self.store.borrow().is_pinned(&id);
                self.store.borrow_mut().set_pinned(&id, pinned);
                self.toast(if pinned {
                    vermar_core::t("Nota fijada", "Note pinned")
                } else {
                    vermar_core::t("Nota desfijada", "Note unpinned")
                });
                refocus(self);
            }
            Act::OpenLink => {
                if let Some(url) = self
                    .blocks
                    .borrow()
                    .get(active)
                    .and_then(|b| link_at(&b.text, 0))
                {
                    let _ = actions::open(&url);
                }
                refocus(self);
            }
            Act::Toolbar => {
                self.toggle_toolbar();
                refocus(self);
            }
            Act::OnTop => {
                let on = !self.prefs.borrow().on_top;
                self.prefs.borrow_mut().on_top = on;
                self.window.set_on_top(on);
                self.save_prefs();
                refocus(self);
            }
            Act::AutoHeight => {
                self.prefs.borrow_mut().auto_height = true;
                self.last_height.set(0.0);
                self.wants_height(self.window.get_desired_height());
                self.save_prefs();
                refocus(self);
            }
            Act::Folder => {
                let dir = self.store.borrow().dir().to_string_lossy().into_owned();
                let _ = actions::open(&dir);
            }
            Act::Delete => {
                self.confirm_delete.set(false);
                let id = self.id.borrow().clone();
                self.delete_note(&id);
                self.toast(vermar_core::t(
                    "Nota borrada (está en la papelera)",
                    "Note deleted (moved to trash)",
                ));
            }
        }
    }
}

/// Límites `(inicio, fin)` en bytes de la palabra donde está `cursor` (si toca una).
fn word_bounds(text: &str, cursor: usize) -> Option<(usize, usize)> {
    if text.is_empty() {
        return None;
    }
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let c = blocks::floor_char(text, cursor);
    let on_right = text[c..].chars().next().is_some_and(is_word);
    let on_left = text[..c].chars().next_back().is_some_and(is_word);
    if !on_right && !on_left {
        return None;
    }
    let mut start = c;
    while let Some(ch) = text[..start].chars().next_back() {
        if !is_word(ch) {
            break;
        }
        start -= ch.len_utf8();
    }
    let mut end = c;
    while let Some(ch) = text[end..].chars().next() {
        if !is_word(ch) {
            break;
        }
        end += ch.len_utf8();
    }
    (start < end).then_some((start, end))
}

/// El texto del portapapeles, si hay.
fn vermar_clipboard_text() -> Option<String> {
    match vermar_clipboard::read_text() {
        Some(t) if !t.trim().is_empty() => Some(t),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Slint tiene que aceptar el código con colores tal cual (si no, se
    /// vería sin colores): símbolos, sangría, líneas vacías, HTML…
    #[test]
    fn el_codigo_con_colores_es_markdown_valido() {
        let samples = [
            (
                "rust",
                "fn main() {\n    let v: Vec<u8> = vec![1, 2]; // *hola* _x_\n\n    println!(\"{}\", v[0]);\n}",
            ),
            (
                "html",
                "<div class=\"a\">\n  <!-- nota -->\n  <p>Hola & chau</p>\n</div>",
            ),
            (
                "json",
                "{\n  \"a\": [1, 2.5, -3],\n  \"b\": {\"c\": null}\n}",
            ),
            ("css", "#id > .clase:hover {\n  color: #fff !important;\n}"),
            (
                "python",
                "# título\ndef f(x):\n    return x ** 2  # potencia\n",
            ),
            ("bash", "echo \"$HOME\" | grep -i '[a-z]+' > salida.txt"),
            ("sql", "SELECT * FROM t WHERE a <> 'b' -- comentario"),
            ("diff", "--- a\n+++ b\n@@ -1 +1 @@\n-viejo\n+nuevo"),
            ("", "1. no es lista\n- tampoco\n> ni cita\n    indentado"),
        ];
        for dark in [true, false] {
            for (lang, code) in samples {
                let md = highlight::to_markdown(code, lang, |t| token_color(t, dark));
                assert!(StyledText::from_markdown(&md).is_ok(), "{lang}: {md:?}");
            }
        }
        let colored = blocks::resolve_colors(
            "a <u><font color=\"rojo\">b</font></u> <font color=\"azul\">c</font>",
            true,
        );
        assert!(StyledText::from_markdown(&colored).is_ok(), "{colored}");
    }

    #[test]
    fn enlaces_en_la_linea() {
        assert_eq!(
            link_at("ver [sitio](https://a.b) y más", 6).as_deref(),
            Some("https://a.b")
        );
        assert_eq!(
            link_at("ir a https://x.y/z ahora", 0).as_deref(),
            Some("https://x.y/z")
        );
        assert_eq!(link_at("nada", 0), None);
    }

    #[test]
    fn palabra_bajo_el_cursor() {
        assert_eq!(word_bounds("hola mundo", 2), Some((0, 4)));
        assert_eq!(word_bounds("hola mundo", 4), Some((0, 4)));
        assert_eq!(word_bounds("hola mundo", 5), Some((5, 10)));
        assert_eq!(word_bounds("hola   mundo", 6), None);
    }

    #[test]
    fn marcas_en_linea_generan_markdown_valido() {
        let mut b = Block::paragraph("hola mundo bonito");
        marks::toggle(&mut b.marks, 0, 4, MarkKind::Underline);
        marks::toggle(&mut b.marks, 5, 10, MarkKind::Bold);
        marks::toggle(&mut b.marks, 5, 10, MarkKind::Italic);
        marks::set(&mut b.marks, 11, 17, MarkKind::Color, Some("rojo"));
        let md = blocks::resolve_colors(&marks::apply(&b.text, &b.marks), true);
        assert!(StyledText::from_markdown(&md).is_ok(), "{md}");
    }
}
