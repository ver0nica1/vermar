//! Ventanas: acomodar la ventana en la que estabas, escribiendo dónde la
//! quieres (como "Window Management" de Raycast): mitades, tercios, cuartos,
//! sextos, maximizar, centrar, minimizar, siempre encima, a otra pantalla…
//!
//! Actúa sobre la ventana que estaba al frente antes de abrir Vermar (o la
//! del frente, si el comando se lanza con su propio atajo). Los comandos se
//! buscan en español o en inglés ("mitad izquierda" o "left half") y no se
//! muestran en la pantalla inicial (serían 46): aparecen al escribir.
//!
//! Lo que no hace: mover ventanas a otro escritorio virtual (Windows solo lo
//! permite con las ventanas propias) ni tocar las de apps abiertas como
//! administrador (Windows no lo deja; se avisa).

mod icons;
mod layout;
#[cfg_attr(not(windows), path = "nowindow.rs")]
mod window;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use vermar_core::{Action, Icon, Outcome, Provider, Query, ResultItem, i18n, score, t};

use layout::{Gaps, Rect, Region};
use window::{Screen, Window};

/// Hacia dónde crece una mitad al repetir el comando.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// Qué hace cada comando.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    /// Una zona fija de la pantalla.
    Region(Region),
    /// Una mitad; al repetirla (con "cambiar al repetir") pasa a ⅔ y a ⅓.
    Half(Side, Region),
    Maximize,
    AlmostMaximize,
    MaximizeHeight,
    MaximizeWidth,
    Center,
    Reasonable,
    Restore,
    Minimize,
    TopMost,
    NextScreen,
    PreviousScreen,
}

const T: f32 = 1.0 / 3.0;
const TT: f32 = 2.0 / 3.0;
const fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> Op {
    Op::Region(Region(x0, y0, x1, y1))
}

