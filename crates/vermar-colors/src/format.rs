//! Los formatos en que se copia un color (como los de "Color Picker" de
//! Raycast): HEX, RGB, HSL, HSV, OKLCH, LCH y Display P3.
//!
//! Todo parte de un color sRGB de 8 bits por canal (`0xRRGGBB`, sin
//! transparencia: la que se muestra en RGBA y compañía es siempre 1).

/// Un formato para copiar un color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    /// `#FF8800`
    #[default]
    Hex,
    /// `#ff8800`
    HexLower,
    /// `FF8800`
    HexNoPrefix,
    /// `rgb(255, 136, 0)`
    Rgb,
    /// `rgb(100%, 53.33%, 0%)`
    RgbPercent,
    /// `rgba(255, 136, 0, 1)`
    Rgba,
    /// `rgba(100%, 53.33%, 0%, 1)`
    RgbaPercent,
    /// `hsl(32, 100%, 50%)`
    Hsl,
    /// `hsla(32, 100%, 50%, 1)`
    Hsla,
    /// `hsva(32, 100%, 100%, 1)`
    Hsva,
    /// `oklch(73.5% 0.172 57.3)`
    Oklch,
    /// `lch(69.65% 88.95 63.06)`
    Lch,
    /// `color(display-p3 0.9411 0.5571 0.2052)`
    P3,
}

impl Format {
    /// Todos, en el orden en que se muestran.
    pub const ALL: [Format; 13] = [
        Format::Hex,
        Format::HexLower,
        Format::HexNoPrefix,
        Format::Rgb,
        Format::RgbPercent,
        Format::Rgba,
        Format::RgbaPercent,
        Format::Hsl,
        Format::Hsla,
        Format::Hsva,
        Format::Oklch,
        Format::Lch,
        Format::P3,
    ];

    /// El nombre que se guarda en config.toml.
    pub fn id(self) -> &'static str {
        match self {
            Format::Hex => "hex",
            Format::HexLower => "hex-lower-case",
            Format::HexNoPrefix => "hex-no-prefix",
            Format::Rgb => "rgb",
            Format::RgbPercent => "rgb-percentage",
            Format::Rgba => "rgba",
            Format::RgbaPercent => "rgba-percentage",
            Format::Hsl => "hsl",
            Format::Hsla => "hsla",
            Format::Hsva => "hsva",
            Format::Oklch => "oklch",
            Format::Lch => "lch",
            Format::P3 => "p3",
        }
    }

    /// El formato con ese nombre (el de config.toml), o `None`.
    pub fn from_id(id: &str) -> Option<Format> {
        let id = id.trim().to_lowercase();
        Format::ALL.into_iter().find(|f| f.id() == id)
    }

    /// Cómo se llama en la interfaz.
    pub fn label(self) -> &'static str {
        use vermar_core::t;
        match self {
            Format::Hex => "HEX",
            Format::HexLower => t("HEX en minúsculas", "HEX lowercase"),
            Format::HexNoPrefix => t("HEX sin #", "HEX without #"),
            Format::Rgb => "RGB",
            Format::RgbPercent => t("RGB en %", "RGB in %"),
            Format::Rgba => "RGBA",
            Format::RgbaPercent => t("RGBA en %", "RGBA in %"),
            Format::Hsl => "HSL",
            Format::Hsla => "HSLA",
            Format::Hsva => "HSVA",
            Format::Oklch => "OKLCH",
            Format::Lch => "LCH",
            Format::P3 => "Display P3",
        }
    }

    /// El color `rgb` (`0xRRGGBB`) escrito en este formato.
    pub fn apply(self, rgb: u32) -> String {
        let [r, g, b] = channels(rgb);
        let pct = |c: u32| num(c as f64 / 255.0 * 100.0, 2);
        match self {
            Format::Hex => format!("#{rgb:06X}"),
            Format::HexLower => format!("#{rgb:06x}"),
            Format::HexNoPrefix => format!("{rgb:06X}"),
            Format::Rgb => format!("rgb({r}, {g}, {b})"),
            Format::RgbPercent => format!("rgb({}%, {}%, {}%)", pct(r), pct(g), pct(b)),
            Format::Rgba => format!("rgba({r}, {g}, {b}, 1)"),
            Format::RgbaPercent => format!("rgba({}%, {}%, {}%, 1)", pct(r), pct(g), pct(b)),
            Format::Hsl => {
                let (h, s, l) = hsl(rgb);
                format!("hsl({h}, {s}%, {l}%)")
            }
            Format::Hsla => {
                let (h, s, l) = hsl(rgb);
                format!("hsla({h}, {s}%, {l}%, 1)")
            }
            Format::Hsva => {
                let (h, s, v) = hsv(rgb);
                format!("hsva({h}, {s}%, {v}%, 1)")
            }
            Format::Oklch => {
                let (l, c, h) = oklch(rgb);
                format!("oklch({}% {} {})", num(l * 100.0, 2), num(c, 4), num(h, 2))
            }
            Format::Lch => {
                let (l, c, h) = lch(rgb);
                format!("lch({}% {} {})", num(l, 2), num(c, 2), num(h, 2))
            }
            Format::P3 => {
                let [r, g, b] = display_p3(rgb);
                format!(
                    "color(display-p3 {} {} {})",
                    num(r, 4),
                    num(g, 4),
                    num(b, 4)
                )
            }
        }
    }
}

