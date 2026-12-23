//! El menú del ícono junto al reloj (clic derecho), con el diseño del de
//! Raycast en lugar del menú de Windows.
//!
//! A propósito es corto: lo de Vermar y las tres herramientas que más usas
//! ([`tools::most_used`]). Spotify y Colores se usan ahí mismo, en un submenú
//! que se abre en el mismo lugar; las demás se abren en Vermar.
//!
//! No toma el foco, como los menús de Windows: así no se cierra el cuadro de
//! los íconos ocultos. Por eso el teclado y los clics de afuera le llegan por
//! [`win::MenuWatch`]. La ventana se crea la primera vez y se guarda oculta.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, VecModel};
use vermar_media::menu::{Part, Row};
use windows::Win32::Foundation::HWND;

use crate::tray::TrayEvent;
use crate::{APP, App, TrayMenuWindow, TrayRow, theme, tools, win};

/// Tamaños lógicos: deben coincidir con traymenu.slint.
const WIDTH: f32 = 240.0;
const ROW_H: f32 = 32.0;
const LINE_H: f32 = 3.0;
const PADDING: f32 = 4.0;
/// Más alto que esto, se desplaza (p. ej. muchas playlists).
const MAX_H: f32 = 560.0;
/// Lo mínimo entre el menú y el borde de la pantalla.
const MARGIN: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Colors,
    Spotify(Part),
}

/// Lo que hace una fila.
#[derive(Debug, Clone, Copy)]
enum Act {
    Nothing,
    Back,
    Open(Page),
    Run(TrayEvent),
}

type Rows = Vec<(TrayRow, Act)>;

struct Menu {
    window: TrayMenuWindow,
    /// Las páginas abiertas; la última es la que se ve.
    trail: RefCell<Vec<Page>>,
    acts: RefCell<Vec<Act>>,
    open: Cell<bool>,
    /// Cambia con cada página: lo que llegue tarde para otra no cuenta.
    round: Cell<u64>,
    /// Dónde se hizo el clic.
    at: Cell<(i32, i32)>,
    /// La ventana que está al frente: si cambia, el menú se cierra.
    front: Cell<Option<HWND>>,
    input: RefCell<Option<win::MenuWatch>>,
    front_timer: slint::Timer,
}

thread_local! {
    static MENU: RefCell<Option<Rc<Menu>>> = const { RefCell::new(None) };
}

fn app() -> Option<Rc<App>> {
    APP.with(|a| a.borrow().clone())
}

fn item(icon: &str, text: &str, act: Act) -> (TrayRow, Act) {
    let row = TrayRow {
        kind: "item".into(),
        text: text.into(),
        icon: icon.into(),
        sub: matches!(act, Act::Open(_)),
        ..Default::default()
    };
    (row, act)
}

fn note(icon: &str, text: &str) -> (TrayRow, Act) {
    let (mut row, act) = item(icon, text, Act::Nothing);
    row.kind = "note".into();
    (row, act)
}

fn line() -> (TrayRow, Act) {
    let (mut row, act) = item("", "", Act::Nothing);
    row.kind = "line".into();
    (row, act)
}

/// El título de un submenú: vuelve al anterior.
fn back(text: &str) -> Rows {
    let (mut row, act) = item("chevron-left", text, Act::Back);
    row.kind = "back".into();
    vec![(row, act), line()]
}

