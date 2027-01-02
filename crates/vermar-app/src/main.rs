// En release no abrimos una consola negra junto a la app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
#[cfg_attr(not(windows), path = "linux/autostart.rs")]
mod autostart;
mod boottrace;
mod builtin;
mod closeup;
mod config;
mod emoji;
mod engine;
#[cfg_attr(not(windows), path = "linux/hotkey.rs")]
mod hotkey;
mod ext_form;
mod ext_images;
mod extensions_ui;
mod hud;
mod i18n;
mod icons;
mod imgscale;
mod live;
mod notes;
mod ready;
mod settings;
mod store;
mod theme;
mod tools;
mod translate_ui;
#[cfg_attr(not(windows), path = "linux/tray.rs")]
mod tray;
mod traymenu;
mod update;
mod usage;
#[cfg_attr(not(windows), path = "linux/watch.rs")]
mod watch;
mod welcome;
#[cfg_attr(not(windows), path = "linux/win.rs")]
mod win;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use vermar_core::{Outcome, Provider};

use engine::Engine;

// Genera el tipo `Launcher` (y `ResultRow`) a partir de ui/launcher.slint.
slint::include_modules!();

/// Tamaño lógico de la ventana; debe coincidir con launcher.slint.
const WIDTH: f32 = 750.0;
const HEIGHT: f32 = 475.0;
/// Alto de la ventana compacta: solo la barra de búsqueda.
const COMPACT_HEIGHT: f32 = 64.0;
/// Alto de una fila normal, de una fila de dos líneas de la Tienda y de un
/// título de sección (deben coincidir con launcher.slint).
const ROW_HEIGHT: f32 = 38.0;
const STORE_ROW_HEIGHT: f32 = 56.0;
const HEADER_HEIGHT: f32 = 32.0;

/// Estado de la app que vive en el hilo principal (el de la interfaz).
///
/// `Rc<RefCell<...>>` es el patrón típico de Rust para "estado compartido y
/// mutable en un solo hilo": `Rc` permite que varios closures sean dueños del
/// mismo valor y `RefCell` permite modificarlo, verificando en tiempo de
/// ejecución que nadie lo esté usando al mismo tiempo.
struct App {
    ui: Launcher,
    engine: RefCell<Engine>,
    model: Rc<icons::ResultsModel>,
    emoji_model: Rc<emoji::EmojiGridModel>,
    emoji_category: Cell<usize>,
    /// Filtro elegido en la cuadrícula de logos (índice en [`logo_filters`]).
    logo_category: Cell<usize>,
    /// Vista de Spotify abierta ("Buscar", "Tu biblioteca"): la barra
    /// muestra solo lo que se busca y se le agrega el prefijo por dentro.
    spotify_view: Cell<Option<vermar_media::View>>,
    /// Las vistas de Spotify por las que pasaste, para volver a la anterior.
    spotify_trail: RefCell<Vec<SpotifyStep>>,
    /// Lo que había en el inicio al entrar a una opción, para cuando se vuelva.
    home: RefCell<Option<Home>>,
    /// La vista de Colores abierta (Organizar colores, Favoritos…).
    colors_view: Cell<Option<vermar_colors::View>>,
    /// La vista del traductor abierta (Traducir, Traducción rápida o el formulario).
    translate_view: Cell<Option<vermar_translate::View>>,
    /// La vista de una extensión hecha para Raycast está abierta.
    ext_view: Cell<bool>,
    /// Dentro de la Tienda: la barra muestra solo lo que se busca, sin "store ".
    store_view: Cell<bool>,
    /// Dentro de SVG Logos: igual, sin "svgl " en la barra.
    logos_view: Cell<bool>,
    /// Modo compacto sin texto: la ventana es solo la barra de búsqueda.
    collapsed: Cell<bool>,
    /// Atajos de las acciones del panel Ctrl+K abierto (mismo orden).
    action_keys: RefCell<Vec<&'static str>>,
    /// El submenú de cada una ("Copiar como" ›), si va en uno.
    action_submenus: RefCell<Vec<Option<vermar_core::Submenu>>>,
    /// Estilo visual (ícono, grupo, destructivo) de cada acción abierta.
    action_styles: RefCell<Vec<vermar_core::ActionStyle>>,
    /// El submenú abierto en el panel.
    open_submenu: RefCell<Option<String>>,
    /// Acciones del logo del panel Ctrl+K: (id del logo, acciones en orden).
    logo_actions: RefCell<(u64, Vec<vermar_svgl::LogoAction>)>,
    /// Filtro elegido en la cuadrícula de fuentes (índice en [`font_filters`]).
    font_category: Cell<usize>,
    /// Acciones de la fuente del panel Ctrl+K: (familia, acciones en orden).
    font_actions: RefCell<(String, Vec<vermar_fonts::FontAction>)>,
    /// Todas las acciones del resultado del panel Ctrl+K (antes de filtrar).
    actions: RefCell<Vec<String>>,
    visible: RefCell<bool>,
    hwnd: RefCell<Option<win::HWND>>,
    /// Ventana que estaba activa antes de abrir Vermar: ahí se pega.
    previous: RefCell<Option<win::HWND>>,
    /// Anima la opacidad al abrir y cerrar.
    fade: slint::Timer,
    /// Vuelve a buscar cada 1,5 s en los modos que cambian solos (procesos).
    live: slint::Timer,
    /// Qué modo está actualizando `live` ahora.
    live_kind: Cell<Live>,
    /// Avisa cuando llega una traducción (para mostrarla enseguida).
    translate: vermar_translate::TranslateControl,
    /// Las extensiones hechas para Raycast (el puente de Node).
    extensions: vermar_extensions::ExtensionsControl,
    /// Avisa cuando llega el catálogo o un logo de SVGL.
    svgl: vermar_svgl::SvglControl,
    /// Avisa cuando llega el catálogo o una vista previa de Google Fonts.
    fonts: vermar_fonts::FontsControl,
    /// Lo que suena en Spotify (tarjeta de `sp `).
    spotify: vermar_media::SpotifyControl,
    /// Colores: el formato en que copia y la lupa de la rueda.
    picker: vermar_colors::ColorsControl,
    /// Carátula ya cargada: (ruta, imagen), para no leerla en cada tic.
    media_art: RefCell<Option<(std::path::PathBuf, slint::Image)>>,
    /// Las fotos de las playlists de "Ahora suena", ya achicadas.
    media_tags: RefCell<Vec<(String, slint::Image)>>,
    /// El aviso de abajo que se ve (cada uno tiene su número).
    toast_id: Cell<u64>,
    /// Opacidad final (0–255), de `opacity` en config.toml.
    opacity: Cell<u8>,
    /// Lo que dice config.toml ahora (se actualiza en vivo, ver live.rs).
    config: RefCell<config::Config>,
    /// Ruta de config.toml (para el comando "Configuración" del snippet vacío).
    config_file: String,
    /// Lista de apps (para la sección Aplicaciones de los ajustes).
    apps: vermar_apps::AppsControl,
    /// Índice de archivos y portapapeles: se reconfiguran en vivo.
    files: vermar_files::FilesControl,
    clipboard: vermar_clipboard::ClipboardControl,
    /// Caché de íconos (la comparten el launcher y la ventana de ajustes).
    icons: Rc<icons::IconCache>,
    /// Atajo principal que Vermar tiene (o está registrando) ahora. Puede
    /// diferir de config.toml solo si se arrancó con VERMAR_HOTKEY (pruebas).
    main_hotkey: RefCell<String>,
    /// Mientras se registra un atajo nuevo: (atajo activo antes, el de
    /// config.toml antes). Si el nuevo falla, se vuelve a ellos.
    hotkey_fallback: RefCell<Option<(String, String)>>,
    /// Colores que se ven ahora (durante un cambio de tema, los intermedios).
    colors: Cell<theme::Colors>,
    /// Anima el paso de un tema a otro.
    theme_anim: slint::Timer,
    /// Anima el cambio de tamaño de la interfaz con el launcher abierto.
    size_anim: slint::Timer,
    /// Tamaño de la interfaz que se ve ahora (factor de `ui_size`).
    factor: Cell<f32>,
    /// Última escala física con la que se actualizaron los logos de `Theme`.
    logo_scale: Cell<f32>,
    /// Último modo claro/oscuro aplicado (para evitar reaplicar en cada apertura).
    last_dark: Cell<bool>,
    /// La ventana está "guardada": sigue creada y dibujada, pero invisible y
    /// dejando pasar los clics. Abrirla así es casi instantáneo (como Raycast):
    /// no hay que pedirle a Windows que la muestre ni redibujarla entera.
    parked: Cell<bool>,
}

thread_local! {
    // El hilo del atajo no puede tocar la interfaz directamente (Slint no es
    // multi-hilo). Le pide al hilo principal que ejecute código con
    // `invoke_from_event_loop`, y ese código encuentra la app aquí.
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
    /// Mientras se crea la ventana del launcher (ver `select_backend`).
    static CREATING_LAUNCHER: Cell<bool> = const { Cell::new(false) };
}

/// Elige el backend de Slint a mano para que la ventana del launcher se cree
/// "sin activarse": la primera vez que se muestra (al prepararla en
/// [`prewarm`]) Windows no le da el foco ni la pone al frente; las siguientes
/// veces se activa normal. Las demás ventanas (ajustes, notas…) no cambian.
fn select_backend() {
    #[cfg(windows)]
    use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
    let selected = slint::BackendSelector::new()
        .with_winit_window_attributes_hook(|attributes| {
            // Opacas: así el escritorio les pone la sombra.
            #[cfg(not(windows))]
            let attributes = attributes.with_transparent(false);
            if CREATING_LAUNCHER.get() {
                #[cfg(windows)]
                let attributes = attributes.with_skip_taskbar(true);
                attributes.with_active(false)
            } else {
                attributes
            }
        })
        .select();
    if let Err(e) = selected {
        boottrace::mark(&format!("backend: {e}"));
    }
}

/// Actualiza los logos vectoriales/PNG de `Theme` solo cuando cambia la escala.
fn sync_logos(app: &App, scale: f32) {
    if (app.logo_scale.get() - scale).abs() > 0.001 {
        app.logo_scale.set(scale);
        theme::set_logos!(app.ui, scale);
    }
}

/// Crea y dibuja la ventana del launcher apenas arranca Vermar, invisible y
/// sin quitarle el foco a nadie, y la deja "guardada" (ver [`park`]), igual
/// que después de cerrarla. Así la primera apertura es tan rápida como las
/// demás. Antes la ventana se creaba al abrirla por primera vez: al encender
/// el PC, crearla y dibujarla (cargar fuentes, íconos…) tardaba un par de
/// segundos, y lo que escribías en ese rato no llegaba.
///
/// Solo en Windows: en Linux una ventana invisible igual aparecería en la
/// lista de ventanas abiertas.
fn prewarm(app: &App) {
    if cfg!(not(windows)) {
        return;
    }
    if *app.visible.borrow() || app.hwnd.borrow().is_some() {
        return; // ya existe (p. ej. se mostró por un error del atajo)
    }
    boottrace::doing("preparar la ventana");
    let factor = app.config.borrow().ui_size.factor();
    let scale = place(app, factor, true);
    app.model.set_scale(scale);
    app.emoji_model.set_scale(scale);
    sync_logos(app, scale);
    // Fuera de la pantalla hasta que sea transparente: así no se alcanza a
    // ver ni un instante.
    app.ui
        .window()
        .set_position(slint::PhysicalPosition::new(-32000, -32000));
    if let Err(e) = app.ui.show() {
        boottrace::mark(&format!("preparar la ventana: {e}"));
        return;
    }
    let Some(h) = win::hwnd_of(app.ui.window()) else {
        // Slint la creará más tarde: se oculta y se crea al abrir, como antes.
        boottrace::mark("preparar la ventana: todavía sin HWND");
        let _ = app.ui.hide();
        return;
    };
    win::style_as_popup(h); // en capas y con opacidad 0
    win::set_click_through(h, true);
    *app.hwnd.borrow_mut() = Some(h);
    // A su lugar (invisible): winit pudo cambiar la escala al crearla.
    let scale = place(app, factor, true);
    app.model.set_scale(scale);
    app.emoji_model.set_scale(scale);
    sync_logos(app, scale);
    app.parked.set(true);
    boottrace::mark("ventana preparada");
}

/// Las búsquedas de prueba de [`warm_up`]: con una letra y con dos (varias
/// herramientas, como los proyectos y los archivos, responden desde la segunda).
const WARM_UP: [&str; 2] = ["a", "ap"];
/// Cuánto sigue Vermar con prioridad alta después de estar listo: en ese rato
/// el PC todavía está abriendo programas y es cuando se trababa al escribir.
const BOOST_AFTER_READY: Duration = Duration::from_secs(120);

/// Con la ventana ya preparada (invisible), hace unas búsquedas para que la primera
/// búsqueda de verdad no pague lo que solo cuesta la primera vez: cada
/// herramienta carga lo suyo, se leen los íconos y se dibujan la lista y
/// las letras. Antes eso pasaba con la primera letra que escribías, y se
/// trababa. [`go_live`] vuelve a dejar la búsqueda vacía.
fn warm_up(app: &App) {
    if !app.parked.get() || *app.visible.borrow() {
        return;
    }
    boottrace::doing("calentar: buscar");
    for text in WARM_UP {
        app.ui
            .invoke_set_query_text(text.into(), text.len() as i32);
        refresh_results(app, text);
    }
    // En modo compacto la ventana crece al escribir: también eso.
    place(app, app.factor.get(), false);
    boottrace::mark("calentar: búsqueda de prueba");
}

/// El atajo si el de config.toml no se entiende. (Alt+Espacio en GNOME es el
/// menú de la ventana.)
const FALLBACK_HOTKEY: &str = if cfg!(windows) { "Alt+Space" } else { "Ctrl+Space" };

/// Vermar está listo: vacía la búsqueda de prueba, toma el atajo (la tecla
/// Windows) y muestra el ícono de la bandeja. Ver [`ready`].
fn go_live(restarting: bool, welcome: bool) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    // Si se abrió mientras tanto (p. ej. desde la bienvenida), la búsqueda
    // ya es la del usuario.
    if !*app.visible.borrow() && WARM_UP.contains(&app.ui.get_query().as_str()) {
        app.ui.invoke_set_query_text("".into(), 0);
        refresh_results(&app, "");
        if app.hwnd.borrow().is_some() {
            place(&app, app.factor.get(), false);
        }
        app.model.clear();
        app.emoji_model.clear();
    }

    // VERMAR_HOTKEY permite probar con otro atajo sin tocar config.toml.
    let hotkey_text = app.main_hotkey.borrow().clone();
    #[cfg(windows)]
    let parsed = hotkey::Hotkey::parse(&hotkey_text);
    #[cfg(not(windows))]
    let parsed = hotkey::validate(&hotkey_text);
    let hotkey = match parsed {
        Ok(h) => h,
        Err(e) => {
            let msg = if vermar_core::i18n::is_en() {
                format!("Invalid hotkey ({e}); using {FALLBACK_HOTKEY}")
            } else {
                format!("Atajo inválido ({e}); usando {FALLBACK_HOTKEY}")
            };
            app.ui.set_hint(msg.into());
            hotkey::Hotkey::parse(FALLBACK_HOTKEY).expect("atajo de respaldo válido")
        }
    };
    // Al recargar, la copia vieja puede tardar un instante en soltar el atajo.
    let attempts = if restarting { 25 } else { 1 };
    let mut registered = Err(String::new());
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(200));
        }
        registered = hotkey::spawn(hotkey, |event| {
            // Este closure corre en el hilo del atajo: delegamos al hilo de la UI.
            let _ = slint::invoke_from_event_loop(move || on_hotkey_event(event));
        });
        if registered.is_ok() {
            break;
        }
    }
    boottrace::mark(&format!("atajo {hotkey_text}: {registered:?}"));
    if let Err(e) = registered {
        // Sin atajo la app es inútil: la mostramos con el error para que se vea.
        app.ui.set_hint(e.into());
        show(&app, None);
    }

    let tray_icon = app.config.borrow().tray_icon;
    tray::spawn(tray_icon, |event| {
        // Este closure corre en el hilo de la bandeja: delegamos al hilo de la UI.
        let _ = slint::invoke_from_event_loop(move || on_tray_event(event));
    });
    boottrace::mark("listo: ícono de la bandeja");
    boottrace::mark(&format!(
        "apps: {} ({})",
        app.apps.count(),
        match app.apps.age() {
            Some(age) => format!("leídas hace {:.1} s", age.as_secs_f64()),
            None if app.apps.is_loading() => "todavía leyendo".into(),
            None => "de la última vez".into(),
        }
    ));
    // Lo que puede esperar unos segundos después de anunciarnos: releer las
    // apps (ya tenemos la caché `apps.txt`), indexar archivos y revisar la
    // tarea de inicio con Windows. Así la primera apertura tras encender el PC
    // no compite contra nuestro propio escaneo de disco/COM.
    let deferred_app = app.clone();
    slint::Timer::single_shot(Duration::from_secs(8), move || {
        if deferred_app.apps.age().is_none() {
            deferred_app.apps.rescan();
        }
        deferred_app.files.start_indexing();
        if !bench_enabled() {
            update::start();
            let wanted = deferred_app.config.borrow().start_at_login;
            let _ = std::thread::Builder::new()
                .name("autostart".into())
                .spawn(move || {
                    ready::set_background_thread();
                    autostart::sync(wanted);
                    if let Some(old) = config::cache_dir().map(|d| d.join("recent.toml")) {
                        let _ = std::fs::remove_file(old);
                    }
                });
        }
    });
    slint::Timer::single_shot(BOOST_AFTER_READY, || ready::boost(false));
    if welcome::pending() {
        slint::Timer::single_shot(Duration::from_millis(800), welcome::open);
    }
    if welcome {
        // Un momento después, cuando el ícono ya existe.
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            let body = if vermar_core::i18n::is_en() {
                format!("Open it with {hotkey_text}. Right-click this icon for more options.")
            } else {
                format!("Ábrelo con {hotkey_text}. Clic derecho en este ícono para más opciones.")
            };
            tray::notify(
                vermar_core::t("Vermar está listo", "Vermar is ready"),
                &body,
            );
        });
    }
    boottrace::doing("esperando");
}

