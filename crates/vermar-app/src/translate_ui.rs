//! Traducir en la ventana: las vistas (Traducir, Traducción rápida y el
//! formulario), el selector de idiomas de arriba a la derecha, los comandos
//! que traducen lo seleccionado en otro programa, el aviso flotante y
//! "Escuchar".

use std::cell::Cell;
use std::time::Duration;

use slint::{ModelRc, SharedString, VecModel};
use vermar_core::{i18n, t};
use vermar_translate::{AUTO, MAX_CHARS, Pick, View, app as cmd};

use crate::{APP, App, CategoryRow, Toast, config, live, settings, tools, win};

/// Qué muestra el selector de arriba a la derecha.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Picking {
    /// Lo de la vista: los conjuntos de idiomas (Traducir) o el idioma de
    /// origen (Traducción rápida).
    View,
    /// Formulario: el idioma de origen.
    From,
    /// Formulario: el de destino.
    To,
}

thread_local! {
    static PICKING: Cell<Picking> = const { Cell::new(Picking::View) };
}

/// Entra a una vista del traductor (o sale con `None`).
pub fn set_view(app: &App, view: Option<View>) {
    if app.translate_view.replace(view) == view {
        return;
    }
    PICKING.set(Picking::View);
    app.ui.set_spotify_search(
        view.is_some() || app.spotify_view.get().is_some() || app.colors_view.get().is_some(),
    );
    app.ui.set_form_open(view == Some(View::Form));
    app.ui.set_category_width(if view.is_some() { 290.0 } else { 212.0 });
    let Some(view) = view else {
        return;
    };
    app.ui.set_view_placeholder(view.placeholder().into());
    app.ui.set_view_title(view.title().into());
    app.ui.set_view_glyph("translate".into());
    show_filters(app, "");
}

/// Entra a `view` con `text`: en la barra, o en el texto del formulario.
pub fn enter(app: &App, view: View, text: &str) {
    set_view(app, Some(view));
    if view == View::Form {
        let text = clip(text);
        app.ui.set_form_text(text.as_str().into());
        app.ui.invoke_set_query_text(SharedString::new(), 0);
        refresh(app, view, "");
        app.ui.invoke_focus_form();
        return;
    }
    let text = text.replace(['\r', '\n'], " ");
    app.ui
        .invoke_set_query_text(text.as_str().into(), text.len() as i32);
    refresh(app, view, &text);
}

/// Abre `view` con `text` desde cualquier lado (como un comando que escribe
/// en la barra): muestra la ventana si estaba oculta y sale de otras vistas.
pub fn open(app: &App, view: View, text: &str) {
    crate::remember_home(app);
    app.ui.set_option_prefix(SharedString::new());
    if !*app.visible.borrow() {
        crate::show(app, None);
    }
    crate::set_spotify_view(app, None);
    crate::set_colors_view(app, None);
    app.store_view.set(false);
    app.logos_view.set(false);
    set_view(app, None);
    enter(app, view, text);
    app.ui.invoke_scroll_to_top();
}

/// Lo que se ve en la vista: la lista (o la fila escondida del formulario).
pub fn refresh(app: &App, view: View, text: &str) {
    show_current(app, view);
    if view == View::Form {
        let form_text = app.ui.get_form_text().to_string();
        crate::refresh_list(app, &format!("{} {form_text}", view.prefix()), "");
        fill_form(app, &form_text);
        return;
    }
    crate::refresh_list(app, &format!("{} {text}", view.prefix()), text);
}

/// Más de 5.000 letras no se traducen (el límite de Google): se corta.
fn clip(text: &str) -> String {
    text.chars().take(MAX_CHARS).collect()
}

/// Se escribió en el texto del formulario.
pub fn form_edited(app: &App, text: &str) {
    if text.chars().count() > MAX_CHARS {
        app.ui.set_form_text(clip(text).into());
        crate::toast(
            app,
            Toast::Warning,
            t(
                "El texto puede tener hasta 5.000 caracteres",
                "Text can be up to 5,000 characters",
            ),
        );
    }
    refresh(app, View::Form, "");
}

/// El formulario: los idiomas, la traducción y la pronunciación.
fn fill_form(app: &App, text: &str) {
    let form = app.translate.form(text);
    app.ui.set_form_from(form.from_label().into());
    app.ui.set_form_to(form.to_label().into());
    let (result, pron, status) = match &form.result {
        Some(Ok(t)) => (
            t.text.clone(),
            t.pronunciation.clone().unwrap_or_default(),
            String::new(),
        ),
        Some(Err(e)) => (String::new(), String::new(), e.clone()),
        None if text.trim().is_empty() => (
            String::new(),
            String::new(),
            t("Traducción", "Translation").into(),
        ),
        None => (
            String::new(),
            String::new(),
            t("Traduciendo…", "Translating…").into(),
        ),
    };
    app.ui.set_form_result(result.into());
    app.ui.set_form_pron(pron.into());
    app.ui.set_form_status(status.into());
}

