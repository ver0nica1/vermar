//! Temas de color.
//!
//! Los temas son datos, no código: vienen en `themes.toml` (dentro del
//! programa) y puedes agregar los tuyos como archivos `.toml` en
//! `%APPDATA%\vermar\themes`, o como `.json` copiados de Raycast (Theme
//! Studio → "Copy as JSON", o ray.so/themes).
//!
//! Funcionan como los de Raycast: pocos colores base (fondo, fondo de abajo,
//! texto y selección) y el resto de los tonos sale del texto con
//! transparencia (texto secundario al 60 %, bordes al 10 %…); la fila elegida
//! es el color de selección, también con transparencia. Así todo se ve bien sobre el
//! fondo translúcido y desenfocado de las ventanas, sin manchas opacas.
//!
//! En config.toml, `theme_dark` y `theme_light` dicen cuál usar en cada modo, y
//! `theme` ("system", "light" o "dark") cuál de los dos va ahora.

use std::sync::{Mutex, OnceLock};

use serde::Deserialize;

use crate::config::Config;

const BUILTIN: &str = include_str!("../themes.toml");
pub const DEFAULT_DARK: &str = "raycast-dark";
pub const DEFAULT_LIGHT: &str = "raycast-light";
/// Colores opcionales: los que usa un tema que no los nombra.
const DEFAULT_SHADOW: &str = "#00000040";
const DEFAULT_DANGER: &str = "#dc2626";
/// Transparencias de Raycast para los tonos que salen de los colores base.
const SECONDARY_ALPHA: f32 = 0.6;
const BORDER_ALPHA: f32 = 0.1;
/// La fila elegida: el color de selección del tema al 10 %. Medido en Dawn en
/// capturas de Raycast: #602aff sobre #e5dfe7 da #d8cdea. En los oscuros va más
/// fuerte para que se note igual (como `nav-selected` en common.slint).
const SELECTION_ALPHA: f32 = 0.1;
const SELECTION_ALPHA_DARK: f32 = 0.2;
/// Raycast no pinta el fondo del tema sólido: lo pone al 40 % sobre el fondo
/// neutro de la ventana de Windows. Por eso sus temas se ven suaves (Overmar
/// es #d9f9ff, pero en pantalla queda #effbfe). Medido en capturas de Raycast
/// para Windows.
const BACKGROUND_ALPHA: f32 = 0.4;
const BASE_LIGHT: Rgba = [
    0xf3 as f32 / 255.0,
    0xf3 as f32 / 255.0,
    0xf5 as f32 / 255.0,
    1.0,
];
const BASE_DARK: Rgba = [
    0x1f as f32 / 255.0,
    0x1f as f32 / 255.0,
    0x1f as f32 / 255.0,
    1.0,
];

/// Un color RGBA con componentes de 0 a 1 (para poder mezclarlos).
pub type Rgba = [f32; 4];

/// Los colores con nombre de un tema.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    pub background: Rgba,
    /// Fondo de abajo: la ventana va en degradado de `background` (arriba) a
    /// este (al 70 % de la altura), como en Raycast.
    pub background_secondary: Rgba,
    pub selection: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub accent: Rgba,
    /// El color de selección del tema tal cual (opaco): Raycast tiñe con él
    /// la tarjeta de la calculadora (lila en Dawn, azul pizarra en Sky).
    pub tint: Rgba,
    pub border: Rgba,
    /// Sombra de paneles flotantes, avisos e interruptores.
    pub shadow: Rgba,
    /// Errores (avisos y mensajes en rojo).
    pub danger: Rgba,
}

