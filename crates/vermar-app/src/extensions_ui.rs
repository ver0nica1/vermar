//! La vista de una extensión hecha para Raycast: el título y la búsqueda de
//! arriba, el selector de arriba a la derecha, los avisos y lo que la
//! extensión le pide a Vermar (copiar, pegar, abrir, el texto seleccionado…).

use std::cell::Cell;
use std::time::Duration;

use slint::{ModelRc, SharedString, VecModel};
use vermar_core::{Outcome, i18n, t};
use vermar_extensions::{Notice, ToastStyle, VIEW_PREFIX, app as cmd};

use crate::{APP, App, CategoryRow, Toast, win};

thread_local! {
    /// Cuántas vistas había encima la última vez (al cambiar, se limpia la búsqueda).
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// Si pusimos nosotros el aviso de carga (evita comparar contra texto visible).
    static LOADING_HINT: Cell<bool> = const { Cell::new(false) };
}

/// Entra a la vista de la extensión abierta (o sale, y la cierra).
pub fn set_view(app: &App, on: bool) {
    if app.ext_view.replace(on) == on {
        return;
    }
    if !on {
        app.extensions.close();
        DEPTH.set(0);
        LOADING_HINT.set(false);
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
            DEPTH.set(1);
            app.ui.invoke_set_query_text(SharedString::new(), 0);
            refresh(app, "");
            app.ui.invoke_scroll_to_top();
        }
        // Sin vista: la ventana se va y el comando sigue solo (sus avisos
        // salen abajo en la pantalla).
        cmd::RUN => crate::handle_outcome(app, Ok(Outcome::Hide)),
        _ => {}
    }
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
    // Al entrar o volver de otra vista, la búsqueda empieza vacía.
    if view.depth > 0 && DEPTH.replace(view.depth) != view.depth {
        app.ui.invoke_set_query_text(SharedString::new(), 0);
        app.extensions.search("");
    }
    if let Some(text) = view.search_text.filter(|t| *t != app.ui.get_query().as_str()) {
        app.ui
            .invoke_set_query_text(text.as_str().into(), text.len() as i32);
    }
    show_filters(app, "");
    if let Some(label) = view.dropdown.get(view.dropdown_index) {
        app.ui.set_emoji_category(view.dropdown_index as i32);
        app.ui.set_emoji_category_label(label.as_str().into());
        app.ui.set_emoji_category_icon("all".into());
    }
    sync_loading(app, view.loading);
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
        Notice::OpenPreferences => notify(
            app,
            Toast::Warning,
            t(
                "Las preferencias de las extensiones todavía no están en Ajustes",
                "Extension preferences aren't in Settings yet",
            )
            .into(),
        ),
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
