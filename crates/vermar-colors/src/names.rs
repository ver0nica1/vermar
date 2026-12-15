//! Nombres de colores en español: los colores con nombre de CSS (`coral`,
//! `steelblue`…), traducidos. A un color cualquiera se le da el nombre del más
//! parecido, midiendo la distancia en OKLab (que se parece a cómo vemos).

use crate::format::oklab;

/// (color, nombre en español, nombre en CSS).
const NAMES: &[(u32, &str, &str)] = &[
    (0xF0F8FF, "Azul Alicia", "aliceblue"),
    (0xFAEBD7, "Blanco antiguo", "antiquewhite"),
    (0x7FFFD4, "Aguamarina", "aquamarine"),
    (0xF0FFFF, "Azur", "azure"),
    (0xF5F5DC, "Beige", "beige"),
    (0xFFE4C4, "Bizcocho", "bisque"),
    (0x000000, "Negro", "black"),
    (0xFFEBCD, "Almendra blanqueada", "blanchedalmond"),
    (0x0000FF, "Azul", "blue"),
    (0x8A2BE2, "Azul violeta", "blueviolet"),
    (0xA52A2A, "Marrón", "brown"),
    (0xDEB887, "Madera", "burlywood"),
    (0x5F9EA0, "Azul cadete", "cadetblue"),
    (0x7FFF00, "Chartreuse", "chartreuse"),
    (0xD2691E, "Chocolate", "chocolate"),
    (0xFF7F50, "Coral", "coral"),
    (0x6495ED, "Azul aciano", "cornflowerblue"),
    (0xFFF8DC, "Seda de maíz", "cornsilk"),
    (0xDC143C, "Carmesí", "crimson"),
    (0x00FFFF, "Cian", "cyan"),
    (0x00008B, "Azul oscuro", "darkblue"),
    (0x008B8B, "Cian oscuro", "darkcyan"),
    (0xB8860B, "Vara de oro oscuro", "darkgoldenrod"),
    (0xA9A9A9, "Gris oscuro", "darkgray"),
    (0x006400, "Verde oscuro", "darkgreen"),
    (0xBDB76B, "Caqui oscuro", "darkkhaki"),
    (0x8B008B, "Magenta oscuro", "darkmagenta"),
    (0x556B2F, "Verde oliva oscuro", "darkolivegreen"),
    (0xFF8C00, "Naranja oscuro", "darkorange"),
    (0x9932CC, "Orquídea oscura", "darkorchid"),
    (0x8B0000, "Rojo oscuro", "darkred"),
    (0xE9967A, "Salmón oscuro", "darksalmon"),
    (0x8FBC8F, "Verde mar oscuro", "darkseagreen"),
    (0x483D8B, "Azul pizarra oscuro", "darkslateblue"),
    (0x2F4F4F, "Gris pizarra oscuro", "darkslategray"),
    (0x00CED1, "Turquesa oscuro", "darkturquoise"),
    (0x9400D3, "Violeta oscuro", "darkviolet"),
    (0xFF1493, "Rosa intenso", "deeppink"),
    (0x00BFFF, "Azul cielo intenso", "deepskyblue"),
    (0x696969, "Gris tenue", "dimgray"),
    (0x1E90FF, "Azul Dodger", "dodgerblue"),
    (0xB22222, "Ladrillo", "firebrick"),
    (0xFFFAF0, "Blanco floral", "floralwhite"),
    (0x228B22, "Verde bosque", "forestgreen"),
    (0xFF00FF, "Fucsia", "fuchsia"),
    (0xDCDCDC, "Gris Gainsboro", "gainsboro"),
    (0xF8F8FF, "Blanco fantasma", "ghostwhite"),
    (0xFFD700, "Dorado", "gold"),
    (0xDAA520, "Vara de oro", "goldenrod"),
    (0x808080, "Gris", "gray"),
    (0x008000, "Verde", "green"),
    (0xADFF2F, "Verde amarillo", "greenyellow"),
    (0xF0FFF0, "Melón dulce", "honeydew"),
    (0xFF69B4, "Rosa fuerte", "hotpink"),
    (0xCD5C5C, "Rojo indio", "indianred"),
    (0x4B0082, "Índigo", "indigo"),
    (0xFFFFF0, "Marfil", "ivory"),
    (0xF0E68C, "Caqui", "khaki"),
    (0xE6E6FA, "Lavanda", "lavender"),
    (0xFFF0F5, "Lavanda rosada", "lavenderblush"),
    (0x7CFC00, "Verde césped", "lawngreen"),
    (0xFFFACD, "Limón chifón", "lemonchiffon"),
    (0xADD8E6, "Azul claro", "lightblue"),
    (0xF08080, "Coral claro", "lightcoral"),
    (0xE0FFFF, "Cian claro", "lightcyan"),
    (
        0xFAFAD2,
        "Amarillo vara de oro claro",
        "lightgoldenrodyellow",
    ),
    (0xD3D3D3, "Gris claro", "lightgray"),
    (0x90EE90, "Verde claro", "lightgreen"),
    (0xFFB6C1, "Rosa claro", "lightpink"),
    (0xFFA07A, "Salmón claro", "lightsalmon"),
    (0x20B2AA, "Verde mar claro", "lightseagreen"),
    (0x87CEFA, "Azul cielo claro", "lightskyblue"),
    (0x778899, "Gris pizarra claro", "lightslategray"),
    (0xB0C4DE, "Azul acero claro", "lightsteelblue"),
    (0xFFFFE0, "Amarillo claro", "lightyellow"),
    (0x00FF00, "Lima", "lime"),
    (0x32CD32, "Verde lima", "limegreen"),
    (0xFAF0E6, "Lino", "linen"),
    (0x800000, "Granate", "maroon"),
    (0x66CDAA, "Aguamarina medio", "mediumaquamarine"),
    (0x0000CD, "Azul medio", "mediumblue"),
    (0xBA55D3, "Orquídea media", "mediumorchid"),
    (0x9370DB, "Púrpura medio", "mediumpurple"),
    (0x3CB371, "Verde mar medio", "mediumseagreen"),
    (0x7B68EE, "Azul pizarra medio", "mediumslateblue"),
    (0x00FA9A, "Verde primavera medio", "mediumspringgreen"),
    (0x48D1CC, "Turquesa medio", "mediumturquoise"),
    (0xC71585, "Rojo violeta medio", "mediumvioletred"),
    (0x191970, "Azul medianoche", "midnightblue"),
    (0xF5FFFA, "Crema de menta", "mintcream"),
    (0xFFE4E1, "Rosa niebla", "mistyrose"),
    (0xFFE4B5, "Mocasín", "moccasin"),
    (0xFFDEAD, "Blanco navajo", "navajowhite"),
    (0x000080, "Azul marino", "navy"),
    (0xFDF5E6, "Encaje antiguo", "oldlace"),
    (0x808000, "Oliva", "olive"),
    (0x6B8E23, "Verde oliva apagado", "olivedrab"),
    (0xFFA500, "Naranja", "orange"),
    (0xFF4500, "Rojo anaranjado", "orangered"),
    (0xDA70D6, "Orquídea", "orchid"),
    (0xEEE8AA, "Vara de oro pálido", "palegoldenrod"),
    (0x98FB98, "Verde pálido", "palegreen"),
    (0xAFEEEE, "Turquesa pálido", "paleturquoise"),
    (0xDB7093, "Rojo violeta pálido", "palevioletred"),
    (0xFFEFD5, "Papaya", "papayawhip"),
    (0xFFDAB9, "Melocotón", "peachpuff"),
    (0xCD853F, "Perú", "peru"),
    (0xFFC0CB, "Rosa", "pink"),
    (0xDDA0DD, "Ciruela", "plum"),
    (0xB0E0E6, "Azul polvo", "powderblue"),
    (0x800080, "Púrpura", "purple"),
    (0x663399, "Púrpura Rebecca", "rebeccapurple"),
    (0xFF0000, "Rojo", "red"),
    (0xBC8F8F, "Marrón rosado", "rosybrown"),
    (0x4169E1, "Azul real", "royalblue"),
    (0x8B4513, "Marrón cuero", "saddlebrown"),
    (0xFA8072, "Salmón", "salmon"),
    (0xF4A460, "Marrón arena", "sandybrown"),
    (0x2E8B57, "Verde mar", "seagreen"),
    (0xFFF5EE, "Concha", "seashell"),
    (0xA0522D, "Siena", "sienna"),
    (0xC0C0C0, "Plata", "silver"),
    (0x87CEEB, "Azul cielo", "skyblue"),
    (0x6A5ACD, "Azul pizarra", "slateblue"),
    (0x708090, "Gris pizarra", "slategray"),
    (0xFFFAFA, "Nieve", "snow"),
    (0x00FF7F, "Verde primavera", "springgreen"),
    (0x4682B4, "Azul acero", "steelblue"),
    (0xD2B48C, "Canela", "tan"),
    (0x008080, "Verde azulado", "teal"),
    (0xD8BFD8, "Cardo", "thistle"),
    (0xFF6347, "Tomate", "tomato"),
    (0x40E0D0, "Turquesa", "turquoise"),
    (0xEE82EE, "Violeta", "violet"),
    (0xF5DEB3, "Trigo", "wheat"),
    (0xFFFFFF, "Blanco", "white"),
    (0xF5F5F5, "Humo blanco", "whitesmoke"),
    (0xFFFF00, "Amarillo", "yellow"),
    (0x9ACD32, "Verde amarillento", "yellowgreen"),
];

