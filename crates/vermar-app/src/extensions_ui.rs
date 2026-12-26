//! La vista de una extensión hecha para Raycast: el título y la búsqueda de
//! arriba, el selector de arriba a la derecha, los avisos y lo que la
//! extensión le pide a Vermar (copiar, pegar, abrir, el texto seleccionado…).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use vermar_core::{Icon, Outcome, i18n, t};
use vermar_extensions::page::{Block, Fact};
use vermar_extensions::{Extension, Mode, Notice, ToastStyle, VIEW_PREFIX, app as cmd, login};

use crate::{APP, App, CategoryRow, PageBlock, PageFact, PageTag, Toast, win};

/// El ancho de la columna de texto de la pantalla de detalle, con datos al
/// lado y sin ellos (lo que queda en `launcher.slint` sin los márgenes).
const PAGE_WIDTH: (f32, f32) = (437.0, 702.0);
/// El de la columna de datos, para repartir las etiquetas en renglones.
const SIDE_WIDTH: f32 = 224.0;

thread_local! {
    /// Cuántas vistas había encima la última vez (al cambiar, se limpia la búsqueda).
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// Si pusimos nosotros el aviso de carga (evita comparar contra texto visible).
    static LOADING_HINT: Cell<bool> = const { Cell::new(false) };
    /// Las imágenes de la pantalla de detalle, ya a su tamaño: la extensión
    /// la vuelve a mandar entera con cada cambio.
    static PAGE_IMAGES: RefCell<HashMap<String, Option<Image>>> = RefCell::new(HashMap::new());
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
        LOADING_HINT.set(false);
        sync_page(app);
        PAGE_IMAGES.with_borrow_mut(HashMap::clear);
        app.ui.set_spotify_search(
            app.spotify_view.get().is_some()
                || app.colors_view.get().is_some()
                || app.translate_view.get().is_some(),
        );
        app.ui.set_emoji_categories(ModelRc::default());
        return;
    }
    app.ui.set_spotify_search(true);
    app.ui.set_view_glyph("store".into());
    sync_header(app);
}