fn main() {
    // --restart: lo usa "Recargar Vermar" (la copia vieja todavía se está
    // cerrando). --welcome: lo usa el instalador para avisar que ya corre.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--emoji-worker") {
        icons::run_emoji_worker();
        return;
    }
    let restarting = args.iter().any(|a| a == "--restart");
    let welcome = args.iter().any(|a| a == "--welcome");
    let wait = if restarting {
        Duration::from_secs(5)
    } else {
        Duration::ZERO
    };
    ready::boost(true);
    boottrace::init();
    let _ = std::thread::Builder::new()
        .name("prefetch".into())
        .spawn(|| {
            ready::prefetch_exe();
            boottrace::mark("vermar.exe traído del disco");
        });
    ready::no_power_throttling();
    if !win::acquire_single_instance(wait) {
        boottrace::mark("ya hay otra copia: se cierra");
        // Ya hay una copia corriendo. Con --settings, le pide abrir los ajustes.
        if args.iter().any(|a| a == "--settings") {
            tray::request_settings();
            return;
        }
        // En Linux el atajo es otra copia que le avisa a esta.
        #[cfg(not(windows))]
        win::single::send(&win::single::Message::from_args(&args));
        return;
    }
    // Con el atajo también se puede abrir Vermar cuando estaba cerrado.
    #[cfg(not(windows))]
    if args.iter().any(|a| a == "--toggle" || a == "--run") {
        win::single::send(&win::single::Message::from_args(&args));
    }
    boottrace::mark("instancia única tomada");
    let (config, config_error) = config::load();
    vermar_core::i18n::set_lang(config.language.resolve());
    autostart::seed_cache(config.start_at_login);
    boottrace::mark("config cargada");
    let usage = usage::Usage::load(config::config_dir().map(|d| d.join("usage.toml")));
    boottrace::mark("historial de uso cargado");

    // El orden importa solo para desempatar resultados con el mismo puntaje.
    let config_file = config::path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let apps_provider = vermar_apps::AppsProvider::new(
        config.apps.folders.clone(),
        config::cache_dir().map(|d| d.join("apps.txt")),
    );
    let apps_control = apps_provider.control();
    let providers: Vec<Box<dyn Provider>> = vec![
        calc_provider(&config),
        Box::new(apps_provider),
        Box::new(vermar_system::SystemProvider::default()),
        Box::new(vermar_system::SettingsPagesProvider),
        Box::new(builtin::BuiltinProvider),
        snippets_provider(&config, &config_file),
        Box::new(vermar_snippets::EmojiProvider::default()),
        web_provider(&config),
    ];
    let mut providers = providers;
    if let Some(dir) = scripts_dir() {
        // Los scripts avisan (fallos, "copiado") con una notificación de la bandeja.
        let notify: vermar_scripts::Notify = Arc::new(|title, body| tray::notify(&title, &body));
        providers.push(Box::new(vermar_scripts::ScriptsProvider::new_async(
            dir, notify,
        )));
    }
    // Se crean aunque estén desactivados: así se pueden activar en vivo.
    let clipboard_provider = vermar_clipboard::ClipboardProvider::start(
        config::cache_dir().map(|d| d.join("clipboard")),
        clipboard_settings(&config),
    );
    let clipboard_control = clipboard_provider.control();
    providers.push(Box::new(clipboard_provider));
    boottrace::mark("proveedores: portapapeles");
    let files_provider = vermar_files::FilesProvider::start(files_settings(&config));
    let files_control = files_provider.control();
    providers.push(Box::new(files_provider));
    providers.push(Box::new(vermar_processes::ProcessesProvider::default()));
    let translate_provider = vermar_translate::TranslateProvider::new();
    let translate_control = translate_provider.control();
    translate_control.set_options(config.translate.clone());
    providers.push(Box::new(translate_provider));
    boottrace::mark("proveedores: traductor");
    // Las extensiones hechas para Raycast: lo que mandan (en otro hilo) se
    // atiende en el bucle de la interfaz.
    let extensions_provider = vermar_extensions::ExtensionsProvider::new();
    let extensions_control = extensions_provider.control();
    extensions_control.set_known_client("spotify-player", &config.spotify.client_id);
    extensions_control.set_waker(|| {
        let _ = slint::invoke_from_event_loop(extensions_ui::pump);
    });
    vermar_extensions::images::on_ready(std::sync::Arc::new(|url: &str| {
        let url = url.to_string();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = APP.with(|a| a.borrow().clone()) {
                app.model.image_ready(&url);
                extensions_ui::image_ready(&app);
                store::image_ready(&app, &url);
            }
        });
    }));
    vermar_extensions::metadata::on_ready(std::sync::Arc::new(|slug: &str| {
        let slug = slug.to_string();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = APP.with(|a| a.borrow().clone()) {
                store::metadata_ready(&app, &slug);
            }
        });
    }));
    providers.push(Box::new(extensions_provider));
    providers.push(Box::new(vermar_editors::EditorsProvider::new_async()));
    let svgl_provider = vermar_svgl::SvglProvider::new(config::cache_dir());
    let svgl_control = svgl_provider.control();
    providers.push(Box::new(svgl_provider));
    let fonts_provider = vermar_fonts::FontsProvider::new(config::cache_dir());
    let fonts_control = fonts_provider.control();
    providers.push(Box::new(fonts_provider));
    let spotify_provider =
        vermar_media::SpotifyProvider::new(config::cache_dir().map(|d| d.join("spotify")))
            .with_settings(|| {
                slint::Timer::single_shot(Duration::ZERO, || {
                    settings::open_page(settings::spotify_page());
                });
            });
    let spotify_control = spotify_provider.control();
    spotify_control.on_notify(|text| tray::notify("Spotify", text));
    providers.push(Box::new(spotify_provider));
    providers.push(Box::new(store::StoreProvider));
    let colors_provider =
        vermar_colors::ColorsProvider::new(config::cache_dir().map(|d| d.join("colors.txt")));
    let colors_control = colors_provider.control();
    colors_control.set_options(config.colors);
    colors_control.on_event(|event| {
        let _ = slint::invoke_from_event_loop(move || on_colors_event(event));
    });
    providers.push(Box::new(colors_provider));
    providers.push(Box::new(vermar_wm::WindowsProvider::new(
        config::cache_dir().map(|d| d.join("ventanas")),
    )));

    // Con los datos y no con la caché: las reuniones guardadas no se regeneran.
    providers.push(Box::new(vermar_zoom::ZoomProvider::new(
        config::config_dir().map(|d| d.join("zoom.bin")),
    )));

    boottrace::mark("proveedores creados");
    select_backend();
    CREATING_LAUNCHER.set(true);
    let ui = Launcher::new().expect("no se pudo crear la ventana");
    CREATING_LAUNCHER.set(false);
    i18n::apply!(ui);
    boottrace::mark("launcher creado");
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    // Escala de la pantalla donde está el mouse (se ajusta en cada apertura).
    let (_, _, scale) = win::placement_near_cursor(WIDTH, HEIGHT);
    let init_logo_scale = scale * config.ui_size.factor();
    theme::set_logos!(ui, init_logo_scale);
    let init_theme = theme::active(&config);
    let icon_cache = Rc::new(icons::IconCache::new(
        config::cache_dir().map(|d| d.join("icons")),
        scale,
        init_theme.dark,
        on_icon_ready,
    ));
    let model = Rc::new(icons::ResultsModel::new(icon_cache.clone()));
    ui.set_results(ModelRc::from(model.clone()));
    let emoji_cache = Rc::new(icons::EmojiCache::new(
        config::cache_dir().map(|d| d.join("emojis")),
        scale,
        on_emoji_ready,
    ));
    let emoji_model = Rc::new(emoji::EmojiGridModel::new(emoji_cache, scale));
    emoji_model.set_svgl(svgl_control.clone());
    emoji_model.set_fonts(fonts_control.clone());
    ui.set_emoji_rows(ModelRc::from(emoji_model.clone()));
    show_emoji_categories(&ui, "");
    ui.set_emoji_category_label(vermar_snippets::EmojiCategory::All.label().into());
    ui.set_emoji_category_icon(emoji_category_icon(vermar_snippets::EmojiCategory::All).into());
    if let Some(err) = &config_error {
        ui.set_hint(err.into());
    }

    let app = Rc::new(App {
        ui: ui.clone_strong(),
        engine: RefCell::new(Engine::new(providers, usage)),
        model,
        emoji_model,
        emoji_category: Cell::new(0),
        logo_category: Cell::new(0),
        spotify_view: Cell::new(None),
        spotify_trail: RefCell::new(Vec::new()),
        home: RefCell::new(None),
        colors_view: Cell::new(None),
        translate_view: Cell::new(None),
        ext_view: Cell::new(false),
        store_view: Cell::new(false),
        logos_view: Cell::new(false),
        collapsed: Cell::new(false),
        action_keys: RefCell::new(Vec::new()),
        action_submenus: RefCell::new(Vec::new()),
        action_styles: RefCell::new(Vec::new()),
        open_submenu: RefCell::new(None),
        logo_actions: RefCell::new((0, Vec::new())),
        font_category: Cell::new(0),
        font_actions: RefCell::new((String::new(), Vec::new())),
        actions: RefCell::new(Vec::new()),
        visible: RefCell::new(false),
        hwnd: RefCell::new(None),
        previous: RefCell::new(None),
        fade: slint::Timer::default(),
        live: slint::Timer::default(),
        live_kind: Cell::new(Live::Off),
        translate: translate_control,
        extensions: extensions_control,
        svgl: svgl_control,
        fonts: fonts_control,
        spotify: spotify_control,
        picker: colors_control,
        media_art: RefCell::new(None),
        media_tags: RefCell::new(Vec::new()),
        toast_id: Cell::new(0),
        opacity: Cell::new((config.opacity * 255.0).round() as u8),
        config: RefCell::new(config.clone()),
        config_file,
        apps: apps_control,
        files: files_control,
        clipboard: clipboard_control,
        icons: icon_cache,
        main_hotkey: RefCell::new(
            std::env::var("VERMAR_HOTKEY").unwrap_or_else(|_| config.hotkey.clone()),
        ),
        hotkey_fallback: RefCell::new(None),
        colors: Cell::new(init_theme.colors),
        theme_anim: slint::Timer::default(),
        size_anim: slint::Timer::default(),
        factor: Cell::new(config.ui_size.factor()),
        logo_scale: Cell::new(init_logo_scale),
        last_dark: Cell::new(init_theme.dark),
        parked: Cell::new(false),
    });
    APP.with(|a| *a.borrow_mut() = Some(app.clone()));

    wire_callbacks(&app);
    boottrace::doing("primera búsqueda");
    refresh_results(&app, "");
    boottrace::mark("primera búsqueda lista");

    // Apenas arranca el bucle de eventos se prepara la ventana (ver
    // `prewarm`) y se hace una búsqueda de prueba (ver `warm_up`), todo
    // invisible. Vermar se anuncia (tecla Windows, ícono de la bandeja)
    // recién cuando la interfaz ya responde bien (ver `ready`): así, si ya ves el
    // ícono, Vermar abre al instante y no se traba al escribir.
    // Con `invoke_from_event_loop` (no con un Timer): desde ahí Slint crea la
    // ventana de Windows en el acto; desde un Timer la deja para más tarde.
    let _ = slint::invoke_from_event_loop(move || {
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        prewarm(&app);
        warm_up(&app);
        boottrace::doing("esperando");
        let icons = app.icons.loaded_flag();
        ready::when_calm(icons, move || go_live(restarting, welcome));
    });
    if args.iter().any(|a| a == "--settings") {
        slint::Timer::single_shot(Duration::from_millis(300), settings::open);
    }

    // La tecla Windows que llega a una ventana de Vermar en vez de al gancho.
    hotkey::install_window_fallback();

    // Lo que no depende de los proveedores: tema, bandeja, inicio con
    // Windows, ocultos/alias y atajos por resultado.
    boottrace::doing("aplicar ajustes (tema, inicio con Windows…)");
    live::apply_all(&app);
    boottrace::mark("ajustes aplicados");
    show_menu(&app, "");
    // Cambios en config.toml (de la ventana de ajustes o a mano).
    if let Some(dir) = config::config_dir() {
        watch::spawn(dir, live::on_file_changed);
    }

    boottrace::doing("esperando");
    boottrace::watch_event_loop();
    // Sigue corriendo aunque no haya ventanas visibles.
    slint::run_event_loop_until_quit().expect("el bucle de eventos falló");
    notes::save_before_exit();
    tray::remove();
}

fn calc_provider(config: &config::Config) -> Box<dyn Provider> {
    Box::new(vermar_calc::CalcProvider::new(
        config::cache_dir().map(|d| d.join("rates.json")),
        &config.base_currency,
    ))
}

fn web_provider(config: &config::Config) -> Box<dyn Provider> {
    let engines = config
        .web_search
        .iter()
        .map(|(prefix, e)| vermar_web::Engine {
            prefix: prefix.clone(),
            name: e.name.clone(),
            url: e.url.clone(),
        })
        .collect();
    Box::new(vermar_web::WebProvider::new(engines))
}

fn snippets_provider(config: &config::Config, config_file: &str) -> Box<dyn Provider> {
    Box::new(vermar_snippets::SnippetsProvider::new(
        config
            .snippets
            .iter()
            .map(|(keyword, text)| vermar_snippets::Snippet {
                keyword: keyword.clone(),
                text: text.clone(),
            })
            .collect(),
        config_file.to_string(),
    ))
}

/// Rehace los proveedores que dependen de config.toml (tras un cambio).
fn rebuild_providers(app: &App, config: &config::Config) {
    let mut engine = app.engine.borrow_mut();
    engine.replace_provider(calc_provider(config));
    engine.replace_provider(web_provider(config));
    engine.replace_provider(snippets_provider(config, &app.config_file));
    drop(engine);
    app.apps.set_folders(config.apps.folders.clone());
    app.files.set_settings(files_settings(config));
    app.clipboard.set_settings(clipboard_settings(config));
}

fn files_settings(config: &config::Config) -> vermar_files::FilesSettings {
    vermar_files::FilesSettings {
        // Apagada en Ajustes: el índice se suelta.
        enabled: config.files.enabled && tools::is_active(config, "files"),
        extra: config.files.folders.clone(),
        ignore: config.files.ignore.clone(),
        max_files: config.files.max_files,
    }
}

fn clipboard_settings(config: &config::Config) -> vermar_clipboard::ClipboardSettings {
    vermar_clipboard::ClipboardSettings {
        // Apagado en Ajustes: deja de guardar lo que copias.
        enabled: config.clipboard.enabled && tools::is_active(config, "clipboard"),
        max_items: config.clipboard.max_items,
        ignore_apps: config.clipboard.ignore_apps.clone(),
    }
}

/// Pone el tema que corresponde (según config.toml y el modo de Windows) en
/// el launcher y en la ventana de ajustes. Con `animate`, los colores pasan
/// del tema anterior al nuevo en 180 ms.
fn apply_theme(app: &App, animate: bool) {
    let def = theme::active(&app.config.borrow());
    app.last_dark.set(def.dark);
    // Los logos de SVGL se muestran en la variante que contrasta con el tema.
    app.svgl.set_dark(def.dark);
    vermar_extensions::tree::set_light(!def.dark);
    app.fonts.set_dark(def.dark);
    app.ui.invoke_set_dark(def.dark);
    app.model.set_dark(def.dark);
    settings::set_dark(def.dark);
    notes::set_dark(def.dark);
    let from = app.colors.get();
    let to = def.colors;
    app.theme_anim.stop();
    if !animate || from == to {
        set_colors(app, to);
        return;
    }
    let start = Instant::now();
    const DURATION: f32 = 0.18;
    app.theme_anim.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(16),
        move || {
            let Some(app) = APP.with(|a| a.borrow().clone()) else {
                return;
            };
            let t = (start.elapsed().as_secs_f32() / DURATION).min(1.0);
            // "Ease-in-out": suave al empezar y al terminar.
            let eased = t * t * (3.0 - 2.0 * t);
            set_colors(&app, from.lerp(&to, eased));
            if t >= 1.0 {
                app.theme_anim.stop();
            }
        },
    );
}

/// Colores en las dos ventanas (la de ajustes, si está abierta).
fn set_colors(app: &App, colors: theme::Colors) {
    app.colors.set(colors);
    theme::set_colors!(app.ui, colors);
    settings::set_colors(colors);
    welcome::set_colors(colors);
    notes::set_colors(colors);
}

/// Ubica el launcher centrado en su pantalla con el tamaño de la interfaz
/// `factor`. Devuelve la escala final (pantalla × factor).
fn place(app: &App, factor: f32, near_cursor: bool) -> f32 {
    let (w, h) = (WIDTH * factor, HEIGHT * factor);
    let hwnd = *app.hwnd.borrow();
    let (x, y, monitor_scale) = match hwnd.filter(|_| !near_cursor) {
        Some(h_) => win::placement_on_window_monitor(h_, w, h),
        None => win::placement_near_cursor(w, h),
    };
    let scale = monitor_scale * factor;
    if (app.ui.window().scale_factor() - scale).abs() > 0.001 {
        app.ui
            .window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
    }
    // La ventana crece o se achica con el tamaño de la interfaz. Solo se toca
    // si cambia: cada cambio le cuesta a Windows un mensaje y un redibujo.
    let height = if app.collapsed.get() {
        COMPACT_HEIGHT
    } else {
        HEIGHT
    };
    let size = slint::PhysicalSize::new(
        (WIDTH * scale).round() as u32,
        (height * scale).round() as u32,
    );
    if app.ui.window().size() != size {
        app.ui.window().set_size(size);
    }
    let position = slint::PhysicalPosition::new(x, y);
    if app.ui.window().position() != position {
        app.ui.window().set_position(position);
    }
    // `set_size` le suma una barra de título que esta ventana no tiene, y
    // queda más alta que el diseño (sobra espacio debajo de la barra de
    // abajo). Se fija el rectángulo exacto con Windows.
    if let Some(h_) = hwnd {
        win::set_rect(h_, x, y, size.width as i32, size.height as i32);
    }
    app.factor.set(factor);
    scale
}