/// (id, título, nombre en inglés para buscar, qué hace). El orden es el de
/// la página de Ajustes. Los ids van en las claves (`wm:<id>`) que guardan
/// los atajos y el uso: no se cambian.
pub const COMMANDS: &[(&str, &str, &str, Op)] = &[
    (
        "left-half",
        "Mitad izquierda",
        "Left Half",
        Op::Half(Side::Left, Region(0.0, 0.0, 0.5, 1.0)),
    ),
    (
        "right-half",
        "Mitad derecha",
        "Right Half",
        Op::Half(Side::Right, Region(0.5, 0.0, 1.0, 1.0)),
    ),
    (
        "top-half",
        "Mitad superior",
        "Top Half",
        Op::Half(Side::Top, Region(0.0, 0.0, 1.0, 0.5)),
    ),
    (
        "bottom-half",
        "Mitad inferior",
        "Bottom Half",
        Op::Half(Side::Bottom, Region(0.0, 0.5, 1.0, 1.0)),
    ),
    (
        "center-half",
        "Mitad central",
        "Center Half",
        r(0.25, 0.0, 0.75, 1.0),
    ),
    ("maximize", "Maximizar", "Maximize", Op::Maximize),
    (
        "almost-maximize",
        "Casi maximizar",
        "Almost Maximize",
        Op::AlmostMaximize,
    ),
    (
        "maximize-height",
        "Maximizar alto",
        "Maximize Height",
        Op::MaximizeHeight,
    ),
    (
        "maximize-width",
        "Maximizar ancho",
        "Maximize Width",
        Op::MaximizeWidth,
    ),
    ("center", "Centrar", "Center", Op::Center),
    (
        "reasonable-size",
        "Tamaño razonable",
        "Reasonable Size",
        Op::Reasonable,
    ),
    ("restore", "Restaurar", "Restore", Op::Restore),
    ("minimize", "Minimizar", "Minimize", Op::Minimize),
    (
        "always-on-top",
        "Siempre encima",
        "Toggle Always on Top",
        Op::TopMost,
    ),
    (
        "next-display",
        "Mover a pantalla siguiente",
        "Move to Next Display",
        Op::NextScreen,
    ),
    (
        "previous-display",
        "Mover a pantalla anterior",
        "Move to Previous Display",
        Op::PreviousScreen,
    ),
    (
        "first-third",
        "Primer tercio",
        "First Third",
        r(0.0, 0.0, T, 1.0),
    ),
    (
        "center-third",
        "Tercio central",
        "Center Third",
        r(T, 0.0, TT, 1.0),
    ),
    (
        "last-third",
        "Último tercio",
        "Last Third",
        r(TT, 0.0, 1.0, 1.0),
    ),
    (
        "first-two-thirds",
        "Primeros dos tercios",
        "First Two Thirds",
        r(0.0, 0.0, TT, 1.0),
    ),
    (
        "center-two-thirds",
        "Dos tercios centrales",
        "Center Two Thirds",
        r(1.0 / 6.0, 0.0, 5.0 / 6.0, 1.0),
    ),
    (
        "last-two-thirds",
        "Últimos dos tercios",
        "Last Two Thirds",
        r(T, 0.0, 1.0, 1.0),
    ),
    (
        "top-third",
        "Tercio superior",
        "Top Third",
        r(0.0, 0.0, 1.0, T),
    ),
    (
        "middle-third",
        "Tercio del medio",
        "Middle Third",
        r(0.0, T, 1.0, TT),
    ),
    (
        "bottom-third",
        "Tercio inferior",
        "Bottom Third",
        r(0.0, TT, 1.0, 1.0),
    ),
    (
        "top-two-thirds",
        "Dos tercios superiores",
        "Top Two Thirds",
        r(0.0, 0.0, 1.0, TT),
    ),
    (
        "bottom-two-thirds",
        "Dos tercios inferiores",
        "Bottom Two Thirds",
        r(0.0, T, 1.0, 1.0),
    ),
    (
        "first-fourth",
        "Primer cuarto",
        "First Fourth",
        r(0.0, 0.0, 0.25, 1.0),
    ),
    (
        "second-fourth",
        "Segundo cuarto",
        "Second Fourth",
        r(0.25, 0.0, 0.5, 1.0),
    ),
    (
        "third-fourth",
        "Tercer cuarto",
        "Third Fourth",
        r(0.5, 0.0, 0.75, 1.0),
    ),
    (
        "last-fourth",
        "Último cuarto",
        "Last Fourth",
        r(0.75, 0.0, 1.0, 1.0),
    ),
    (
        "first-three-fourths",
        "Primeros tres cuartos",
        "First Three Fourths",
        r(0.0, 0.0, 0.75, 1.0),
    ),
    (
        "center-three-fourths",
        "Tres cuartos centrales",
        "Center Three Fourths",
        r(0.125, 0.0, 0.875, 1.0),
    ),
    (
        "last-three-fourths",
        "Últimos tres cuartos",
        "Last Three Fourths",
        r(0.25, 0.0, 1.0, 1.0),
    ),
    (
        "top-three-fourths",
        "Tres cuartos superiores",
        "Top Three Fourths",
        r(0.0, 0.0, 1.0, 0.75),
    ),
    (
        "bottom-three-fourths",
        "Tres cuartos inferiores",
        "Bottom Three Fourths",
        r(0.0, 0.25, 1.0, 1.0),
    ),
    (
        "top-left-quarter",
        "Cuarto superior izquierdo",
        "Top Left Quarter",
        r(0.0, 0.0, 0.5, 0.5),
    ),
    (
        "top-right-quarter",
        "Cuarto superior derecho",
        "Top Right Quarter",
        r(0.5, 0.0, 1.0, 0.5),
    ),
    (
        "bottom-left-quarter",
        "Cuarto inferior izquierdo",
        "Bottom Left Quarter",
        r(0.0, 0.5, 0.5, 1.0),
    ),
    (
        "bottom-right-quarter",
        "Cuarto inferior derecho",
        "Bottom Right Quarter",
        r(0.5, 0.5, 1.0, 1.0),
    ),
    (
        "top-left-sixth",
        "Sexto superior izquierdo",
        "Top Left Sixth",
        r(0.0, 0.0, T, 0.5),
    ),
    (
        "top-center-sixth",
        "Sexto superior central",
        "Top Center Sixth",
        r(T, 0.0, TT, 0.5),
    ),
    (
        "top-right-sixth",
        "Sexto superior derecho",
        "Top Right Sixth",
        r(TT, 0.0, 1.0, 0.5),
    ),
    (
        "bottom-left-sixth",
        "Sexto inferior izquierdo",
        "Bottom Left Sixth",
        r(0.0, 0.5, T, 1.0),
    ),
    (
        "bottom-center-sixth",
        "Sexto inferior central",
        "Bottom Center Sixth",
        r(T, 0.5, TT, 1.0),
    ),
    (
        "bottom-right-sixth",
        "Sexto inferior derecho",
        "Bottom Right Sixth",
        r(TT, 0.5, 1.0, 1.0),
    ),
];