impl Colors {
    /// Mezcla `self` con `other`: `t = 0` es `self`, `t = 1` es `other`.
    pub fn lerp(&self, other: &Colors, t: f32) -> Colors {
        let mix =
            |a: Rgba, b: Rgba| -> Rgba { std::array::from_fn(|i| a[i] * (1.0 - t) + b[i] * t) };
        Colors {
            background: mix(self.background, other.background),
            background_secondary: mix(self.background_secondary, other.background_secondary),
            selection: mix(self.selection, other.selection),
            text: mix(self.text, other.text),
            text_secondary: mix(self.text_secondary, other.text_secondary),
            accent: mix(self.accent, other.accent),
            tint: mix(self.tint, other.tint),
            border: mix(self.border, other.border),
            shadow: mix(self.shadow, other.shadow),
            danger: mix(self.danger, other.danger),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeDef {
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub colors: Colors,
}

/// Así se escribe un tema en el archivo. Solo `background`, `text` y
/// `selection` son obligatorios (como en Raycast); los demás tonos salen de
/// esos. Los temas propios del formato anterior (con `text_secondary` y
/// `border`) siguen valiendo tal cual.
#[derive(Deserialize, Default)]
struct RawTheme {
    id: String,
    name: String,
    dark: bool,
    background: String,
    background_secondary: Option<String>,
    text: String,
    selection: String,
    accent: Option<String>,
    text_secondary: Option<String>,
    border: Option<String>,
    shadow: Option<String>,
    danger: Option<String>,
    red: Option<String>,
}

/// Un tema de Raycast tal como lo copia Theme Studio o lo baja ray.so.
#[derive(Deserialize)]
struct RaycastTheme {
    name: String,
    appearance: String,
    colors: RaycastColors,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RaycastColors {
    background: String,
    background_secondary: Option<String>,
    text: String,
    selection: String,
    accent: Option<String>,
    red: Option<String>,
}

fn with_alpha(c: Rgba, a: f32) -> Rgba {
    [c[0], c[1], c[2], c[3] * a]
}

/// Los colores de un tema a partir de los que nombra (ver [`RawTheme`]).
fn derive(t: &RawTheme, color: &mut dyn FnMut(&str, &str) -> Option<Rgba>) -> Option<Colors> {
    let background = color("background", &t.background)?;
    let text = color("text", &t.text)?;
    let selection = color("selection", &t.selection)?;
    let mut opt = |name: &str, v: &Option<String>| -> Option<Option<Rgba>> {
        match v {
            Some(v) => color(name, v).map(Some),
            None => Some(None),
        }
    };
    let background_secondary = opt("background_secondary", &t.background_secondary)?;
    let accent = opt("accent", &t.accent)?;
    let text_secondary = opt("text_secondary", &t.text_secondary)?;
    let border = opt("border", &t.border)?;
    let shadow = opt("shadow", &t.shadow)?;
    let danger = opt("danger", &t.danger)?;
    let red = opt("red", &t.red)?;
    // Formato anterior: `selection` ya era el color de la fila, y el fondo
    // va tal cual.
    let legacy = t.text_secondary.is_some() || t.border.is_some();
    let base = if t.dark { BASE_DARK } else { BASE_LIGHT };
    let tone = |c: Rgba| -> Rgba {
        if legacy {
            c
        } else {
            let a = BACKGROUND_ALPHA * c[3];
            std::array::from_fn(|i| {
                if i == 3 {
                    1.0
                } else {
                    base[i] * (1.0 - a) + c[i] * a
                }
            })
        }
    };
    Some(Colors {
        background: tone(background),
        background_secondary: tone(background_secondary.unwrap_or(background)),
        selection: if legacy {
            selection
        } else {
            // Los de selección gris (Light y Dark) se notan igual con 10 %.
            let strong = t.dark && is_vivid(selection);
            with_alpha(selection, if strong { SELECTION_ALPHA_DARK } else { SELECTION_ALPHA })
        },
        text,
        text_secondary: text_secondary.unwrap_or(with_alpha(text, SECONDARY_ALPHA)),
        // Sin acento propio, el de selección.
        accent: accent.unwrap_or(selection),
        // En el formato anterior `selection` es el de la fila (casi
        // transparente): ahí tiñe el acento.
        tint: {
            let c = if legacy {
                accent.unwrap_or(selection)
            } else {
                selection
            };
            [c[0], c[1], c[2], 1.0]
        },
        border: border.unwrap_or(with_alpha(text, BORDER_ALPHA)),
        shadow: shadow.unwrap_or(parse_color(DEFAULT_SHADOW).expect("válido")),
        danger: danger
            .or(red)
            .unwrap_or(parse_color(DEFAULT_DANGER).expect("válido")),
    })
}

/// Un tema de Raycast (`.json`); `id` sale del nombre del archivo.
fn parse_raycast(id: &str, text: &str, errors: &mut Vec<String>) -> Option<ThemeDef> {
    let rt: RaycastTheme = match serde_json::from_str(text) {
        Ok(t) => t,
        Err(e) => {
            errors.push(e.to_string());
            return None;
        }
    };
    let c = rt.colors;
    let raw = RawTheme {
        id: id.to_string(),
        name: rt.name.trim().to_string(),
        dark: rt.appearance != "light",
        background: c.background,
        background_secondary: c.background_secondary,
        text: c.text,
        selection: c.selection,
        accent: c.accent,
        red: c.red,
        ..Default::default()
    };
    let colors = derive(&raw, &mut |name, value| {
        let c = parse_color(value);
        if c.is_none() {
            errors.push(format!("el color {name} = \"{value}\" no es válido"));
        }
        c
    })?;
    Some(ThemeDef {
        id: raw.id,
        name: raw.name,
        dark: raw.dark,
        colors,
    })
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(default)]
    theme: Vec<RawTheme>,
}

/// Lee los temas de un texto TOML. Los temas con un color mal escrito se
/// saltan (con el motivo en `errors`).
fn parse(text: &str, errors: &mut Vec<String>) -> Vec<ThemeDef> {
    let file: RawFile = match toml::from_str(text) {
        Ok(f) => f,
        Err(e) => {
            errors.push(e.to_string());
            return Vec::new();
        }
    };
    file.theme
        .into_iter()
        .filter_map(|t| {
            let mut color = |name: &str, value: &str| {
                let c = parse_color(value);
                if c.is_none() {
                    errors.push(format!(
                        "tema «{}»: el color {name} = \"{value}\" no es válido",
                        t.id
                    ));
                }
                c
            };
            let colors = derive(&t, &mut color)?;
            Some(ThemeDef {
                id: t.id.trim().to_string(),
                name: t.name.trim().to_string(),
                dark: t.dark,
                colors,
            })
        })
        .collect()
}

/// `"#RRGGBB"` o `"#RRGGBBAA"`.
pub fn parse_color(text: &str) -> Option<Rgba> {
    let hex = text.trim().strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    let alpha = if hex.len() == 8 { byte(6)? } else { 255 };
    Some([
        byte(0)? as f32 / 255.0,
        byte(2)? as f32 / 255.0,
        byte(4)? as f32 / 255.0,
        alpha as f32 / 255.0,
    ])
}

/// Los temas de fábrica, leídos una sola vez en todo el proceso.
fn builtin_themes() -> &'static [ThemeDef] {
    static THEMES: OnceLock<Vec<ThemeDef>> = OnceLock::new();
    THEMES.get_or_init(|| {
        let mut errors = Vec::new();
        let themes = parse(BUILTIN, &mut errors);
        debug_assert!(errors.is_empty(), "themes.toml tiene errores: {errors:?}");
        themes
    })
}

/// Caché de `all()` (de fábrica + propios en `%APPDATA%\vermar\themes`),
/// invalidada cuando cambia la carpeta de configuración.
static ALL_CACHE: Mutex<Option<(Vec<ThemeDef>, Vec<String>)>> = Mutex::new(None);

/// Fuerza volver a leer los temas propios del disco la próxima vez.
pub fn invalidate_cache() {
    *ALL_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Todos los temas: los de fábrica y los de `%APPDATA%\vermar\themes` (un
/// tema propio con el mismo `id` reemplaza al de fábrica). Devuelve también
/// los errores de los archivos propios, para avisarlos.
pub fn all() -> (Vec<ThemeDef>, Vec<String>) {
    if let Some(cached) = ALL_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return cached;
    }
    let mut errors = Vec::new();
    let mut themes = builtin_themes().to_vec();
    if let Some(dir) = crate::config::config_dir().map(|d| d.join("themes"))
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        let mut files: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("toml") || e.eq_ignore_ascii_case("json")
                })
            })
            .collect();
        files.sort();
        for path in files {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let mut file_errors = Vec::new();
            let is_json = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"));
            let found = if is_json {
                let id = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    .replace(' ', "-");
                parse_raycast(&id, &text, &mut file_errors)
                    .into_iter()
                    .collect()
            } else {
                parse(&text, &mut file_errors)
            };
            for theme in found {
                match themes.iter_mut().find(|t| t.id == theme.id) {
                    Some(existing) => *existing = theme,
                    None => themes.push(theme),
                }
            }
            errors.extend(file_errors.into_iter().map(|e| format!("{name}: {e}")));
        }
    }
    let result = (themes, errors);
    *ALL_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(result.clone());
    result
}