/// Cambia el tamaño de la interfaz. Con el launcher abierto, crece o se
/// achica de a poco (150 ms), siempre centrado; si no, se aplica al abrirlo.
fn animate_size(app: &App, to: f32) {
    app.size_anim.stop();
    let from = app.factor.get();
    if !*app.visible.borrow() || (from - to).abs() < 0.001 {
        return;
    }
    let start = Instant::now();
    const DURATION: f32 = 0.15;
    app.size_anim.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(16),
        move || {
            let Some(app) = APP.with(|a| a.borrow().clone()) else {
                return;
            };
            let t = (start.elapsed().as_secs_f32() / DURATION).min(1.0);
            let eased = 1.0 - (1.0 - t).powi(3);
            let scale = place(&app, from + (to - from) * eased, false);
            if t >= 1.0 {
                app.size_anim.stop();
                // Íconos y logo al tamaño exacto en píxeles de la escala final.
                app.model.set_scale(scale);
                app.emoji_model.set_scale(scale);
                sync_logos(&app, scale);
            }
        },
    );
}

/// `%APPDATA%\vermar\scripts`.
fn scripts_dir() -> Option<std::path::PathBuf> {
    config::config_dir().map(|d| d.join("scripts"))
}

fn on_tray_event(event: tray::TrayEvent) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let result = match event {
        tray::TrayEvent::Menu(x, y) => {
            traymenu::open((x, y));
            Ok(())
        }
        tray::TrayEvent::Open => {
            win::leave_taskbar();
            if !*app.visible.borrow() {
                show(&app, None);
            }
            Ok(())
        }
        tray::TrayEvent::Settings => {
            settings::open();
            Ok(())
        }
        tray::TrayEvent::PickColor => {
            app.picker.pick_now();
            Ok(())
        }
        tray::TrayEvent::CopyColor(rgb) => {
            app.picker.copy_from_tray(rgb);
            Ok(())
        }
        tray::TrayEvent::FavoriteColors => {
            let query = format!("{} ", vermar_colors::View::Favorites.prefix());
            handle_outcome(&app, Ok(Outcome::SetQuery(query)));
            Ok(())
        }
        tray::TrayEvent::Spotify(vermar_media::menu::SETTINGS) => {
            settings::open_page(settings::spotify_page());
            Ok(())
        }
        tray::TrayEvent::Spotify(id) => match app.spotify.menu_run(id) {
            Ok(outcome @ Outcome::SetQuery(_)) => {
                handle_outcome(&app, Ok(outcome));
                Ok(())
            }
            result => result.map(|_| ()),
        },
        tray::TrayEvent::ScriptsFolder => match scripts_dir() {
            Some(dir) => {
                let _ = std::fs::create_dir_all(&dir);
                actions::open(&dir.to_string_lossy())
            }
            None => Err(vermar_core::t("no se encontró %APPDATA%", "%APPDATA% not found").into()),
        },
        tray::TrayEvent::Tool(key) => {
            let result = app.engine.borrow_mut().run_key(key);
            handle_outcome(&app, result);
            Ok(())
        }
        tray::TrayEvent::Quit => {
            let _ = slint::quit_event_loop();
            Ok(())
        }
    };
    if let Err(e) = result {
        tray::notify("Vermar", &e);
    }
}

fn on_hotkey_event(event: hotkey::Event) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    match event {
        hotkey::Event::Hotkey(pressed_at) => {
            debug_log("atajo");
            boottrace::mark(&format!(
                "atajo (llegó a la interfaz {:.0} ms después)",
                pressed_at.elapsed().as_secs_f64() * 1000.0
            ));
            if *app.visible.borrow() {
                hide(&app);
            } else {
                show(&app, Some(pressed_at));
            }
        }
        hotkey::Event::Item(key) => {
            // Atajo de un resultado: se ejecuta sin abrir el launcher.
            let current = win::foreground_window();
            if current.is_some() && current != *app.hwnd.borrow() {
                *app.previous.borrow_mut() = current;
            }
            let result = app.engine.borrow_mut().run_key(&key);
            // El volumen se oye: con el launcher cerrado no se abre a decirlo.
            if key.starts_with("system:")
                && matches!(result, Ok(Outcome::Message(_) | Outcome::Refresh(_)))
                && !*app.visible.borrow()
            {
                return;
            }
            handle_outcome(&app, result);
        }
        hotkey::Event::MainRegistered(Ok(())) => {
            // El atajo nuevo quedó activo (y el viejo, liberado).
            app.hotkey_fallback.borrow_mut().take();
            settings::refresh();
        }
        hotkey::Event::MainRegistered(Err(e)) => live::hotkey_failed(&app, &e),
        hotkey::Event::ForegroundChanged(hwnd) => {
            win::note_foreground(hwnd);
            // Si el usuario hace clic en otra ventana, nos ocultamos (como
            // Raycast). La ventana de ajustes no cuenta: así se ven los cambios
            // en el launcher mientras los haces.
            let ours = app.hwnd.borrow().map(|h| h.0 as isize);
            let settings = settings::hwnd().map(|h| h.0 as isize);
            debug_log(&format!("foreground: {hwnd:#x} (nuestra: {ours:x?})"));
            // Con la lupa sobre "Rueda de colores" tampoco: se elige de ahí.
            let wheel = app.colors_view.get() == Some(vermar_colors::View::Wheel)
                && app.picker.wheel_open();
            if *app.visible.borrow()
                && ours != Some(hwnd)
                && settings != Some(hwnd)
                && hwnd != 0
                && !wheel
                && !ext_form::dialog_open()
            {
                hide(&app);
            }
        }
    }
}

fn show(app: &App, pressed_at: Option<Instant>) {
    // Antes de tomar el foco, recordamos quién lo tenía (para pegar ahí).
    let current = win::foreground_window();
    if current.is_some() && current != *app.hwnd.borrow() {
        *app.previous.borrow_mut() = current;
    }
    boottrace::doing("abrir: avisar a los proveedores");
    app.engine.borrow_mut().on_show();
    boottrace::doing("abrir: buscar");
    // La lista se reconstruye al abrir (al cerrar se vacía para liberar los íconos).
    let current_query = app.ui.get_query();
    refresh_results(app, &current_query);
    // Si se estaba desvaneciendo al cerrar, se cancela y arranca invisible.
    // winit vuelve a poner sus estilos al mostrar la ventana (y borra el de
    // "ventana en capas"), así que el estilo se aplica antes y después de mostrar.
    app.fade.stop();
    // ¿Estaba guardada (invisible pero creada)? Entonces no hace falta
    // mostrarla con Windows: basta con hacerla visible otra vez.
    let parked = app.parked.replace(false);
    if !parked && let Some(h) = *app.hwnd.borrow() {
        win::style_as_popup(h);
    }
    // Tamaño de la interfaz: se multiplica la escala de la pantalla donde
    // está el mouse.
    app.size_anim.stop();
    let factor = app.config.borrow().ui_size.factor();
    let scale = place(app, factor, true);
    // Con "seguir al sistema", el tema se vuelve a mirar en cada apertura,
    // pero solo se reaplica si Windows realmente cambió de claro a oscuro.
    if app.config.borrow().theme == config::Theme::System
        && live::dark_mode(config::Theme::System) != app.last_dark.get()
    {
        apply_theme(app, false);
    }
    // Íconos y logo al tamaño exacto en píxeles de esta pantalla (125 %, 150 %…).
    app.model.set_scale(scale);
    app.emoji_model.set_scale(scale);
    sync_logos(app, scale);
    boottrace::doing("abrir: mostrar la ventana");
    if !parked {
        let _ = app.ui.show();
        // Al crear el HWND por primera vez, winit restaura el tamaño/escala del
        // monitor; reaplicamos factor para que ui_size (small/large) se respete.
        let scale = place(app, factor, true);
        app.model.set_scale(scale);
        app.emoji_model.set_scale(scale);
        sync_logos(app, scale);
    }
    // El HWND puede cambiar si el sistema de ventanas recrea la ventana, así
    // que lo volvemos a leer en cada apertura.
    let hwnd = win::hwnd_of(app.ui.window());
    if let Some(h) = hwnd
        && !win::is_layered(h)
    {
        win::style_as_popup(h);
    }
    // Recién mostrada por winit (la primera vez, o después de ocultarla de
    // verdad): Windows ya le puso un botón en la barra de tareas, que se
    // quedaría ahí mientras está guardada.
    if !parked && let Some(h) = hwnd {
        win::drop_taskbar_button(h);
    }
    if hwnd != *app.hwnd.borrow() {
        debug_log(&format!(
            "HWND cambió: {:?} -> {:?}",
            app.hwnd.borrow(),
            hwnd
        ));
        *app.hwnd.borrow_mut() = hwnd;
        // En Linux, una ventana nueva la acomoda el escritorio donde quiere.
        if cfg!(not(windows)) {
            place(app, factor, true);
        }
    }
    if let Some(h) = hwnd {
        win::set_click_through(h, false);
        // Si Windows no le dio el foco a la ventana guardada (a veces lo
        // niega), se muestra de nuevo de la forma normal, que sí lo toma.
        boottrace::doing("abrir: tomar el foco");
        let focused = win::focus(h);
        boottrace::mark(&format!(
            "abrir: foco {}",
            if focused { "tomado" } else { "NEGADO" }
        ));
        if !focused {
            debug_log("foco negado");
        }
        if !focused && parked {
            debug_log("foco negado: se muestra de la forma normal");
            let _ = app.ui.hide();
            let _ = app.ui.show();
            win::style_as_popup(h);
            win::set_alpha(h, 0);
            win::drop_taskbar_button(h);
            win::focus(h);
        }
    }
    boottrace::doing("abrir: dibujar");
    app.ui.invoke_reset_view();
    *app.visible.borrow_mut() = true;
    debug_log("show");
    boottrace::mark("abrir: listo");
    boottrace::doing("esperando");
    fade(app, true);
    if let Some(news) = update::take_news() {
        toast(app, Toast::Success, news);
    }

    // Medición del tiempo de apertura: tiempo desde el atajo hasta que el
    // bucle de eventos terminó de procesar el show (incluye el primer dibujo).
    if let Some(t0) = pressed_at
        && bench_enabled()
    {
        slint::Timer::single_shot(Duration::ZERO, move || {
            log(&format!(
                "apertura: {:.1} ms",
                t0.elapsed().as_secs_f64() * 1000.0
            ));
        });
    }
}

fn hide(app: &App) {
    *app.visible.borrow_mut() = false;
    clear_toast(app);
    if app.ui.get_detail_open() {
        app.ui.set_detail_open(false);
        store::detail_closed();
    }
    debug_log("hide");
    if app.hwnd.borrow().is_some() {
        fade(app, false); // desaparece y se guarda
    } else {
        let _ = app.ui.hide();
        app.model.clear();
        app.emoji_model.clear();
    }
}

/// Guarda la ventana ya desvanecida: queda creada y dibujada, invisible y
/// sin recibir clics. Si todavía tiene el foco (Esc, Enter), se lo devuelve a
/// la ventana de antes; si esa ya no existe, la oculta de verdad (Windows
/// elige a quién darle el foco) y la próxima apertura la vuelve a mostrar.
fn park(app: &App) {
    let Some(h) = *app.hwnd.borrow() else {
        let _ = app.ui.hide();
        app.model.clear();
        app.emoji_model.clear();
        return;
    };
    if cfg!(not(windows)) {
        // El escritorio le devuelve el foco a la ventana de antes.
        let _ = app.ui.hide();
        app.model.clear();
        app.emoji_model.clear();
        return;
    }
    win::set_alpha(h, 0);
    win::set_click_through(h, true);
    if win::foreground_window() == Some(h) {
        let restored = app.previous.borrow().is_some_and(win::restore_focus);
        if !restored {
            let _ = app.ui.hide();
            app.model.clear();
            app.emoji_model.clear();
            return;
        }
    }
    app.model.clear();
    app.emoji_model.clear();
    app.parked.set(true);
}

/// Muestra u oculta la ventana sin animación, como Raycast: al abrir se ve
/// entera apenas está lista (antes aparecía con un fundido de 60 ms y se
/// sentía más lenta); al cerrar desaparece de inmediato y se guarda (ver
/// [`park`]). Windows aplica la opacidad al componer la pantalla, así que no
/// se redibuja nada.
fn fade(app: &App, appearing: bool) {
    let Some(hwnd) = *app.hwnd.borrow() else {
        return;
    };
    app.fade.stop();
    if appearing {
        // Justo después de este evento, cuando Slint ya dibujó la lista
        // nueva: así no se alcanza a ver la de la vez anterior.
        let opacity = app.opacity.get();
        slint::Timer::single_shot(Duration::ZERO, move || {
            if APP.with(|a| a.borrow().as_ref().is_some_and(|app| *app.visible.borrow())) {
                win::set_alpha(hwnd, opacity);
            }
        });
    } else {
        win::set_alpha(hwnd, 0);
        park(app);
    }
}

/// ¿Se arrancó con `VERMAR_BENCH=1`? (activa mediciones y registros).
fn bench_enabled() -> bool {
    std::env::var_os("VERMAR_BENCH").is_some()
}

fn debug_log(line: &str) {
    if bench_enabled() {
        log(line);
    }
}

