//! Aplica la configuración en vivo, sin reiniciar.
//!
//! Hay un solo camino para cualquier cambio: se escribe `config.toml` (desde
//! la ventana de ajustes, la bandeja, un comando o a mano) y [`apply`]
//! compara lo nuevo con lo anterior y aplica solo lo que cambió.

use std::collections::BTreeMap;

use toml_edit::DocumentMut;

use crate::config::{self, Config, ItemConfig, Theme};
use crate::{APP, App, autostart, hotkey, settings, tray};

/// Guarda un cambio en config.toml y lo aplica. Devuelve el error para
/// mostrarlo si el valor no es válido o no se pudo escribir.
pub fn save(edit: impl FnOnce(&mut DocumentMut)) -> Result<(), String> {
    let new = config::update(edit)?;
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        apply(&app, new);
    }
    Ok(())
}

/// El archivo cambió en disco (la vigilancia de `watch.rs`). Si es un cambio
/// real de config.toml, se aplica; si tiene un error, se avisa y se sigue
/// con la configuración anterior.
pub fn on_file_changed() {
    crate::theme::invalidate_cache();
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(text) = config::path().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return;
    };
    match config::parse(&text) {
        Ok(new) if new != *app.config.borrow() => apply(&app, new),
        Ok(_) => {} // otro archivo de la carpeta (p. ej. usage.toml) o sin cambios
        Err(e) => {
            let message = if vermar_core::i18n::is_en() {
                format!("config.toml has an error and wasn't applied: {e}")
            } else {
                format!("config.toml tiene un error y no se aplicó: {e}")
            };
            settings::show_status(&message, true);
            tray::notify("Vermar", &message);
        }
    }
}

/// ¿Va el tema oscuro? Con "system", lo que diga Windows.
pub fn dark_mode(theme: Theme) -> bool {
    match theme {
        Theme::System => !crate::win::system_light_theme(),
        Theme::Light => false,
        Theme::Dark => true,
    }
}

/// El atajo nuevo no se pudo registrar (otra app lo tiene): Vermar sigue con
/// el anterior, que nunca se soltó, y config.toml vuelve a decir ese.
pub fn hotkey_failed(app: &App, error: &str) {
    let Some((previous, previous_in_file)) = app.hotkey_fallback.borrow_mut().take() else {
        return;
    };
    let failed = app.main_hotkey.replace(previous.clone());
    let message = if vermar_core::i18n::is_en() {
        format!("Couldn't use {failed}: {error}. Vermar keeps {previous}.")
    } else {
        format!("No se pudo usar {failed}: {error}. Vermar sigue con {previous}.")
    };
    if let Err(e) = save(|doc| config::set(doc, None, "hotkey", previous_in_file.as_str())) {
        let full = if vermar_core::i18n::is_en() {
            format!("{message} Also couldn't fix config.toml: {e}")
        } else {
            format!("{message} Además, no se pudo corregir config.toml: {e}")
        };
        settings::show_status(&full, true);
    } else {
        settings::show_status(&message, true);
    }
    // Junto al campo, corto (el aviso de arriba tiene el mensaje completo).
    let short = if vermar_core::i18n::is_en() {
        format!("{failed} is in use; keeping {previous}.")
    } else {
        format!("{failed} está ocupado; sigue {previous}.")
    };
    settings::show_hotkey_error(&short);
    tray::notify("Vermar", &message);
}

/// Atajos por resultado de `[items]`, ya traducidos.
pub fn item_hotkeys(items: &BTreeMap<String, ItemConfig>) -> Vec<(hotkey::Hotkey, String)> {
    items
        .iter()
        .filter(|(_, i)| !i.hotkey.trim().is_empty())
        .filter_map(|(key, i)| hotkey::validate(&i.hotkey).ok().map(|h| (h, key.clone())))
        .collect()
}

/// Al arrancar: aplica lo que no depende de los proveedores (los proveedores
/// ya se crearon con esta configuración).
pub fn apply_all(app: &App) {
    let config = app.config.borrow().clone();
    tray::set_visible(config.tray_icon);
    vermar_media::set_options(config.spotify.options);
    crate::apply_theme(app, false);
    crate::tools::apply(app);
    app.engine.borrow_mut().set_item_settings(&config.items);
    hotkey::send(hotkey::Command::SetItems(item_hotkeys(&config.items)));
    apply_windows(&config.windows);
}