/// El nombre en español del color con nombre más parecido a `rgb`.
pub fn name_of(rgb: u32) -> &'static str {
    let [l, a, b] = oklab(rgb);
    NAMES
        .iter()
        .map(|(c, name, _)| {
            let [l2, a2, b2] = oklab(*c);
            let d = (l - l2).powi(2) + (a - a2).powi(2) + (b - b2).powi(2);
            (d, *name)
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map_or("", |(_, name)| name)
}

/// El color de un nombre escrito, en español o en CSS (`coral`, `azul acero`,
/// `steelblue`), sin importar mayúsculas ni tildes. `aqua`, `magenta` y los
/// `grey` de CSS también sirven.
pub fn by_name(text: &str) -> Option<u32> {
    let wanted = simple(text);
    if wanted.is_empty() {
        return None;
    }
    let wanted = match wanted.as_str() {
        "aqua" => "cyan".to_string(),
        "magenta" => "fuchsia".to_string(),
        other => other.replace("grey", "gray"),
    };
    NAMES
        .iter()
        .find(|(_, name, css)| *css == wanted || simple(name) == wanted)
        .map(|(c, _, _)| *c)
}

/// Un color con nombre: (color, nombre en español, nombre en CSS).
pub(crate) type Named = (u32, &'static str, &'static str);

/// Los colores con nombre cuyo nombre (en español o en CSS) contiene `text`,
/// ordenados por su nombre en español. Con `text` vacío, todos.
pub(crate) fn search(text: &str) -> Vec<Named> {
    let wanted = simple(text);
    let compact = wanted.replace(' ', "");
    let mut found: Vec<Named> = NAMES
        .iter()
        .copied()
        .filter(|(_, name, css)| simple(name).contains(&wanted) || css.contains(&compact))
        .collect();
    found.sort_by_key(|(_, name, _)| simple(name));
    found
}

/// Todos los colores con nombre (el grupo "HTML" de Raycast).
pub(crate) fn all() -> Vec<Named> {
    NAMES.to_vec()
}

/// Los 16 colores básicos de HTML (el grupo "basic" de Raycast).
pub(crate) fn basic() -> Vec<Named> {
    [
        "black", "silver", "gray", "white", "maroon", "red", "purple", "fuchsia", "green", "lime",
        "olive", "yellow", "navy", "blue", "teal", "cyan",
    ]
    .iter()
    .filter_map(|css| NAMES.iter().find(|n| n.2 == *css).copied())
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
    nearest_in(NAMES, rgb, n)
}

/// En minúsculas, sin tildes y sin espacios de sobra.
fn simple(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            other => other,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombra_el_mas_parecido() {
        assert_eq!(name_of(0xFF7F50), "Coral");
        assert_eq!(name_of(0x4682B4), "Azul acero");
        assert_eq!(name_of(0xFE0101), "Rojo");
        assert_eq!(name_of(0x0F0F0F), "Negro");
    }

    #[test]
    fn lee_nombres_escritos() {
        assert_eq!(by_name("coral"), Some(0xFF7F50));
        assert_eq!(by_name("Azul  Acero"), Some(0x4682B4));
        assert_eq!(by_name("steelblue"), Some(0x4682B4));
        assert_eq!(by_name("indigo"), Some(0x4B0082));
        assert_eq!(by_name("aqua"), Some(0x00FFFF));
        assert_eq!(by_name("darkgrey"), Some(0xA9A9A9));
        assert_eq!(by_name("grey"), Some(0x808080));
        assert_eq!(by_name("hola"), None);
    }

    #[test]
    fn busca_y_ordena_por_parecido() {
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
    }

    #[test]
    fn sin_repetidos() {
        let mut colors = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for (c, name, css) in NAMES {
            assert!(colors.insert(*c), "color repetido: {css}");
            assert!(names.insert(simple(name)), "nombre repetido: {name}");
        }
    }
}