fn wire_callbacks(app: &Rc<App>) {
    // Cada closure guarda su propia copia del `Rc` (barata: solo suma un contador).
    let a = app.clone();
    app.ui.on_query_edited(move |text: SharedString| {
        // Solo el largo (no lo que escribes) en el registro de arranque.
        boottrace::mark(&format!("escribir ({} letras)", text.chars().count()));
        let before = boottrace::doing("escribir");
        // Escribir vuelve de la página de detalle a la lista.
        if a.ui.get_detail_open() {
            a.ui.set_detail_open(false);
            store::detail_closed();
        }
        // Se borró o cambió lo que puso la opción: ya no se está en ella.
        if !in_view(&a) && !text.starts_with(a.ui.get_option_prefix().as_str()) {
            forget_home(&a);
        }
        refresh_results(&a, &text);
        boottrace::doing(before);
    });

    app.ui.on_detail_activate(store::detail_activate);
    app.ui.on_detail_closed(store::detail_closed);
    let a = app.clone();
    app.ui.on_open_url(move |url: SharedString| {
        if !url.is_empty()
            && let Err(e) = actions::open(url.as_str())
        {
            toast(&a, Toast::Failure, e);
        }
    });

    let a = app.clone();
    app.ui.on_activate(move |index| run(&a, index, 0));
    let a = app.clone();
    app.ui.on_activate_with(move |index, text| {
        if index >= 0 {
            let result = a.engine.borrow_mut().activate_with(index as usize, &text);
            handle_outcome(&a, result);
        }
    });

    let a = app.clone();
    app.ui
        .on_run_action(move |index, action| run(&a, index, action));

    // Diálogo de confirmación (Apagar, Reiniciar…): Slint ya lo cerró.
    let a = app.clone();
    app.ui.on_confirm_accepted(move || {
        if extensions_ui::confirmed(&a, true) {
            return;
        }
        let result = a.engine.borrow_mut().confirm();
        handle_outcome(&a, result);
    });
    let a = app.clone();
    app.ui
        .on_confirm_cancelled(move || {
            if !extensions_ui::confirmed(&a, false) {
                a.engine.borrow_mut().cancel_confirm();
            }
        });

    let a = app.clone();
    app.ui.on_open_actions(move |index| {
        a.action_keys.borrow_mut().clear();
        a.action_submenus.borrow_mut().clear();
        a.action_styles.borrow_mut().clear();
        // En la cuadrícula de colores, `index` es la muestra: se usan las
        // acciones de su resultado.
        let index = match a.emoji_model.swatch(index.max(0) as usize) {
            Some(swatch) if a.ui.get_emoji_mode() => {
                let engine = a.engine.borrow();
                *a.actions.borrow_mut() = engine.action_labels(swatch.index);
                *a.action_keys.borrow_mut() = engine.action_shortcuts(swatch.index);
                *a.action_submenus.borrow_mut() = engine.action_submenus(swatch.index);
                *a.action_styles.borrow_mut() = engine.action_styles(swatch.index);
                drop(engine);
                show_actions(&a, "");
                return;
            }
            _ => index,
        };
        if a.ui.get_emoji_mode()
            && let Some(logo) = a.emoji_model.logo(index.max(0) as usize)
        {
            let actions = a.svgl.actions(logo.id);
            *a.actions.borrow_mut() = actions.iter().map(|(label, _)| label.clone()).collect();
            *a.action_styles.borrow_mut() = actions
                .iter()
                .map(|(_, kind)| logo_action_style(*kind))
                .collect();
            *a.logo_actions.borrow_mut() = (logo.id, actions.into_iter().map(|(_, k)| k).collect());
            show_actions(&a, "");
            return;
        }
        if a.ui.get_emoji_mode()
            && let Some(font) = a.emoji_model.font(index.max(0) as usize)
        {
            let actions = a.fonts.actions(&font.family);
            *a.actions.borrow_mut() = actions.iter().map(|(label, _)| label.clone()).collect();
            *a.action_styles.borrow_mut() = actions
                .iter()
                .map(|(_, kind)| font_action_style(*kind))
                .collect();
            *a.font_actions.borrow_mut() = (
                font.family.clone(),
                actions.into_iter().map(|(_, k)| k).collect(),
            );
            show_actions(&a, "");
            return;
        }
        if a.ui.get_emoji_mode() {
            *a.actions.borrow_mut() = vec![
                vermar_core::t("Pegar", "Paste").into(),
                vermar_core::t("Copiar", "Copy").into(),
            ];
            *a.action_styles.borrow_mut() = vec![
                vermar_core::ActionStyle::new("clipboard", 0),
                vermar_core::ActionStyle::new("clipboard", 1),
            ];
            show_actions(&a, "");
            return;
        }
        let engine = a.engine.borrow();
        *a.actions.borrow_mut() = engine.action_labels(index as usize);
        *a.action_keys.borrow_mut() = engine.action_shortcuts(index as usize);
        *a.action_submenus.borrow_mut() = engine.action_submenus(index as usize);
        *a.action_styles.borrow_mut() = engine.action_styles(index as usize);
        drop(engine);
        show_actions(&a, "");
    });

    let a = app.clone();
    app.ui.on_open_submenu(move |index| {
        let submenu = usize::try_from(index)
            .ok()
            .and_then(|i| a.action_submenus.borrow().get(i).cloned().flatten())
            .map(|s| s.title);
        a.ui.set_actions_submenu(submenu.as_deref().unwrap_or("").into());
        *a.open_submenu.borrow_mut() = submenu;
        show_action_rows(&a, "");
    });

    let a = app.clone();
    app.ui
        .on_actions_filter_edited(move |text| show_action_rows(&a, &text));

    let a = app.clone();
    app.ui.on_dismiss(move || hide(&a));

    let a = app.clone();
    app.ui.on_open_settings(move || {
        hide(&a);
        slint::Timer::single_shot(Duration::ZERO, settings::open);
    });

    let a = app.clone();
    app.ui
        .on_menu_filter_edited(move |text| show_menu(&a, &text));

    let a = app.clone();
    app.ui.on_menu_run(move |index| run_menu(&a, index));

    let a = app.clone();
    app.ui.on_emoji_move(move |dx, dy| {
        let cur = a.ui.get_emoji_selected().max(0) as usize;
        let next = a.emoji_model.move_selection(cur, dx, dy);
        update_emoji_selection(&a, next, true);
    });

    let a = app.clone();
    app.ui.on_emoji_select(move |index| {
        if index >= 0 {
            update_emoji_selection(&a, index as usize, false);
        }
    });

    let a = app.clone();
    app.ui.on_emoji_activate(move |index, action| {
        if let Some(swatch) = a.emoji_model.swatch(index.max(0) as usize) {
            run(&a, swatch.index as i32, action);
            return;
        }
        if let Some(logo) = a.emoji_model.logo(index.max(0) as usize) {
            run_logo_action(&a, &logo, action.max(0) as usize);
            return;
        }
        if let Some(font) = a.emoji_model.font(index.max(0) as usize) {
            run_font_action(&a, &font.family, action.max(0) as usize);
            return;
        }
        let Some(entry) = a.emoji_model.entry(index.max(0) as usize) else {
            return;
        };
        let outcome = match vermar_clipboard::set_text(entry.emoji) {
            Ok(()) => {
                a.engine
                    .borrow_mut()
                    .record_usage(&format!("emoji:{}", entry.emoji));
                if action == 0 {
                    Ok(Outcome::Paste)
                } else {
                    Ok(Outcome::Hide)
                }
            }
            Err(e) => Err(e),
        };
        handle_outcome(&a, outcome);
    });

    let a = app.clone();
    app.ui.on_emoji_category_changed(move |idx| {
        let idx = idx.max(0) as usize;
        if ext_form::picked(&a, idx) {
            return;
        }
        if a.ext_view.get() {
            extensions_ui::picked(&a, idx);
            return;
        }
        if a.translate_view.get().is_some() {
            translate_ui::picked(&a, idx);
            return;
        }
        a.ui.invoke_scroll_to_top();
        if let Some(view) = a.colors_view.get() {
            view.set_filter(idx);
            let text = a.ui.get_query();
            refresh_results(&a, &text);
            if view == vermar_colors::View::Organize && idx == 1 {
                a.ui.set_hint(
                    vermar_core::t(
                        "Ctrl+S selecciona un color; Ctrl+K, qué hacer con los seleccionados",
                        "Ctrl+S selects a color; Ctrl+K shows actions for selected colors",
                    )
                    .into(),
                );
            }
            return;
        }
        if let Some(view) = a.spotify_view.get() {
            view.set_filter(idx);
            let text = a.ui.get_query();
            refresh_results(&a, &text);
            return;
        }
        if a.ui.get_store_mode() {
            store::set_filter(idx);
            let text = a.ui.get_query();
            refresh_results(&a, &text);
            return;
        }
        if a.ui.get_grid_kind() == "logos" {
            a.logo_category.set(idx);
            let text = a.ui.get_query();
            refresh_results(&a, &text);
            return;
        }
        if a.ui.get_grid_kind() == "fonts" {
            a.font_category.set(idx);
            let text = a.ui.get_query();
            refresh_results(&a, &text);
            return;
        }
        a.emoji_category.set(idx);
        let cat = vermar_snippets::EmojiCategory::ALL
            .get(idx)
            .copied()
            .unwrap_or(vermar_snippets::EmojiCategory::All);
        a.ui.set_emoji_category_label(cat.label().into());
        a.ui.set_emoji_category_icon(emoji_category_icon(cat).into());
        let text = a.ui.get_query();
        refresh_results(&a, &text);
    });

    let a = app.clone();
    app.ui.on_emoji_category_filter_edited(move |text| {
        if ext_form::show_choices(&a, &text) {
        } else if a.ext_view.get() {
            extensions_ui::show_filters(&a, &text);
        } else if a.translate_view.get().is_some() {
            translate_ui::show_filters(&a, &text);
        } else if let Some(view) = a.colors_view.get() {
            show_colors_filters(&a, view, &text);
        } else if let Some(view) = a.spotify_view.get() {
            show_spotify_filters(&a, view, &text);
        } else if a.ui.get_store_mode() {
            a.ui.set_emoji_categories(store::filter_rows(&text));
        } else if a.ui.get_grid_kind() == "logos" {
            show_logo_filters(&a, &text);
        } else if a.ui.get_grid_kind() == "fonts" {
            show_font_filters(&a, &text);
        } else {
            show_emoji_categories(&a.ui, &text);
        }
    });

    let a = app.clone();
    app.ui.on_key_shortcut(move |combo| {
        let index = if a.ui.get_emoji_mode() {
            match a
                .emoji_model
                .swatch(a.ui.get_emoji_selected().max(0) as usize)
            {
                Some(swatch) => swatch.index as i32,
                None => return false,
            }
        } else {
            a.ui.get_selected()
        };
        if index < 0 {
            return false;
        }
        // El atajo de un submenú lo abre en el panel.
        let submenu = a
            .engine
            .borrow()
            .action_submenus(index as usize)
            .iter()
            .position(|s| {
                s.as_ref().is_some_and(|s| {
                    !s.shortcut.is_empty() && s.shortcut.eq_ignore_ascii_case(&combo)
                })
            });
        if let Some(first) = submenu {
            a.ui.invoke_open_actions_panel();
            a.ui.invoke_enter_submenu(first as i32);
            return true;
        }
        let keys = a.engine.borrow().action_shortcuts(index as usize);
        let Some(action) = keys
            .iter()
            .position(|k| !k.is_empty() && k.eq_ignore_ascii_case(&combo))
        else {
            return false;
        };
        a.ui.set_actions_open(false);
        run(&a, index, action as i32);
        true
    });

    let a = app.clone();
    app.ui.on_emoji_exit(move || {
        // En una extensión, Esc vuelve a su vista anterior, si hay.
        if extensions_ui::back(&a) {
            return;
        }
        // Desde "Editar nombre" o un grupo se vuelve a Organizar colores (como
        // los formularios de Raycast); desde las otras vistas, al inicio.
        if a.colors_view
            .get()
            .is_some_and(vermar_colors::View::is_form)
        {
            let back = format!("{} ", vermar_colors::View::Organize.prefix());
            handle_outcome(&a, Ok(Outcome::SetQuery(back)));
            return;
        }
        if spotify_back(&a) {
            return;
        }
        vermar_colors::View::Organize.set_filter(0);
        set_colors_view(&a, None);
        set_spotify_view(&a, None);
        translate_ui::set_view(&a, None);
        extensions_ui::set_view(&a, false);
        a.store_view.set(false);
        a.logos_view.set(false);
        store::set_filter(0);
        a.emoji_category.set(0);
        a.logo_category.set(0);
        a.font_category.set(0);
        a.ui.set_emoji_category(0);
        a.ui.set_emoji_category_label(vermar_snippets::EmojiCategory::All.label().into());
        a.ui.set_emoji_category_icon(
            emoji_category_icon(vermar_snippets::EmojiCategory::All).into(),
        );
        restore_home(&a);
    });

    let a = app.clone();
    app.ui.on_toast_dismiss(move || clear_toast(&a));

    let a = app.clone();
    app.ui.on_category_closed(move || {
        ext_form::picker_closed(&a);
        translate_ui::picker_closed(&a);
    });
    extensions_ui::connect(app);
    ext_form::connect(app);

    let a = app.clone();
    app.ui.on_form_edited(move |text| translate_ui::form_edited(&a, &text));

    let a = app.clone();
    app.ui.on_form_pick(move |which| {
        let what = match which {
            0 => vermar_translate::app::PICK_FROM,
            _ => vermar_translate::app::PICK_TO,
        };
        translate_ui::run(&a, what);
    });

    let a = app.clone();
    app.ui.on_media_command(move |cmd| {
        let np = a.spotify.now();
        match cmd.as_str() {
            "open" => {
                if actions::open("spotify:").is_ok() {
                    hide(&a);
                }
            }
            "playpause" => a.spotify.send(vermar_media::Command::PlayPause),
            "next" => a.spotify.send(vermar_media::Command::Next),
            "previous" => a.spotify.send(vermar_media::Command::Previous),
            "shuffle" => {
                if let Some(on) = np.shuffle {
                    a.spotify.send(vermar_media::Command::Shuffle(!on));
                }
            }
            "repeat" => {
                if let Some(r) = np.repeat {
                    a.spotify.send(vermar_media::Command::Repeat(r.next()));
                }
            }
            _ => {}
        }
    });
}

/// Acciones del menú de Vermar (botón de tres líneas): (ES, EN, ícono, modificador, tecla, grupo, destructiva).
const MENU: [(&str, &str, &str, &str, &str, u8, bool); 6] = [
    ("Ajustes", "Settings", "sliders", "Ctrl", ",", 0, false),
    ("Configuración inicial", "Welcome Setup", "check", "", "", 0, false),
    ("Acerca de Vermar", "About Vermar", "info", "", "", 0, false),
    ("Abrir carpeta de configuración", "Open Config Folder", "folder", "", "", 1, false),
    ("Recargar Vermar", "Reload Vermar", "reset", "", "", 1, false),
    ("Salir de Vermar", "Quit Vermar", "logout", "", "", 2, true),
];

/// Llena el menú de Vermar con las acciones que coinciden con `filter`.
fn show_menu(app: &App, filter: &str) {
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let mut last_group: Option<u8> = None;
    let rows: Vec<ActionRow> = MENU
        .iter()
        .enumerate()
        .filter(|(_, (es, en, _, _, _, _, _))| {
            filter.is_empty() || fuzzy.best_score([*es, *en]).is_some()
        })
        .map(|(i, (es, en, icon, modifier, key, group, destructive))| {
            let separator_before = last_group.is_some_and(|g| g != *group);
            last_group = Some(*group);
            ActionRow {
                label: vermar_core::t(es, en).into(),
                icon: (*icon).into(),
                modifier: (*modifier).into(),
                modifier2: SharedString::new(),
                key: (*key).into(),
                index: i as i32,
                separator_before,
                destructive: *destructive,
                ..Default::default()
            }
        })
        .collect();
    app.ui.set_menu_items(ModelRc::new(VecModel::from(rows)));
}

/// Ejecuta la acción `index` de [`MENU`].
fn run_menu(app: &App, index: i32) {
    let result = match index {
        0 => {
            hide(app);
            slint::Timer::single_shot(Duration::ZERO, settings::open);
            Ok(())
        }
        1 => {
            hide(app);
            slint::Timer::single_shot(Duration::ZERO, welcome::open);
            Ok(())
        }
        2 => {
            hide(app);
            slint::Timer::single_shot(Duration::ZERO, || settings::open_page(settings::ABOUT_PAGE));
            Ok(())
        }
        3 => match config::config_dir() {
            Some(dir) => {
                hide(app);
                actions::open(&dir.to_string_lossy())
            }
            None => Err(vermar_core::t("no se encontró %APPDATA%", "%APPDATA% not found").into()),
        },
        4 => reload(),
        5 => {
            let _ = slint::quit_event_loop();
            Ok(())
        }
        _ => Ok(()),
    };
    if let Err(e) = result {
        toast(app, Toast::Failure, e);
    }
}

/// "Recargar Vermar": arranca una copia nueva (que espera a que esta suelte
/// el atajo) y cierra esta.
fn reload() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .arg("--restart")
        .spawn()
        .map_err(|e| {
            if vermar_core::i18n::is_en() {
                format!("couldn't restart: {e}")
            } else {
                format!("no se pudo arrancar de nuevo: {e}")
            }
        })?;
    let _ = slint::quit_event_loop();
    Ok(())
}

fn run(app: &App, index: i32, action: i32) {
    if index < 0 || action < 0 {
        return;
    }
    let result = app
        .engine
        .borrow_mut()
        .activate(index as usize, action as usize);
    handle_outcome(app, result);
}

/// Abre el launcher en la Tienda, en la página de la herramienta `index`
/// («Ver en la Tienda» del menú ⋯ de Ajustes).
pub fn open_store_page(index: usize) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    handle_outcome(&app, Ok(Outcome::SetQuery(format!("{} ", store::PREFIX))));
    store::show_details(index);
}

/// Lo mismo, para la extensión de Raycast `slug`.
pub fn open_store_extension(slug: &str) {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    handle_outcome(&app, Ok(Outcome::SetQuery(format!("{} ", store::PREFIX))));
    store::show_ext_details(slug);
}

/// Los avisos de la barra de abajo, como los de Raycast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Toast {
    /// Salió bien: un punto verde.
    Success,
    /// Va en camino: un anillo que gira, hasta que llegue otro aviso.
    Working,
    /// Atención (amarillo): no se hizo, o falta confirmar.
    Warning,
    /// Falló (rojo).
    Failure,
}

/// Muestra un aviso abajo; se quita solo en unos segundos.
pub(crate) fn toast(app: &App, kind: Toast, text: impl Into<String>) {
    let text: String = text.into();
    let mut letters = text.chars();
    let Some(first) = letters.next() else {
        return;
    };
    let text: String = first.to_uppercase().chain(letters).collect();
    // Si venía girando, el color entra poco a poco (va antes que el tipo: la
    // animación se decide con este valor).
    let working = app.ui.get_toast_on() && app.ui.get_toast_kind() == "pending";
    app.ui.set_toast_morph(working && kind != Toast::Working);
    let (name, seconds) = match kind {
        Toast::Success => ("success", 3),
        Toast::Working => ("pending", 60),
        Toast::Warning => ("warning", 4),
        Toast::Failure => ("failure", 6),
    };
    app.ui.set_toast_kind(name.into());
    app.ui.set_toast_text(text.into());
    app.ui.set_toast_action(SharedString::new());
    app.ui.set_toast_on(true);
    let id = app.toast_id.get() + 1;
    app.toast_id.set(id);
    if kind == Toast::Working {
        watch_toast(id);
    }
    slint::Timer::single_shot(Duration::from_secs(seconds), move || {
        if let Some(app) = APP.with(|a| a.borrow().clone())
            && app.toast_id.get() == id
        {
            clear_toast(&app);
        }
    });
}

/// `Ok`: salió bien; `Err`: falló.
pub(crate) fn toast_result(app: &App, result: Result<String, String>) {
    match result {
        Ok(text) => toast(app, Toast::Success, text),
        Err(text) => toast(app, Toast::Failure, text),
    }
}

fn clear_toast(app: &App) {
    app.toast_id.set(app.toast_id.get() + 1);
    app.ui.set_toast_on(false);
}

/// Mientras el aviso `id` gira, mira si ya se sabe cómo salió (aunque hayas
/// pasado a otra vista).
fn watch_toast(id: u64) {
    slint::Timer::single_shot(Duration::from_millis(100), move || {
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        if app.toast_id.get() == id {
            take_notices(&app);
            if app.toast_id.get() == id {
                watch_toast(id);
            }
        }
    });
}

/// Cómo salió lo que se hizo en segundo plano (Spotify, bajar una fuente).
fn take_notices(app: &App) {
    match app.spotify.take_notice() {
        Some(Ok(Outcome::Warn(text))) => toast(app, Toast::Warning, text),
        Some(Ok(Outcome::Message(text))) => toast(app, Toast::Success, text),
        Some(Err(text)) => toast(app, Toast::Failure, text),
        _ => {}
    }
    if let Some(result) = app.fonts.take_notice() {
        toast_result(app, result);
    }
}

/// El inicio, como estaba al entrar a una opción.
struct Home {
    text: SharedString,
    /// La fila elegida (su clave).
    key: Option<String>,
}

/// ¿Se está en una vista con su propia búsqueda (Tienda, Spotify…)?
fn in_view(app: &App) -> bool {
    app.spotify_view.get().is_some()
        || app.colors_view.get().is_some()
        || app.translate_view.get().is_some()
        || app.ext_view.get()
        || app.store_view.get()
        || app.logos_view.get()
}

/// Se va a entrar a una opción: si se está en el inicio, guarda lo escrito.
/// Va antes de mostrar la ventana: abierta desde un atajo no hay a qué volver.
pub(crate) fn remember_home(app: &App) {
    if !*app.visible.borrow() {
        return forget_home(app);
    }
    if in_view(app) || app.home.borrow().is_some() {
        return;
    }
    let selected = app.ui.get_selected().max(0) as usize;
    let key = app
        .engine
        .borrow()
        .results()
        .get(selected)
        .map(|r| r.key.clone());
    *app.home.borrow_mut() = Some(Home {
        text: app.ui.get_query(),
        key,
    });
}