// --- Opciones (de config.toml, las cambia la app en vivo) ---

static GAP: AtomicU32 = AtomicU32::new(0);
static SCREEN_GAP: AtomicU32 = AtomicU32::new(0);
static CYCLE: AtomicBool = AtomicBool::new(true);

/// Espacio entre ventanas y contra el borde (en píxeles al 100 %), y si al
/// repetir una mitad pasa a ⅔ y ⅓.
pub fn set_options(gap: u32, screen_gap: u32, cycle: bool) {
    GAP.store(gap.min(64), Ordering::Relaxed);
    SCREEN_GAP.store(screen_gap.min(64), Ordering::Relaxed);
    CYCLE.store(cycle, Ordering::Relaxed);
}

fn gaps(screen: &Screen) -> Gaps {
    let px = |v: u32| (v as f32 * screen.scale).round() as i32;
    Gaps {
        windows: px(GAP.load(Ordering::Relaxed)),
        screen: px(SCREEN_GAP.load(Ordering::Relaxed)),
    }
}

/// Dónde estaba cada ventana antes de que Vermar la moviera (para
/// "Restaurar").
fn before() -> &'static Mutex<HashMap<Window, Rect>> {
    static BEFORE: OnceLock<Mutex<HashMap<Window, Rect>>> = OnceLock::new();
    BEFORE.get_or_init(Default::default)
}

fn remember(w: Window) {
    if w.is_maximized() || w.is_minimized() {
        return;
    }
    let mut map = before().lock().unwrap_or_else(|e| e.into_inner());
    map.entry(w).or_insert_with(|| w.visible_rect());
}

/// Una mitad hacia `side` de tamaño `f` (½, ⅔, ⅓).
fn half(side: Side, f: f32) -> Region {
    match side {
        Side::Left => Region(0.0, 0.0, f, 1.0),
        Side::Right => Region(1.0 - f, 0.0, 1.0, 1.0),
        Side::Top => Region(0.0, 0.0, 1.0, f),
        Side::Bottom => Region(0.0, 1.0 - f, 1.0, 1.0),
    }
}

/// La zona de una mitad: la primera vez ½; si ya está ahí (y se cambia al
/// repetir), la que sigue en ½ → ⅔ → ⅓ → ½.
fn next_half(work: Rect, current: Rect, side: Side, gaps: Gaps, cycle: bool) -> Rect {
    const SIZES: [f32; 3] = [0.5, TT, T];
    let rects = SIZES.map(|f| layout::place(work, half(side, f), gaps));
    if cycle && let Some(i) = rects.iter().position(|r| r.near(&current, 6)) {
        return rects[(i + 1) % rects.len()];
    }
    rects[0]
}

