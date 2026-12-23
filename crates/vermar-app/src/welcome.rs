//! Configuración inicial (bienvenida): la primera vez que abres Vermar, o
//! desde el menú de Vermar → "Configuración inicial".
//!
//! Cinco pasos: el atajo, la apariencia, qué herramientas quieres, tu
//! cuenta de Spotify (opcional) y unos consejos para empezar. Todo se
//! aplica al momento y se puede cambiar después en Ajustes.
//!
//! Como Ajustes, la ventana se crea al abrirla y se destruye al cerrarla.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use vermar_core::{i18n, t};

use crate::config::{self, Theme};
use crate::{APP, ToolNav, WelcomeWindow, live, settings, theme, tools, win};

thread_local! {
    static WINDOW: RefCell<Option<WelcomeWindow>> = const { RefCell::new(None) };
    /// Actualiza el estado de las cuentas (se conectan desde Ajustes).
    static TICK: slint::Timer = slint::Timer::default();
    /// Anima la entrada escalonada estilo Apple en el paso 1 (logo → título → subtítulo → atajo).
    static INTRO: slint::Timer = slint::Timer::default();
    /// Última escala DPI aplicada al logo e ícono de la ventana de bienvenida.
    static LAST_LOGO_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// Si existe, ya se vio la bienvenida (`%APPDATA%\vermar\bienvenida-vista`).
fn marker() -> Option<PathBuf> {
    config::config_dir().map(|d| d.join("bienvenida-vista"))
}

/// ¿Hay que mostrarla al arrancar? (Nunca se vio.)
pub fn pending() -> bool {
    marker().is_some_and(|m| !m.exists())
}

fn mark_seen() {
    if let Some(path) = marker() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, "La configuración inicial ya se vio.\n");
    }
}

/// Abre la bienvenida (o la trae al frente).
pub fn open() {
    let existing = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong()));
    if let Some(window) = existing {
        let _ = window.show();
        if let Some(h) = win::hwnd_of(window.window()) {
            win::focus(h);
        }
        return;
    }
    let Ok(window) = WelcomeWindow::new() else {
        return;
    };
    crate::i18n::apply!(window);
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    theme::set_colors!(window, app.colors.get());
    let (x, y, init_scale) = win::placement_near_cursor(700.0, 550.0);
    theme::set_logos!(window, init_scale);
    window.set_hero_logo(crate::imgscale::vermar_logo(84.0, init_scale, false));
    LAST_LOGO_SCALE.with(|s| s.set(init_scale));
    window.set_appearance(match app.config.borrow().theme {
        Theme::System => 0,
        Theme::Light => 1,
        Theme::Dark => 2,
    });
    wire(&window);
    refresh(&window);
    WINDOW.with(|w| *w.borrow_mut() = Some(window.clone_strong()));
    window
        .window()
        .set_position(slint::PhysicalPosition::new(x, y));
    let _ = window.show();
    TICK.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            if let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) {
                if let Some(h) = win::hwnd_of(window.window()) {
                    let scale = win::monitor_scale(h);
                    if (LAST_LOGO_SCALE.with(|s| s.get()) - scale).abs() > 0.01 {
                        LAST_LOGO_SCALE.with(|s| s.set(scale));
                        theme::set_logos!(window, scale);
                        if window.get_logo_settled() {
                            window.set_hero_logo(crate::imgscale::vermar_logo(84.0, scale, false));
                        }
                        win::set_window_icon(h);
                    }
                }
                refresh(&window);
            }
        })
    });
    finish_when_ready(0);
}