/// El tema que va ahora según la configuración (y el modo de Windows si
/// `theme = "system"`). Si el `id` no existe, el de fábrica de ese modo.
pub fn active(config: &Config) -> ThemeDef {
    let dark = crate::live::dark_mode(config.theme);
    pick(&all().0, config, dark)
}

fn pick(themes: &[ThemeDef], config: &Config, dark: bool) -> ThemeDef {
    let wanted = if dark {
        &config.theme_dark
    } else {
        &config.theme_light
    };
    let fallback = if dark { DEFAULT_DARK } else { DEFAULT_LIGHT };
    themes
        .iter()
        .find(|t| t.id == *wanted && t.dark == dark)
        .or_else(|| themes.iter().find(|t| t.id == fallback))
        .cloned()
        .expect("los temas de fábrica existen")
}

/// El color de fondo como lo escribe el tema, sin suavizar (al revés de lo
/// que hace [`derive`]): para la muestra de cada tema en Ajustes.
pub fn vivid(c: Rgba, dark: bool) -> Rgba {
    let base = if dark { BASE_DARK } else { BASE_LIGHT };
    std::array::from_fn(|i| {
        ((c[i] - base[i] * (1.0 - BACKGROUND_ALPHA)) / BACKGROUND_ALPHA).clamp(0.0, 1.0)
    })
}