/// Lo que pidió un comando de extensión ([`Outcome::App`]).
pub fn run(app: &App, what: &str) {
    match what {
        cmd::OPEN => {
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
    app.extensions.search(text);
    crate::refresh_list(app, &format!("{VIEW_PREFIX} {text}"), text);
    sync_header(app);
}

/// El título, el texto de ayuda de la búsqueda, el selector y "Cargando…".
fn sync_header(app: &App) {
    let Some(view) = app.extensions.view() else {
        return;
    };
    app.ui.set_view_title(view.title.as_str().into());
    app.ui.set_view_placeholder(view.placeholder.as_str().into());
    // Al entrar o volver de otra vista, la búsqueda es la de esa vista.
    let text = app.extensions.take_search_text();
    if view.depth > 0 && DEPTH.replace(view.depth) != view.depth {
        let text = text.unwrap_or_default();
        app.ui
            .invoke_set_query_text(text.as_str().into(), text.len() as i32);
        app.extensions.search(&text);
    } else if let Some(text) = text.filter(|t| *t != app.ui.get_query().as_str()) {
        app.ui
            .invoke_set_query_text(text.as_str().into(), text.len() as i32);
    }
    sync_page(app);
    show_filters(app, "");
    if let Some(label) = view.dropdown.get(view.dropdown_index) {
        app.ui.set_emoji_category(view.dropdown_index as i32);
        app.ui.set_emoji_category_label(label.as_str().into());
        app.ui.set_emoji_category_icon("all".into());
    }
    sync_loading(app, view.loading);
}

/// Terminó de bajar una imagen: la pantalla de detalle puede estar esperándola.
pub fn image_ready(app: &App) {
    if app.ext_view.get() && app.ui.get_page_open() {
        sync_page(app);
    }
}

/// Una imagen de la pantalla de detalle, de `make` si todavía no está.
fn page_image(key: String, make: impl FnOnce() -> Option<Image>) -> Option<Image> {
    if let Some(found) = PAGE_IMAGES.with_borrow(|images| images.get(&key).cloned()) {
        return found;
    }
    let image = make();
    PAGE_IMAGES.with_borrow_mut(|images| images.insert(key, image.clone()));
    image
}

/// La pantalla de detalle (`Detail`): su texto, sus imágenes y sus datos.
fn sync_page(app: &App) {
    let Some(page) = app.extensions.page() else {
        if app.ui.get_page_open() {
            app.ui.set_page_open(false);
            app.ui.set_page_blocks(ModelRc::default());
            app.ui.set_page_facts(ModelRc::default());
        }
        return;
    };
    let scale = app.ui.window().scale_factor();
    let max = if page.facts.is_empty() { PAGE_WIDTH.1 } else { PAGE_WIDTH.0 };
    let text = |kind: &str, text: String| PageBlock {
        kind: kind.into(),
        text: text.into(),
        ..Default::default()
    };
    let blocks: Vec<PageBlock> = page
        .blocks
        .into_iter()
        .filter_map(|block| {
            Some(match block {
                Block::Heading(1, t) => text("h1", t),
                Block::Heading(2, t) => text("h2", t),
                Block::Heading(_, t) => text("h3", t),
                Block::Text(t) => text("text", t),
                Block::Bullet(t) => text("bullet", t),
                Block::Quote(t) => text("quote", t),
                Block::Code(t) => text("code", t),
                Block::Rule => text("rule", String::new()),
                Block::Image { file, width, height } => picture(file.as_deref(), width, height, max, scale)?,
            })
        })
        .collect();
    let facts: Vec<PageFact> = page.facts.into_iter().map(|fact| fact_row(fact, scale)).collect();
    app.ui.set_page_blocks(ModelRc::new(VecModel::from(blocks)));
    app.ui.set_page_facts(ModelRc::new(VecModel::from(facts)));
    if !app.ui.get_page_open() {
        app.ui.set_page_open(true);
        app.ui.invoke_scroll_to_top();
    }
}

/// Una imagen del texto: del tamaño que pide la extensión o del suyo, sin
/// pasarse del ancho. Mientras se baja, si se sabe cuánto ocupa, va su lugar.
fn picture(file: Option<&str>, width: Option<f32>, height: Option<f32>, max: f32, scale: f32) -> Option<PageBlock> {
    let natural = match file {
        Some(path) => {
            let image = page_image(path.to_string(), || Image::load_from_path(Path::new(path)).ok())?;
            let size = image.size();
            Some((image, size.width.max(1) as f32, size.height.max(1) as f32))
        }
        None => None,
    };
    let ratio = natural.as_ref().map(|(_, w, h)| h / w);
    let (mut w, mut h) = match (width, height, ratio) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(r)) => (w, w * r),
        (None, Some(h), Some(r)) => (h / r, h),
        (None, None, Some(_)) => natural.as_ref().map(|(_, w, h)| (*w, *h))?,
        _ => return None,
    };
    if w > max {
        (w, h) = (max, h * max / w);
    }
    let mut block = PageBlock { kind: "image".into(), width: w, height: h, ..Default::default() };
    if let (Some((image, ..)), Some(path)) = (natural, file) {
        let (pw, ph) = ((w * scale).round() as u32, (h * scale).round() as u32);
        let shown = page_image(format!("{path}:{pw}x{ph}"), || {
            Some(crate::imgscale::rounded_cover(&image, pw, ph, 10.0 * scale))
        });
        block.has_image = shown.is_some();
        block.image = shown.unwrap_or_default();
    }
    Some(block)
}

fn rgb(color: u32) -> slint::Color {
    slint::Color::from_rgb_u8((color >> 16) as u8, (color >> 8) as u8, color as u8)
}

/// Un ícono de imagen, del tamaño de los datos.
fn small_icon(icon: &Icon, round: bool, scale: f32) -> Option<Image> {
    let Icon::Image(path) = icon else {
        return None;
    };
    let px = (16.0 * scale).round() as u32;
    page_image(format!("{path}:{px}:{round}"), || {
        crate::icons::load_icon_image(Path::new(path), px, round, !round)
    })
}