/// Abre el menú donde se hizo el clic (`at`, en píxeles de la pantalla).
pub fn open(at: (i32, i32)) {
    let Some(app) = app() else {
        return;
    };
    let menu = match MENU.with(|m| m.borrow().clone()) {
        Some(menu) => menu,
        None => {
            let Ok(window) = TrayMenuWindow::new() else {
                return;
            };
            let menu = Rc::new(Menu {
                window,
                trail: RefCell::new(Vec::new()),
                acts: RefCell::new(Vec::new()),
                open: Cell::new(false),
                round: Cell::new(0),
                at: Cell::new(at),
                front: Cell::new(None),
                input: RefCell::new(None),
                front_timer: slint::Timer::default(),
            });
            menu.window.on_run(run);
            menu.window.on_back(go_back);
            MENU.with(|m| *m.borrow_mut() = Some(menu.clone()));
            menu
        }
    };
    if tools::is_active(&app.config.borrow(), "spotify") {
        app.spotify.menu_open();
    }
    if app.config.borrow().theme == crate::config::Theme::System {
        crate::apply_theme(&app, false);
    }
    theme::set_colors!(menu.window, app.colors.get());
    crate::i18n::apply!(menu.window);
    menu.at.set(at);
    menu.open.set(true);
    *menu.trail.borrow_mut() = vec![Page::Main];
    let rows = main_rows(&app);

    match win::hwnd_of(menu.window.window()) {
        Some(h) => {
            win::set_cloaked(h, true);
            fill(&menu, rows);
            win::show_on_top(h);
            reveal(&menu, h);
        }
        None => {
            // La primera vez: lejos de la vista hasta que tenga su estilo.
            let (x, y) = at;
            let place = slint::PhysicalPosition::new(x, y + 20_000);
            menu.window.window().set_position(place);
            let quiet = win::NoActivate::new();
            let _ = menu.window.show();
            fill(&menu, rows);
            first_show(0, quiet);
        }
    }
}

/// Le da su estilo a la ventana en cuanto Windows la creó.
fn first_show(attempt: u32, quiet: Option<win::NoActivate>) {
    let Some(menu) = MENU.with(|m| m.borrow().clone()) else {
        return;
    };
    match win::hwnd_of(menu.window.window()) {
        Some(h) => {
            win::set_cloaked(h, true);
            win::silence_beeps(h);
            win::style_as_menu(h);
            win::style_rounded(h);
            // Windows ya le puso un botón en la barra de tareas.
            win::drop_taskbar_button(h);
            win::show_on_top(h);
            drop(quiet);
            place(&menu);
            reveal(&menu, h);
        }
        None if attempt < 40 => {
            slint::Timer::single_shot(Duration::from_millis(5), move || {
                first_show(attempt + 1, quiet)
            });
        }
        None => menu.open.set(false),
    }
}

/// Actualiza el idioma en el menú de la bandeja si ya fue creado.
pub fn set_lang() {
    MENU.with(|m| {
        if let Some(menu) = &*m.borrow() {
            crate::i18n::apply!(menu.window);
            if menu.open.get() {
                close();
            }
        }
    });
}

/// Se ve cuando ya está dibujado: así no se alcanza a ver lo de la vez pasada.
fn reveal(menu: &Rc<Menu>, h: HWND) {
    if let Some(app) = app() {
        win::set_acrylic(h, theme::active(&app.config.borrow()).dark);
    }
    menu.window.invoke_reset();
    menu.window.window().request_redraw();
    let menu = menu.clone();
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        if !menu.open.get() {
            return;
        }
        win::set_cloaked(h, false);
        *menu.input.borrow_mut() = Some(win::MenuWatch::new(h, on_input));
        menu.front.set(None);
        let m = Rc::downgrade(&menu);
        menu.front_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(150),
            move || {
                // Alt+Tab, el atajo de Vermar… (los primeros 150 ms no
                // cuentan: el clic en el ícono todavía está cambiando el foco).
                let front = win::foreground_window();
                if let Some(menu) = m.upgrade()
                    && let Some(before) = menu.front.replace(front)
                    && front != Some(before)
                {
                    close();
                }
            },
        );
    });
}

fn on_input(input: win::MenuInput) {
    match input {
        win::MenuInput::Outside | win::MenuInput::Escape => close(),
        win::MenuInput::Key(key) => {
            if let Some(menu) = MENU.with(|m| m.borrow().clone()) {
                menu.window.invoke_press(key.into());
            }
        }
    }
}

pub fn close() {
    let Some(menu) = MENU.with(|m| m.borrow().clone()) else {
        return;
    };
    menu.front_timer.stop();
    menu.input.borrow_mut().take();
    if !menu.open.replace(false) {
        return;
    }
    menu.round.set(menu.round.get() + 1);
    if let Some(h) = win::hwnd_of(menu.window.window()) {
        win::hide_window(h);
    }
}

