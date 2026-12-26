//! Idioma de la interfaz (`Es` o `En`) y utilidades compartidas dependientes
//! de la región (fechas, números, tiempo relativo y comparación sin tildes).
//!
//! Todas las crates leen el idioma activo con [`lang`] / [`t`] sin asignaciones
//! en heap ni archivos externos. Al cambiar el idioma en Ajustes, [`set_lang`]
//! actualiza el estado atómico y las vistas se vuelven a dibujar al instante.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

/// Idioma activo de Vermar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Es,
    En,
}

static GLOBAL_LANG: AtomicU8 = AtomicU8::new(0);
/// Cuántos hilos tienen un override temporal (solo pruebas unitarias).
/// En producción siempre vale 0 y [`lang`] evita tocar `thread_local!`.
static OVERRIDE_ACTIVE: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// 0 = usar GLOBAL_LANG, 1 = Es, 2 = En.
    static TLS_LANG: Cell<u8> = const { Cell::new(0) };
}

/// Idioma activo actualmente.
#[inline]
pub fn lang() -> Lang {
    if OVERRIDE_ACTIVE.load(Ordering::Relaxed) != 0 {
        let local = TLS_LANG.with(Cell::get);
        if local != 0 {
            return if local == 2 { Lang::En } else { Lang::Es };
        }
    }
    if GLOBAL_LANG.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::Es
    }
}

/// `true` si el idioma activo es inglés.
#[inline]
pub fn is_en() -> bool {
    lang() == Lang::En
}

/// Cambia el idioma activo para toda la app.
pub fn set_lang(l: Lang) {
    GLOBAL_LANG.store(u8::from(l == Lang::En), Ordering::Relaxed);
}

/// Devuelve `en` en inglés o `es` en español, sin asignar memoria.
#[inline]
pub fn t(es: &'static str, en: &'static str) -> &'static str {
    if is_en() { en } else { es }
}

/// Ejecuta `f` con el idioma `l` solo en el hilo actual (para pruebas en
/// paralelo sin carreras sobre el estado global).
pub fn with_lang<T>(l: Lang, f: impl FnOnce() -> T) -> T {
    struct Guard(u8);
    impl Drop for Guard {
        fn drop(&mut self) {
            TLS_LANG.with(|c| c.set(self.0));
            OVERRIDE_ACTIVE.fetch_sub(1, Ordering::AcqRel);
        }
    }
    OVERRIDE_ACTIVE.fetch_add(1, Ordering::AcqRel);
    let prev = TLS_LANG.with(|c| c.replace(if l == Lang::En { 2 } else { 1 }));
    let _guard = Guard(prev);
    f()
}

/// Separador de miles según el idioma activo (`'.'` en español, `','` en inglés).
#[inline]
pub fn thousands_sep() -> char {
    if is_en() { ',' } else { '.' }
}

/// Separador decimal según el idioma activo (`','` en español, `'.'` en inglés).
#[inline]
pub fn decimal_sep() -> char {
    if is_en() { '.' } else { ',' }
}

/// Formatea un entero con separador de miles: `123456` → `"123.456"` (ES) o `"123,456"` (EN).
pub fn format_int(n: u64) -> String {
    let sep = thousands_sep();
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        let left = s.len() - i;
        if i > 0 && left.is_multiple_of(3) {
            out.push(sep);
        }
        out.push(ch);
    }
    out
}

/// Un número grande, abreviado: `553402` → `"553,4 mil"` (ES) o `"553.4K"` (EN).
pub fn format_compact(n: u64) -> String {
    let (unit, name) = match n {
        0..1_000 => return n.to_string(),
        // Desde aquí ya se redondearía a «1.000 mil».
        1_000..999_950 => (1e3, t(" mil", "K")),
        _ => (1e6, t(" M", "M")),
    };
    let number = format_decimal(n as f64 / unit, 1);
    let zero = format!("{}0", decimal_sep());
    format!("{}{name}", number.strip_suffix(&zero).unwrap_or(&number))
}

/// Formatea un decimal fijo según el idioma activo (`"1,2"` en ES, `"1.2"` en EN).
pub fn format_decimal(value: f64, decimals: usize) -> String {
    let s = format!("{value:.decimals$}");
    if is_en() { s } else { s.replace('.', ",") }
}