/// Ejecuta `op` sobre `w`.
fn apply(w: Window, op: Op) {
    let screen = w.screen();
    let gaps = gaps(&screen);
    let work = screen.work;
    let place = |region| layout::place(work, region, gaps);
    match op {
        Op::Region(region) => {
            remember(w);
            w.set_visible_rect(place(region));
        }
        Op::Half(side, _) => {
            remember(w);
            let current = w.visible_rect();
            let cycle = CYCLE.load(Ordering::Relaxed) && !w.is_maximized();
            w.set_visible_rect(next_half(work, current, side, gaps, cycle));
        }
        Op::Maximize => {
            remember(w);
            if gaps == Gaps::default() {
                w.maximize();
            } else {
                w.set_visible_rect(place(Region(0.0, 0.0, 1.0, 1.0)));
            }
        }
        Op::AlmostMaximize => {
            remember(w);
            w.set_visible_rect(place(Region(0.05, 0.05, 0.95, 0.95)));
        }
        Op::MaximizeHeight | Op::MaximizeWidth => {
            remember(w);
            w.unmaximize();
            let current = w.visible_rect();
            let vertical = op == Op::MaximizeHeight;
            w.set_visible_rect(layout::maximize_axis(work, current, gaps, vertical));
        }
        Op::Center => {
            remember(w);
            w.unmaximize();
            w.set_visible_rect(layout::center(work, w.visible_rect(), gaps));
        }
        Op::Reasonable => {
            remember(w);
            w.set_visible_rect(place(Region(0.2, 0.15, 0.8, 0.85)));
        }
        Op::Restore => {
            if w.is_maximized() || w.is_minimized() {
                w.restore();
            } else {
                let saved = before()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&w);
                if let Some(rect) = saved {
                    w.set_visible_rect(rect);
                }
            }
        }
        Op::Minimize => w.minimize(),
        Op::TopMost => w.set_topmost(!w.is_topmost()),
        Op::NextScreen | Op::PreviousScreen => {
            let screens = Screen::all();
            let Some(i) = screens.iter().position(|s| s.same(&screen)) else {
                return;
            };
            if screens.len() < 2 {
                return;
            }
            let n = screens.len();
            let to = if op == Op::NextScreen {
                screens[(i + 1) % n]
            } else {
                screens[(i + n - 1) % n]
            };
            let was_maximized = w.is_maximized();
            w.unmaximize();
            let moved = layout::move_between(w.visible_rect(), work, to.work);
            w.set_visible_rect(moved);
            if was_maximized {
                w.maximize();
            }
        }
    }
}

/// Lo que tarda el launcher en ocultarse y devolverle el foco a la ventana
/// (minimizarla antes de eso la dejaría "activa" pero minimizada).
const AFTER_HIDE: Duration = Duration::from_millis(60);

/// SVG del ícono del comando `id` (en memoria, sin tocar el disco).
pub fn icon_svg(id: &str) -> Option<String> {
    COMMANDS
        .iter()
        .find(|c| c.0 == id)
        .map(|c| icons::svg(c.3))
}

pub struct WindowsProvider {
    /// La ventana que estaba al frente al abrir Vermar.
    target: Option<Window>,
}

impl WindowsProvider {
    /// Los íconos se generan en memoria con [`icon_svg`]: cero accesos a disco al arrancar.
    pub fn new(_icon_dir: Option<PathBuf>) -> Self {
        Self { target: None }
    }

    fn item(&self, i: usize) -> ResultItem {
        let (id, title_es, title_en, _) = COMMANDS[i];
        let (title, alt) = if i18n::is_en() {
            (title_en, title_es)
        } else {
            (title_es, title_en)
        };
        ResultItem::new(format!("wm:{id}"), title, Action::Custom(i as u32))
            .alt_title(alt)
            .subtitle(alt)
            .kind(t("Ventana", "Window"))
            .primary_label(t("Acomodar", "Arrange"))
            .primary_icon("layout")
            .icon(Icon::Image(format!("wm:{id}")))
    }
}