fn run(index: i32) {
    let Some(menu) = MENU.with(|m| m.borrow().clone()) else {
        return;
    };
    let act = menu.acts.borrow().get(index.max(0) as usize).copied();
    match act.unwrap_or(Act::Nothing) {
        Act::Nothing => {}
        Act::Back => go_back(),
        Act::Open(page) => {
            menu.trail.borrow_mut().push(page);
            show_page(&menu, page);
        }
        Act::Run(event) => {
            close();
            // La lupa trabaja sobre lo que se ve: se espera a que Windows
            // termine de cerrar el cuadro de los íconos ocultos.
            let wait = if win::leave_taskbar() { 200 } else { 20 };
            slint::Timer::single_shot(Duration::from_millis(wait), move || {
                crate::on_tray_event(event);
            });
        }
    }
}

/// Vuelve al menú anterior. En el principal no hace nada.
fn go_back() {
    let Some(menu) = MENU.with(|m| m.borrow().clone()) else {
        return;
    };
    let page = {
        let mut trail = menu.trail.borrow_mut();
        if trail.len() < 2 {
            return;
        }
        trail.pop();
        trail.last().copied().unwrap_or(Page::Main)
    };
    show_page(&menu, page);
}

fn show_page(menu: &Rc<Menu>, page: Page) {
    let Some(app) = app() else {
        return;
    };
    menu.round.set(menu.round.get() + 1);
    let part = match page {
        Page::Main => return turn(menu, main_rows(&app)),
        Page::Colors => return turn(menu, color_rows(&app)),
        Page::Spotify(part) => part,
    };
    // Spotify se lee en otro hilo. Casi siempre llega enseguida: el aviso de
    // "Cargando…" solo sale si se demora.
    let round = menu.round.get();
    let control = app.spotify.clone();
    let _ = std::thread::Builder::new()
        .name("tray-spotify".into())
        .spawn(move || {
            let rows = control.menu_rows(part);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(menu) = MENU.with(|m| m.borrow().clone())
                    && menu.round.get() == round
                {
                    // Ya llegó: que el aviso no salga después.
                    menu.round.set(round + 1);
                    turn(&menu, spotify_rows(part, rows));
                }
            });
        });
    let menu = menu.clone();
    slint::Timer::single_shot(Duration::from_millis(180), move || {
        if menu.round.get() == round {
            let mut rows = back(spotify_title(part));
            rows.push(note("", vermar_core::t("Cargando…", "Loading…")));
            turn(&menu, rows);
        }
    });
}

/// Cambia lo que se ve, con el menú abierto.
fn turn(menu: &Menu, rows: Rows) {
    if menu.open.get() {
        fill(menu, rows);
        menu.window.invoke_reset();
    }
}

fn fill(menu: &Menu, rows: Rows) {
    let height: f32 = rows
        .iter()
        .map(|(row, _)| if row.kind == "line" { LINE_H } else { ROW_H })
        .sum();
    let (rows, acts): (Vec<TrayRow>, Vec<Act>) = rows.into_iter().unzip();
    *menu.acts.borrow_mut() = acts;
    menu.window.set_rows(ModelRc::new(VecModel::from(rows)));
    menu.window.set_content_height(height + PADDING * 2.0);
    place(menu);
}

/// Donde abre los menús Windows: la esquina de abajo en el mouse (o la de
/// arriba, con la barra de tareas arriba), sin salirse de la pantalla.
fn place(menu: &Menu) {
    let Some(h) = win::hwnd_of(menu.window.window()) else {
        return;
    };
    let (x, y) = menu.at.get();
    let scale = win::monitor_scale_at(x, y);
    let height = menu.window.get_content_height().min(MAX_H) * scale;
    let (x, y, w, h_px) = spot(
        (x, y),
        ((WIDTH * scale).round() as i32, height.round() as i32),
        win::work_area_at(x, y),
        (MARGIN * scale) as i32,
    );
    let before = win::monitor_scale(h);
    win::set_rect(h, x, y, w, h_px);
    // Al pasar a una pantalla con otra escala, Windows le cambia el tamaño.
    if win::monitor_scale(h) != before {
        win::set_rect(h, x, y, w, h_px);
    }
}

/// Dónde va un menú de tamaño `size` para un clic en `at`.
fn spot(
    at: (i32, i32),
    size: (i32, i32),
    (left, top, right, bottom): (i32, i32, i32, i32),
    margin: i32,
) -> (i32, i32, i32, i32) {
    let w = size.0;
    let h = size.1.min(bottom - top - margin * 2);
    let fits = at.0 + w <= right - margin;
    let x = if fits { at.0 } else { at.0 - w };
    let y = if at.1 - h >= top { at.1 - h } else { at.1 };
    (
        x.clamp(left + margin, (right - w - margin).max(left + margin)),
        y.clamp(top + margin, bottom - h - margin),
        w,
        h,
    )
}