/// Barra de título del color del tema, ícono multi-resolución y foco, en cuanto Windows creó la ventana.
fn finish_when_ready(attempt: u32) {
    let hwnd = WINDOW.with(|w| w.borrow().as_ref().and_then(|s| win::hwnd_of(s.window())));
    match hwnd {
        Some(h) => {
            if let Some(app) = APP.with(|a| a.borrow().clone()) {
                win::set_dark_title_bar(h, theme::active(&app.config.borrow()).dark);
                let colors = app.colors.get();
                win::set_title_bar_colors(h, colors.background, colors.text);
            }
            win::set_window_icon(h);
            if let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) {
                let scale = win::monitor_scale(h);
                theme::set_logos!(window, scale);
                window.set_hero_logo(crate::imgscale::vermar_logo(84.0, scale, false));
                LAST_LOGO_SCALE.with(|s| s.set(scale));
            }
            win::center_visible(h);
            win::focus(h);
            play_intro();
        }
        None if attempt < 20 => {
            slint::Timer::single_shot(Duration::from_millis(5), move || {
                finish_when_ready(attempt + 1)
            });
        }
        None => play_intro(),
    }
}

/// Curva suave estilo Apple: arranque sin tirones y aterrizaje sedoso.
fn apple_zoom_ease(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    // S-curve suave combinada con desaceleración cúbica para llegar sin brusquedad.
    let smooth = u * u * (3.0 - 2.0 * u);
    let out = 1.0 - (1.0 - u).powi(3);
    smooth * 0.55 + out * 0.45
}

fn ease_out_cubic(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    1.0 - (1.0 - u).powi(3)
}

fn ease_in_out_sine(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    0.5 - 0.5 * (std::f32::consts::PI * u).cos()
}

/// Coreografía continua a 60 fps estilo Apple:
/// 1. 0..1150 ms: el logo entra ocupando toda la ventana y se encoge suavemente hasta su sitio exacto (84 px);
/// 2. 1150..1950 ms: al llegar, cruza un destello de luz diagonal de la esquina superior izquierda a la inferior derecha;
/// 3. 1680..2420 ms: surgen suavemente el título, la línea corta, el atajo y la barra inferior.
fn play_intro() {
    let start = std::time::Instant::now();
    INTRO.with(|t| {
        t.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(16),
            move || {
                let ms = start.elapsed().as_secs_f32() * 1000.0;
                let opacity = ease_out_cubic(ms / 260.0);
                let zoom = apple_zoom_ease(ms / 1150.0);
                let settled = ms >= 1150.0;
                let sheen_u = ((ms - 1150.0) / 800.0).clamp(0.0, 1.0);
                let title_p = ease_out_cubic((ms - 1680.0) / 420.0);
                let sub_p = ease_out_cubic((ms - 1850.0) / 400.0);
                let keys_p = ease_out_cubic((ms - 2020.0) / 400.0);

                WINDOW.with(|w| {
                    let Some(window) = &*w.borrow() else {
                        return;
                    };
                    window.set_logo_opacity(opacity);
                    window.set_logo_zoom(zoom);
                    window.set_logo_settled(settled);
                    if settled {
                        let scale = LAST_LOGO_SCALE.with(|s| s.get()).max(1.0);
                        if sheen_u < 1.0 {
                            let p = ease_in_out_sine(sheen_u);
                            window
                                .set_hero_logo(crate::imgscale::vermar_logo_sheen(84.0, scale, p));
                        } else {
                            window.set_hero_logo(crate::imgscale::vermar_logo(84.0, scale, false));
                        }
                    }
                    window.set_title_p(title_p);
                    window.set_sub_p(sub_p);
                    window.set_keys_p(keys_p);
                });

                if ms >= 2450.0 {
                    INTRO.with(|t| t.stop());
                }
            },
        );
    });
}

/// Actualiza el idioma en la ventana de bienvenida si está abierta.
pub fn set_lang() {
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow() {
            crate::i18n::apply!(window);
            refresh(window);
        }
    });
}

/// Modo claro/oscuro de la barra de título en la ventana (si está abierta).
pub fn set_dark(dark: bool) {
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow()
            && let Some(h) = win::hwnd_of(window.window())
        {
            win::set_dark_title_bar(h, dark);
        }
    });
}

/// Colores del tema en la ventana (si está abierta).
pub fn set_colors(colors: theme::Colors) {
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow() {
            theme::set_colors!(window, colors);
            // La barra de título también, con el fondo y el texto del tema.
            if let Some(h) = win::hwnd_of(window.window()) {
                win::set_title_bar_colors(h, colors.background, colors.text);
            }
        }
    });
}