fn forget_home(app: &App) {
    app.home.borrow_mut().take();
    app.ui.set_option_prefix(SharedString::new());
}

/// Vuelve al inicio con lo que se había escrito y la misma fila elegida.
fn restore_home(app: &App) {
    let home = app.home.borrow_mut().take();
    forget_home(app);
    let (text, key) = home.map(|h| (h.text, h.key)).unwrap_or_default();
    app.ui
        .invoke_set_query_text(text.clone(), text.len() as i32);
    refresh_results(app, &text);
    let row = key.and_then(|key| {
        let engine = app.engine.borrow();
        engine.results().iter().position(|r| r.key == key)
    });
    if let Some(row) = row.filter(|_| !text.is_empty()) {
        app.ui.set_selected(row as i32);
        app.ui.invoke_show_selected();
    }
}

/// Qué hacer después de ejecutar un resultado (desde la lista o un atajo).
fn handle_outcome(app: &App, result: Result<Outcome, String>) {
    match result {
        Ok(Outcome::Hide) => {
            hide(app);
            forget_home(app);
            set_spotify_view(app, None);
            app.spotify_trail.borrow_mut().clear();
            vermar_colors::View::Organize.set_filter(0);
            set_colors_view(app, None);
            translate_ui::set_view(app, None);
            extensions_ui::set_view(app, false);
            app.store_view.set(false);
            app.logos_view.set(false);
            app.ui.set_query(SharedString::new());
            refresh_results(app, "");
        }
        Ok(Outcome::Paste) => {
            hide(app);
            forget_home(app);
            set_colors_view(app, None);
            translate_ui::set_view(app, None);
            extensions_ui::set_view(app, false);
            app.store_view.set(false);
            app.logos_view.set(false);
            app.ui.set_query(SharedString::new());
            refresh_results(app, "");
            #[cfg(windows)]
            if let Some(previous) = *app.previous.borrow() {
                win::restore_focus(previous);
                // Un momento para que la otra ventana reciba el foco antes de pegar.
                slint::Timer::single_shot(Duration::from_millis(60), win::send_ctrl_v);
            }
            // En Linux el foco lo devuelve el escritorio.
            #[cfg(not(windows))]
            slint::Timer::single_shot(Duration::from_millis(120), win::send_ctrl_v);
        }
        Ok(Outcome::SetQuery(text)) => {
            remember_home(app);
            if !*app.visible.borrow() {
                show(app, None);
            }
            remember_spotify_view(app, &text);
            set_spotify_view(app, None);
            set_colors_view(app, None);
            translate_ui::set_view(app, None);
            extensions_ui::set_view(app, false);
            app.store_view.set(false);
            app.logos_view.set(false);
            app.ui
                .invoke_set_query_text(text.as_str().into(), text.len() as i32);
            refresh_results(app, &text);
            let prefix = if in_view(app) { "" } else { text.as_str() };
            app.ui.set_option_prefix(prefix.into());
            // La lista de antes pudo quedar bajada.
            app.ui.invoke_scroll_to_top();
            app.ui.invoke_show_selected();
        }
        Ok(Outcome::Message(msg)) => {
            if !*app.visible.borrow() {
                show(app, None);
            }
            app.ui.set_hint(SharedString::new());
            toast(app, Toast::Success, msg);
        }
        Ok(kind @ (Outcome::Warn(_) | Outcome::Working(_))) => {
            if !*app.visible.borrow() {
                show(app, None);
            }
            app.ui.set_hint(SharedString::new());
            match kind {
                Outcome::Working(msg) => toast(app, Toast::Working, msg),
                Outcome::Warn(msg) => toast(app, Toast::Warning, msg),
                _ => {}
            }
        }
        Ok(Outcome::App(what)) if what.starts_with("ext:") => extensions_ui::run(app, what),
        Ok(Outcome::App(what)) => translate_ui::run(app, what),
        Ok(Outcome::Confirm(c)) => {
            // Desde un atajo con la ventana oculta: se muestra para preguntar.
            if !*app.visible.borrow() {
                show(app, None);
            }
            app.ui.set_hint(SharedString::new());
            app.ui.set_confirm_title(c.title.into());
            app.ui.set_confirm_message(c.message.into());
            app.ui.set_confirm_button(c.button.into());
            app.ui.set_confirm_icon(c.icon.into());
            app.ui.set_confirm_dismiss(SharedString::new());
            app.ui.set_confirm_danger(true);
            app.ui.invoke_open_confirm();
        }
        Ok(outcome @ (Outcome::Refresh(_) | Outcome::WarnRefresh(_))) => {
            if !*app.visible.borrow() {
                show(app, None);
            }
            let query = app.ui.get_query();
            // La misma fila sigue elegida aunque se haya movido (p. ej. un
            // color que se sube en Favoritos).
            refresh_keeping_selection(app);
            app.ui.set_hint(SharedString::new());
            match outcome {
                Outcome::Refresh(msg) => toast(app, Toast::Success, msg),
                Outcome::WarnRefresh(msg) => toast(app, Toast::Warning, msg),
                _ => {}
            }
            // Las apps a las que se les pidió cerrarse tardan un poco: se
            // vuelve a mirar en un momento, si la búsqueda sigue igual.
            slint::Timer::single_shot(Duration::from_millis(1500), move || {
                let Some(app) = APP.with(|a| a.borrow().clone()) else {
                    return;
                };
                if *app.visible.borrow() && app.ui.get_query() == query {
                    refresh_keeping_selection(&app);
                }
            });
        }
        Err(e) => {
            if *app.visible.borrow() {
                app.ui.set_hint(SharedString::new());
                toast(app, Toast::Failure, e);
            } else {
                tray::notify("Vermar", &e);
            }
        }
    }
}

/// Los filtros de la cuadrícula de logos: (texto, filtro, ícono).
fn logo_filters(app: &App) -> Vec<(String, vermar_svgl::LogoFilter, &'static str)> {
    use vermar_core::t;
    use vermar_svgl::LogoFilter;
    let mut list = vec![
        (t("Todos los logos", "All Logos").to_string(), LogoFilter::All, "all"),
        (t("Fijados", "Pinned").to_string(), LogoFilter::Pinned, "pinned"),
        (
            t("Usados recientemente", "Recently Used").to_string(),
            LogoFilter::Recent,
            "recent",
        ),
    ];
    for (name, count) in app.svgl.categories() {
        list.push((
            format!("{name} ({count})"),
            LogoFilter::Category(name),
            "logos",
        ));
    }
    list
}

/// Llena el selector de filtros de logos con los que coinciden con `filter`.
fn show_logo_filters(app: &App, filter: &str) {
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let rows: Vec<CategoryRow> = logo_filters(app)
        .into_iter()
        .enumerate()
        .filter(|(_, (label, _, _))| filter.is_empty() || fuzzy.score(label).is_some())
        .map(|(i, (label, _, icon))| CategoryRow {
            label: label.into(),
            icon: icon.into(),
            index: i as i32,
            ..Default::default()
        })
        .collect();
    app.ui
        .set_emoji_categories(ModelRc::new(VecModel::from(rows)));
}

/// La cuadrícula de logos de SVGL (`svgl texto`), como en Raycast.
fn refresh_logos(app: &App, text: &str) {
    app.model.clear();
    app.ui.set_row_tops(ModelRc::default());
    app.ui.set_has_card(false);
    app.ui.set_mode("SVG Logos".into());
    let entering = app.ui.get_grid_kind() != "logos" || !app.ui.get_emoji_mode();
    app.ui.set_grid_kind("logos".into());
    app.ui.set_emoji_mode(true);
    update_live(app, Live::Logos);

    let state = app.svgl.ensure_catalog();
    let filters = logo_filters(app);
    if app.logo_category.get() >= filters.len() {
        app.logo_category.set(0);
    }
    if entering {
        show_logo_filters(app, "");
    }
    let (label, filter, icon) = filters[app.logo_category.get()].clone();
    app.ui.set_emoji_category(app.logo_category.get() as i32);
    app.ui.set_emoji_category_label(label.into());
    app.ui.set_emoji_category_icon(icon.into());

    let sections = match &state {
        vermar_svgl::Catalog::Ready => {
            let recent: Vec<u64> = app
                .engine
                .borrow()
                .recent_keys("svgl:", 12)
                .iter()
                .filter_map(|k| k.strip_prefix("svgl:")?.parse().ok())
                .collect();
            app.svgl.sections(text, &filter, &recent)
        }
        _ => Vec::new(),
    };
    let (tops, total) = app.emoji_model.set_logo_sections(sections);
    app.ui
        .set_emoji_row_tops(ModelRc::new(VecModel::from(tops)));
    app.ui.set_emoji_count(total as i32);
    update_emoji_selection(app, 0, total > 0);
    let hint = match state {
        vermar_svgl::Catalog::Failed(e) => e,
        vermar_svgl::Catalog::Ready if total == 0 => match filter {
            vermar_svgl::LogoFilter::Pinned => vermar_core::t(
                "Todavía no fijaste logos (Ctrl+K → Fijar)",
                "No pinned logos yet (Ctrl+K → Pin)",
            )
            .into(),
            vermar_svgl::LogoFilter::Recent => vermar_core::t(
                "Todavía no usaste ningún logo",
                "No recently used logos yet",
            )
            .into(),
            _ => vermar_core::t("Ningún logo coincide", "No matching logos").into(),
        },
        vermar_svgl::Catalog::Ready => String::new(),
        _ => vermar_core::t(
            "Bajando el catálogo de svgl.app… (solo la primera vez)",
            "Downloading svgl.app catalog… (first time only)",
        )
        .into(),
    };
    app.ui.set_hint(hint.into());
}

/// Enter (acción 0) o una acción del panel Ctrl+K sobre un logo.
fn run_logo_action(app: &App, logo: &vermar_svgl::LogoCell, action: usize) {
    use vermar_svgl::{Done, LogoAction};
    let kind = if action == 0 {
        LogoAction::CopySvg
    } else {
        let saved = app.logo_actions.borrow();
        let list = if saved.0 == logo.id {
            saved.1.clone()
        } else {
            app.svgl
                .actions(logo.id)
                .into_iter()
                .map(|(_, k)| k)
                .collect()
        };
        match list.get(action) {
            Some(k) => *k,
            None => return,
        }
    };
    match app.svgl.run(logo.id, kind) {
        Ok(Done::Copied) => {
            app.engine
                .borrow_mut()
                .record_usage(&format!("svgl:{}", logo.id));
            handle_outcome(app, Ok(Outcome::Hide));
        }
        Ok(Done::Open(url)) => {
            handle_outcome(app, actions::open(&url).map(|_| Outcome::Hide));
        }
        Ok(Done::Message(message)) => {
            // Fijar cambia las secciones: se vuelven a armar.
            if kind == LogoAction::TogglePin {
                let text = app.ui.get_query();
                refresh_results(app, &text);
            }
            toast(app, Toast::Success, message);
        }
        Err(e) => toast(app, Toast::Failure, e),
    }
}

/// Los filtros de la cuadrícula de fuentes: (texto, filtro, ícono).
fn font_filters(app: &App) -> Vec<(String, vermar_fonts::FontFilter, &'static str)> {
    use vermar_core::t;
    use vermar_fonts::FontFilter;
    let mut list = vec![
        (t("Todas las fuentes", "All Fonts").to_string(), FontFilter::All, "all"),
        (t("Fijadas", "Pinned").to_string(), FontFilter::Pinned, "pinned"),
        (
            t("Usadas recientemente", "Recently Used").to_string(),
            FontFilter::Recent,
            "recent",
        ),
    ];
    for (name, count) in app.fonts.categories() {
        list.push((
            format!("{} ({count})", vermar_fonts::category_label(&name)),
            FontFilter::Category(name),
            "fonts",
        ));
    }
    list
}

/// Llena el selector de filtros de fuentes con los que coinciden con `filter`.
fn show_font_filters(app: &App, filter: &str) {
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let rows: Vec<CategoryRow> = font_filters(app)
        .into_iter()
        .enumerate()
        .filter(|(_, (label, _, _))| filter.is_empty() || fuzzy.score(label).is_some())
        .map(|(i, (label, _, icon))| CategoryRow {
            label: label.into(),
            icon: icon.into(),
            index: i as i32,
            ..Default::default()
        })
        .collect();
    app.ui
        .set_emoji_categories(ModelRc::new(VecModel::from(rows)));
}

/// La cuadrícula de Google Fonts (`gf texto`), como en Raycast.
fn refresh_fonts(app: &App, text: &str) {
    use vermar_fonts::{Catalog, FontFilter};
    app.model.clear();
    app.ui.set_row_tops(ModelRc::default());
    app.ui.set_has_card(false);
    app.ui.set_mode("Google Fonts".into());
    let entering = app.ui.get_grid_kind() != "fonts" || !app.ui.get_emoji_mode();
    app.ui.set_grid_kind("fonts".into());
    app.ui.set_emoji_mode(true);
    update_live(app, Live::Fonts);

    let state = app.fonts.ensure_catalog();
    let filters = font_filters(app);
    if app.font_category.get() >= filters.len() {
        app.font_category.set(0);
    }
    if entering {
        // Un aviso de una descarga que terminó con la ventana cerrada ya no sirve.
        let _ = app.fonts.take_notice();
        show_font_filters(app, "");
    }
    let (label, filter, icon) = filters[app.font_category.get()].clone();
    app.ui.set_emoji_category(app.font_category.get() as i32);
    app.ui.set_emoji_category_label(label.into());
    app.ui.set_emoji_category_icon(icon.into());

    let sections = match &state {
        Catalog::Ready => {
            let recent: Vec<String> = app
                .engine
                .borrow()
                .recent_keys(vermar_fonts::USAGE_PREFIX, 12)
                .iter()
                .filter_map(|k| k.strip_prefix(vermar_fonts::USAGE_PREFIX).map(String::from))
                .collect();
            app.fonts.sections(text, &filter, &recent)
        }
        _ => Vec::new(),
    };
    let (tops, total) = app.emoji_model.set_font_sections(sections);
    app.ui
        .set_emoji_row_tops(ModelRc::new(VecModel::from(tops)));
    app.ui.set_emoji_count(total as i32);
    update_emoji_selection(app, 0, total > 0);
    let hint = match state {
        Catalog::Failed(e) => e,
        Catalog::Ready if total == 0 => match filter {
            FontFilter::Pinned => vermar_core::t(
                "Todavía no fijaste fuentes (Ctrl+K → Fijar)",
                "No pinned fonts yet (Ctrl+K → Pin)",
            )
            .into(),
            FontFilter::Recent => vermar_core::t(
                "Todavía no usaste ninguna fuente",
                "No recently used fonts yet",
            )
            .into(),
            _ => vermar_core::t("Ninguna fuente coincide", "No matching fonts").into(),
        },
        Catalog::Ready => String::new(),
        _ => vermar_core::t(
            "Bajando el catálogo de Google Fonts… (solo la primera vez)",
            "Downloading Google Fonts catalog… (first time only)",
        )
        .into(),
    };
    app.ui.set_hint(hint.into());
}

/// Enter (acción 0) o una acción del panel Ctrl+K sobre una fuente.
fn run_font_action(app: &App, family: &str, action: usize) {
    use vermar_fonts::{Done, FontAction};
    let kind = if action == 0 {
        FontAction::CopyLink
    } else {
        let saved = app.font_actions.borrow();
        let list = if saved.0 == family {
            saved.1.clone()
        } else {
            app.fonts
                .actions(family)
                .into_iter()
                .map(|(_, k)| k)
                .collect()
        };
        match list.get(action) {
            Some(k) => *k,
            None => return,
        }
    };
    let used = || {
        app.engine
            .borrow_mut()
            .record_usage(&format!("{}{family}", vermar_fonts::USAGE_PREFIX));
    };
    match app.fonts.run(family, kind) {
        Ok(Done::Copied) => {
            used();
            handle_outcome(app, Ok(Outcome::Hide));
        }
        Ok(Done::Open(url)) => {
            used();
            handle_outcome(app, actions::open(&url).map(|_| Outcome::Hide));
        }
        Ok(Done::Message(message)) => {
            if kind == FontAction::Download {
                used();
            }
            // Fijar cambia las secciones: se vuelven a armar.
            if kind == FontAction::TogglePin {
                let text = app.ui.get_query();
                refresh_results(app, &text);
            }
            // Bajar una fuente tarda: gira hasta que avise.
            let kind = match kind {
                FontAction::Download => Toast::Working,
                _ => Toast::Success,
            };
            toast(app, kind, message);
        }
        Err(e) => toast(app, Toast::Failure, e),
    }
}

fn update_emoji_selection(app: &App, index: usize, scroll: bool) {
    app.ui.set_emoji_selected(index as i32);
    let label = app.emoji_model.name_of(index).unwrap_or_default();
    app.ui.set_emoji_selected_name(label.into());
    if scroll && let Some(row) = app.emoji_model.row_of(index) {
        app.ui.invoke_scroll_to_emoji_row(row as i32, row == 0);
    }
}

fn emoji_category_icon(cat: vermar_snippets::EmojiCategory) -> &'static str {
    use vermar_snippets::EmojiCategory;
    match cat {
        EmojiCategory::All => "all",
        EmojiCategory::Recent => "recent",
        EmojiCategory::SmileysAndPeople => "smileys",
        EmojiCategory::AnimalsAndNature => "nature",
        EmojiCategory::FoodAndDrink => "food",
        EmojiCategory::TravelAndPlaces => "travel",
        EmojiCategory::Activities => "activity",
        EmojiCategory::Objects => "objects",
        EmojiCategory::Symbols => "symbols",
        EmojiCategory::Flags => "flags",
    }
}