fn main_rows(app: &App) -> Rows {
    use vermar_core::t;
    let mut rows = vec![
        item("open", t("Abrir Vermar", "Open Vermar"), Act::Run(TrayEvent::Open)),
        line(),
    ];
    for (tool, name) in tools::most_used(app) {
        let act = match tool.id {
            "spotify" => Act::Open(Page::Spotify(Part::Main)),
            "colors" => Act::Open(Page::Colors),
            _ => Act::Run(TrayEvent::Tool(tool.open)),
        };
        rows.push(item(tool.icon, name, act));
    }
    rows.extend([
        line(),
        item(
            "folder",
            t("Carpeta de scripts", "Scripts Folder"),
            Act::Run(TrayEvent::ScriptsFolder),
        ),
        line(),
        note(
            "tag",
            t(
                concat!("Versión ", env!("CARGO_PKG_VERSION")),
                concat!("Version ", env!("CARGO_PKG_VERSION")),
            ),
        ),
        item("gear", t("Ajustes…", "Settings…"), Act::Run(TrayEvent::Settings)),
        line(),
        item("power", t("Salir", "Quit"), Act::Run(TrayEvent::Quit)),
    ]);
    rows
}

fn color_rows(app: &App) -> Rows {
    use vermar_core::t;
    let (favorites, recent) = app.picker.tray_colors();
    let mut rows = back(t("Colores", "Colors"));
    rows.push(item(
        "eyedropper",
        t("Elegir color", "Pick Color"),
        Act::Run(TrayEvent::PickColor),
    ));
    for (is_fav, title, colors) in [
        (true, t("Favoritos", "Favorites"), &favorites),
        (false, t("Recientes", "Recent"), &recent),
    ] {
        if colors.is_empty() {
            continue;
        }
        rows.extend([line(), note("", title)]);
        for (rgb, label) in colors {
            let mut row = item("", label, Act::Run(TrayEvent::CopyColor(*rgb)));
            row.0.image = crate::icons::swatch(*rgb, true);
            row.0.has_image = true;
            rows.push(row);
        }
        if is_fav {
            rows.push(item(
                "star",
                t("Ver todos los favoritos", "View all favorites"),
                Act::Run(TrayEvent::FavoriteColors),
            ));
        }
    }
    rows
}

fn spotify_title(part: Part) -> &'static str {
    use vermar_core::t;
    match part {
        Part::Main => "Spotify",
        Part::Playlists => t("Agregar a una playlist", "Add to Playlist"),
        Part::Devices => t("Elegir dispositivo", "Choose Device"),
    }
}

fn spotify_rows(part: Part, list: Vec<Row>) -> Rows {
    let mut rows = back(spotify_title(part));
    for row in list {
        let icon = row.icon();
        rows.push(match row {
            Row::Separator => line(),
            Row::Note(text) => note("", &text),
            Row::Sub(part, text) => item(icon, text, Act::Open(Page::Spotify(part))),
            Row::Item(id, text, on) => {
                let mut row = item(icon, &text, Act::Run(TrayEvent::Spotify(id)));
                row.0.checked = on;
                row
            }
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_menu_no_se_sale_de_la_pantalla() {
        let work = (0, 0, 1920, 1032); // barra de tareas abajo
        // Cabe a la derecha del mouse: la esquina de abajo queda en el clic.
        assert_eq!(
            spot((1500, 990), (300, 400), work, 8),
            (1500, 590, 300, 400)
        );
        // En la barra y cerca de la esquina: hacia la izquierda y encima.
        assert_eq!(
            spot((1900, 1060), (300, 400), work, 8),
            (1600, 624, 300, 400)
        );
        // Barra arriba: va debajo.
        let work = (0, 48, 1920, 1080);
        assert_eq!(spot((960, 20), (300, 400), work, 8), (960, 56, 300, 400));
        // Más alto que la pantalla: se achica.
        assert_eq!(spot((960, 1000), (300, 5000), work, 8).3, 1016);
    }
}