fn fact_row(fact: Fact, scale: f32) -> PageFact {
    match fact {
        Fact::Separator => PageFact { kind: "line".into(), ..Default::default() },
        Fact::Value { title, text, color, icon, round, tint, url } => {
            let image = small_icon(&icon, round, scale);
            let mut row = PageFact {
                kind: "value".into(),
                title: title.into(),
                text: text.into(),
                color: rgb(color.unwrap_or_default()),
                has_color: color.is_some(),
                url: url.into(),
                has_icon: image.is_some(),
                icon: image.unwrap_or_default(),
                tint: rgb(tint.unwrap_or_default()),
                has_tint: tint.is_some(),
                ..Default::default()
            };
            match icon {
                Icon::Builtin(name) if !name.starts_with('@') => row.glyph = name.into(),
                Icon::Text(emoji) => row.text = format!("{emoji} {}", row.text).into(),
                Icon::Color(dot) => {
                    row.text = format!("● {}", row.text).into();
                    row.color = rgb(dot);
                    row.has_color = true;
                }
                _ => {}
            }
            row
        }
        Fact::Tags { title, tags } => {
            // Se reparten en renglones según lo que ocupa cada una, más o menos.
            let mut lines: Vec<Vec<PageTag>> = Vec::new();
            let mut used = SIDE_WIDTH;
            for tag in tags {
                let image = small_icon(&tag.icon, tag.round, scale);
                let extra = if image.is_some() { 40.0 } else { 21.0 };
                let width = (tag.text.chars().count() as f32 * 6.8 + extra).min(215.0);
                if used + width > SIDE_WIDTH {
                    lines.push(Vec::new());
                    used = 0.0;
                }
                used += width;
                if let Some(line) = lines.last_mut() {
                    line.push(PageTag {
                        text: tag.text.into(),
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

/// "Cargando…" abajo mientras la extensión trabaja y todavía no hay filas; se
/// quita en cuanto llegan.
fn sync_loading(app: &App, loading: bool) {
    if loading && app.engine.borrow().results().is_empty() {
        LOADING_HINT.set(true);
        app.ui.set_hint(t("Cargando…", "Loading…").into());
    } else if LOADING_HINT.replace(false) {
        app.ui.set_hint(SharedString::new());
    }
}

/// Las opciones del selector de arriba, filtradas por lo escrito en su buscador.
pub fn show_filters(app: &App, filter: &str) {
    let Some(view) = app.extensions.view() else {
        return;
    };
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let rows: Vec<CategoryRow> = view
        .dropdown
        .iter()
        .enumerate()
        .filter(|(_, label)| filter.is_empty() || fuzzy.score(label).is_some())
        .map(|(i, label)| CategoryRow {
            label: label.as_str().into(),
            icon: "all".into(),
            index: i as i32,
        })
        .collect();
    app.ui
        .set_emoji_categories(ModelRc::new(VecModel::from(rows)));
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
        // Se quita antes: `refresh_keeping_selection` conserva el texto de abajo
        // y lo volvería a poner con las filas ya cargadas.
        if LOADING_HINT.replace(false) {
            app.ui.set_hint(SharedString::new());
        }
        crate::refresh_keeping_selection(&app);
        let loading = app.extensions.view().is_some_and(|v| v.loading);
        sync_loading(&app, loading);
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

fn handle(app: &App, notice: Notice) {
    let visible = *app.visible.borrow();
    match notice {
        Notice::Toast { style, text } => {
            let kind = match style {
                ToastStyle::Success => Toast::Success,
                ToastStyle::Failure => Toast::Failure,
                ToastStyle::Working => Toast::Working,
            };
            notify(app, kind, text);
        }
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
        Notice::Paste(text) => match vermar_clipboard::set_text(&text) {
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
        Notice::Request { id, what } => answer(app, id, &what),
    }
}

/// Contesta lo que la extensión preguntó.
fn answer(app: &App, id: u64, what: &str) {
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
        // Las preguntas de "¿Seguro?" todavía se aceptan solas.
        "confirm" => control.reply(id, Ok(true.into())),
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