/// 0xRRGGBB → [r, g, b] de 0 a 255.
fn channels(rgb: u32) -> [u32; 3] {
    [rgb >> 16 & 0xFF, rgb >> 8 & 0xFF, rgb & 0xFF]
}

/// Un número con hasta `decimals` decimales, sin ceros de sobra (`53.3`,
/// `0`, `-0` no: `0`).
fn num(x: f64, decimals: usize) -> String {
    let text = format!("{x:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

/// El tono (0–360) de un color con estos máximo, mínimo y diferencia.
fn hue(r: f64, g: f64, b: f64, max: f64, d: f64) -> f64 {
    if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    }
}

/// 0xRRGGBB → (tono 0–360, saturación 0–100, luminosidad 0–100).
pub fn hsl(rgb: u32) -> (u32, u32, u32) {
    let [r, g, b] = channels(rgb).map(|c| c as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < f64::EPSILON {
        return (0, 0, (l * 100.0).round() as u32);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    (
        hue(r, g, b, max, d).round() as u32 % 360,
        (s * 100.0).round() as u32,
        (l * 100.0).round() as u32,
    )
}

/// 0xRRGGBB → (tono 0–360, saturación 0–100, valor 0–100).
pub fn hsv(rgb: u32) -> (u32, u32, u32) {
    let [r, g, b] = channels(rgb).map(|c| c as f64 / 255.0);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d < f64::EPSILON {
        0.0
    } else {
        hue(r, g, b, max, d)
    };
    let s = if max < f64::EPSILON { 0.0 } else { d / max };
    (
        h.round() as u32 % 360,
        (s * 100.0).round() as u32,
        (max * 100.0).round() as u32,
    )
}

/// Un canal sRGB (0–1) a lineal.
fn linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Un canal lineal a sRGB (la misma curva sirve para Display P3).
fn gamma(c: f64) -> f64 {
    let sign = c.signum();
    let c = c.abs();
    sign * if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// 0xRRGGBB → sRGB lineal.
fn linear_rgb(rgb: u32) -> [f64; 3] {
    channels(rgb).map(|c| linear(c as f64 / 255.0))
}

fn mul(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// sRGB lineal → XYZ (blanco D65).
const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [
        0.412_390_799_265_959_3,
        0.357_584_339_383_878,
        0.180_480_788_401_834_3,
    ],
    [
        0.212_639_005_871_510_27,
        0.715_168_678_767_756,
        0.072_192_315_360_733_71,
    ],
    [
        0.019_330_818_715_591_82,
        0.119_194_779_794_625_98,
        0.950_532_152_249_660_7,
    ],
];

/// XYZ D65 → D50 (adaptación de Bradford), para Lab y LCH.
const D65_TO_D50: [[f64; 3]; 3] = [
    [
        1.047_929_820_840_548_8,
        0.022_946_793_341_019_088,
        -0.050_192_229_543_135_57,
    ],
    [
        0.029_627_815_688_159_344,
        0.990_434_484_573_249,
        -0.017_073_825_029_385_14,
    ],
    [
        -0.009_243_058_152_591_178,
        0.015_055_144_896_577_895,
        0.751_874_289_958_000_8,
    ],
];

/// XYZ D65 → Display P3 lineal.
const XYZ_TO_P3: [[f64; 3]; 3] = [
    [
        2.493_496_911_941_425,
        -0.931_383_617_919_123_9,
        -0.402_710_784_450_716_84,
    ],
    [
        -0.829_488_969_561_574_7,
        1.762_664_060_318_346_3,
        0.023_624_685_841_943_577,
    ],
    [
        0.035_845_830_243_784_47,
        -0.076_172_389_268_041_82,
        0.956_884_524_007_687_2,
    ],
];

/// (L 0–1, a, b) en OKLab.
pub(crate) fn oklab(rgb: u32) -> [f64; 3] {
    let [r, g, b] = linear_rgb(rgb);
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

/// (a, b) → (croma, tono 0–360). Sin color (gris) el tono queda en 0.
fn polar(a: f64, b: f64, gray: f64) -> (f64, f64) {
    let c = a.hypot(b);
    if c < gray {
        return (0.0, 0.0);
    }
    (c, b.atan2(a).to_degrees().rem_euclid(360.0))
}

/// (L 0–1, croma, tono) en OKLCH.
fn oklch(rgb: u32) -> (f64, f64, f64) {
    let [l, a, b] = oklab(rgb);
    let (c, h) = polar(a, b, 0.000_05);
    (l, c, h)
}

/// (L 0–100, croma, tono) en CIE LCH (blanco D50, como en CSS).
fn lch(rgb: u32) -> (f64, f64, f64) {
    let xyz = mul(D65_TO_D50, mul(SRGB_TO_XYZ, linear_rgb(rgb)));
    // Blanco D50.
    let white = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];
    const E: f64 = 216.0 / 24389.0;
    const K: f64 = 24389.0 / 27.0;
    let [fx, fy, fz] = [0, 1, 2].map(|i| {
        let t = xyz[i] / white[i];
        if t > E {
            t.cbrt()
        } else {
            (K * t + 16.0) / 116.0
        }
    });
    let (c, h) = polar(500.0 * (fx - fy), 200.0 * (fy - fz), 0.005);
    (116.0 * fy - 16.0, c, h)
}

/// [r, g, b] de 0 a 1 en Display P3.
fn display_p3(rgb: u32) -> [f64; 3] {
    mul(XYZ_TO_P3, mul(SRGB_TO_XYZ, linear_rgb(rgb))).map(gamma)
}

/// La inversa de una matriz de 3 × 3 (para volver de cada espacio a sRGB).
fn inverse(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    [
        [
            (e * i - f * h) / det,
            (c * h - b * i) / det,
            (b * f - c * e) / det,
        ],
        [
            (f * g - d * i) / det,
            (a * i - c * g) / det,
            (c * d - a * f) / det,
        ],
        [
            (d * h - e * g) / det,
            (b * g - a * h) / det,
            (a * e - b * d) / det,
        ],
    ]
}

/// sRGB lineal (puede salirse de 0–1 si el color no cabe) → 0xRRGGBB.
fn from_linear(rgb: [f64; 3]) -> u32 {
    let [r, g, b] = rgb.map(|c| (gamma(c).clamp(0.0, 1.0) * 255.0).round() as u32);
    r << 16 | g << 8 | b
}

/// Un número de CSS: `0.5`, `50%` (`percent` es lo que vale el 100 %) o
/// `30deg`.
fn css_number(text: &str, percent: f64) -> Option<f64> {
    if let Some(p) = text.strip_suffix('%') {
        return p.parse::<f64>().ok().map(|v| v / 100.0 * percent);
    }
    text.trim_end_matches("deg").parse().ok()
}

/// Lee los colores de CSS que escribe Vermar (y Raycast) y no son RGB ni HSL:
/// `oklch(62.8% 0.2577 29.23)`, `lch(54.29% 106.84 40.86)`,
/// `color(display-p3 0.9175 0.2003 0.1386)` y `hsv(…)` / `hsva(…)` /
/// `color(hsv …)`. `text` ya viene en minúsculas.
pub(crate) fn parse_css(text: &str) -> Option<u32> {
    let (name, inner) = text.trim().strip_suffix(')')?.split_once('(')?;
    let mut parts: Vec<&str> = inner
        .split([',', ' ', '/'])
        .filter(|p| !p.is_empty())
        .collect();
    let mut name = name.trim();
    if name == "color" && !parts.is_empty() {
        name = parts.remove(0);
    }
    // Tres valores, o cuatro con la transparencia (que no se usa).
    if !matches!(parts.len(), 3 | 4) {
        return None;
    }
    match name {
        "display-p3" => {
            let p3 =
                [0, 1, 2].map(|i| css_number(parts[i], 1.0).map(|v| linear(v.clamp(0.0, 1.0))));
            let p3 = [p3[0]?, p3[1]?, p3[2]?];
            let xyz = mul(inverse(XYZ_TO_P3), p3);
            Some(from_linear(mul(inverse(SRGB_TO_XYZ), xyz)))
        }
        "oklch" => {
            let l = css_number(parts[0], 1.0)?;
            let c = css_number(parts[1], 0.4)?;
            let h = css_number(parts[2], 360.0)?.to_radians();
            let (a, b) = (c * h.cos(), c * h.sin());
            // OKLab → LMS (inverso de las matrices de Ottosson).
            let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
            let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
            let s_ = l - 0.089_484_177_5 * a - 1.291_485_548 * b;
            let [l3, m3, s3] = [l_.powi(3), m_.powi(3), s_.powi(3)];
            Some(from_linear([
                4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
                -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
                -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701 * s3,
            ]))
        }
        "lch" => {
            let l = css_number(parts[0], 100.0)?;
            let c = css_number(parts[1], 150.0)?;
            let h = css_number(parts[2], 360.0)?.to_radians();
            let (a, b) = (c * h.cos(), c * h.sin());
            const E: f64 = 216.0 / 24389.0;
            const K: f64 = 24389.0 / 27.0;
            let fy = (l + 16.0) / 116.0;
            let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
            let back = |f: f64| {
                if f.powi(3) > E {
                    f.powi(3)
                } else {
                    (116.0 * f - 16.0) / K
                }
            };
            let white = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];
            let y = if l > K * E { fy.powi(3) } else { l / K };
            let d50 = [back(fx) * white[0], y, back(fz) * white[2]];
            let d65 = mul(inverse(D65_TO_D50), d50);
            Some(from_linear(mul(inverse(SRGB_TO_XYZ), d65)))
        }
        "hsv" | "hsva" => {
            let h = css_number(parts[0], 360.0)?;
            let s = css_number(parts[1], 1.0)?;
            let v = css_number(parts[2], 1.0)?;
            // Sin %, la saturación y el valor van de 0 a 100.
            let (s, v) = (
                if parts[1].ends_with('%') {
                    s
                } else {
                    s / 100.0
                },
                if parts[2].ends_with('%') {
                    v
                } else {
                    v / 100.0
                },
            );
            let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
            let c = v * s;
            let x = c * (1.0 - ((h.rem_euclid(360.0) / 60.0) % 2.0 - 1.0).abs());
            let (r, g, b) = match (h.rem_euclid(360.0) / 60.0) as u32 {
                0 => (c, x, 0.0),
                1 => (x, c, 0.0),
                2 => (0.0, c, x),
                3 => (0.0, x, c),
                4 => (x, 0.0, c),
                _ => (c, 0.0, x),
            };
            let m = v - c;
            let [r, g, b] = [r, g, b].map(|ch| ((ch + m) * 255.0).round() as u32);
            Some(r << 16 | g << 8 | b)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_leen_de_vuelta_todos_los_formatos() {
        let close = |a: u32, b: u32| {
            [16, 8, 0]
                .iter()
                .all(|sh| ((a >> sh & 0xFF) as i32 - (b >> sh & 0xFF) as i32).abs() <= 1)
        };
        for c in [
            0xFF8800, 0xFF0000, 0x122A44, 0xFFFFFF, 0x000000, 0x7FFFD4, 0x808080,
        ] {
            for f in [Format::Oklch, Format::Lch, Format::P3, Format::Hsva] {
                let text = f.apply(c).to_lowercase();
                let back = parse_css(&text).unwrap_or_else(|| panic!("no se leyó {text}"));
                assert!(close(back, c), "{text}: {back:06X} en vez de {c:06X}");
            }
        }
        assert_eq!(parse_css("color(display-p3 1 0 0)"), Some(0xFF0000));
    }

    #[test]
    fn los_nombres_de_config_van_y_vuelven() {
        for f in Format::ALL {
            assert_eq!(Format::from_id(f.id()), Some(f));
        }
        assert_eq!(Format::from_id(" OKLCH "), Some(Format::Oklch));
        assert_eq!(Format::from_id("cmyk"), None);
    }

    #[test]
    fn formatos_sencillos() {
        let c = 0xFF8800;
        assert_eq!(Format::Hex.apply(c), "#FF8800");
        assert_eq!(Format::HexLower.apply(c), "#ff8800");
        assert_eq!(Format::HexNoPrefix.apply(c), "FF8800");
        assert_eq!(Format::Rgb.apply(c), "rgb(255, 136, 0)");
        assert_eq!(Format::RgbPercent.apply(c), "rgb(100%, 53.33%, 0%)");
        assert_eq!(Format::Rgba.apply(c), "rgba(255, 136, 0, 1)");
        assert_eq!(Format::RgbaPercent.apply(c), "rgba(100%, 53.33%, 0%, 1)");
        assert_eq!(Format::Hsl.apply(c), "hsl(32, 100%, 50%)");
        assert_eq!(Format::Hsla.apply(c), "hsla(32, 100%, 50%, 1)");
        assert_eq!(Format::Hsva.apply(c), "hsva(32, 100%, 100%, 1)");
        assert_eq!(hsl(0x1E1E2E), (240, 21, 15));
        assert_eq!(hsv(0x000000), (0, 0, 0));
    }

    #[test]
    fn etiquetas_en_ambos_idiomas() {
        use vermar_core::{Lang, i18n};
        i18n::with_lang(Lang::Es, || {
            assert_eq!(Format::Hex.label(), "HEX");
            assert_eq!(Format::HexLower.label(), "HEX en minúsculas");
            assert_eq!(Format::HexNoPrefix.label(), "HEX sin #");
            assert_eq!(Format::RgbPercent.label(), "RGB en %");
            assert_eq!(Format::RgbaPercent.label(), "RGBA en %");
            assert_eq!(Format::P3.label(), "Display P3");
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(Format::Hex.label(), "HEX");
            assert_eq!(Format::HexLower.label(), "HEX lowercase");
            assert_eq!(Format::HexNoPrefix.label(), "HEX without #");
            assert_eq!(Format::RgbPercent.label(), "RGB in %");
            assert_eq!(Format::RgbaPercent.label(), "RGBA in %");
            assert_eq!(Format::P3.label(), "Display P3");
        });
    }

    #[test]
    fn espacios_de_color_modernos() {
        // Valores de referencia de CSS Color 4 para el rojo puro.
        assert_eq!(Format::Oklch.apply(0xFF0000), "oklch(62.8% 0.2577 29.23)");
        assert_eq!(Format::Lch.apply(0xFF0000), "lch(54.29% 106.84 40.86)");
        assert_eq!(
            Format::P3.apply(0xFF0000),
            "color(display-p3 0.9175 0.2003 0.1386)"
        );
        // Blanco y negro: sin croma ni tono.
        assert_eq!(Format::Oklch.apply(0xFFFFFF), "oklch(100% 0 0)");
        assert_eq!(Format::Lch.apply(0x000000), "lch(0% 0 0)");
        assert_eq!(Format::P3.apply(0xFFFFFF), "color(display-p3 1 1 1)");
    }
}