/// Opciones de Ventanas (espacios y "cambiar al repetir").
fn apply_windows(w: &crate::config::WindowsConfig) {
    vermar_wm::set_options(w.gap, w.screen_gap, w.cycle);
}

/// Aplica la configuración `new` (que ya está guardada en el archivo).
pub fn apply(app: &App, new: Config) {
    let old = app.config.replace(new.clone());
    if new == old {
        return;
    }
    if new.windows != old.windows {
        apply_windows(&new.windows);
    }
    vermar_media::set_options(new.spotify.options);
    if new.translate != old.translate {
        app.translate.set_options(new.translate.clone());
    }
    if new.colors != old.colors {
        app.picker.set_options(new.colors);
    }
    // Atajo principal: si cambió en config.toml, se registra el nuevo (el
    // hilo de atajos suelta el viejo solo si el nuevo funcionó).
    if new.hotkey != old.hotkey && new.hotkey != *app.main_hotkey.borrow() {
        match hotkey::validate(&new.hotkey) {
            Ok(h) => {
                let previous = app.main_hotkey.replace(new.hotkey.clone());
                *app.hotkey_fallback.borrow_mut() = Some((previous, old.hotkey.clone()));
                hotkey::send(hotkey::Command::SetMain(Some(h)));
            }
            Err(e) => {
                let message = if vermar_core::i18n::is_en() {
                    format!(
                        "Hotkey “{}” in config.toml isn't valid ({e}). Vermar keeps {}.",
                        new.hotkey,
                        app.main_hotkey.borrow()
                    )
                } else {
                    format!(
                        "El atajo «{}» de config.toml no es válido ({e}). Vermar sigue con {}.",
                        new.hotkey,
                        app.main_hotkey.borrow()
                    )
                };
                settings::show_status(&message, true);
                tray::notify("Vermar", &message);
            }
        }
    }
    if new.start_at_login != old.start_at_login
        && let Some(on) = new.start_at_login
        && autostart::is_enabled() != on
    {
        let result = if on {
            autostart::enable()
        } else {
            autostart::disable()
        };
        if let Err(e) = result {
            let msg = if vermar_core::i18n::is_en() {
                format!("Couldn't update Launch at Login: {e}")
            } else {
                format!("No se pudo cambiar el inicio con el sistema: {e}")
            };
            settings::show_status(&msg, true);
        }
    }
    if new.tray_icon != old.tray_icon {
        tray::set_visible(new.tray_icon);
    }
    if new.language != old.language {
        crate::apply_language(app, new.language);
    }
    // Lo visual se aplica con una transición corta si el launcher está abierto.
    if new.theme != old.theme
        || new.theme_dark != old.theme_dark
        || new.theme_light != old.theme_light
    {
        crate::apply_theme(app, true);
    }
    if new.window_mode != old.window_mode {
        crate::apply_window_mode(app);
    }
    if new.ui_size != old.ui_size {
        crate::animate_size(app, new.ui_size.factor());
        crate::settings::apply_ui_size();
    }
    if new.items != old.items {
        app.engine.borrow_mut().set_item_settings(&new.items);
        hotkey::send(hotkey::Command::SetItems(item_hotkeys(&new.items)));
    }
    app.opacity.set((new.opacity * 255.0).round() as u8);
    if new.opacity != old.opacity
        && *app.visible.borrow()
        && let Some(h) = *app.hwnd.borrow()
    {
        crate::win::set_alpha(h, app.opacity.get());
    }
    if new.web_search != old.web_search
        || new.base_currency != old.base_currency
        || new.snippets != old.snippets
        || new.apps != old.apps
        || new.files != old.files
        || new.clipboard != old.clipboard
        || new.disabled_tools != old.disabled_tools
    {
        crate::rebuild_providers(app, &new);
    }
    if new.disabled_tools != old.disabled_tools {
        crate::tools::apply(app);
    }
    settings::refresh();
    // Lo que se ve en el launcher (ocultos, alias, comandos) se actualiza.
    let query = app.ui.get_query();
    crate::refresh_results(app, &query);
}