/// Los colores para la ventana de Ajustes. En los temas claros Raycast la
/// pinta sobre blanco, no sobre el gris del buscador ([`BASE_LIGHT`]): queda
/// más clara y la página elegida resalta. Medido en Dawn: de #fbf6fb arriba a
/// #ebe6fe abajo.
pub fn for_settings(mut c: Colors) -> Colors {
    let luminance =
        c.background[0] * 0.299 + c.background[1] * 0.587 + c.background[2] * 0.114;
    // Gradual, para que no salte al pasar de un tema oscuro a uno claro.
    let light = ((luminance - 0.4) / 0.4).clamp(0.0, 1.0);
    for bg in [&mut c.background, &mut c.background_secondary] {
        for i in 0..3 {
            let extra = (1.0 - BASE_LIGHT[i]) * (1.0 - BACKGROUND_ALPHA);
            bg[i] = (bg[i] + extra * light).min(1.0);
        }
    }
    c
}

/// El color propio del tema: el de selección (morado en Dawn, azul lavanda
/// en Sky…). Si es gris, blanco o negro (los temas de Raycast), el acento.
pub fn brand(c: &Colors) -> Rgba {
    if is_vivid(c.tint) { c.tint } else { c.accent }
}

/// ¿Es un color, y no un gris, blanco o negro?
fn is_vivid([r, g, b, _]: Rgba) -> bool {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    max > 0.0 && (max - min) / max >= 0.25
}

/// Color de Slint a partir de un `Rgba`.
pub fn slint_color(c: Rgba) -> slint::Color {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    slint::Color::from_argb_u8(byte(c[3]), byte(c[0]), byte(c[1]), byte(c[2]))
}