fn show_emoji_categories(ui: &Launcher, filter: &str) {
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let rows: Vec<CategoryRow> = vermar_snippets::EmojiCategory::ALL
        .iter()
        .enumerate()
        .filter(|(_, cat)| filter.is_empty() || fuzzy.score(cat.label()).is_some())
        .map(|(i, cat)| CategoryRow {
            label: cat.label().into(),
            icon: emoji_category_icon(*cat).into(),
            index: i as i32,
            ..Default::default()
        })
        .collect();
    ui.set_emoji_categories(ModelRc::new(VecModel::from(rows)));
}

/// Entra o sale de una vista de Spotify ("Buscar", "Tu biblioteca").
fn set_spotify_view(app: &App, view: Option<vermar_media::View>) {
    if app.spotify_view.replace(view) == view {
        return;
    }
    app.ui.set_spotify_search(
        view.is_some()
            || app.colors_view.get().is_some()
            || app.translate_view.get().is_some()
            || app.ext_view.get(),
    );
    let Some(view) = view else {
        return;
    };
    view.set_filter(view.first_filter());
    app.spotify.open_view(view);
    let (title, placeholder) = app.spotify.view_texts(view);
    app.ui.set_view_placeholder(placeholder.into());
    app.ui.set_view_title(title.into());
    app.ui.set_view_glyph("music".into());
    show_spotify_filters(app, view, "");
}

/// Una vista de Spotify por la que pasaste, tal como la dejaste.
struct SpotifyStep {
    view: vermar_media::View,
    filter: usize,
    text: SharedString,
    selected: i32,
    /// Lo que estaba abierto (el álbum, la playlist…).
    opened: Option<vermar_media::Entry>,
}

/// Se va a entrar a `query`: si es de una vista de Spotify a otra, se anota
/// la que se deja.
fn remember_spotify_view(app: &App, query: &str) {
    let mut trail = app.spotify_trail.borrow_mut();
    match (app.spotify_view.get(), vermar_media::view_of(query)) {
        (Some(view), Some(_)) => trail.push(SpotifyStep {
            view,
            filter: view.filter(),
            text: app.ui.get_query(),
            selected: match app.ui.get_emoji_mode() {
                true => app.ui.get_emoji_selected(),
                false => app.ui.get_selected(),
            },
            opened: app.spotify.opened(),
        }),
        _ => trail.clear(),
    }
}

/// Vuelve a la vista de Spotify anterior, como estaba. `false`: no hay.
fn spotify_back(app: &App) -> bool {
    if app.spotify_view.get().is_none() {
        return false;
    }
    let Some(step) = app.spotify_trail.borrow_mut().pop() else {
        return false;
    };
    set_spotify_view(app, None);
    app.spotify.open_next(step.opened);
    set_spotify_view(app, Some(step.view));
    step.view.set_filter(step.filter);
    app.ui
        .invoke_set_query_text(step.text.clone(), step.text.len() as i32);
    refresh_results(app, &step.text);
    app.ui.invoke_scroll_to_top();
    if app.ui.get_emoji_mode() {
        if step.selected > 0 && step.selected < app.ui.get_emoji_count() {
            update_emoji_selection(app, step.selected as usize, true);
        }
        return true;
    }
    let count = app.engine.borrow().results().len() as i32;
    if step.selected > 0 && step.selected < count {
        app.ui.set_selected(step.selected);
    }
    app.ui.invoke_show_selected();
    true
}

/// Entra a una vista de Colores (o sale con `None`): flecha para volver, su
/// nombre abajo y en la barra solo lo que se escribe, como en Raycast.
fn set_colors_view(app: &App, view: Option<vermar_colors::View>) {
    if app.colors_view.replace(view) == view {
        return;
    }
    app.ui.set_spotify_search(
        view.is_some()
            || app.spotify_view.get().is_some()
            || app.translate_view.get().is_some()
            || app.ext_view.get(),
    );
    if view != Some(vermar_colors::View::Wheel) && app.ui.get_show_wheel() {
        app.ui.set_show_wheel(false);
        app.ui.set_wheel(slint::Image::default()); // suelta su memoria
    }
    let Some(view) = view else {
        return;
    };
    app.ui.set_view_placeholder(view.placeholder().into());
    app.ui.set_view_title(view.title().into());
    app.ui.set_view_glyph("eyedropper".into());
    show_colors_filters(app, view, "");
}

/// El selector de la vista de Colores ("Ordenar por grupo / por parecido"
/// en Nombres de colores); vacío en las que no tienen.
fn show_colors_filters(app: &App, view: vermar_colors::View, filter: &str) {
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter.trim());
    let rows: Vec<CategoryRow> = view
        .filters()
        .iter()
        .enumerate()
        .filter(|(_, (label, _))| filter.trim().is_empty() || fuzzy.score(label).is_some())
        .map(|(i, (label, icon))| CategoryRow {
            label: (*label).into(),
            icon: (*icon).into(),
            index: i as i32,
            ..Default::default()
        })
        .collect();
    app.ui
        .set_emoji_categories(ModelRc::new(VecModel::from(rows)));
}

/// "Organizar colores" y "Colores favoritos": las muestras en cuadrícula. Cada
/// muestra es un resultado del motor (Enter y Ctrl+K usan sus acciones).
fn refresh_color_grid(app: &App, search: &str, cols: usize) {
    app.model.clear();
    app.ui.set_row_tops(ModelRc::default());
    app.ui.set_has_card(false);
    app.ui.set_grid_kind("colors".into());
    app.ui.set_emoji_mode(true);
    update_live(app, Live::Off);

    let mut engine = app.engine.borrow_mut();
    let mut sections: Vec<(String, Vec<emoji::Swatch>)> = Vec::new();
    let mut notice = None;
    // Lo que hace Enter sobre un color (copiar o pegar, según Ajustes).
    let mut enter = "";
    for (index, r) in engine.search(search).iter().enumerate() {
        let vermar_core::Icon::Color(rgb) = r.icon else {
            notice.get_or_insert_with(|| {
                (
                    r.title.clone(),
                    r.subtitle.clone(),
                    r.primary_label.unwrap_or(""),
                )
            });
            continue;
        };
        // Solo los colores (no las filas de cada formato del convertidor).
        if r.key.len() != "color:RRGGBB".len() {
            continue;
        }
        enter = r.primary_label.unwrap_or("");
        let swatch = emoji::Swatch {
            index,
            key: r.key.clone(),
            rgb,
            title: r.title.clone(),
            subtitle: r.subtitle.clone(),
            cover: None,
        };
        match sections.last_mut() {
            Some((title, items)) if title.as_str() == r.section => items.push(swatch),
            _ => sections.push((r.section.to_string(), vec![swatch])),
        }
    }
    drop(engine);
    // La fecha debajo del código, solo donde la hay.
    let label = match sections
        .iter()
        .flat_map(|s| &s.1)
        .any(|s| !s.subtitle.is_empty())
    {
        true => emoji::SWATCH_LABEL,
        false => emoji::SWATCH_LABEL_SHORT,
    };
    app.ui.set_swatch_cols(cols as i32);
    app.ui.set_swatch_label(label);
    let (tops, total) = app.emoji_model.set_swatch_sections(sections, cols, label);
    app.ui
        .set_emoji_row_tops(ModelRc::new(VecModel::from(tops)));
    app.ui.set_emoji_count(total as i32);
    update_emoji_selection(app, 0, total > 0);
    // Sin colores, el aviso va en el centro (con lo que hace Enter, si hace algo).
    let (title, text, action) = match notice {
        _ if total > 0 => (String::new(), String::new(), enter),
        Some(notice) => notice,
        None => (
            vermar_core::t("Ningún color coincide", "No matching colors").into(),
            String::new(),
            "",
        ),
    };
    app.ui.set_empty_title(title.into());
    app.ui.set_empty_text(text.into());
    app.ui.set_swatch_action(action.into());
    app.ui.set_hint(SharedString::new());
}

/// Artistas, álbumes y podcasts de Spotify: las portadas en cuadrícula. Como
/// en Colores, cada una es un resultado del motor. Deja elegida la primera.
fn refresh_cover_grid(app: &App, search: &str) {
    fill_cover_grid(app, search);
    let any = app.ui.get_emoji_count() > 0;
    update_emoji_selection(app, 0, any);
    app.ui.set_hint(SharedString::new());
}

/// Pone las portadas sin tocar lo elegido ni lo bajado que esté la lista.
fn fill_cover_grid(app: &App, search: &str) {
    app.model.clear();
    app.ui.set_row_tops(ModelRc::default());
    app.ui.set_has_card(false);
    app.ui.set_sheet_open(false);
    app.ui.set_grid_kind("covers".into());
    app.ui.set_emoji_mode(true);

    let mut engine = app.engine.borrow_mut();
    let mut sections: Vec<(String, Vec<emoji::Swatch>)> = Vec::new();
    let mut notice = (String::new(), String::new(), String::new());
    let mut enter = String::new();
    for (index, r) in engine.search(search).iter().enumerate() {
        if !r.key.starts_with("spotify:row:") {
            let label = r.primary_label.unwrap_or("").to_string();
            notice = (r.title.clone(), r.subtitle.clone(), label);
            continue;
        }
        enter = engine::label_of(r).to_string();
        let swatch = emoji::Swatch {
            index,
            key: r.key.clone(),
            rgb: 0,
            title: r.title.clone(),
            subtitle: r.subtitle.clone(),
            cover: Some(match &r.icon {
                vermar_core::Icon::Image(path) => Some(path.into()),
                _ => None,
            }),
        };
        match sections.last_mut() {
            Some((title, items)) if title.as_str() == r.section => items.push(swatch),
            _ => sections.push((r.section.to_string(), vec![swatch])),
        }
    }
    drop(engine);
    // Los artistas solo llevan el nombre.
    let label = match sections
        .iter()
        .flat_map(|s| &s.1)
        .any(|s| !s.subtitle.is_empty())
    {
        true => emoji::SWATCH_LABEL,
        false => emoji::SWATCH_LABEL_SHORT,
    };
    let cols = emoji::COVER_COLS;
    app.ui.set_swatch_cols(cols as i32);
    app.ui.set_swatch_label(label);
    let (tops, total) = app.emoji_model.set_swatch_sections(sections, cols, label);
    app.ui
        .set_emoji_row_tops(ModelRc::new(VecModel::from(tops)));
    app.ui.set_emoji_count(total as i32);
    if total > 0 {
        notice = (String::new(), String::new(), enter);
    }
    app.ui.set_empty_title(notice.0.into());
    app.ui.set_empty_text(notice.1.into());
    app.ui.set_swatch_action(notice.2.into());
    update_live(app, Live::Media);
}

/// "Rueda de colores": la dibuja en el lugar de la lista y, al entrar, abre
/// la lupa encima (Enter la vuelve a abrir).
fn show_wheel(app: &App) {
    const SIDE: f32 = 340.0; // el tamaño en launcher.slint
    if app.ui.get_show_wheel() {
        return;
    }
    let side = (SIDE * app.ui.window().scale_factor()).round().max(1.0) as u32;
    let pixels = vermar_colors::wheel::pixels(side);
    app.ui.set_wheel(slint::Image::from_rgba8(
        slint::SharedPixelBuffer::clone_from_slice(&pixels, side, side),
    ));
    app.ui.set_show_wheel(true);
    // Un momento para que la ventana alcance a dibujarse: la lupa trabaja
    // sobre una captura de lo que se ve.
    slint::Timer::single_shot(Duration::from_millis(250), || {
        if let Some(app) = APP.with(|a| a.borrow().clone())
            && *app.visible.borrow()
            && app.colors_view.get() == Some(vermar_colors::View::Wheel)
        {
            app.picker.pick_from_wheel();
        }
    });
}

/// Algo de Colores que terminó en otro hilo.
fn on_colors_event(event: vermar_colors::Event) {
    use vermar_colors::{Event, View};
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    match event {
        Event::Extracted => {
            if *app.visible.borrow() && app.colors_view.get() == Some(View::Extract) {
                refresh_keeping_selection(&app);
            }
        }
        // Ya está copiado: el launcher se va mientras sale el aviso.
        Event::WheelPicked => handle_outcome(&app, Ok(Outcome::Hide)),
        // Se canceló: se vuelve a la rueda, con el teclado otra vez en la barra.
        Event::WheelClosed { picked: false } => {
            if *app.visible.borrow()
                && let Some(h) = *app.hwnd.borrow()
            {
                win::focus(h);
            }
            // Los avisos de cambio de foco de ese cierre todavía vienen en camino.
            let control = app.picker.clone();
            slint::Timer::single_shot(Duration::from_millis(300), move || control.wheel_done());
        }
        Event::WheelClosed { picked: true } => {
            app.picker.wheel_done();
            // Al irse el aviso, Windows puede darle el foco al launcher ya
            // guardado (invisible): se lo devuelve a la ventana de antes.
            if !*app.visible.borrow()
                && win::foreground_window() == *app.hwnd.borrow()
                && let Some(previous) = *app.previous.borrow()
            {
                win::restore_focus(previous);
            }
        }
    }
}