/// Las opciones del selector según lo que se esté eligiendo: (texto, ícono).
fn picks(app: &App, view: View) -> Vec<(String, &'static str)> {
    let languages = vermar_translate::languages()
        .iter()
        .map(|(_, name)| ((*name).to_string(), "language"));
    match PICKING.get() {
        Picking::View => app
            .translate
            .picks(view)
            .into_iter()
            .map(|(label, icon, _)| (label, icon))
            .collect(),
        Picking::From => std::iter::once((vermar_translate::language_name(AUTO), "language"))
            .chain(languages)
            .collect(),
        Picking::To => languages.collect(),
    }
}

/// El código de la opción `index` al elegir un idioma del formulario.
fn picked_code(index: usize) -> Option<String> {
    let codes = vermar_translate::languages().iter().map(|(code, _)| *code);
    match PICKING.get() {
        Picking::From => std::iter::once(AUTO).chain(codes).nth(index),
        Picking::To => codes.clone().nth(index),
        Picking::View => None,
    }
    .map(str::to_string)
}

/// Las opciones del selector, filtradas por lo escrito en su buscador.
pub fn show_filters(app: &App, filter: &str) {
    let Some(view) = app.translate_view.get() else {
        return;
    };
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let rows: Vec<CategoryRow> = picks(app, view)
        .into_iter()
        .enumerate()
        .filter(|(_, (label, _))| filter.is_empty() || fuzzy.score(label).is_some())
        .map(|(i, (label, icon))| CategoryRow {
            label: label.into(),
            icon: icon.into(),
            index: i as i32,
            ..Default::default()
        })
        .collect();
    app.ui
        .set_emoji_categories(ModelRc::new(VecModel::from(rows)));
}

/// Arriba a la derecha: lo que está elegido.
fn show_current(app: &App, view: View) {
    let picks = picks(app, view);
    let index = match PICKING.get() {
        Picking::View => app.translate.picked(view),
        which => {
            let form = app.translate.form("");
            let code = if which == Picking::From { form.from } else { form.to };
            let names = vermar_translate::languages().iter().map(|(c, _)| *c);
            let found = match which {
                Picking::From => std::iter::once(AUTO).chain(names).position(|c| c == code),
                _ => names.clone().position(|c| c == code),
            };
            found.unwrap_or(0)
        }
    };
    if let Some((label, icon)) = picks.get(index) {
        app.ui.set_emoji_category(index as i32);
        app.ui.set_emoji_category_label(label.as_str().into());
        app.ui.set_emoji_category_icon((*icon).into());
    }
}

/// Se eligió la opción `index` del selector.
pub fn picked(app: &App, index: usize) {
    let Some(view) = app.translate_view.get() else {
        return;
    };
    let picking = PICKING.get();
    match picking {
        Picking::View => match app.translate.picks(view).into_iter().nth(index) {
            Some((_, _, Pick::Manage)) => {
                settings::open_page(tools::page_of("translate"));
                return;
            }
            Some((_, _, Pick::Set(set))) => {
                app.translate.select_set(set);
                save_selected(app);
            }
            Some((_, _, Pick::QuickFrom(code))) => {
                app.translate.set_quick_from(&code);
                let _ = live::save(|doc| {
                    config::set(doc, Some("translate"), "quick_from", code.as_str())
                });
            }
            None => {}
        },
        Picking::From | Picking::To => {
            if let Some(code) = picked_code(index) {
                let mut set = app.translate.options().current_set();
                if picking == Picking::From {
                    set.from = code;
                } else {
                    set.to = vec![code];
                }
                set.to.truncate(1);
                app.translate.select_set(set);
                save_selected(app);
            }
            PICKING.set(Picking::View);
            show_filters(app, "");
        }
    }
    app.ui.invoke_scroll_to_top();
    crate::refresh_keeping_selection(app);
    if view == View::Form {
        app.ui.invoke_focus_form();
    }
}

/// Se cerró el selector: si se elegía un idioma del formulario sin elegir
/// ninguno, vuelve a lo de siempre.
pub fn picker_closed(app: &App) {
    if PICKING.replace(Picking::View) != Picking::View {
        show_filters(app, "");
        if let Some(view) = app.translate_view.get() {
            show_current(app, view);
        }
    }
}

/// Guarda en config.toml el conjunto de idiomas elegido.
fn save_selected(app: &App) {
    let set = app.translate.options().current_set();
    let _ = live::save(|doc| {
        config::set(doc, Some("translate"), "selected", set.to_config())
    });
}

