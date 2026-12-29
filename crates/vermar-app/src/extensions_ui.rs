//! La vista de una extensión hecha para Raycast: el título y la búsqueda de
//! arriba, el selector de arriba a la derecha, los avisos y lo que la
//! extensión le pide a Vermar (copiar, pegar, abrir, el texto seleccionado…).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use slint::{ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker, SharedString, StyledText, VecModel};
use vermar_core::{Accessory, Icon, Input, Outcome, i18n, t};
use vermar_extensions::page::{self, Block, Fact, Page};
use vermar_extensions::tree::Choice;
use vermar_extensions::view::{Empty, GridCell, GridSection, Screen};
use vermar_extensions::{Extension, Mode, Notice, ToastStyle, VIEW_PREFIX, app as cmd, login, tree};

use crate::{
    APP, App, CategoryRow, ExtCell, ExtGridRow, PageBlock, PageFact, PageTag, RowAccessory, RowInput, Toast,
    ext_form, ext_images, win,
};

/// El ancho del texto de la pantalla de detalle: con datos al lado, sin
/// ellos, y en el panel de una lista (lo que queda en `launcher.slint` sin
/// los márgenes).
const PAGE_WIDTH: f32 = 437.0;
const WIDE_PAGE_WIDTH: f32 = 702.0;
const SPLIT_PAGE_WIDTH: f32 = 420.0;
/// El de los datos, para repartir las etiquetas en renglones.
const SIDE_WIDTH: f32 = 224.0;
const SPLIT_SIDE_WIDTH: f32 = 270.0;
/// El del selector de arriba a la derecha.
pub const DROPDOWN_WIDTH: f32 = 250.0;
/// La cuadrícula: el ancho de la ventana sin los márgenes, y lo que separa
/// las fichas.
const GRID_WIDTH: f32 = 718.0;
const GRID_GAP: f32 = 10.0;

/// Un renglón de la cuadrícula: su primera ficha, cuántas tiene, dónde
/// empieza y su alto.
#[derive(Clone, Copy)]
struct Line {
    first: usize,
    count: usize,
    top: f32,
    height: f32,
}