fn close() {
    mark_seen();
    TICK.with(|t| t.stop());
    INTRO.with(|t| t.stop());
    if let Some(window) = WINDOW.with(|w| w.borrow_mut().take()) {
        let _ = window.hide();
    }
}

/// Lo que cambia mientras está abierta: el atajo, las herramientas y las cuentas.
fn refresh(window: &WelcomeWindow) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let hotkey = app.main_hotkey.borrow().clone();
    let keys: Vec<SharedString> = hotkey
        .split('+')
        .filter(|k| !k.is_empty())
        .map(Into::into)
        .collect();
    window.set_hotkey_keys(ModelRc::new(VecModel::from(keys)));

    let cfg = app.config.borrow().clone();
    window.set_language(match cfg.language {
        config::Language::System => 0,
        config::Language::Es => 1,
        config::Language::En => 2,
    });
    // Las que vienen con Vermar (Aplicaciones) no se pueden apagar.
    let list: Vec<ToolNav> = tools::TOOLS
        .iter()
        .filter(|t| !t.core)
        .map(|t| ToolNav {
            id: t.id.into(),
            name: t.title().into(),
            glyph: t.glyph.into(),
            installed: t.store.is_none() || tools::is_active(&cfg, t.id),
            active: tools::is_active(&cfg, t.id),
        })
        .collect();
    window.set_tools(ModelRc::new(VecModel::from(list)));
    set_account_tools(window, &cfg);

    let (spotify, spotify_done) = match app.spotify.auth_status() {
        vermar_media::AuthStatus::Connected(name) => (
            if i18n::is_en() {
                format!("Connected as {name}")
            } else {
                format!("Conectada como {name}")
            },
            true,
        ),
        vermar_media::AuthStatus::Connecting => (
            t("Esperando al navegador…", "Waiting for browser…").into(),
            false,
        ),
        vermar_media::AuthStatus::Disconnected => (
            t(
                "Controla tu música con «sp».",
                "Control your music with “sp”.",
            )
            .into(),
            false,
        ),
    };
    window.set_spotify_status(spotify.into());
    window.set_spotify_done(spotify_done);
}

/// Qué cuentas y consejos tiene sentido ofrecer: solo los de herramientas
/// prendidas (la cuenta de Spotify y el consejo del Traductor).
fn set_account_tools(window: &WelcomeWindow, cfg: &config::Config) {
    window.set_spotify_on(tools::is_active(cfg, "spotify"));
    window.set_translate_on(tools::is_active(cfg, "translate"));
}

fn wire(window: &WelcomeWindow) {
    window.on_set_language(|i| {
        let lang = match i {
            1 => config::Language::Es,
            2 => config::Language::En,
            _ => config::Language::System,
        };
        let _ = live::save(|doc| config::set(doc, None, "language", lang.as_str()));
    });
    window.on_set_appearance(|mode| {
        let value = match mode {
            1 => "light",
            2 => "dark",
            _ => "system",
        };
        if let Err(e) = live::save(|doc| config::set(doc, None, "theme", value)) {
            settings::show_status(&e, true);
        }
    });
    window.on_set_tool(|id, on| {
        if let Some(i) = tools::TOOLS.iter().position(|t| t.id == id.as_str())
            && let Err(e) = tools::set_active(i, on)
        {
            settings::show_status(
                &format!("{}: {e}", t("No se pudo guardar", "Could not save")),
                true,
            );
        }
        // Al momento (sin esperar al refresco de cada segundo), para que el
        // paso de Cuentas ya muestre solo lo elegido.
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            WINDOW.with(|w| {
                if let Some(window) = &*w.borrow() {
                    set_account_tools(window, &app.config.borrow());
                }
            });
        }
    });
    // Las cuentas se conectan en su página de Ajustes (la bienvenida queda
    // abierta detrás y se entera sola cuando quedan conectadas).
    window.on_connect_spotify(|| settings::open_page(settings::spotify_page()));
    window.on_finish(|| {
        close();
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            crate::show(&app, None);
        }
    });
    window.window().on_close_requested(|| {
        close();
        slint::CloseRequestResponse::HideWindow
    });
}