/// Lo que pidió un comando o una acción del traductor ([`vermar_core::Outcome::App`]).
pub fn run(app: &App, what: &str) {
    match what {
        cmd::TRANSLATE => open_with_selection(app, View::Translate),
        cmd::QUICK | cmd::QUICK_VIEW => open_with_selection(app, View::Quick),
        cmd::FORM => open_with_selection(app, View::Form),
        cmd::FORM_WITH => {
            let text = app.translate.take_form_text().unwrap_or_default();
            open(app, View::Form, &text);
        }
        cmd::INSTANT_COPY => instant(app, Instant::Copy),
        cmd::INSTANT_PASTE => instant(app, Instant::Paste),
        cmd::INSTANT_VIEW => instant(app, Instant::View),
        cmd::SPEAK => speak(app),
        cmd::SET_CHANGED => {
            save_selected(app);
            if let Some(view) = app.translate_view.get() {
                show_current(app, view);
                crate::refresh_keeping_selection(app);
                if view == View::Form {
                    app.ui.invoke_focus_form();
                }
            }
        }
        cmd::MANAGE => settings::open_page(tools::page_of("translate")),
        cmd::PICK_FROM | cmd::PICK_TO => {
            if app.translate_view.get() != Some(View::Form) {
                return;
            }
            PICKING.set(if what == cmd::PICK_FROM {
                Picking::From
            } else {
                Picking::To
            });
            show_filters(app, "");
            show_current(app, View::Form);
            app.ui.invoke_open_picker();
        }
        _ => {}
    }
}

/// Abre la vista. Con el atajo (la ventana oculta) y "Llenar con el texto
/// seleccionado" prendido, se llena con lo que tengas seleccionado en el
/// programa de antes, como en Raycast.
fn open_with_selection(app: &App, view: View) {
    if *app.visible.borrow() || !app.translate.options().autofill {
        return open(app, view, "");
    }
    std::thread::spawn(move || {
        let text = vermar_clipboard::copy_selection(win::send_ctrl_c).unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = APP.with(|a| a.borrow().clone()) {
                open(&app, view, text.trim());
            }
        });
    });
}

#[derive(Clone, Copy)]
enum Instant {
    Copy,
    Paste,
    View,
}

/// Traduce lo seleccionado en el programa de antes y lo copia, lo pega en su
/// lugar o lo muestra en el aviso flotante, sin abrir la ventana.
fn instant(app: &App, what: Instant) {
    let mut wait = Duration::ZERO;
    if *app.visible.borrow() {
        // Desde la lista: primero se vuelve al programa de antes.
        crate::handle_outcome(app, Ok(vermar_core::Outcome::Hide));
        if let Some(previous) = *app.previous.borrow() {
            win::restore_focus(previous);
        }
        wait = Duration::from_millis(200);
    }
    let control = app.translate.clone();
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        let Some(text) = vermar_clipboard::copy_selection(win::send_ctrl_c) else {
            return crate::hud::show(
                t("No hay texto seleccionado", "No text selected"),
                Duration::from_secs(2),
            );
        };
        let options = control.options();
        let targets = [options.lang1.clone(), options.lang2.clone()];
        let translation = match control.translate_now(text.trim(), &options.from, &targets) {
            Ok(t) => t,
            Err(e) => {
                let msg = if i18n::is_en() {
                    format!("Couldn't translate: {e}")
                } else {
                    format!("No se pudo traducir: {e}")
                };
                return crate::hud::show(msg, Duration::from_secs(3));
            }
        };
        match what {
            Instant::Copy => match vermar_clipboard::set_text(&translation.text) {
                Ok(()) => crate::hud::show(
                    t("✓ Copiado al portapapeles", "✓ Copied to clipboard"),
                    Duration::from_secs(2),
                ),
                Err(e) => crate::hud::show(
                    if i18n::is_en() {
                        format!("Couldn't copy: {e}")
                    } else {
                        format!("No se pudo copiar: {e}")
                    },
                    Duration::from_secs(3),
                ),
            },
            Instant::Paste => match vermar_clipboard::set_text(&translation.text) {
                Ok(()) => {
                    win::send_ctrl_v();
                    crate::hud::show(t("✓ Pegado", "✓ Pasted"), Duration::from_secs(2));
                }
                Err(e) => crate::hud::show(
                    if i18n::is_en() {
                        format!("Couldn't paste: {e}")
                    } else {
                        format!("No se pudo pegar: {e}")
                    },
                    Duration::from_secs(3),
                ),
            },
            Instant::View => {
                let time = crate::hud::reading_time(&translation.text);
                crate::hud::show(translation.text, time);
            }
        }
    });
}

/// "Escuchar": la voz de Google dice la fila elegida.
fn speak(app: &App) {
    let Some((text, lang)) = app.translate.take_speech() else {
        return;
    };
    crate::toast(app, Toast::Success, t("Escuchando…", "Speaking…"));
    let agent = app.translate.agent();
    std::thread::spawn(move || {
        if let Err(e) = vermar_translate::speak::speak(&agent, &text, &lang) {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(app) = APP.with(|a| a.borrow().clone()) {
                    crate::toast(&app, Toast::Failure, e);
                }
            });
        }
    });
}