/// Llena el selector de la vista de Spotify con los filtros que coinciden
/// con `filter`.
fn show_spotify_filters(app: &App, view: vermar_media::View, filter: &str) {
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let rows: Vec<CategoryRow> = view
        .filters()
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

fn refresh_results(app: &App, text: &str) {
    refresh_results_inner(app, text);
    update_collapsed(app);
}

/// Cambió el modo de ventana en Ajustes: se aplica ya.
pub(crate) fn apply_window_mode(app: &App) {
    let query = app.ui.get_query();
    refresh_results(app, &query);
}

/// Modo compacto: sin texto (y fuera de los modos con su propia vista) la
/// ventana es solo la barra; al escribir crece hacia abajo, como en Raycast.
fn update_collapsed(app: &App) {
    let compact = app.config.borrow().window_mode == config::WindowMode::Compact;
    let collapsed = compact
        && app.ui.get_query().trim().is_empty()
        && app.spotify_view.get().is_none()
        && app.colors_view.get().is_none()
        && app.translate_view.get().is_none()
        && !app.ext_view.get()
        && !app.ui.get_emoji_mode()
        && !app.ui.get_store_mode()
        && !app.ui.get_detail_open();
    if collapsed {
        // Nada escondido que Enter o Ctrl+K puedan usar.
        app.model.set(Vec::new());
        app.ui.set_row_tops(ModelRc::default());
        app.ui.set_has_card(false);
        app.ui.set_hint(SharedString::new());
    }
    if app.collapsed.replace(collapsed) == collapsed && app.ui.get_collapsed() == collapsed {
        return;
    }
    app.ui.set_collapsed(collapsed);
    if *app.visible.borrow() {
        place(app, app.factor.get(), false);
    }
}

fn refresh_results_inner(app: &App, text: &str) {
    // La vista de una extensión: todo lo escrito es para ella.
    if app.ext_view.get() {
        return extensions_ui::refresh(app, text);
    }
    // SVG Logos: al entrar con "svgl " o "logo " se quita el prefijo de la
    // barra y queda vacía para buscar. Ya adentro, todo lo escrito se busca.
    let logos_on = tools::is_active(&app.config.borrow(), "svgl");
    if app.logos_view.get() {
        if logos_on {
            return refresh_logos(app, text);
        }
        app.logos_view.set(false);
    } else if logos_on
        && app.spotify_view.get().is_none()
        && app.colors_view.get().is_none()
        && app.translate_view.get().is_none()
        && !app.store_view.get()
        && let Some(rest) = vermar_svgl::filter_of(text.trim_start())
    {
        app.logos_view.set(true);
        let rest = rest.to_string();
        app.ui
            .invoke_set_query_text(rest.as_str().into(), rest.len() as i32);
        return refresh_logos(app, &rest);
    }
    // Los comandos de Spotify escriben el prefijo de su vista (y `sp ` es
    // "Ahora suena"): se entra a ella y en la barra queda solo lo que se busca.
    // Ya en una vista, escribir "sp " es parte de lo que se busca.
    if tools::is_active(&app.config.borrow(), "spotify")
        && app.colors_view.get().is_none()
        && app.translate_view.get().is_none()
        && let Some((view, rest)) = vermar_media::view_of(text.trim_start())
        && (app.spotify_view.get().is_none() || view != vermar_media::View::Now)
    {
        set_spotify_view(app, Some(view));
        let rest = rest.to_string();
        app.ui
            .invoke_set_query_text(rest.as_str().into(), rest.len() as i32);
        return refresh_results_inner(app, &rest);
    }
    // Las vistas del traductor: `tr ` entra a Traducir y en la barra queda
    // solo lo que se traduce (el formulario tiene su propio texto).
    if let Some(view) = app.translate_view.get() {
        if tools::is_active(&app.config.borrow(), "translate") {
            return translate_ui::refresh(app, view, text);
        }
        translate_ui::set_view(app, None);
    } else if tools::is_active(&app.config.borrow(), "translate")
        && app.colors_view.get().is_none()
        && app.spotify_view.get().is_none()
        && !app.store_view.get()
        && let Some((view, rest)) = vermar_translate::view_of(text.trim_start())
    {
        let rest = rest.to_string();
        return translate_ui::enter(app, view, &rest);
    }
    // Las vistas de Colores, igual: `color ` (o un comando) entra y en la
    // barra queda solo lo que se busca.
    if app.colors_view.get().is_none()
        && tools::is_active(&app.config.borrow(), "colors")
        && let Some((view, rest)) = vermar_colors::view_of(text.trim_start())
    {
        set_colors_view(app, Some(view));
        let rest = rest.to_string();
        app.ui
            .invoke_set_query_text(rest.as_str().into(), rest.len() as i32);
        return refresh_results_inner(app, &rest);
    }
    if let Some(view) = app.colors_view.get() {
        if let Some((label, icon)) = view.filters().get(view.filter()) {
            app.ui.set_emoji_category(view.filter() as i32);
            app.ui.set_emoji_category_label((*label).into());
            app.ui.set_emoji_category_icon((*icon).into());
        }
        let inner = format!("{} {text}", view.prefix());
        if view.grid() {
            refresh_color_grid(app, &inner, view.columns());
        } else {
            refresh_list(app, &inner, text);
        }
        if view == vermar_colors::View::Wheel {
            show_wheel(app);
        }
        return;
    }
    if let Some(view) = app.spotify_view.get() {
        if let Some((label, icon)) = view.filters().get(view.filter()) {
            app.ui.set_emoji_category(view.filter() as i32);
            app.ui.set_emoji_category_label((*label).into());
            app.ui.set_emoji_category_icon((*icon).into());
        }
        if app.ui.get_store_mode() {
            app.ui.set_store_mode(false);
        }
        let inner = format!("{} {text}", view.prefix());
        if app.spotify.grid(view, text) {
            refresh_cover_grid(app, &inner);
        } else {
            refresh_list(app, &inner, text);
        }
        return;
    }
    // La Tienda, igual: al entrar con "store " o "tienda " se quita el
    // prefijo de la barra y queda vacía para buscar.
    if !app.store_view.get()
        && let Some(rest) = store::filter_of(text.trim_start())
    {
        app.store_view.set(true);
        vermar_extensions::downloads::refresh();
        let rest = rest.to_string();
        app.ui
            .invoke_set_query_text(rest.as_str().into(), rest.len() as i32);
        return refresh_results_inner(app, &rest);
    }
    // La Tienda usa la lista normal con el selector de categorías arriba.
    let is_store = app.store_view.get();
    if is_store != app.ui.get_store_mode() {
        if is_store {
            app.ui.set_emoji_categories(store::filter_rows(""));
        }
        app.ui.set_store_mode(is_store);
    }
    if is_store {
        let f = store::filter();
        let (label, icon) = store::filters().swap_remove(f);
        app.ui.set_emoji_category(f as i32);
        app.ui.set_emoji_category_label(label.into());
        app.ui.set_emoji_category_icon(icon.into());
        let inner = format!("{} {text}", store::PREFIX);
        refresh_list(app, &inner, text);
        return;
    }
    let (emoji_on, fonts_on) = {
        let config = app.config.borrow();
        (
            tools::is_active(&config, "emoji"),
            tools::is_active(&config, "google-fonts"),
        )
    };
    if let Some(filter) = vermar_fonts::filter_of(text.trim_start()).filter(|_| fonts_on) {
        refresh_fonts(app, filter);
        return;
    }
    if let Some(filter) =
        vermar_core::strip_prefix(text.trim_start(), vermar_snippets::EMOJI_PREFIX)
            .filter(|_| emoji_on)
    {
        app.model.clear();
        app.ui.set_row_tops(ModelRc::default());
        app.ui.set_has_card(false);
        app.ui.set_mode("Emoji".into());
        if app.ui.get_grid_kind() != "emoji" {
            app.ui.set_grid_kind("emoji".into());
            show_emoji_categories(&app.ui, "");
            app.ui.set_emoji_category(app.emoji_category.get() as i32);
            // El texto del filtro también vuelve al de emojis.
            let cat = vermar_snippets::EmojiCategory::ALL
                .get(app.emoji_category.get())
                .copied()
                .unwrap_or(vermar_snippets::EmojiCategory::All);
            app.ui.set_emoji_category_label(cat.label().into());
            app.ui
                .set_emoji_category_icon(emoji_category_icon(cat).into());
        }
        app.ui.set_emoji_mode(true);
        update_live(app, Live::Off);

        let recent = app.engine.borrow().recent_emoji_keys(16);
        let category = vermar_snippets::EmojiCategory::ALL
            .get(app.emoji_category.get())
            .copied()
            .unwrap_or(vermar_snippets::EmojiCategory::All);
        let sections = vermar_snippets::emoji_sections(filter, category, &recent);
        let (tops, total) = app.emoji_model.set_sections(sections);
        app.ui
            .set_emoji_row_tops(ModelRc::new(VecModel::from(tops)));
        app.ui.set_emoji_count(total as i32);
        update_emoji_selection(app, 0, total > 0);
        if total == 0 {
            app.ui
                .set_hint(vermar_core::t("Ningún emoji coincide", "No matching emojis").into());
        } else {
            app.ui.set_hint(SharedString::new());
        }
        return;
    }

    refresh_list(app, text, text);
}

/// La lista normal. `search`: lo que recibe el motor; `shown`: lo que se ve
/// en la barra (distintos en la búsqueda de Spotify).
fn refresh_list(app: &App, search: &str, shown: &str) {
    let text = shown;
    if app.ui.get_emoji_mode() {
        app.ui.set_emoji_mode(false);
        app.emoji_model.clear();
        app.ui.set_emoji_count(0);
        app.ui.set_emoji_selected_name(SharedString::new());
    }

    let mut engine = app.engine.borrow_mut();
    engine.search(search);
    let results = engine.results();

    // La calculadora y "Ahora suena" (Spotify) van en una tarjeta grande
    // arriba (son el resultado 0).
    let mode = engine.mode();
    let first_key = results.first().map(|r| r.key.as_str());
    let is_media = first_key == Some(vermar_media::CARD_KEY);
    let is_calc = first_key.is_some_and(|k| k == "calc" || k == "calc:currency");
    let has_card = is_calc || is_media;
    if let Some(item) = results.first().filter(|_| is_media) {
        app.ui.set_card_kind("media".into());
        app.ui.set_media(media_card(app, item));
    }
    if let Some(calc) = results.first().filter(|_| is_calc) {
        app.ui.set_card_kind("calc".into());
        let currency = calc.key == "calc:currency";
        // "2,5*4" se muestra como "2,5 × 4".
        let pretty = text
            .trim()
            .replace('*', " × ")
            .replace('/', " ÷ ")
            .replace("  ", " ");
        app.ui.set_card(CalcCard {
            left_parts: ModelRc::new(VecModel::from(calc_parts(text))),
            left: pretty.into(),
            left_caption: if currency {
                vermar_core::t("Moneda", "Currency")
            } else {
                vermar_core::t("Expresión", "Expression")
            }
            .into(),
            right: calc.title.as_str().into(),
            // El subtítulo de la calculadora repite la expresión ("= 2,5*4");
            // el de las conversiones sí aporta ("10 km → mi", la tasa del día).
            right_caption: if calc.subtitle.starts_with('=') {
                vermar_core::t("Resultado", "Result")
            } else {
                calc.subtitle.as_str()
            }
            .into(),
            action: engine::label_of(calc).into(),
        });
    }
    // La letra sin tiempos se lee entera, como una página.
    let sheet = match first_key == Some(vermar_media::SHEET_KEY) {
        true => app.spotify.sheet(),
        false => None,
    };
    if let Some(sheet) = &sheet {
        app.ui.set_sheet_title(sheet.title.as_str().into());
        let from = [sheet.artist.as_str(), sheet.album.as_str()];
        let from: Vec<&str> = from.into_iter().filter(|t| !t.is_empty()).collect();
        app.ui.set_sheet_artist(from.join(" · ").into());
        if app.ui.get_sheet_text() != sheet.text.as_str() {
            app.ui.set_sheet_text(sheet.text.as_str().into());
            app.ui.invoke_scroll_to_top();
        }
    }
    app.ui.set_sheet_open(sheet.is_some());
    let offset = has_card as usize;
    let query = text.trim();
    // Los procesos cambian solos: mientras se ven, la lista se actualiza.
    let live = match mode {
        Some("processes") => Live::Processes,
        Some("translate") => Live::Translate,
        Some("svgl") => Live::Logos,
        Some("spotify") => Live::Media,
        _ => Live::Off,
    };
    // Títulos de sección: en la pantalla inicial, los del motor ("Sugerencias",
    // "Comandos"); al buscar, uno solo encima de la lista.
    let mut sections: Vec<(usize, &str)> = engine.sections().to_vec();
    let own_sections = results.iter().skip(offset).any(|r| !r.section.is_empty());
    // En una extensión, solo las secciones que ella pone.
    let from_extension = search.starts_with(vermar_extensions::VIEW_PREFIX);
    if own_sections || from_extension {
        sections.clear();
        let mut last = "";
        for (i, r) in results.iter().enumerate().skip(offset) {
            if !r.section.is_empty() && r.section != last {
                sections.push((i, &r.section));
                last = &r.section;
            }
        }
    } else if !query.is_empty() {
        sections = vec![(
            offset,
            if mode.is_some() {
                mode_label(mode)
            } else {
                vermar_core::t("Resultados", "Results")
            },
        )];
    }
    let rows: Vec<icons::RowSpec> = results
        .iter()
        .enumerate()
        .skip(offset)
        .map(|(i, r)| {
            let (mut title, mut subtitle, badge, badge_tone) = format_row_visuals(r);
            // Comandos como en Raycast: el nombre de la función y, al lado, el
            // de la herramienta ("Siguiente canción  Spotify").
            if r.is_command
                && r.key != vermar_media::CURRENT_KEY // el suyo dice qué suena
                && let Some(tool) = engine
                    .provider_name(r.provider)
                    .and_then(|p| tools::tool_name_of(p, &r.key))
            {
                (title, subtitle) = command_labels(&title, &subtitle, tool);
            }
            let (avatar_url, avatar_initial, avatar_color, avatar_vermar) =
                match store::author_of(&r.key) {
                    Some((name, url, vermar)) => {
                        let (initial, color) = if vermar || name.is_empty() {
                            (String::new(), 0)
                        } else {
                            icons::initial_avatar(&name)
                        };
                        (url.unwrap_or_default(), initial, color, vermar)
                    }
                    None => (String::new(), String::new(), 0, false),
                };
            icons::RowSpec {
                header: sections
                    .iter()
                    .find(|(start, _)| *start == i)
                    .map(|(_, title)| title.to_string())
                    .unwrap_or_default(),
                title,
                subtitle,
                kind: r.kind,
                badge_color: r.tag.as_ref().map_or(0, |(_, rgb)| *rgb),
                badge_tone: if r.tag.is_some() { "color" } else { badge_tone },
                badge: r.tag.as_ref().map_or(badge, |(text, _)| text.clone()),
                icon: r.icon.clone(),
                action: engine::label_of(r).to_string(),
                accessory: r.accessory.clone(),
                round: r.round_icon,
                dim: r.dim,
                category: store::category_icon_of(&r.key),
                avatar_url,
                avatar_initial,
                avatar_color,
                avatar_vermar,
                downloads: store::downloads_of(&r.key),
                inputs: match r.argument {
                    Some(hint) => vec![vermar_core::Input {
                        hint: hint.into(),
                        required: true,
                        ..Default::default()
                    }],
                    None => r.inputs.clone(),
                },
                accessories: r.accessories.clone(),
                header_note: r.section_note.clone(),
                arg_numeric: r.arg_numeric,
                // Ctrl+1..9 para los primeros nueve (contando la tarjeta);
                // en la búsqueda de Spotify no (ahí va la duración).
                shortcut: if i < 9 && r.accessory.is_empty() && !own_sections && !from_extension {
                    (i + 1).to_string()
                } else {
                    String::new()
                },
            }
        })
        .collect();
    let empty = results.is_empty();
    drop(engine);

    // Posición de cada fila (las que llevan título de sección son más altas;
    // las de la Tienda son de dos líneas), para que la interfaz se desplace bien.
    let row_height = if mode == Some("store") {
        STORE_ROW_HEIGHT
    } else {
        ROW_HEIGHT
    };
    let mut top = 0.0f32;
    let tops: Vec<f32> = rows
        .iter()
        .map(|r| {
            let y = top;
            top += row_height
                + if r.header.is_empty() {
                    0.0
                } else {
                    HEADER_HEIGHT
                };
            y
        })
        .collect();
    let has_extra = !rows.is_empty();
    app.ui.set_row_tops(ModelRc::new(VecModel::from(tops)));
    app.model.set(rows);
    app.ui.set_has_card(has_card);
    // Si buscas una canción en `sp <texto>`, el primer Enter busca directamente.
    let initial_sel = if is_media && has_extra { 1 } else { 0 };
    app.ui.set_selected(initial_sel);
    app.ui.set_mode(mode_label(mode).into());
    if empty && !query.is_empty() && !from_extension {
        app.ui
            .set_hint(vermar_core::t("Sin resultados", "No results").into());
    } else {
        app.ui.set_hint(SharedString::new());
    }
    update_live(app, live);
}

/// Modos cuya lista cambia sola mientras se ve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Live {
    Off,
    /// Procesos: se vuelven a medir cada 1,5 s.
    Processes,
    /// Traducir: se mira cada 100 ms si llegó la traducción (y solo entonces
    /// se redibuja).
    Translate,
    /// SVGL: lo mismo, con el catálogo y los logos que se van bajando.
    Logos,
    /// Google Fonts: el catálogo, las vistas previas y los avisos de descarga.
    Fonts,
    /// Spotify: cada medio segundo avanza la barra de progreso y se vuelve a
    /// leer Spotify (si cambió la canción o la pausa, se rearma la lista).
    Media,
}

/// Separa título, subtítulo y píldora accesoria (estilo Apple/Raycast) para
/// proyectos (`code `) y resultados con `badge` propio (como procesos `k `).
fn format_row_visuals(
    r: &vermar_core::ResultItem,
) -> (String, String, String, &'static str) {
    if let Some(badge) = &r.badge {
        return (
            r.title.clone(),
            r.subtitle.clone(),
            badge.to_string(),
            r.badge_tone,
        );
    }

    // Proyectos recientes (`code ` y búsqueda global): editor en píldora acentuada.
    if r.key.starts_with("project:") {
        return (
            r.title.clone(),
            r.subtitle.clone(),
            r.kind.to_string(),
            "accent",
        );
    }

    (r.title.clone(), r.subtitle.clone(), String::new(), "")
}

/// Título y subtítulo de un comando: sin el prefijo "Herramienta: " en el
/// título (con la primera letra en mayúscula) y con el nombre de la
/// herramienta de subtítulo. Si el título ya es el nombre de la herramienta,
/// se deja el subtítulo que traía.
fn command_labels(title: &str, subtitle: &str, tool: &str) -> (String, String) {
    let stripped = title
        .strip_prefix(tool)
        .and_then(|rest| rest.strip_prefix(": "))
        .map(|rest| {
            let mut chars = rest.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        });
    match stripped {
        Some(t) if !t.is_empty() => (t, tool.to_string()),
        _ if title.eq_ignore_ascii_case(tool) => (title.to_string(), subtitle.to_string()),
        _ => (title.to_string(), tool.to_string()),
    }
}

/// La expresión de la calculadora en pedazos, con los operadores aparte para
/// verlos más claros (como Raycast): `8+8*2` → `8` `+` `8` `×` `2`. Vacía si
/// tiene letras ("10 km a mi", "100 usd") o es muy larga (no cabría y no se
/// puede recortar): entonces la tarjeta muestra el texto entero.
fn calc_parts(text: &str) -> Vec<CalcPart> {
    let text = text.trim();
    if text.chars().any(char::is_alphabetic) || text.chars().count() > 22 {
        return Vec::new();
    }
    let mut parts: Vec<CalcPart> = Vec::new();
    for c in text.chars().filter(|c| !c.is_whitespace()) {
        let (c, op) = match c {
            '*' | 'x' | '×' => ('×', true),
            '/' | '÷' => ('÷', true),
            '+' | '-' | '−' | '^' | '%' => (c, true),
            _ => (c, false),
        };
        match parts.last_mut() {
            Some(last) if !op && !last.op => last.text.push_str(c.encode_utf8(&mut [0; 4])),
            _ => parts.push(CalcPart {
                text: c.to_string().into(),
                op,
            }),
        }
    }
    parts
}

/// La tarjeta "Ahora suena" a partir del resultado de Spotify y lo último leído.
fn media_card(app: &App, item: &vermar_core::ResultItem) -> MediaCard {
    let np = app.spotify.now();
    let mut card = MediaCard {
        title: item.title.as_str().into(),
        subtitle: item.subtitle.as_str().into(),
        artist: np.artist.as_str().into(),
        album: np.album.as_str().into(),
        playing: np.playing,
        running: np.running,
        can_next: np.can_next,
        can_previous: np.can_previous,
        has_shuffle: np.shuffle.is_some(),
        shuffle: np.shuffle.unwrap_or(false),
        has_repeat: np.repeat.is_some(),
        repeat_active: np.repeat.is_some_and(|r| r != vermar_media::Repeat::Off),
        repeat_track: np.repeat == Some(vermar_media::Repeat::Track),
        action: engine::label_of(item).into(),
        ..Default::default()
    };
    let scale = app.ui.window().scale_factor();
    if let Some(path) = np.art.as_ref().filter(|_| np.running) {
        let mut cache = app.media_art.borrow_mut();
        if cache.as_ref().is_none_or(|(p, _)| p != path)
            && let Ok(image) = slint::Image::load_from_path(path)
        {
            // Achicada al tamaño real de la portada grande (244 px lógicos).
            let side = (244.0 * scale).round() as u32;
            *cache = Some((path.clone(), imgscale::fit(&image, side, side, true)));
        }
        if let Some((_, image)) = cache.as_ref().filter(|(p, _)| p == path) {
            card.art = image.clone();
            card.has_art = true;
        }
    }
    if np.running && !np.title.is_empty() {
        media_account(app, &np, &mut card, scale);
    }
    set_media_progress(&mut card, &np);
    card
}