thread_local! {
    /// Cuántas vistas había encima la última vez (al cambiar, se limpia la búsqueda).
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// Lo escrito en las vistas que quedaron atrás, para cuando se vuelva.
    static TYPED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static LINES: RefCell<Vec<Line>> = const { RefCell::new(Vec::new()) };
    /// La fila del panel de al lado: al cambiar, el panel empieza arriba.
    static SIDE: RefCell<String> = const { RefCell::new(String::new()) };
    /// Ya está pedido avisar cuál es la fila elegida.
    static TELLING: Cell<bool> = const { Cell::new(false) };
    /// Ya está pedido volver a dibujar por las imágenes que llegaron.
    static REDRAWING: Cell<bool> = const { Cell::new(false) };
    /// La extensión espera la respuesta de una pregunta (`confirmAlert`).
    static ASKING: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Entra a la vista de la extensión abierta (o sale, y la cierra).
pub fn set_view(app: &App, on: bool) {
    if app.ext_view.replace(on) == on {
        return;
    }
    if !on {
        app.extensions.close();
        app.ui.set_view_image(slint::Image::default());
        DEPTH.set(0);
        TYPED.with_borrow_mut(Vec::clear);
        ASKING.set(None);
        LINES.with_borrow_mut(Vec::clear);
        SIDE.with_borrow_mut(String::clear);
        ext_form::clear(app);
        app.ui.set_ext_screen(SharedString::new());
        app.ui.set_ext_loading(false);
        app.ui.set_ext_rows(ModelRc::default());
        app.ui.set_page_open(false);
        app.ui.set_page_blocks(ModelRc::default());
        app.ui.set_page_facts(ModelRc::default());
        app.ui.set_category_heads(0);
        app.ui.set_category_width(212.0);
        ext_images::clear();
        app.ui.set_spotify_search(
            app.spotify_view.get().is_some()
                || app.colors_view.get().is_some()
                || app.translate_view.get().is_some(),
        );
        app.ui.set_emoji_categories(ModelRc::default());
        return;
    }
    app.ui.set_spotify_search(true);
    app.ui.set_category_width(DROPDOWN_WIDTH);
    app.ui.set_view_glyph("store".into());
    sync_header(app);
}

/// Lo que pidió un comando de extensión ([`Outcome::App`]).
pub fn run(app: &App, what: &str) {
    match what {
        cmd::OPEN => {
            crate::remember_home(app);
            app.ui.set_option_prefix(SharedString::new());
            if !*app.visible.borrow() {
                crate::show(app, None);
            }
            crate::set_spotify_view(app, None);
            crate::set_colors_view(app, None);
            crate::translate_ui::set_view(app, None);
            app.store_view.set(false);
            app.logos_view.set(false);
            set_view(app, true);
            app.ui.set_view_image(view_icon(app).unwrap_or_default());
            DEPTH.set(1);
            TYPED.with_borrow_mut(Vec::clear);
            app.ui.invoke_set_query_text(SharedString::new(), 0);
            refresh(app, "");
            app.ui.invoke_scroll_to_top();
        }
        // Sin vista: la ventana se va y el comando sigue solo (sus avisos
        // salen abajo en la pantalla).
        cmd::RUN => crate::handle_outcome(app, Ok(Outcome::Hide)),
        // Le faltan opciones obligatorias: su página de Ajustes.
        cmd::SETUP => {
            if let Some((slug, first)) = app.extensions.take_setup() {
                crate::settings::open_extension(&slug, Some(&first));
            }
        }
        _ => {}
    }
}

/// El botón «Conectar» de Ajustes: abre el comando de `ext` que inicia sesión.
pub fn sign_in(app: &App, ext: &Extension) -> Result<(), String> {
    let Some(command) = login::command(ext) else {
        return Ok(());
    };
    if app.extensions.needs_setup(&ext.name, &command.name) {
        run(app, cmd::SETUP);
        return Ok(());
    }
    app.extensions.open(&ext.name, &command.name)?;
    run(app, if command.mode == Mode::View { cmd::OPEN } else { cmd::RUN });
    Ok(())
}

/// El ícono del comando abierto, para la barra de abajo.
fn view_icon(app: &App) -> Option<slint::Image> {
    let icon = app.extensions.view()?.icon?;
    let px = (20.0_f32 * app.ui.window().scale_factor()).round().max(1.0) as u32;
    crate::icons::load_icon_image(icon.as_ref(), px, false, true)
}

/// La lista de la vista, con lo que se escribió.
pub fn refresh(app: &App, text: &str) {
    let text = &sync_text(app, text);
    app.extensions.search(text);
    crate::refresh_list(app, &format!("{VIEW_PREFIX} {text}"), text);
    sync_header(app);
}

/// Lo que va en la búsqueda, si no es `text`: lo que puso la extensión o, al
/// volver a una vista, lo que se había escrito en ella.
fn sync_text(app: &App, text: &str) -> String {
    let Some(view) = app.extensions.view() else {
        return text.to_string();
    };
    let own = app.extensions.take_search_text();
    let from = DEPTH.get();
    let new = if view.depth > 0 && view.depth != from {
        DEPTH.set(view.depth);
        let typed = TYPED.with_borrow_mut(|typed| change_view(typed, from, view.depth, text));
        own.unwrap_or(typed)
    } else {
        own.unwrap_or_else(|| text.to_string())
    };
    if new != app.ui.get_query().as_str() {
        app.ui.invoke_set_query_text(new.as_str().into(), new.len() as i32);
    }
    new
}

/// Se pasó de la vista `from` a la `to` (la primera es la 1): guarda lo escrito
/// en la que queda atrás y devuelve lo que va en la nueva.
fn change_view(typed: &mut Vec<String>, from: usize, to: usize, text: &str) -> String {
    if to > from {
        typed.resize(to - 1, String::new());
        if from > 0 {
            typed[from - 1] = text.to_string();
        }
        return String::new();
    }
    let back = typed.get(to - 1).cloned().unwrap_or_default();
    typed.truncate(to - 1);
    back
}

/// El título, el texto de ayuda de la búsqueda, el selector y "Cargando…".
fn sync_header(app: &App) {
    let Some(view) = app.extensions.view() else {
        return;
    };
    app.ui.set_view_title(view.title.as_str().into());
    app.ui.set_view_placeholder(view.placeholder.as_str().into());
    let text = app.ui.get_query();
    sync_screen(app, app.extensions.screen(&text));
    if !app.ui.get_category_open() {
        show_filters(app, "");
    }
    if let Some(choice) = view.dropdown.get(view.dropdown_index) {
        let icon = small_icon(&choice.icon, choice.round, app.ui.window().scale_factor());
        app.ui.set_emoji_category(view.dropdown_index as i32);
        app.ui.set_emoji_category_label(with_emoji(&choice.icon, &choice.title).into());
        app.ui.set_emoji_category_icon(if icon.is_some() { "image" } else { "" }.into());
        app.ui.set_emoji_category_image(icon.unwrap_or_default());
    }
    app.ui.set_ext_loading(view.loading);
    tell_selected();
}

fn with_emoji(icon: &Icon, text: &str) -> String {
    match ext_images::emoji(icon) {
        "" => text.to_string(),
        emoji => format!("{emoji}  {text}"),
    }
}

/// Lo que se ve: la lista, la cuadrícula, el detalle, el formulario…
fn sync_screen(app: &App, screen: Screen) {
    let ui = &app.ui;
    let name = match &screen {
        Screen::List => "list",
        Screen::Split => "split",
        Screen::Grid(_) => "grid",
        Screen::Detail => "page",
        Screen::Form => "form",
        Screen::Empty(_) => "empty",
    };
    let other = ui.get_ext_screen() != name;
    if !matches!(screen, Screen::Form) {
        ext_form::clear(app);
    }
    if !matches!(screen, Screen::Grid(_)) {
        LINES.with_borrow_mut(Vec::clear);
        ui.set_ext_rows(ModelRc::default());
    }
    if !matches!(screen, Screen::Detail | Screen::Split) {
        ui.set_page_blocks(ModelRc::default());
        ui.set_page_facts(ModelRc::default());
    }
    if !matches!(screen, Screen::Split) {
        SIDE.with_borrow_mut(String::clear);
    }
    ui.set_page_open(matches!(screen, Screen::Detail));
    ui.set_ext_screen(name.into());
    match screen {
        Screen::Detail => {
            if let Some(page) = app.extensions.page() {
                let width = if page.facts.is_empty() { WIDE_PAGE_WIDTH } else { PAGE_WIDTH };
                show_page(app, page, width, SIDE_WIDTH);
            }
        }
        Screen::Grid(sections) => show_grid(app, sections),
        Screen::Form => {
            if let Some(form) = app.extensions.form() {
                ext_form::sync(app, form);
            }
        }
        Screen::Empty(empty) => show_empty(app, empty),
        Screen::List | Screen::Split => {}
    }
    if other {
        ui.invoke_scroll_to_top();
    }
}

fn show_empty(app: &App, empty: Empty) {
    let icon = ext_images::icon(&empty.icon, empty.round, 48.0, app.ui.window().scale_factor());
    app.ui.set_empty_has_image(icon.is_some());
    app.ui.set_empty_image(icon.unwrap_or_default());
    app.ui.set_empty_emoji(ext_images::emoji(&empty.icon).into());
    app.ui.set_empty_head(empty.title.into());
    app.ui.set_empty_note(empty.description.into());
}

/// Los renglones de la cuadrícula. Las imágenes se leen al dibujar cada uno:
/// solo se ven unos pocos a la vez.
struct GridRows {
    sections: Vec<GridSection>,
    /// Por renglón: su sección y su primera ficha dentro de ella.
    rows: Vec<(usize, usize)>,
    lines: Vec<Line>,
    scale: f32,
    notify: ModelNotify,
}

impl Model for GridRows {
    type Data = ExtGridRow;

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn row_data(&self, row: usize) -> Option<ExtGridRow> {
        let (section, start) = *self.rows.get(row)?;
        let line = self.lines.get(row)?;
        let section = &self.sections[section];
        let (width, height) = tile_size(section);
        let cells: Vec<ExtCell> = section.cells[start..start + line.count]
            .iter()
            .enumerate()
            .map(|(i, cell)| grid_cell(cell, section, line.first + i, width, height, self.scale))
            .collect();
        Some(ExtGridRow {
            header: if start == 0 { section.title.as_str().into() } else { SharedString::new() },
            note: if start == 0 { section.note.as_str().into() } else { SharedString::new() },
            cells: ModelRc::new(VecModel::from(cells)),
            cell_width: width,
            tile_height: height,
            label_height: label_height(section, start, line.count),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

fn tile_size(section: &GridSection) -> (f32, f32) {
    let columns = section.columns as f32;
    let width = ((GRID_WIDTH - GRID_GAP * (columns - 1.0)) / columns).floor();
    (width, (width / section.ratio).round())
}

/// Lo que ocupan los textos de abajo en un renglón.
fn label_height(section: &GridSection, start: usize, count: usize) -> f32 {
    let cells = &section.cells[start..start + count];
    let title = cells.iter().any(|c| !c.title.is_empty() || c.accessory.is_some());
    let subtitle = cells.iter().any(|c| !c.subtitle.is_empty());
    match (title, subtitle) {
        (true, true) => 41.0,
        (false, false) => 0.0,
        _ => 25.0,
    }
}

fn grid_cell(cell: &GridCell, section: &GridSection, index: usize, width: f32, height: f32, scale: f32) -> ExtCell {
    let inset = section.inset * width.min(height);
    let (w, h) = (width - 2.0 * inset, height - 2.0 * inset);
    let (pw, ph) = ((w * scale).round() as u32, (h * scale).round() as u32);
    let image = match &cell.content {
        Icon::Image(path) if section.fill => ext_images::cover(path, pw, ph, 9.0 * scale).map(|image| (image, w, h)),
        Icon::Image(path) => ext_images::contain(path, pw, ph).map(|(image, w, h)| (image, w / scale, h / scale)),
        _ => None,
    };
    let (image, image_width, image_height) = image.map_or((None, 0.0, 0.0), |(i, w, h)| (Some(i), w, h));
    let badge = cell.accessory.as_ref().and_then(|a| small_icon(&a.icon, a.round, scale));
    ExtCell {
        index: index as i32,
        has_image: image.is_some(),
        image: image.unwrap_or_default(),
        image_width,
        image_height,
        emoji: ext_images::emoji(&cell.content).into(),
        color: rgb(cell.color.unwrap_or_default()),
        has_color: cell.color.is_some(),
        title: cell.title.as_str().into(),
        subtitle: cell.subtitle.as_str().into(),
        has_badge: badge.is_some(),
        badge: badge.unwrap_or_default(),
        badge_tip: cell.accessory.as_ref().map(|a| a.tooltip.as_str()).unwrap_or_default().into(),
    }
}

fn show_grid(app: &App, sections: Vec<GridSection>) {
    let (mut rows, mut lines) = (Vec::new(), Vec::new());
    let (mut first, mut top) = (0, 0.0);
    for (at, section) in sections.iter().enumerate() {
        let (_, tile) = tile_size(section);
        for start in (0..section.cells.len()).step_by(section.columns) {
            let count = section.columns.min(section.cells.len() - start);
            let head = if start == 0 && !section.title.is_empty() { 32.0 } else { 0.0 };
            let height = head + tile + label_height(section, start, count) + GRID_GAP;
            rows.push((at, start));
            lines.push(Line { first, count, top, height });
            first += count;
            top += height;
        }
    }
    LINES.set(lines.clone());
    let scale = app.ui.window().scale_factor();
    app.ui.set_ext_rows(ModelRc::new(GridRows { sections, rows, lines, scale, notify: ModelNotify::default() }));
}

/// A qué ficha se llega desde `selected` con las flechas.
fn grid_target(lines: &[Line], selected: usize, dx: i32, dy: i32) -> Option<usize> {
    let last = lines.last().map(|l| l.first + l.count - 1)?;
    if dy == 0 {
        return Some(selected.saturating_add_signed(dx as isize).min(last));
    }
    let row = lines.iter().position(|l| selected < l.first + l.count)?;
    // En el mismo lugar del renglón, aunque tenga otra cantidad de fichas.
    let from = lines[row];
    let to = lines[row.saturating_add_signed(dy as isize).min(lines.len() - 1)];
    let column = selected - from.first;
    Some(to.first + column.min(to.count - 1))
}

/// Terminó de bajar una imagen: puede ser de lo que se ve. Suelen llegar
/// muchas juntas, así que se dibuja una vez por todas.
pub fn image_ready(app: &App) {
    if !app.ext_view.get() || app.ui.get_ext_screen() == "form" || REDRAWING.replace(true) {
        return;
    }
    slint::Timer::single_shot(Duration::from_millis(120), || {
        REDRAWING.set(false);
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        if app.ext_view.get() {
            let text = app.ui.get_query();
            sync_screen(&app, app.extensions.screen(&text));
            tell_selected();
        }
    });
}

/// Avisa enseguida cuál es la fila elegida (una vez, aunque cambien varias
/// cosas juntas).
fn tell_selected() {
    if TELLING.replace(true) {
        return;
    }
    slint::Timer::single_shot(Duration::ZERO, || {
        TELLING.set(false);
        if let Some(app) = APP.with(|a| a.borrow().clone())
            && app.ext_view.get()
        {
            selected(&app);
        }
    });
}

/// Quedó elegida otra fila: la extensión se entera y el panel de al lado
/// muestra la suya.
fn selected(app: &App) {
    // La que quiere la extensión, si pidió una.
    if let Some(wanted) = app.extensions.take_selected() {
        let at = app.engine.borrow().results().iter().position(|r| r.key == wanted);
        if let Some(at) = at {
            app.ui.set_selected(at as i32);
            show_line(app, at);
            app.ui.invoke_show_selected();
        }
    }
    let index = app.ui.get_selected().max(0) as usize;
    let (key, count) = {
        let engine = app.engine.borrow();
        let results = engine.results();
        (results.get(index).map(|r| r.key.clone()), results.len())
    };
    let Some(key) = key else {
        if app.ui.get_ext_screen() == "split" {
            app.ui.set_page_blocks(ModelRc::default());
            app.ui.set_page_facts(ModelRc::default());
        }
        return;
    };
    if matches!(app.ui.get_ext_screen().as_str(), "list" | "split" | "grid") {
        app.extensions.row_selected(&key, index, count);
    }
    if app.ui.get_ext_screen() == "split" {
        show_page(app, app.extensions.side(&key).unwrap_or_default(), SPLIT_PAGE_WIDTH, SPLIT_SIDE_WIDTH);
        if SIDE.replace(key.clone()) != key {
            app.ui.invoke_reset_side();
        }
    }
}

/// Deja a la vista el renglón de la ficha `index`.
fn show_line(app: &App, index: usize) {
    let line = LINES.with_borrow(|lines| lines.iter().find(|l| index < l.first + l.count).copied());
    if let Some(line) = line {
        app.ui.invoke_show_ext_row(line.top, line.height);
    }
}

/// Un texto con sus marcas (negrita, enlaces, código…).
fn styled(text: &str) -> StyledText {
    StyledText::from_markdown(&vermar_notes::blocks::display_markdown(text))
        .unwrap_or_else(|_| StyledText::from_plain_text(&page::plain(text)))
}

/// Un texto de código, con sus colores.
fn code(lang: &str, text: &str) -> StyledText {
    let dark = !tree::is_light();
    let colored = vermar_notes::highlight::to_markdown(text, lang, |token| crate::notes::token_color(token, dark));
    StyledText::from_markdown(&colored).unwrap_or_else(|_| StyledText::from_plain_text(text))
}

/// La pantalla de detalle (`Detail`), o el panel al lado de una lista: su
/// texto, sus imágenes y sus datos.
fn show_page(app: &App, page: Page, width: f32, side: f32) {
    let scale = app.ui.window().scale_factor();
    let block = |kind: &str, text: StyledText| PageBlock { kind: kind.into(), text, ..Default::default() };
    let heading = |text: &str| styled(&format!("**{}**", text.replace("**", "")));
    let blocks: Vec<PageBlock> = page
        .blocks
        .into_iter()
        .filter_map(|b| {
            Some(match b {
                Block::Heading(1, t) => block("h1", heading(&t)),
                Block::Heading(2, t) => block("h2", heading(&t)),
                Block::Heading(_, t) => block("h3", heading(&t)),
                Block::Text(t) => block("text", styled(&t)),
                Block::Item { mark, indent, text } => PageBlock {
                    mark: mark.into(),
                    indent: 4.0 + indent as f32 * 18.0,
                    ..block("item", styled(&text))
                },
                Block::Quote(t) => block("quote", styled(&t)),
                Block::Code { lang, text } => block("code", code(&lang, &text)),
                Block::Rule => block("rule", StyledText::default()),
                Block::Image { file, width: w, height: h } => picture(file.as_deref(), w, h, width, scale)?,
            })
        })
        .collect();
    let facts: Vec<PageFact> = page.facts.into_iter().map(|fact| fact_row(fact, side, scale)).collect();
    app.ui.set_page_blocks(ModelRc::new(VecModel::from(blocks)));
    app.ui.set_page_facts(ModelRc::new(VecModel::from(facts)));
}

/// Una imagen del texto: del tamaño que pide la extensión o del suyo, sin
/// pasarse del ancho. Mientras se baja, si se sabe cuánto ocupa, va su lugar.
fn picture(file: Option<&str>, width: Option<f32>, height: Option<f32>, max: f32, scale: f32) -> Option<PageBlock> {
    let natural = match file {
        Some(path) => {
            let size = ext_images::whole(path)?.size();
            Some((size.width.max(1) as f32, size.height.max(1) as f32))
        }
        None => None,
    };
    let ratio = natural.map(|(w, h)| h / w);
    let (mut w, mut h) = match (width, height, ratio) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(r)) => (w, w * r),
        (None, Some(h), Some(r)) => (h / r, h),
        (None, None, Some(_)) => natural?,
        _ => return None,
    };
    if w > max {
        (w, h) = (max, h * max / w);
    }
    let shown = file.and_then(|path| {
        ext_images::cover(path, (w * scale).round() as u32, (h * scale).round() as u32, 10.0 * scale)
    });
    Some(PageBlock {
        kind: "image".into(),
        width: w,
        height: h,
        has_image: shown.is_some(),
        image: shown.unwrap_or_default(),
        ..Default::default()
    })
}

fn rgb(color: u32) -> slint::Color {
    slint::Color::from_rgb_u8((color >> 16) as u8, (color >> 8) as u8, color as u8)
}

/// Un ícono de imagen, del tamaño de los datos.
pub fn small_icon(icon: &Icon, round: bool, scale: f32) -> Option<slint::Image> {
    ext_images::icon(icon, round, 16.0, scale)
}

/// Lo que va a la derecha de una fila.
pub fn row_accessories(list: &[Accessory], scale: f32) -> ModelRc<RowAccessory> {
    if list.is_empty() {
        return ModelRc::default();
    }
    let rows: Vec<RowAccessory> = list
        .iter()
        .map(|a| {
            let icon = small_icon(&a.icon, a.round, scale);
            RowAccessory {
                text: a.text.as_str().into(),
                color: rgb(a.color.unwrap_or_default()),
                has_color: a.color.is_some(),
                tag: a.tag,
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                emoji: ext_images::emoji(&a.icon).into(),
                tooltip: a.tooltip.as_str().into(),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// Los datos que pide una fila antes de ejecutarse.
pub fn row_inputs(list: &[Input]) -> ModelRc<RowInput> {
    if list.is_empty() {
        return ModelRc::default();
    }
    let rows: Vec<RowInput> = list
        .iter()
        .take(3)
        .map(|input| {
            let options: Vec<SharedString> = input.options.iter().map(|o| o.as_str().into()).collect();
            RowInput {
                hint: input.hint.as_str().into(),
                required: input.required,
                secret: input.secret,
                options: ModelRc::new(VecModel::from(options)),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn fact_row(fact: Fact, side: f32, scale: f32) -> PageFact {
    match fact {
        Fact::Separator => PageFact { kind: "line".into(), ..Default::default() },
        Fact::Value { title, text, color, icon, round, url } => {
            let image = small_icon(&icon, round, scale);
            PageFact {
                kind: "value".into(),
                title: title.into(),
                text: with_emoji(&icon, &text).into(),
                color: rgb(color.unwrap_or_default()),
                has_color: color.is_some(),
                url: url.into(),
                has_icon: image.is_some(),
                icon: image.unwrap_or_default(),
                ..Default::default()
            }
        }
        Fact::Tags { title, tags } => {
            // Se reparten en renglones según lo que ocupa cada una, más o menos.
            let mut lines: Vec<Vec<PageTag>> = Vec::new();
            let mut used = side;
            for tag in tags {
                let image = small_icon(&tag.icon, tag.round, scale);
                let text = with_emoji(&tag.icon, &tag.text);
                let extra = if image.is_some() { 40.0 } else { 21.0 };
                let width = (text.chars().count() as f32 * 6.8 + extra).min(215.0);
                if used + width > side {
                    lines.push(Vec::new());
                    used = 0.0;
                }
                used += width;
                if let Some(line) = lines.last_mut() {
                    line.push(PageTag {
                        text: text.into(),
                        color: rgb(tag.color.unwrap_or_default()),
                        has_color: tag.color.is_some(),
                        has_icon: image.is_some(),
                        icon: image.unwrap_or_default(),
                    });
                }
            }
            let lines: Vec<_> = lines.into_iter().map(|l| ModelRc::new(VecModel::from(l))).collect();
            PageFact {
                kind: "tags".into(),
                title: title.into(),
                tags: ModelRc::new(VecModel::from(lines)),
                ..Default::default()
            }
        }
    }
}

/// Las opciones del selector de arriba, filtradas por lo escrito en su buscador.
pub fn show_filters(app: &App, filter: &str) {
    if let Some(view) = app.extensions.view() {
        show_choice_rows(app, &view.dropdown, filter, &[]);
    }
}

/// Las opciones en la lista desplegable, con sus secciones; `chosen` son las
/// que llevan la marca de elegidas.
pub fn show_choice_rows(app: &App, choices: &[Choice], filter: &str, chosen: &[Value]) {
    let scale = app.ui.window().scale_factor();
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let mut last = "";
    let mut heads = 0;
    let rows: Vec<CategoryRow> = choices
        .iter()
        .enumerate()
        .filter(|(_, c)| filter.is_empty() || fuzzy.score(&c.title).is_some())
        .map(|(i, c)| {
            let starts = c.section != last;
            last = &c.section;
            let section = if starts { c.section.as_str() } else { "" };
            heads += i32::from(!section.is_empty());
            let icon = small_icon(&c.icon, c.round, scale);
            CategoryRow {
                label: c.title.as_str().into(),
                index: i as i32,
                has_image: icon.is_some(),
                image: icon.unwrap_or_default(),
                emoji: ext_images::emoji(&c.icon).into(),
                section: section.into(),
                checked: chosen.contains(&c.value),
                ..Default::default()
            }
        })
        .collect();
    app.ui.set_category_heads(heads);
    app.ui.set_emoji_categories(ModelRc::new(VecModel::from(rows)));
}

/// Se eligió la opción `index` del selector.
pub fn picked(app: &App, index: usize) {
    app.extensions.pick(index);
    app.ui.invoke_scroll_to_top();
}

/// Esc: vuelve a la vista anterior de la extensión. `false` si ya estaba en
/// la primera (entonces se sale al inicio).
pub fn back(app: &App) -> bool {
    app.ext_view.get() && app.extensions.pop()
}

/// La extensión mandó algo: se atiende (lo llama el puente desde otro hilo,
/// a través del bucle de la interfaz).
pub fn pump() {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    for notice in app.extensions.take_notices() {
        handle(&app, notice);
    }
    if !app.ext_view.get() || !*app.visible.borrow() {
        return;
    }
    // Con el panel de acciones o el menú abiertos no se toca la lista: se
    // vuelve a mirar en un rato.
    if app.ui.get_actions_open() || app.ui.get_menu_open() {
        slint::Timer::single_shot(Duration::from_millis(300), pump);
        return;
    }
    if app.extensions.take_changed() {
        crate::refresh_keeping_selection(&app);
    }
}

/// Un aviso en la ventana si se ve; si no, el flotante de abajo.
fn notify(app: &App, kind: Toast, text: String) {
    if *app.visible.borrow() {
        crate::toast(app, kind, text);
    } else {
        crate::hud::show(text, Duration::from_secs(2));
    }
}

/// Pone en el portapapeles lo que se va a pegar.
fn put(notice: &Notice) -> Result<(), String> {
    match notice {
        Notice::Paste(text) => vermar_clipboard::set_text(text),
        Notice::CopyFile { path, .. } => vermar_clipboard::set_file(path),
        _ => Ok(()),
    }
}

/// Abre `target` con un programa: su archivo, o su nombre como sale en Inicio.
/// Sin programa, sale el «Abrir con» de Windows; si no se encuentra, el de siempre.
fn open_with(app: &App, target: &str, program: &str) -> Result<(), String> {
    if program.is_empty() {
        let shown = std::process::Command::new("rundll32.exe").arg("shell32.dll,OpenAs_RunDLL").arg(target).spawn();
        return shown.map(|_| ()).map_err(|e| e.to_string());
    }
    let is_exe = |path: &str| path.to_lowercase().ends_with(".exe") && std::path::Path::new(path).is_file();
    let path = if is_exe(program) {
        Some(program.to_string())
    } else {
        let apps = app.apps.apps();
        apps.iter().find(|a| a.name.eq_ignore_ascii_case(program) && is_exe(&a.id)).map(|a| a.id.clone())
    };
    match path.map(|path| std::process::Command::new(path).arg(target).spawn()) {
        Some(Ok(_)) => Ok(()),
        _ => crate::actions::open(target),
    }
}

fn handle(app: &App, notice: Notice) {
    let visible = *app.visible.borrow();
    match notice {
        Notice::Toast { style, text, action } => {
            let kind = match style {
                ToastStyle::Success => Toast::Success,
                ToastStyle::Failure => Toast::Failure,
                ToastStyle::Working => Toast::Working,
            };
            notify(app, kind, text);
            if visible {
                app.ui.set_toast_action(action.into());
            }
        }
        Notice::Reveal(path) => win::reveal(&path),
        Notice::Trash(paths) => {
            if !win::trash(&paths) {
                notify(app, Toast::Failure, t("No se pudo mover a la papelera", "Couldn't move to the Recycle Bin").into());
            }
        }
        Notice::FocusField(node) => ext_form::focus_node(app, node),
        Notice::HideToast => crate::clear_toast(app),
        Notice::Hud(text) => {
            if visible {
                crate::handle_outcome(app, Ok(Outcome::Hide));
            }
            crate::hud::show(text, Duration::from_secs(2));
        }
        Notice::Copy(text) => {
            if let Err(e) = vermar_clipboard::set_text(&text) {
                let msg = if i18n::is_en() {
                    format!("Couldn't copy: {e}")
                } else {
                    format!("No se pudo copiar: {e}")
                };
                notify(app, Toast::Failure, msg);
            }
        }
        Notice::CopyFile { path, paste: false } => {
            if let Err(e) = vermar_clipboard::set_file(&path) {
                notify(app, Toast::Failure, e);
            }
        }
        Notice::OpenWith { target, app: program } => {
            if let Err(e) = open_with(app, &target, &program) {
                notify(app, Toast::Failure, e);
            }
        }
        Notice::Paste(_) | Notice::CopyFile { .. } => match put(&notice) {
            Ok(()) if visible => crate::handle_outcome(app, Ok(Outcome::Paste)),
            Ok(()) => win::send_ctrl_v(),
            Err(e) => {
                let msg = if i18n::is_en() {
                    format!("Couldn't paste: {e}")
                } else {
                    format!("No se pudo pegar: {e}")
                };
                notify(app, Toast::Failure, msg);
            }
        },
        Notice::Open(target) => {
            if let Err(e) = crate::actions::open(&target) {
                notify(app, Toast::Failure, e);
            }
        }
        Notice::Close => {
            if visible {
                crate::handle_outcome(app, Ok(Outcome::Hide));
            }
        }
        Notice::ClearSearch => {
            if app.ext_view.get() {
                app.ui.invoke_set_query_text(SharedString::new(), 0);
                refresh(app, "");
            }
        }
        Notice::Done => {
            if !app.ext_view.get() {
                app.extensions.close();
            }
        }
        Notice::Error(message) => {
            let msg = if i18n::is_en() {
                format!("Extension failed: {message}")
            } else {
                format!("La extensión falló: {message}")
            };
            notify(app, Toast::Failure, msg);
        }
        Notice::OpenPreferences => {
            if let Some(slug) = app.extensions.current_extension() {
                crate::settings::open_extension(&slug, None);
            }
        }
        // El navegador tapó la ventana: se vuelve a mostrar con su vista.
        Notice::SignedIn => {
            if !visible && app.ext_view.get() {
                crate::show(app, None);
            }
        }
        Notice::LoginChanged(slug) => crate::settings::login_changed(&slug),
        Notice::Request { id, what, data } => answer(app, id, &what, &data),
    }
}

/// Contesta lo que la extensión preguntó.
fn answer(app: &App, id: u64, what: &str, data: &Value) {
    let control = app.extensions.clone();
    match what {
        // Lo seleccionado en el programa de antes (si la ventana se ve, no se
        // puede leer sin quitarle el foco).
        "selectedText" if !*app.visible.borrow() => {
            std::thread::spawn(move || {
                let text = vermar_clipboard::copy_selection(win::send_ctrl_c);
                control.reply(id, text.map(Into::into).ok_or_else(|| "Unable to get selected text".into()));
            });
        }
        "clipboardText" => control.reply(
            id,
            Ok(vermar_clipboard::read_text().map(Into::into).unwrap_or_default()),
        ),
        "confirm" => ask(app, id, data),
        "launchCommand" => {
            let text = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or_default();
            let (ext, name) = (text("extensionName"), text("name"));
            let launch = data.get("launch").cloned().unwrap_or_else(|| json!({}));
            let behind = data.get("background").and_then(Value::as_bool).unwrap_or(false);
            if !control.has_command(ext, name) {
                control.reply(id, Err(format!("Could not find command {name} in extension {ext}")));
                return;
            }
            // Se contesta antes: si el otro comando se ve, este se cierra.
            control.reply(id, Ok(Value::Null));
            if behind {
                if let Err(e) = control.launch_behind(ext, name, &launch) {
                    notify(app, Toast::Failure, e);
                }
            } else if control.needs_setup(ext, name) {
                run(app, cmd::SETUP);
            } else {
                match control.launch(ext, name, &launch) {
                    Ok(Mode::View) => run(app, cmd::OPEN),
                    Ok(_) => run(app, cmd::RUN),
                    Err(e) => notify(app, Toast::Failure, e),
                }
            }
        }
        "applications" => {
            let apps: Vec<Value> = app
                .apps
                .apps()
                .iter()
                .map(|a| json!({ "name": a.name, "path": a.id, "windowsAppId": a.id }))
                .collect();
            control.reply(id, Ok(apps.into()));
        }
        "frontmostApp" => {
            // Con la ventana abierta, el programa de antes.
            let window = if *app.visible.borrow() { *app.previous.borrow() } else { win::foreground_window() };
            let path = window.and_then(win::program_of);
            control.reply(
                id,
                path.map(|path| {
                    let file = path.rsplit('\\').next().unwrap_or(&path);
                    let name = file.strip_suffix(".exe").unwrap_or(file);
                    json!({ "name": name, "path": path, "windowsAppId": path })
                })
                .ok_or_else(|| "Unable to get the frontmost application".into()),
            );
        }
        _ => control.reply(
            id,
            Err(if i18n::is_en() {
                format!("{what} isn't available in Vermar")
            } else {
                format!("{what} no está disponible en Vermar")
            }),
        ),
    }
}

/// `confirmAlert`: la pregunta de la extensión, en el diálogo de Vermar.
fn ask(app: &App, id: u64, data: &Value) {
    // Una pregunta nueva deja sin efecto la anterior.
    if let Some(old) = ASKING.replace(Some(id)) {
        app.extensions.reply(old, Ok(false.into()));
    }
    if !*app.visible.borrow() {
        crate::show(app, None);
    }
    let text = |key: &str| data.get(key).and_then(tree::text_of).unwrap_or_default();
    let scale = app.ui.window().scale_factor();
    let own = data.get("icon").filter(|v| !v.is_null()).map(|v| app.extensions.icon(v)).unwrap_or_default();
    let icon = ext_images::icon(&own.0, own.1, 30.0, scale).or_else(|| {
        let icon = app.extensions.view()?.icon?;
        ext_images::icon(&Icon::Image(icon.into()), false, 30.0, scale)
    });
    let primary = text("primary");
    app.ui.set_confirm_title(text("title").into());
    app.ui.set_confirm_message(text("message").into());
    app.ui.set_confirm_button(if primary.is_empty() { "OK".into() } else { primary.into() });
    app.ui.set_confirm_dismiss(text("dismiss").into());
    app.ui.set_confirm_danger(data.get("destructive").and_then(Value::as_bool).unwrap_or(false));
    app.ui.set_confirm_icon(if icon.is_some() { "image" } else { "store" }.into());
    app.ui.set_confirm_image(icon.unwrap_or_default());
    app.ui.invoke_open_confirm();
}

/// Se contestó el diálogo. `false` si la pregunta no era de una extensión.
pub fn confirmed(app: &App, yes: bool) -> bool {
    let Some(id) = ASKING.take() else {
        return false;
    };
    app.extensions.reply(id, Ok(yes.into()));
    true
}

pub fn connect(app: &Rc<App>) {
    app.ui.on_row_selected(|_| tell_selected());
    let a = app.clone();
    app.ui.on_ext_grid_move(move |dx, dy| {
        let selected = a.ui.get_selected().max(0) as usize;
        let target = LINES.with_borrow(|lines| grid_target(lines, selected, dx, dy));
        if let Some(target) = target {
            a.ui.set_selected(target as i32);
            show_line(&a, target);
        }
    });
    let a = app.clone();
    app.ui.on_toast_act(move || {
        a.ui.set_toast_action(SharedString::new());
        a.extensions.toast_action();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn al_volver_queda_lo_escrito() {
        let mut typed = Vec::new();
        // La lista con «foo», una segunda con «bar» y un detalle.
        assert_eq!(change_view(&mut typed, 1, 2, "foo"), "");
        assert_eq!(change_view(&mut typed, 2, 3, "bar"), "");
        assert_eq!(change_view(&mut typed, 3, 2, ""), "bar");
        assert_eq!(change_view(&mut typed, 2, 1, "bar"), "foo");
        // Volver de una vez a la primera.
        change_view(&mut typed, 1, 2, "uno");
        change_view(&mut typed, 2, 3, "dos");
        assert_eq!(change_view(&mut typed, 3, 1, ""), "uno");
        // Recién abierta, o sin nada guardado.
        assert_eq!(change_view(&mut typed, 0, 1, "x"), "");
        assert_eq!(change_view(&mut typed, 5, 4, "x"), "");
    }

    #[test]
    fn moverse_en_la_cuadricula() {
        let line = |first, count| Line { first, count, top: 0.0, height: 0.0 };
        // Dos renglones de 4 y 2, y otra sección de 3.
        let lines = [line(0, 4), line(4, 2), line(6, 3)];
        assert_eq!(grid_target(&lines, 3, 1, 0), Some(4));
        assert_eq!(grid_target(&lines, 0, -1, 0), Some(0));
        assert_eq!(grid_target(&lines, 8, 1, 0), Some(8));
        assert_eq!(grid_target(&lines, 3, 0, 1), Some(5));
        assert_eq!(grid_target(&lines, 5, 0, 1), Some(7));
        assert_eq!(grid_target(&lines, 7, 0, -3), Some(1));
        assert_eq!(grid_target(&[], 0, 0, 1), None);
    }
}
