//! Configuración inicial (bienvenida): la primera vez que abres Vermar, o
//! desde el menú de Vermar → "Configuración inicial".
//!
//! Cinco pasos: el saludo y el idioma, la apariencia con sus temas, qué herramientas
//! quieres, tu cuenta de Spotify (opcional) y el atajo con unos ejemplos.
//! Todo se aplica al momento y se puede cambiar después en Ajustes.
//!
//! La ventana lleva siempre los colores del logo ([`logo_colors`]). Los del
//! tema elegido solo se ven en la vista de Vermar, a la derecha.
//!
//! Como Ajustes, la ventana se crea al abrirla y se destruye al cerrarla.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use vermar_core::{i18n, t};

use crate::closeup::Closeup;
use crate::config::{self, Theme};
use crate::{APP, Preview, WelcomeTool, WelcomeWindow, live, settings, theme, tools, win};

/// Tamaño de la ventana (fijo: el de welcome.slint).
const WIDTH: f32 = 860.0;
const HEIGHT: f32 = 540.0;

thread_local! {
    static WINDOW: RefCell<Option<WelcomeWindow>> = const { RefCell::new(None) };
    /// Actualiza el estado de las cuentas (se conectan desde Ajustes).
    static TICK: slint::Timer = slint::Timer::default();
    /// Anima la entrada escalonada estilo Apple en el paso 1 (la V → título → botón).
    static INTRO: slint::Timer = slint::Timer::default();
    /// Última escala DPI aplicada al logo e ícono de la ventana de bienvenida.
    static LAST_LOGO_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// Los colores del logo (tomados de `assets/logo.png`): el azul noche del
/// fondo, el azul vivo de la base de la V y el celeste de sus puntas.
fn logo_colors() -> theme::Colors {
    let color = |hex: &str| theme::parse_color(hex).expect("color válido");
    theme::Colors {
        background: color("#101a3c"),
        background_secondary: color("#0b1130"),
        selection: color("#e6f3ff1f"),
        text: color("#e6f3ff"),
        text_secondary: color("#a9c8ea99"),
        accent: color("#2a63dd"),
        tint: color("#5fb0f5"),
        border: color("#8fc1e72e"),
        shadow: color("#00000040"),
        danger: color("#ff6363"),
    }
}

/// Pone los colores de un tema en la vista de Vermar.
fn set_preview(window: &WelcomeWindow, colors: theme::Colors) {
    let preview = window.global::<Preview>();
    preview.set_background(theme::slint_color(colors.background));
    preview.set_background_secondary(theme::slint_color(colors.background_secondary));
    preview.set_selection(theme::slint_color(colors.selection));
    preview.set_text(theme::slint_color(colors.text));
    preview.set_text_secondary(theme::slint_color(colors.text_secondary));
    preview.set_tint(theme::slint_color(colors.tint));
    preview.set_border(theme::slint_color(colors.border));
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
    theme::set_colors!(window, logo_colors());
    set_preview(&window, app.colors.get());
    let (x, y, init_scale) = win::placement_near_cursor(WIDTH, HEIGHT);
    theme::set_logos!(window, init_scale);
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
                        // Durante la entrada, cada cuadro ya sale a la escala nueva.
                        if !INTRO.with(|t| t.running()) {
                            if let Some(v) = Closeup::load() {
                                window.set_hero(v.frame(scale, 1.0, None));
                            }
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

/// Sin la barra de título de Windows (la ventana dibuja sus botones), con el
/// ícono multi-resolución y el foco, en cuanto Windows creó la ventana.
fn finish_when_ready(attempt: u32) {
    let hwnd = WINDOW.with(|w| w.borrow().as_ref().and_then(|s| win::hwnd_of(s.window())));
    match hwnd {
        Some(h) => {
            let colors = logo_colors();
            win::set_dark_title_bar(h, true);
            win::set_title_bar_colors(h, colors.background, colors.text);
            win::set_window_icon(h);
            win::remove_title_bar(h);
            if let (Some((x, y, w, _)), Some((inside, _))) = (win::outer_rect(h), win::client_size(h)) {
                // winit le sumó el alto de una barra que ya no tiene. A los
                // lados y abajo queda el borde invisible de Windows; el
                // interior mide justo lo del diseño.
                let scale = win::monitor_scale(h);
                let border = ((w - inside) / 2).max(0);
                let (width, height) = ((WIDTH * scale).round() as i32, (HEIGHT * scale).round() as i32);
                win::set_rect(h, x, y, width + 2 * border, height + border);
            }
            if let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) {
                let scale = win::monitor_scale(h);
                theme::set_logos!(window, scale);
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
/// 1. 0..1300 ms: la cámara empieza dentro del vidrio y se aleja hasta que se lee la V;
/// 2. 1150..2050 ms: al llegar, la cruza un destello diagonal;
/// 3. 1550..2250 ms: surgen el título y, después, el botón y el idioma.
fn play_intro() {
    let Some(v) = Closeup::load() else {
        return;
    };
    let start = std::time::Instant::now();
    // Al terminar se suelta la imagen grande: solo hace falta para animar.
    let mut closeup = Some(v);
    INTRO.with(|t| {
        t.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(16),
            move || {
                let ms = start.elapsed().as_secs_f32() * 1000.0;
                let sheen = (ms - 1150.0) / 900.0;
                let done = ms >= 2300.0;
                WINDOW.with(|w| {
                    let (Some(window), Some(v)) = (&*w.borrow(), &closeup) else {
                        return;
                    };
                    let scale = LAST_LOGO_SCALE.with(|s| s.get()).max(1.0);
                    let sheen = (sheen > 0.0 && sheen < 1.0).then(|| ease_in_out_sine(sheen));
                    window.set_hero(v.frame(scale, apple_zoom_ease(ms / 1300.0), sheen));
                    window.set_hero_p(ease_out_cubic(ms / 420.0));
                    window.set_title_p(ease_out_cubic((ms - 1550.0) / 450.0));
                    window.set_keys_p(ease_out_cubic((ms - 1800.0) / 450.0));
                });
                if done {
                    closeup = None;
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

/// Colores del tema en la vista de Vermar (si la ventana está abierta).
pub fn set_colors(colors: theme::Colors) {
    WINDOW.with(|w| {
        if let Some(window) = &*w.borrow() {
            set_preview(window, colors);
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

/// Pone `items` en la lista que ya se ve, cambiando solo las filas distintas.
/// `refresh` corre cada segundo: con una lista nueva cada vez, la ventana
/// volvería a crear las filas y se perdería la que señalas con el mouse.
fn sync<T: Clone + PartialEq + 'static>(
    current: ModelRc<T>,
    items: Vec<T>,
    replace: impl FnOnce(ModelRc<T>),
) {
    if current.row_count() != items.len() {
        replace(ModelRc::new(VecModel::from(items)));
        return;
    }
    for (i, item) in items.into_iter().enumerate() {
        if current.row_data(i).as_ref() != Some(&item) {
            current.set_row_data(i, item);
        }
    }
}

/// Lo que cambia mientras está abierta: el atajo, los temas, las herramientas
/// y la cuenta de Spotify.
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
    sync(window.get_hotkey_keys(), keys, |m| window.set_hotkey_keys(m));

    let cfg = app.config.borrow().clone();
    window.set_language(match cfg.language {
        config::Language::System => 0,
        config::Language::Es => 1,
        config::Language::En => 2,
    });
    let (themes, _) = theme::all();
    let (tiles, current) = settings::theme_tiles(&themes, false, &cfg);
    sync(window.get_light_themes(), tiles, |m| window.set_light_themes(m));
    window.set_light_theme(current);
    let (tiles, current) = settings::theme_tiles(&themes, true, &cfg);
    sync(window.get_dark_themes(), tiles, |m| window.set_dark_themes(m));
    window.set_dark_theme(current);
    set_tools(window, &cfg);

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
        // Sin conectar no hay estado que mostrar.
        vermar_media::AuthStatus::Disconnected => (String::new(), false),
    };
    window.set_spotify_status(spotify.into());
    window.set_spotify_done(spotify_done);
}

/// `refresh` al momento, si la ventana sigue abierta.
fn with_refresh() {
    if let Some(window) = WINDOW.with(|w| w.borrow().as_ref().map(|s| s.clone_strong())) {
        refresh(&window);
    }
}

/// Las herramientas, cuántas van prendidas, y qué pasos y ejemplos tiene
/// sentido mostrar (los de Spotify, el Traductor y la Calculadora).
fn set_tools(window: &WelcomeWindow, cfg: &config::Config) {
    // Las que vienen con Vermar (Aplicaciones) no se pueden apagar.
    let list: Vec<WelcomeTool> = tools::TOOLS
        .iter()
        .filter(|t| !t.core && tools::available(t.id))
        .map(|t| WelcomeTool {
            id: t.id.into(),
            name: t.title().into(),
            description: t.desc().into(),
            glyph: t.glyph.into(),
            active: tools::is_active(cfg, t.id),
        })
        .collect();
    window.set_tools_on(list.iter().filter(|t| t.active).count() as i32);
    sync(window.get_tools(), list, |m| window.set_tools(m));
    window.set_calc_on(tools::is_active(cfg, "calc"));
    window.set_spotify_on(tools::is_active(cfg, "spotify"));
    window.set_translate_on(tools::is_active(cfg, "translate"));
}

fn wire(window: &WelcomeWindow) {
    let weak = window.as_weak();
    window.on_window_drag(move || settings::drag_window(&weak));
    let weak = window.as_weak();
    window.on_window_minimize(move || {
        if let Some(window) = weak.upgrade() {
            window.window().set_minimized(true);
        }
    });
    let weak = window.as_weak();
    window.on_window_close(move || {
        if let Some(h) = weak.upgrade().and_then(|w| win::hwnd_of(w.window())) {
            win::request_close(h);
        }
    });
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
    window.on_pick_theme(|id, dark| {
        settings::pick_theme(&id, dark);
        with_refresh();
        // El tema del modo que no está activo (p. ej. el oscuro, de día)
        // también se ve al elegirlo.
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        if theme::active(&app.config.borrow()).dark != dark
            && let Some(def) = theme::all().0.into_iter().find(|t| t.id == id.as_str())
        {
            set_colors(def.colors);
        }
    });
    window.on_show_active_theme(|| {
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            set_colors(app.colors.get());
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
        // Al momento, sin esperar al refresco de cada segundo.
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            WINDOW.with(|w| {
                if let Some(window) = &*w.borrow() {
                    set_tools(window, &app.config.borrow());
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