/// Lo que dice la cuenta en la tarjeta: si te gusta la canción y en cuáles
/// de tus playlists está.
fn media_account(app: &App, np: &vermar_media::NowPlaying, card: &mut MediaCard, scale: f32) {
    let connected = matches!(app.spotify.auth_status(), vermar_media::AuthStatus::Connected(_));
    let about = app.spotify.about(np);
    // Primero la playlist que está sonando, aunque no sea tuya.
    let mut tags: Vec<(String, Option<String>)> = Vec::new();
    if let Some(name) = &np.playlist {
        let art = np.playlist_art.as_ref().map(|p| p.to_string_lossy().into_owned());
        tags.push((name.clone(), art));
    }
    let checking = about.as_ref().is_none_or(|a| a.checking);
    let liked = about.as_ref().and_then(|a| a.liked);
    for tag in about.map(|a| a.playlists).unwrap_or_default() {
        if !tags.iter().any(|(name, _)| *name == tag.0) {
            tags.push(tag);
        }
    }
    if connected {
        card.liked = match liked {
            Some(true) => "yes",
            Some(false) => "no",
            None if checking => "checking",
            // No se sabe: esa línea no sale.
            None => "",
        }
        .into();
        card.playlists_note = match (checking, liked) {
            (true, _) => vermar_core::t("Revisando…", "Checking…"),
            (false, Some(_)) => vermar_core::t("Ninguna", "None"),
            _ => "",
        }
        .into();
    }
    // Se reparten en renglones según lo que ocupa cada una, más o menos.
    const WIDTH: f32 = 250.0;
    let side = (18.0 * scale).round() as u32;
    let mut cache = app.media_tags.borrow_mut();
    let mut lines: Vec<Vec<PlaylistTag>> = Vec::new();
    let mut used = WIDTH;
    for (name, path) in tags {
        let width = (name.chars().count() as f32 * 6.8 + 44.0).min(240.0);
        if used + width > WIDTH {
            lines.push(Vec::new());
            used = 0.0;
        }
        used += width;
        let mut tag = PlaylistTag { name: name.into(), ..Default::default() };
        if let Some(path) = path {
            let key = format!("{side}:{path}");
            if !cache.iter().any(|(k, _)| *k == key)
                && let Ok(image) = slint::Image::load_from_path(std::path::Path::new(&path))
            {
                if cache.len() >= 24 {
                    cache.remove(0);
                }
                cache.push((key.clone(), imgscale::fit(&image, side, side, true)));
            }
            if let Some((_, image)) = cache.iter().find(|(k, _)| *k == key) {
                tag.art = image.clone();
                tag.has_art = true;
            }
        }
        if let Some(line) = lines.last_mut() {
            line.push(tag);
        }
    }
    let lines: Vec<ModelRc<PlaylistTag>> =
        lines.into_iter().map(|l| ModelRc::new(VecModel::from(l))).collect();
    card.playlists = ModelRc::new(VecModel::from(lines));
}

/// Barra y tiempos de la tarjeta según la posición de ahora.
fn set_media_progress(card: &mut MediaCard, np: &vermar_media::NowPlaying) {
    if !np.running || np.duration.is_zero() || np.title.is_empty() {
        card.total = SharedString::new();
        return;
    }
    let pos = np.position_now();
    card.progress = pos.as_secs_f32() / np.duration.as_secs_f32();
    card.elapsed = vermar_media::clock(pos).into();
    card.total = vermar_media::clock(np.duration).into();
}

/// Prende, cambia o apaga la actualización automática de la lista.
fn update_live(app: &App, live: Live) {
    if live == Live::Off {
        app.live.stop();
        app.live_kind.set(Live::Off);
        return;
    }
    if app.live.running() && app.live_kind.get() == live {
        return;
    }
    app.live_kind.set(live);
    let every = match live {
        Live::Translate | Live::Logos | Live::Fonts => Duration::from_millis(100),
        // Spotify: se mira cada 100 ms si llegó la búsqueda o una carátula
        // (con 500 ms se notaba la espera), pero lo que suena en Windows se
        // vuelve a leer cada 500 ms, como antes.
        Live::Media => Duration::from_millis(100),
        _ => Duration::from_millis(1500),
    };
    let tick = std::cell::Cell::new(0u32);
    app.live.start(slint::TimerMode::Repeated, every, move || {
        let Some(app) = APP.with(|a| a.borrow().clone()) else {
            return;
        };
        if !*app.visible.borrow() {
            app.live.stop();
            app.live_kind.set(Live::Off);
            return;
        }
        if live == Live::Translate && !app.translate.take_changed() {
            return;
        }
        if live == Live::Media {
            let n = tick.get().wrapping_add(1);
            tick.set(n);
            let slow = n % 5 == 0;
            if slow {
                app.spotify.refresh();
            }
            // Con el panel de acciones o el menú abiertos no se toca la lista:
            // se pone al día al cerrarlos.
            let free = !app.ui.get_actions_open() && !app.ui.get_menu_open();
            let lyrics = app.spotify_view.get() == Some(vermar_media::View::Lyrics);
            take_notices(&app);
            if free && (app.spotify.take_changed() || (lyrics && app.spotify.lyric_moved())) {
                refresh_keeping_selection(&app);
            } else if slow && app.ui.get_has_card() && app.ui.get_card_kind() == "media" {
                let mut card = app.ui.get_media();
                set_media_progress(&mut card, &app.spotify.now());
                app.ui.set_media(card);
            }
            if free && lyrics {
                follow_lyrics(&app);
            }
            return;
        }
        if live == Live::Logos {
            // Llegó el catálogo (la cuadrícula estaba vacía) o algún logo.
            if app.svgl.take_changed() && !app.ui.get_category_open() {
                if app.ui.get_emoji_count() == 0 {
                    let text = app.ui.get_query();
                    refresh_results(&app, &text);
                } else {
                    app.emoji_model.refresh_images();
                }
            }
            return;
        }
        if live == Live::Fonts {
            // Llegó el catálogo, alguna vista previa o terminó una descarga.
            if app.fonts.take_changed() && !app.ui.get_category_open() {
                if app.ui.get_emoji_count() == 0 {
                    let text = app.ui.get_query();
                    refresh_results(&app, &text);
                } else {
                    app.emoji_model.refresh_images();
                }
            }
            take_notices(&app);
            return;
        }
        // Con el panel de acciones o el menú abiertos no se toca la lista.
        if !app.ui.get_actions_open() && !app.ui.get_menu_open() {
            refresh_keeping_selection(&app);
        }
    });
}

/// La letra sigue a la canción: el renglón que suena queda elegido y en el
/// centro, hasta que muevas la selección.
fn follow_lyrics(app: &App) {
    let engine = app.engine.borrow();
    let results = engine.results();
    let selected = results.get(app.ui.get_selected().max(0) as usize);
    let Some(key) = app.spotify.follow_lyrics(selected.map(|r| r.key.as_str())) else {
        return;
    };
    let index = results.iter().position(|r| r.key == key);
    drop(engine);
    if let Some(index) = index {
        app.ui.set_selected(index as i32);
        app.ui.invoke_center_selected();
    }
}

/// Vuelve a buscar lo mismo, sin perder la fila seleccionada (si sigue en la
/// lista, aunque se haya movido; si no, la que quedó en su lugar) ni el aviso
/// de abajo (p. ej. "Otra vez para confirmar").
fn refresh_keeping_selection(app: &App) {
    // En la cuadrícula de colores se sigue a la muestra (por su clave).
    if app.ui.get_emoji_mode() && app.ui.get_grid_kind() == "colors" {
        let selected = app.ui.get_emoji_selected().max(0) as usize;
        let key = app.emoji_model.swatch(selected).map(|s| s.key);
        let hint = app.ui.get_hint();
        let text = app.ui.get_query();
        refresh_results(app, &text);
        let count = app.ui.get_emoji_count().max(0) as usize;
        if count > 0 {
            let index = key
                .and_then(|key| app.emoji_model.swatch_with_key(&key))
                .unwrap_or(selected.min(count - 1));
            update_emoji_selection(app, index, true);
        }
        if !hint.is_empty() {
            app.ui.set_hint(hint);
        }
        return;
    }
    // Las portadas: lo mismo, y si no se movió la lista se queda donde estaba.
    let text = app.ui.get_query();
    if app.ui.get_emoji_mode()
        && app.ui.get_grid_kind() == "covers"
        && let Some(view) = app.spotify_view.get()
        && app.spotify.grid(view, &text)
    {
        let selected = app.ui.get_emoji_selected().max(0) as usize;
        let key = app.emoji_model.swatch(selected).map(|s| s.key);
        fill_cover_grid(app, &format!("{} {text}", view.prefix()));
        let count = app.ui.get_emoji_count().max(0) as usize;
        let index = key
            .and_then(|key| app.emoji_model.swatch_with_key(&key))
            .unwrap_or(selected.min(count.saturating_sub(1)));
        update_emoji_selection(app, index, index != selected);
        return;
    }
    let selected = app.ui.get_selected().max(0) as usize;
    let key = app
        .engine
        .borrow()
        .results()
        .get(selected)
        .map(|r| r.key.clone());
    let hint = app.ui.get_hint();
    let text = app.ui.get_query();
    refresh_results(app, &text);
    let count = app.engine.borrow().results().len();
    let index = key
        .and_then(|key| {
            app.engine
                .borrow()
                .results()
                .iter()
                .position(|r| r.key == key)
        })
        .unwrap_or(selected);
    if count > 0 {
        app.ui.set_selected(index.min(count - 1) as i32);
    }
    if !hint.is_empty() {
        app.ui.set_hint(hint);
    }
}

/// Nombre visible de un modo (el proveedor que reclamó la búsqueda).
fn mode_label(mode: Option<&str>) -> &'static str {
    use vermar_core::t;
    match mode {
        Some("clipboard") => t("Portapapeles", "Clipboard"),
        Some("files") => t("Archivos", "Files"),
        Some("processes") => t("Procesos", "Processes"),
        Some("translate") => t("Traducir", "Translate"),
        Some("projects") => t("Proyectos", "Projects"),
        Some("colors") => t("Colores", "Colors"),
        Some("svgl") => "SVG Logos",
        Some("google-fonts") => "Google Fonts",
        Some("spotify") => "Spotify",
        Some("zoom") => "Zoom",
        Some("store") => t("Tienda", "Store"),
        Some("emoji") => "Emoji",
        Some("snippets") => "Snippets",
        Some("web") => t("Búsqueda web", "Web Search"),
        Some(_) => t("Resultados", "Results"),
        None => "",
    }
}

/// "Ctrl+Shift+L" → ("Ctrl", "Shift", "L"); "Ctrl+Right" → ("Ctrl", "", "→").
fn shortcut_keys(shortcut: &'static str) -> (&'static str, &'static str, &'static str) {
    let mut parts: Vec<&'static str> = shortcut.split('+').collect();
    let key = match parts.pop().unwrap_or("") {
        "Right" => "→",
        "Left" => "←",
        "Up" => "↑",
        "Down" => "↓",
        "Enter" => "↵",
        other => other,
    };
    (
        parts.first().copied().unwrap_or(""),
        parts.get(1).copied().unwrap_or(""),
        key,
    )
}

fn logo_action_style(action: vermar_svgl::LogoAction) -> vermar_core::ActionStyle {
    use vermar_core::ActionStyle as S;
    use vermar_svgl::LogoAction as A;
    match action {
        A::CopySvg => S::new("clipboard", 0),
        A::CopyOther | A::CopyWordmark => S::new("clipboard", 1),
        A::Save => S::new("download", 1),
        A::CopyUrl => S::new("link", 1),
        A::OpenSite => S::new("web", 2),
        A::TogglePin => S::new("pin", 1),
    }
}

fn font_action_style(action: vermar_fonts::FontAction) -> vermar_core::ActionStyle {
    use vermar_core::ActionStyle as S;
    use vermar_fonts::FontAction as A;
    match action {
        A::CopyLink => S::new("code", 0),
        A::CopyImport | A::CopyFamilyCss | A::CopyName => S::new("clipboard", 1),
        A::CopyCssUrl => S::new("link", 1),
        A::Download => S::new("download", 1),
        A::OpenSpecimen => S::new("web", 2),
        A::TogglePin => S::new("pin", 1),
    }
}

/// Cambia el idioma activo en vivo en todas las ventanas abiertas y refresca
/// las vistas y menús del launcher sin reiniciar.
pub(crate) fn apply_language(app: &App, language: config::Language) {
    vermar_core::i18n::set_lang(language.resolve());
    app.svgl.clear_failed();
    app.fonts.clear_failed();
    app.translate.clear_failed();
    app.spotify.clear_cache();
    i18n::apply!(app.ui);
    settings::set_lang();
    welcome::set_lang();
    notes::set_lang();
    traymenu::set_lang();
    show_menu(app, "");
    if app.ui.get_actions_open() {
        app.ui.set_actions_open(false);
    }
    if app.ui.get_category_open() {
        app.ui.set_category_open(false);
    }
    if app.store_view.get() {
        app.ui.set_emoji_categories(store::filter_rows(""));
        store::refresh_detail(app);
    } else if let Some(view) = app.spotify_view.get() {
        app.ui.set_view_placeholder(view.placeholder().into());
        app.ui.set_view_title(view.title().into());
        show_spotify_filters(app, view, "");
    } else if let Some(view) = app.colors_view.get() {
        app.ui.set_view_placeholder(view.placeholder().into());
        app.ui.set_view_title(view.title().into());
        show_colors_filters(app, view, "");
    } else if let Some(view) = app.translate_view.get() {
        app.ui.set_view_placeholder(view.placeholder().into());
        app.ui.set_view_title(view.title().into());
        translate_ui::show_filters(app, "");
    } else if app.logos_view.get() {
        show_logo_filters(app, "");
    } else if app.ui.get_emoji_mode() {
        if app.ui.get_grid_kind() == "fonts" {
            show_font_filters(app, "");
        } else {
            show_emoji_categories(&app.ui, "");
            let cat = vermar_snippets::EmojiCategory::ALL
                .get(app.emoji_category.get())
                .copied()
                .unwrap_or(vermar_snippets::EmojiCategory::All);
            app.ui.set_emoji_category_label(cat.label().into());
        }
    }
}

/// Abre el panel Ctrl+K con las acciones de `app.actions` (sin submenú).
fn show_actions(app: &App, filter: &str) {
    app.open_submenu.borrow_mut().take();
    app.ui.set_actions_submenu(SharedString::new());
    show_action_rows(app, filter);
}

/// Llena el panel con las acciones que coinciden con `filter`: las del
/// submenú abierto, o todas. Los submenús son una sola fila con `›`; al
/// buscar, sus acciones salen sueltas ("Copiar como › OKLCH").
fn show_action_rows(app: &App, filter: &str) {
    let filter = filter.trim();
    let mut fuzzy = vermar_core::Fuzzy::new();
    fuzzy.set_query(filter);
    let mut last_group: Option<u8> = None;
    let actions = app.actions.borrow();
    let submenus = app.action_submenus.borrow();
    let styles = app.action_styles.borrow();
    let open = app.open_submenu.borrow();
    let mut rows: Vec<ActionRow> = Vec::new();
    let mut last_submenu = "";
    let scale = app.ui.window().scale_factor();
    for (i, label) in actions.iter().enumerate() {
        let submenu = submenus.get(i).and_then(Option::as_ref);
        let title = submenu.map_or("", |s| s.title.as_str());
        let declared = styles.get(i).copied().unwrap_or_default();
        // (lo que dice, su número, su atajo, estilo declarado)
        let (shown, index, own, chosen_style) = if let Some(open) = &*open {
            if title != open {
                continue;
            }
            let st = if !declared.is_default() {
                declared
            } else {
                submenu.map_or_else(Default::default, |s| s.style)
            };
            (label.clone(), i as i32, "", st)
        } else if let Some(submenu) = submenu {
            if filter.is_empty() {
                // Una fila por submenú: la de su primera acción.
                if std::mem::replace(&mut last_submenu, title) == title {
                    continue;
                }
                (title.to_string(), -1 - i as i32, submenu.shortcut, submenu.style)
            } else {
                let st = if !declared.is_default() {
                    declared
                } else {
                    submenu.style
                };
                (format!("{title} › {label}"), i as i32, "", st)
            }
        } else {
            let own = app.action_keys.borrow().get(i).copied().unwrap_or("");
            (label.clone(), i as i32, own, declared)
        };
        if !filter.is_empty() && fuzzy.score(&shown).is_none() {
            continue;
        }
        // Enter = la principal; Ctrl+Enter = la segunda; las demás, su
        // atajo propio si tienen ("Ctrl+Shift+L").
        let (modifier, modifier2, key) = if !own.is_empty() {
            shortcut_keys(own)
        } else {
            match i {
                0 => ("", "", "↵"),
                1 => ("Ctrl", "", "↵"),
                _ => ("", "", ""),
            }
        };
        let (icon, group, destructive) = (
            if chosen_style.icon.is_empty() {
                "run"
            } else {
                chosen_style.icon
            },
            if chosen_style.is_default() {
                u8::from(i > 0)
            } else {
                chosen_style.group
            },
            chosen_style.destructive,
        );
        let separator_before = i > 0 && last_group.is_some_and(|g| g != group);
        // El título de la sección va en la primera de sus acciones.
        let section = if last_group != Some(group) && open.is_none() { chosen_style.title } else { "" };
        last_group = Some(group);
        // El que trae una extensión: una imagen o un emoji.
        let emoji = icon.strip_prefix("emoji:").unwrap_or_default();
        let image = match icon.contains(':') && emoji.is_empty() {
            true => extensions_ui::small_icon(&vermar_core::Icon::Image(icon.into()), false, scale),
            false => None,
        };
        rows.push(ActionRow {
            section: section.into(),
            has_image: image.is_some(),
            image: image.unwrap_or_default(),
            emoji: emoji.into(),
            label: shown.into(),
            icon: icon.into(),
            modifier: modifier.into(),
            modifier2: modifier2.into(),
            key: key.into(),
            index,
            separator_before,
            destructive,
        });
    }
    app.ui.set_actions(ModelRc::new(VecModel::from(rows)));
}

/// Llegó un ícono nuevo del hilo de íconos.
fn on_icon_ready(key: String) {
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        app.model.icon_ready(&key);
    }
    settings::icon_ready(&key);
}

/// Llegó un emoji rasterizado con DirectWrite (COLRv1 3D).
fn on_emoji_ready(emoji: String) {
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        app.emoji_model.emoji_ready(&emoji);
    }
}

/// Escribe una línea en `%LOCALAPPDATA%\vermar\vermar.log`.
fn log(line: &str) {
    use std::io::Write;
    let Some(dir) = config::cache_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("vermar.log"))
    {
        let _ = writeln!(f, "{line}");
    }
}