/// Pone los colores en el global `Theme` de una ventana (el launcher o los
/// ajustes: cada ventana tiene su propia copia del global).
macro_rules! set_colors {
    ($component:expr, $colors:expr) => {{
        use slint::ComponentHandle as _;
        let c = $colors;
        let g = $component.global::<crate::Theme>();
        g.set_background(crate::theme::slint_color(c.background));
        g.set_background_secondary(crate::theme::slint_color(c.background_secondary));
        g.set_selection(crate::theme::slint_color(c.selection));
        g.set_text(crate::theme::slint_color(c.text));
        g.set_text_secondary(crate::theme::slint_color(c.text_secondary));
        g.set_accent(crate::theme::slint_color(c.accent));
        g.set_tint(crate::theme::slint_color(c.tint));
        g.set_border(crate::theme::slint_color(c.border));
        g.set_shadow(crate::theme::slint_color(c.shadow));
        g.set_danger(crate::theme::slint_color(c.danger));
        g.set_brand(crate::theme::slint_color(crate::theme::brand(&c)));
    }};
}
pub(crate) use set_colors;

/// Actualiza el logo de Vermar en el global `Theme` al tamaño físico exacto
/// para la escala `scale`, evitando el reescalado borroso del renderizador por software.
macro_rules! set_logos {
    ($component:expr, $scale:expr) => {{
        use slint::ComponentHandle as _;
        let s = $scale;
        let g = $component.global::<crate::Theme>();
        g.on_tile_icon(|name, size, scale| crate::imgscale::tile_icon(&name, size, scale));
        g.on_spinner(crate::imgscale::spinner);
        g.set_scale(s);
        g.set_logo_16(crate::imgscale::vermar_logo(16.0, s, true));
        g.set_logo_20(crate::imgscale::vermar_logo(20.0, s, true));
        g.set_logo_24(crate::imgscale::vermar_logo(24.0, s, true));
        g.set_logo_30(crate::imgscale::vermar_logo(30.0, s, true));
        g.set_logo_56(crate::imgscale::vermar_logo(56.0, s, false));
        g.set_logo_84(crate::imgscale::vermar_logo(84.0, s, false));
    }};
}
pub(crate) use set_logos;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_temas_de_fabrica_son_validos_y_hay_de_los_dos_modos() {
        let mut errors = Vec::new();
        let themes = parse(BUILTIN, &mut errors);
        assert!(errors.is_empty(), "{errors:?}");
        let dark = themes.iter().filter(|t| t.dark).count();
        let light = themes.iter().filter(|t| !t.dark).count();
        assert!(dark >= 4 && light >= 4, "oscuros {dark}, claros {light}");
        assert!(themes.iter().any(|t| t.id == DEFAULT_DARK && t.dark));
        assert!(themes.iter().any(|t| t.id == DEFAULT_LIGHT && !t.dark));
        // Sin ids repetidos.
        let mut ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), themes.len());
    }

    #[test]
    fn el_color_propio_es_el_de_seleccion_y_si_es_gris_el_acento() {
        let themes = parse(BUILTIN, &mut Vec::new());
        let get = |id: &str| themes.iter().find(|t| t.id == id).unwrap().colors;
        let dawn = get("dawn");
        assert_eq!(brand(&dawn), dawn.tint);
        assert_eq!(brand(&dawn), parse_color("#602aff").unwrap());
        for id in [DEFAULT_DARK, DEFAULT_LIGHT] {
            let c = get(id);
            assert_eq!(brand(&c), c.accent, "{id}");
        }
    }

    #[test]
    fn la_fila_elegida_lleva_el_color_de_seleccion_del_tema() {
        let themes = parse(BUILTIN, &mut Vec::new());
        let get = |id: &str| themes.iter().find(|t| t.id == id).unwrap().colors;
        // Dawn, sobre el fondo de una captura de Raycast.
        let (s, bg) = (get("dawn").selection, parse_color("#e5dfe7").unwrap());
        let want = parse_color("#d8cdea").unwrap();
        for i in 0..3 {
            let got = bg[i] * (1.0 - s[3]) + s[i] * s[3];
            assert!((got - want[i]).abs() < 2.0 / 255.0, "{got} {}", want[i]);
        }
        for t in &themes {
            assert_eq!(t.colors.selection[..3], t.colors.tint[..3], "{}", t.id);
        }
    }

    #[test]
    fn el_fondo_vivo_es_el_que_escribe_el_tema() {
        for (id, top) in [("dawn", "#fff1f7"), ("sunset", "#451a08"), ("raycast-dark", "#000000")] {
            let t = builtin_themes().iter().find(|t| t.id == id).unwrap();
            let (got, want) = (vivid(t.colors.background, t.dark), parse_color(top).unwrap());
            for i in 0..4 {
                assert!((got[i] - want[i]).abs() < 0.005, "{id}: {got:?} {want:?}");
            }
        }
    }

    #[test]
    fn ajustes_usa_el_fondo_claro_de_raycast() {
        let themes = parse(BUILTIN, &mut Vec::new());
        let get = |id: &str| themes.iter().find(|t| t.id == id).unwrap().colors;
        let near = |c: Rgba, hex: &str| {
            let want = parse_color(hex).unwrap();
            (0..3).all(|i| (c[i] - want[i]).abs() < 5.0 / 255.0)
        };
        let dawn = for_settings(get("dawn"));
        assert!(near(dawn.background, "#fbf6fb"), "{:?}", dawn.background);
        assert!(near(dawn.background_secondary, "#ebe6fe"));
        // Los oscuros no cambian.
        assert_eq!(for_settings(get("sky")), get("sky"));
    }

    #[test]
    fn lee_colores_con_y_sin_transparencia() {
        assert_eq!(parse_color("#ff0000"), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(parse_color("#00000000"), Some([0.0, 0.0, 0.0, 0.0]));
        assert_eq!(parse_color("ff0000"), None);
        assert_eq!(parse_color("#ff00"), None);
        assert_eq!(parse_color("#gg0000"), None);
    }

    #[test]
    fn un_tema_con_un_color_mal_escrito_se_salta_y_se_avisa() {
        let text = r##"
[[theme]]
id = "malo"
name = "Malo"
dark = true
background = "rojo"
selection = "#000000"
text = "#ffffff"
text_secondary = "#888888"
accent = "#ff0000"
border = "#222222"
"##;
        let mut errors = Vec::new();
        assert!(parse(text, &mut errors).is_empty());
        assert!(errors[0].contains("background"), "{errors:?}");
    }

    #[test]
    fn elige_el_tema_del_modo_y_cae_al_de_fabrica_si_no_existe() {
        let themes = parse(BUILTIN, &mut Vec::new());
        let mut config = crate::config::parse("").unwrap();
        config.theme_dark = "sunset".into();
        config.theme_light = "no-existe".into();
        assert_eq!(pick(&themes, &config, true).id, "sunset");
        assert_eq!(pick(&themes, &config, false).id, DEFAULT_LIGHT);
        // Un tema claro elegido como oscuro no vale: va el de fábrica.
        config.theme_dark = "dawn".into();
        assert_eq!(pick(&themes, &config, true).id, DEFAULT_DARK);
    }

    #[test]
    fn sombra_y_error_son_opcionales() {
        let base = r##"
dark = true
background = "#000000"
selection = "#111111"
text = "#ffffff"
text_secondary = "#888888"
accent = "#ff0000"
border = "#222222"
"##;
        let text = format!(
            "[[theme]]
id = \"a\"
name = \"A\"{base}
             [[theme]]
id = \"b\"
name = \"B\"{base}shadow = \"#00000080\"
danger = \"#ff5555\"
"
        );
        let mut errors = Vec::new();
        let themes = parse(&text, &mut errors);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            themes[0].colors.shadow,
            parse_color(DEFAULT_SHADOW).unwrap()
        );
        assert_eq!(
            themes[0].colors.danger,
            parse_color(DEFAULT_DANGER).unwrap()
        );
        assert_eq!(themes[1].colors.shadow, parse_color("#00000080").unwrap());
        assert_eq!(themes[1].colors.danger, parse_color("#ff5555").unwrap());
    }

    #[test]
    fn la_mezcla_va_de_un_tema_al_otro() {
        let themes = parse(BUILTIN, &mut Vec::new());
        let (a, b) = (&themes[0].colors, &themes[1].colors);
        assert_eq!(a.lerp(b, 0.0), *a);
        assert_eq!(a.lerp(b, 1.0), *b);
    }
}