/// Carácter en minúscula y sin tilde, para búsquedas y ordenamiento.
#[inline]
pub fn fold_char(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
        'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
        'ñ' | 'Ñ' => 'n',
        c if c.is_ascii() => c.to_ascii_lowercase(),
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

/// Texto en minúsculas y sin tildes (`"Presentación"` → `"presentacion"`).
pub fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// Fecha `(año, mes, día)` a partir de días desde 1970-01-01 (algoritmo de Howard Hinnant).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Fecha corta según el idioma activo: `DD/MM/YYYY` (ES) o `MM/DD/YYYY` (EN).
pub fn format_date(year: i64, month: u32, day: u32) -> String {
    if is_en() {
        format!("{month:02}/{day:02}/{year:04}")
    } else {
        format!("{day:02}/{month:02}/{year:04}")
    }
}

/// Tiempo relativo natural («hace un momento» / «just now», «ayer» / «yesterday»…).
pub fn ago(secs: u64, now: u64) -> String {
    let d = now.saturating_sub(secs);
    if is_en() {
        match d {
            0..60 => "just now".into(),
            60..3_600 => format!("{} min ago", d / 60),
            3_600..86_400 => {
                let h = d / 3_600;
                if h == 1 {
                    "1 hour ago".into()
                } else {
                    format!("{h} hours ago")
                }
            }
            86_400..172_800 => "yesterday".into(),
            _ if d < 30 * 86_400 => format!("{} days ago", d / 86_400),
            _ if d < 365 * 86_400 => {
                let m = d / (30 * 86_400);
                if m == 1 {
                    "1 month ago".into()
                } else {
                    format!("{m} months ago")
                }
            }
            _ => {
                let y = d / (365 * 86_400);
                if y == 1 {
                    "1 year ago".into()
                } else {
                    format!("{y} years ago")
                }
            }
        }
    } else {
        match d {
            0..60 => "hace un momento".into(),
            60..3_600 => format!("hace {} min", d / 60),
            3_600..86_400 => {
                let h = d / 3_600;
                if h == 1 {
                    "hace 1 hora".into()
                } else {
                    format!("hace {h} horas")
                }
            }
            86_400..172_800 => "ayer".into(),
            _ if d < 30 * 86_400 => format!("hace {} días", d / 86_400),
            _ if d < 365 * 86_400 => {
                let m = d / (30 * 86_400);
                if m == 1 {
                    "hace 1 mes".into()
                } else {
                    format!("hace {m} meses")
                }
            }
            _ => {
                let y = d / (365 * 86_400);
                if y == 1 {
                    "hace 1 año".into()
                } else {
                    format!("hace {y} años")
                }
            }
        }
    }
}

/// Tiempo relativo compacto (usado debajo de muestras de color).
pub fn ago_compact(secs: u64, now: u64) -> String {
    let s = now.saturating_sub(secs);
    if is_en() {
        let (n, one, many) = match s {
            0..60 => return "now".into(),
            60..3_600 => (s / 60, "min", "min"),
            3_600..86_400 => (s / 3_600, "h", "h"),
            86_400..604_800 => (s / 86_400, "day", "days"),
            604_800..2_592_000 => (s / 604_800, "week", "weeks"),
            2_592_000..31_536_000 => (s / 2_592_000, "month", "months"),
            _ => (s / 31_536_000, "year", "years"),
        };
        format!("{n} {} ago", if n == 1 { one } else { many })
    } else {
        let (n, one, many) = match s {
            0..60 => return "ahora".into(),
            60..3_600 => (s / 60, "min", "min"),
            3_600..86_400 => (s / 3_600, "h", "h"),
            86_400..604_800 => (s / 86_400, "día", "días"),
            604_800..2_592_000 => (s / 604_800, "semana", "semanas"),
            2_592_000..31_536_000 => (s / 2_592_000, "mes", "meses"),
            _ => (s / 31_536_000, "año", "años"),
        };
        format!("hace {n} {}", if n == 1 { one } else { many })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traduce_y_formatea_en_ambos_idiomas() {
        with_lang(Lang::Es, || {
            assert_eq!(t("Ajustes", "Settings"), "Ajustes");
            assert_eq!(format_int(123_456), "123.456");
            assert_eq!(format_decimal(1.25, 1), "1,2");
            assert_eq!(format_compact(163), "163");
            assert_eq!(format_compact(553_402), "553,4 mil");
            assert_eq!(format_compact(2_000), "2 mil");
            assert_eq!(format_compact(999_960), "1 M");
            assert_eq!(format_date(2025, 11, 16), "16/11/2025");
            assert_eq!(ago(100, 100), "hace un momento");
            assert_eq!(ago(0, 300), "hace 5 min");
            assert_eq!(ago_compact(0, 0), "ahora");
        });
        with_lang(Lang::En, || {
            assert_eq!(t("Ajustes", "Settings"), "Settings");
            assert_eq!(format_int(123_456), "123,456");
            assert_eq!(format_decimal(1.25, 1), "1.2");
            assert_eq!(format_compact(553_402), "553.4K");
            assert_eq!(format_date(2025, 11, 16), "11/16/2025");
            assert_eq!(ago(100, 100), "just now");
            assert_eq!(ago(0, 300), "5 min ago");
            assert_eq!(ago_compact(0, 0), "now");
        });
    }

    #[test]
    fn fold_quita_tildes_y_mayusculas() {
        assert_eq!(fold("Presentación Año"), "presentacion ano");
        assert_eq!(fold("Árbol Éxito Ü"), "arbol exito u");
    }
}
