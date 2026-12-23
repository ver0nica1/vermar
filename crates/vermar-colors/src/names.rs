//! Nombres de colores en español e inglés: los colores con nombre de CSS
//! (`coral`, `steelblue`…). A un color cualquiera se le da el nombre del más
//! parecido, midiendo la distancia en OKLab (que se parece a cómo vemos).

use vermar_core::{i18n, t};

use crate::format::oklab;

/// (color, nombre en español, nombre en inglés, nombre en CSS).
const NAMES: &[(u32, &str, &str, &str)] = &[
    (0xF0F8FF, "Azul Alicia", "Alice Blue", "aliceblue"),
    (0xFAEBD7, "Blanco antiguo", "Antique White", "antiquewhite"),
    (0x7FFFD4, "Aguamarina", "Aquamarine", "aquamarine"),
    (0xF0FFFF, "Azur", "Azure", "azure"),
    (0xF5F5DC, "Beige", "Beige", "beige"),
    (0xFFE4C4, "Bizcocho", "Bisque", "bisque"),
    (0x000000, "Negro", "Black", "black"),
    (
        0xFFEBCD,
        "Almendra blanqueada",
        "Blanched Almond",
        "blanchedalmond",
    ),
    (0x0000FF, "Azul", "Blue", "blue"),
    (0x8A2BE2, "Azul violeta", "Blue Violet", "blueviolet"),
    (0xA52A2A, "Marrón", "Brown", "brown"),
    (0xDEB887, "Madera", "Burly Wood", "burlywood"),
    (0x5F9EA0, "Azul cadete", "Cadet Blue", "cadetblue"),
    (0x7FFF00, "Chartreuse", "Chartreuse", "chartreuse"),
    (0xD2691E, "Chocolate", "Chocolate", "chocolate"),
    (0xFF7F50, "Coral", "Coral", "coral"),
    (0x6495ED, "Azul aciano", "Cornflower Blue", "cornflowerblue"),
    (0xFFF8DC, "Seda de maíz", "Cornsilk", "cornsilk"),
    (0xDC143C, "Carmesí", "Crimson", "crimson"),
    (0x00FFFF, "Cian", "Cyan", "cyan"),
    (0x00008B, "Azul oscuro", "Dark Blue", "darkblue"),
    (0x008B8B, "Cian oscuro", "Dark Cyan", "darkcyan"),
    (0xB8860B, "Vara de oro oscuro", "Dark Goldenrod", "darkgoldenrod"),
    (0xA9A9A9, "Gris oscuro", "Dark Gray", "darkgray"),
    (0x006400, "Verde oscuro", "Dark Green", "darkgreen"),
    (0xBDB76B, "Caqui oscuro", "Dark Khaki", "darkkhaki"),
    (0x8B008B, "Magenta oscuro", "Dark Magenta", "darkmagenta"),
    (
        0x556B2F,
        "Verde oliva oscuro",
        "Dark Olive Green",
        "darkolivegreen",
    ),
    (0xFF8C00, "Naranja oscuro", "Dark Orange", "darkorange"),
    (0x9932CC, "Orquídea oscura", "Dark Orchid", "darkorchid"),
    (0x8B0000, "Rojo oscuro", "Dark Red", "darkred"),
    (0xE9967A, "Salmón oscuro", "Dark Salmon", "darksalmon"),
    (0x8FBC8F, "Verde mar oscuro", "Dark Sea Green", "darkseagreen"),
    (
        0x483D8B,
        "Azul pizarra oscuro",
        "Dark Slate Blue",
        "darkslateblue",
    ),
    (
        0x2F4F4F,
        "Gris pizarra oscuro",
        "Dark Slate Gray",
        "darkslategray",
    ),
    (0x00CED1, "Turquesa oscuro", "Dark Turquoise", "darkturquoise"),
    (0x9400D3, "Violeta oscuro", "Dark Violet", "darkviolet"),
    (0xFF1493, "Rosa intenso", "Deep Pink", "deeppink"),
    (0x00BFFF, "Azul cielo intenso", "Deep Sky Blue", "deepskyblue"),
    (0x696969, "Gris tenue", "Dim Gray", "dimgray"),
    (0x1E90FF, "Azul Dodger", "Dodger Blue", "dodgerblue"),
    (0xB22222, "Ladrillo", "Firebrick", "firebrick"),
    (0xFFFAF0, "Blanco floral", "Floral White", "floralwhite"),
    (0x228B22, "Verde bosque", "Forest Green", "forestgreen"),
    (0xFF00FF, "Fucsia", "Fuchsia", "fuchsia"),
    (0xDCDCDC, "Gris Gainsboro", "Gainsboro", "gainsboro"),
    (0xF8F8FF, "Blanco fantasma", "Ghost White", "ghostwhite"),
    (0xFFD700, "Dorado", "Gold", "gold"),
    (0xDAA520, "Vara de oro", "Goldenrod", "goldenrod"),
    (0x808080, "Gris", "Gray", "gray"),
    (0x008000, "Verde", "Green", "green"),
    (0xADFF2F, "Verde amarillo", "Green Yellow", "greenyellow"),
    (0xF0FFF0, "Melón dulce", "Honeydew", "honeydew"),
    (0xFF69B4, "Rosa fuerte", "Hot Pink", "hotpink"),
    (0xCD5C5C, "Rojo indio", "Indian Red", "indianred"),
    (0x4B0082, "Índigo", "Indigo", "indigo"),
    (0xFFFFF0, "Marfil", "Ivory", "ivory"),
    (0xF0E68C, "Caqui", "Khaki", "khaki"),
    (0xE6E6FA, "Lavanda", "Lavender", "lavender"),
    (0xFFF0F5, "Lavanda rosada", "Lavender Blush", "lavenderblush"),
    (0x7CFC00, "Verde césped", "Lawn Green", "lawngreen"),
    (0xFFFACD, "Limón chifón", "Lemon Chiffon", "lemonchiffon"),
    (0xADD8E6, "Azul claro", "Light Blue", "lightblue"),
    (0xF08080, "Coral claro", "Light Coral", "lightcoral"),
    (0xE0FFFF, "Cian claro", "Light Cyan", "lightcyan"),
    (
        0xFAFAD2,
        "Amarillo vara de oro claro",
        "Light Goldenrod Yellow",
        "lightgoldenrodyellow",
    ),
    (0xD3D3D3, "Gris claro", "Light Gray", "lightgray"),
    (0x90EE90, "Verde claro", "Light Green", "lightgreen"),
    (0xFFB6C1, "Rosa claro", "Light Pink", "lightpink"),
    (0xFFA07A, "Salmón claro", "Light Salmon", "lightsalmon"),
    (0x20B2AA, "Verde mar claro", "Light Sea Green", "lightseagreen"),
    (0x87CEFA, "Azul cielo claro", "Light Sky Blue", "lightskyblue"),
    (
        0x778899,
        "Gris pizarra claro",
        "Light Slate Gray",
        "lightslategray",
    ),
    (
        0xB0C4DE,
        "Azul acero claro",
        "Light Steel Blue",
        "lightsteelblue",
    ),
    (0xFFFFE0, "Amarillo claro", "Light Yellow", "lightyellow"),
    (0x00FF00, "Lima", "Lime", "lime"),
    (0x32CD32, "Verde lima", "Lime Green", "limegreen"),
    (0xFAF0E6, "Lino", "Linen", "linen"),
    (0x800000, "Granate", "Maroon", "maroon"),
    (
        0x66CDAA,
        "Aguamarina medio",
        "Medium Aquamarine",
        "mediumaquamarine",
    ),
    (0x0000CD, "Azul medio", "Medium Blue", "mediumblue"),
    (0xBA55D3, "Orquídea media", "Medium Orchid", "mediumorchid"),
    (0x9370DB, "Púrpura medio", "Medium Purple", "mediumpurple"),
    (
        0x3CB371,
        "Verde mar medio",
        "Medium Sea Green",
        "mediumseagreen",
    ),
    (
        0x7B68EE,
        "Azul pizarra medio",
        "Medium Slate Blue",
        "mediumslateblue",
    ),
    (
        0x00FA9A,
        "Verde primavera medio",
        "Medium Spring Green",
        "mediumspringgreen",
    ),
    (
        0x48D1CC,
        "Turquesa medio",
        "Medium Turquoise",
        "mediumturquoise",
    ),
    (
        0xC71585,
        "Rojo violeta medio",
        "Medium Violet Red",
        "mediumvioletred",
    ),
    (0x191970, "Azul medianoche", "Midnight Blue", "midnightblue"),
    (0xF5FFFA, "Crema de menta", "Mint Cream", "mintcream"),
    (0xFFE4E1, "Rosa niebla", "Misty Rose", "mistyrose"),
    (0xFFE4B5, "Mocasín", "Moccasin", "moccasin"),
    (0xFFDEAD, "Blanco navajo", "Navajo White", "navajowhite"),
    (0x000080, "Azul marino", "Navy", "navy"),
    (0xFDF5E6, "Encaje antiguo", "Old Lace", "oldlace"),
    (0x808000, "Oliva", "Olive", "olive"),
    (0x6B8E23, "Verde oliva apagado", "Olive Drab", "olivedrab"),
    (0xFFA500, "Naranja", "Orange", "orange"),
    (0xFF4500, "Rojo anaranjado", "Orange Red", "orangered"),
    (0xDA70D6, "Orquídea", "Orchid", "orchid"),
    (
        0xEEE8AA,
        "Vara de oro pálido",
        "Pale Goldenrod",
        "palegoldenrod",
    ),
    (0x98FB98, "Verde pálido", "Pale Green", "palegreen"),
    (0xAFEEEE, "Turquesa pálido", "Pale Turquoise", "paleturquoise"),
    (
        0xDB7093,
        "Rojo violeta pálido",
        "Pale Violet Red",
        "palevioletred",
    ),
    (0xFFEFD5, "Papaya", "Papaya Whip", "papayawhip"),
    (0xFFDAB9, "Melocotón", "Peach Puff", "peachpuff"),
    (0xCD853F, "Perú", "Peru", "peru"),
    (0xFFC0CB, "Rosa", "Pink", "pink"),
    (0xDDA0DD, "Ciruela", "Plum", "plum"),
    (0xB0E0E6, "Azul polvo", "Powder Blue", "powderblue"),
    (0x800080, "Púrpura", "Purple", "purple"),
    (0x663399, "Púrpura Rebecca", "Rebecca Purple", "rebeccapurple"),
    (0xFF0000, "Rojo", "Red", "red"),
    (0xBC8F8F, "Marrón rosado", "Rosy Brown", "rosybrown"),
    (0x4169E1, "Azul real", "Royal Blue", "royalblue"),
    (0x8B4513, "Marrón cuero", "Saddle Brown", "saddlebrown"),
    (0xFA8072, "Salmón", "Salmon", "salmon"),
    (0xF4A460, "Marrón arena", "Sandy Brown", "sandybrown"),
    (0x2E8B57, "Verde mar", "Sea Green", "seagreen"),
    (0xFFF5EE, "Concha", "Seashell", "seashell"),
    (0xA0522D, "Siena", "Sienna", "sienna"),
    (0xC0C0C0, "Plata", "Silver", "silver"),
    (0x87CEEB, "Azul cielo", "Sky Blue", "skyblue"),
    (0x6A5ACD, "Azul pizarra", "Slate Blue", "slateblue"),
    (0x708090, "Gris pizarra", "Slate Gray", "slategray"),
    (0xFFFAFA, "Nieve", "Snow", "snow"),
    (0x00FF7F, "Verde primavera", "Spring Green", "springgreen"),
    (0x4682B4, "Azul acero", "Steel Blue", "steelblue"),
    (0xD2B48C, "Canela", "Tan", "tan"),
    (0x008080, "Verde azulado", "Teal", "teal"),
    (0xD8BFD8, "Cardo", "Thistle", "thistle"),
    (0xFF6347, "Tomate", "Tomato", "tomato"),
    (0x40E0D0, "Turquesa", "Turquoise", "turquoise"),
    (0xEE82EE, "Violeta", "Violet", "violet"),
    (0xF5DEB3, "Trigo", "Wheat", "wheat"),
    (0xFFFFFF, "Blanco", "White", "white"),
    (0xF5F5F5, "Humo blanco", "White Smoke", "whitesmoke"),
    (0xFFFF00, "Amarillo", "Yellow", "yellow"),
    (0x9ACD32, "Verde amarillento", "Yellow Green", "yellowgreen"),
];