impl Provider for WindowsProvider {
    fn name(&self) -> &'static str {
        "wm"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        // Con una sola letra saldrían casi todos: desde dos.
        if query.text.chars().count() < 2 {
            return;
        }
        for (i, (_, title, english, _)) in COMMANDS.iter().enumerate() {
            if let Some(s) = query.fuzzy.best_score([*title, *english]) {
                out.push(self.item(i).score(score::FUZZY_BASE + s));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        let subtitle = t("Ventanas", "Window Management");
        out.extend((0..COMMANDS.len()).map(|i| self.item(i).subtitle(subtitle)));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        let id = key.strip_prefix("wm:")?;
        let i = COMMANDS.iter().position(|c| c.0 == id)?;
        Some(self.item(i))
    }

    fn show_on_home(&self) -> bool {
        false
    }

    fn on_show(&mut self) {
        // Todavía está al frente la ventana de antes (Vermar aún no se ve).
        self.target = Window::foreground();
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        let Some(&(_, _, _, op)) = COMMANDS.get(id as usize) else {
            return Ok(Outcome::Hide);
        };
        // Con su atajo, la ventana es la del frente; desde el launcher, la
        // que estaba antes de abrirlo.
        let target = Window::foreground()
            .or(self.target)
            .filter(|w| w.is_movable())
            .ok_or_else(|| {
                t(
                    "no hay ninguna ventana para acomodar",
                    "there is no window to arrange",
                )
                .to_string()
            })?;
        if !target.allows_changes() {
            return Err(t(
                "esa ventana es de una app abierta como administrador; Windows no deja moverla",
                "that window belongs to an app running as administrator; Windows does not allow moving it",
            )
            .into());
        }
        std::thread::Builder::new()
            .name("ventanas".into())
            .spawn(move || {
                std::thread::sleep(AFTER_HIDE);
                apply(target, op);
            })
            .map_err(|e| e.to_string())?;
        Ok(Outcome::Hide)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_unicos_y_titulos_en_espanol() {
        let mut ids: Vec<&str> = COMMANDS.iter().map(|c| c.0).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
        assert!(
            COMMANDS
                .iter()
                .any(|c| c.1 == "Mitad izquierda" && c.2 == "Left Half")
        );
    }

    #[test]
    fn repetir_una_mitad_pasa_a_dos_tercios_y_un_tercio() {
        let work = Rect::new(0, 0, 1800, 1000);
        let g = Gaps::default();
        let somewhere = Rect::new(300, 200, 900, 700);
        let first = next_half(work, somewhere, Side::Left, g, true);
        assert_eq!(first, Rect::new(0, 0, 900, 1000));
        let second = next_half(work, first, Side::Left, g, true);
        assert_eq!(second, Rect::new(0, 0, 1200, 1000));
        let third = next_half(work, second, Side::Left, g, true);
        assert_eq!(third, Rect::new(0, 0, 600, 1000));
        assert_eq!(next_half(work, third, Side::Left, g, true), first);
        // Sin "cambiar al repetir", siempre la mitad.
        assert_eq!(next_half(work, first, Side::Left, g, false), first);
    }

    #[test]
    fn los_iconos_se_dibujan() {
        for (id, ..) in COMMANDS {
            let svg = icon_svg(id).expect(id);
            assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"), "{id}");
        }
        assert!(icon_svg("inexistente").is_none());
        let mut p = WindowsProvider::new(None);
        assert!(p.resolve("wm:left-half").is_some());
        assert!(p.resolve("app:algo").is_none());
    }

    #[test]
    fn items_y_comandos_bilingues() {
        use vermar_core::{ActionStyle, Fuzzy, Lang};

        let mut p = WindowsProvider::new(None);

        i18n::with_lang(Lang::Es, || {
            let item = p.item(0);
            assert_eq!(item.title, "Mitad izquierda");
            assert_eq!(item.alt_title.as_deref(), Some("Left Half"));
            assert_eq!(item.subtitle, "Left Half");
            assert_eq!(item.kind, "Ventana");
            assert_eq!(item.primary_label, Some("Acomodar"));
            assert_eq!(item.primary_style, ActionStyle::icon("layout"));

            let mut cmds = Vec::new();
            p.commands(&mut cmds);
            assert_eq!(cmds[0].title, "Mitad izquierda");
            assert_eq!(cmds[0].subtitle, "Ventanas");
        });

        i18n::with_lang(Lang::En, || {
            let item = p.item(0);
            assert_eq!(item.title, "Left Half");
            assert_eq!(item.alt_title.as_deref(), Some("Mitad izquierda"));
            assert_eq!(item.subtitle, "Mitad izquierda");
            assert_eq!(item.kind, "Window");
            assert_eq!(item.primary_label, Some("Arrange"));
            assert_eq!(item.primary_style, ActionStyle::icon("layout"));

            let mut cmds = Vec::new();
            p.commands(&mut cmds);
            assert_eq!(cmds[0].title, "Left Half");
            assert_eq!(cmds[0].subtitle, "Window Management");

            let mut fuzzy = Fuzzy::new();
            fuzzy.set_query("mitad izquierda");
            let mut q = Query {
                text: "mitad izquierda",
                raw: "mitad izquierda",
                fuzzy: &mut fuzzy,
            };
            let mut out = Vec::new();
            p.query(&mut q, &mut out);
            assert!(
                out.iter()
                    .any(|r| r.title == "Left Half" && r.subtitle == "Mitad izquierda")
            );
        });
    }
}