fn nearest_entry(rgb: u32) -> (u32, &'static str, &'static str, &'static str) {
    let [l, a, b] = oklab(rgb);
    NAMES
        .iter()
        .map(|entry| {
            let [l2, a2, b2] = oklab(entry.0);
            let d = (l - l2).powi(2) + (a - a2).powi(2) + (b - b2).powi(2);
            (d, *entry)
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map_or((0, "", "", ""), |(_, entry)| entry)
}

/// El nombre del color con nombre más parecido a `rgb`, en el idioma activo.
pub fn name_of(rgb: u32) -> &'static str {
    let (_, es, en, _) = nearest_entry(rgb);
    t(es, en)
}

/// Los nombres (español, inglés, CSS) del color con nombre más parecido a `rgb`.
pub(crate) fn names_of(rgb: u32) -> (&'static str, &'static str, &'static str) {
    let (_, es, en, css) = nearest_entry(rgb);
    (es, en, css)
}

/// El color de un nombre escrito, en español, inglés o CSS (`coral`,
/// `azul acero`, `steel blue`, `steelblue`), sin importar mayúsculas ni
/// tildes. `aqua`, `magenta` y los `grey` de CSS también sirven.
pub fn by_name(text: &str) -> Option<u32> {
    let wanted = normalize(text);
    if wanted.is_empty() {
        return None;
    }
    let wanted = match wanted.as_str() {
        "aqua" => "cyan".to_string(),
        "magenta" => "fuchsia".to_string(),
        other => other.replace("grey", "gray"),
    };
    let compact = wanted.replace(' ', "");
    NAMES
        .iter()
        .find(|(_, es, en, css)| {
            *css == compact || normalize(es) == wanted || normalize(en) == wanted
        })
        .map(|(c, _, _, _)| *c)
}

/// Un color con nombre: (color, nombre en el idioma activo, nombre en CSS).
pub(crate) type Named = (u32, &'static str, &'static str);

fn to_named(&(rgb, es, en, css): &(u32, &'static str, &'static str, &'static str)) -> Named {
    (rgb, t(es, en), css)
}

/// Los colores con nombre cuyo nombre (en español, inglés o CSS) contiene
/// `text`, ordenados por su nombre en el idioma activo. Con `text` vacío, todos.
pub(crate) fn search(text: &str) -> Vec<Named> {
    let wanted = normalize(text);
    let alt = wanted.replace("grey", "gray");
    let compact = alt.replace(' ', "");
    let mut found: Vec<Named> = NAMES
        .iter()
        .filter(|(_, es, en, css)| {
            normalize(es).contains(&wanted)
                || normalize(en).contains(&wanted)
                || normalize(en).contains(&alt)
                || css.contains(&compact)
        })
        .map(to_named)
        .collect();
    found.sort_by_key(|(_, name, _)| normalize(name));
    found
}

/// Todos los colores con nombre (el grupo "HTML" de Raycast).
pub(crate) fn all() -> Vec<Named> {
    NAMES.iter().map(to_named).collect()
}

/// Los 16 colores básicos de HTML (el grupo "basic" de Raycast).
pub(crate) fn basic() -> Vec<Named> {
    [
        "black", "silver", "gray", "white", "maroon", "red", "purple", "fuchsia", "green", "lime",
        "olive", "yellow", "navy", "blue", "teal", "cyan",
    ]
    .iter()
    .filter_map(|css| NAMES.iter().find(|n| n.3 == *css).map(to_named))
    .collect()
}

/// Los `n` colores de `list` más parecidos a `rgb`, del más parecido al menos.
pub(crate) fn nearest_in(list: &[Named], rgb: u32, n: usize) -> Vec<Named> {
    let [l, a, b] = oklab(rgb);
    let mut all: Vec<(_, Named)> = list
        .iter()
        .map(|named| {
            let [l2, a2, b2] = oklab(named.0);
            (
                (l - l2).powi(2) + (a - a2).powi(2) + (b - b2).powi(2),
                *named,
            )
        })
        .collect();
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    all.into_iter().take(n).map(|(_, named)| named).collect()
}

/// Los `n` colores con nombre más parecidos a `rgb`.
#[cfg(test)]
fn nearest(rgb: u32, n: usize) -> Vec<Named> {
    nearest_in(&all(), rgb, n)
}

/// En minúsculas, sin tildes y sin espacios de sobra.
fn normalize(text: &str) -> String {
    i18n::fold(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use vermar_core::Lang;

    use super::*;

    #[test]
    fn nombra_el_mas_parecido() {
        i18n::with_lang(Lang::Es, || {
            assert_eq!(name_of(0xFF7F50), "Coral");
            assert_eq!(name_of(0x4682B4), "Azul acero");
            assert_eq!(name_of(0xFE0101), "Rojo");
            assert_eq!(name_of(0x0F0F0F), "Negro");
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(name_of(0xFF7F50), "Coral");
            assert_eq!(name_of(0x4682B4), "Steel Blue");
            assert_eq!(name_of(0xFE0101), "Red");
            assert_eq!(name_of(0x0F0F0F), "Black");
        });
    }

    #[test]
    fn lee_nombres_escritos() {
        for lang in [Lang::Es, Lang::En] {
            i18n::with_lang(lang, || {
                assert_eq!(by_name("coral"), Some(0xFF7F50));
                assert_eq!(by_name("Azul  Acero"), Some(0x4682B4));
                assert_eq!(by_name("steel blue"), Some(0x4682B4));
                assert_eq!(by_name("Steel  Blue"), Some(0x4682B4));
                assert_eq!(by_name("steelblue"), Some(0x4682B4));
                assert_eq!(by_name("indigo"), Some(0x4B0082));
                assert_eq!(by_name("índigo"), Some(0x4B0082));
                assert_eq!(by_name("aqua"), Some(0x00FFFF));
                assert_eq!(by_name("darkgrey"), Some(0xA9A9A9));
                assert_eq!(by_name("dark grey"), Some(0xA9A9A9));
                assert_eq!(by_name("grey"), Some(0x808080));
                assert_eq!(by_name("hola"), None);
            });
        }
    }

    #[test]
    fn busca_y_ordena_por_parecido() {
        i18n::with_lang(Lang::Es, || {
            let azules = search("azul");
            assert!(azules.len() > 5);
            assert!(
                azules
                    .iter()
                    .all(|(_, name, _)| name.to_lowercase().contains("azul"))
            );
            assert_eq!(search("steel blue")[0].2, "steelblue");
            assert_eq!(search("").len(), NAMES.len());
            assert_eq!(nearest(0xFF7F51, 3)[0].2, "coral");
            assert_eq!(basic().len(), 16);
        });
        i18n::with_lang(Lang::En, || {
            let blues = search("steel blue");
            assert!(
                blues
                    .iter()
                    .any(|(_, name, css)| *name == "Steel Blue" && *css == "steelblue")
            );
            // Búsqueda en español también encuentra colores estando en inglés.
            let from_es = search("azul acero");
            assert!(
                from_es
                    .iter()
                    .any(|(_, name, css)| *name == "Steel Blue" && *css == "steelblue")
            );
            assert_eq!(search("").len(), NAMES.len());
            assert_eq!(nearest(0xFF7F51, 3)[0].1, "Coral");
            assert_eq!(basic().len(), 16);
        });
    }

    #[test]
    fn sin_repetidos() {
        let mut colors = std::collections::HashSet::new();
        let mut names_es = std::collections::HashSet::new();
        let mut names_en = std::collections::HashSet::new();
        let mut css_names = std::collections::HashSet::new();
        for (c, es, en, css) in NAMES {
            assert!(colors.insert(*c), "color repetido: {css}");
            assert!(names_es.insert(normalize(es)), "nombre ES repetido: {es}");
            assert!(names_en.insert(normalize(en)), "nombre EN repetido: {en}");
            assert!(css_names.insert(*css), "css repetido: {css}");
            assert_eq!(
                normalize(en).replace(' ', ""),
                *css,
                "nombre EN no coincide con CSS: {en} vs {css}"
            );
        }
    }
}
