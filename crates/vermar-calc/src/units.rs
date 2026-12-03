//! Conversión de unidades físicas (sin monedas; esas están en `currency.rs`).

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Category {
    Length,
    Mass,
    Volume,
    Time,
    Data,
    Speed,
    Area,
    Temperature,
}

/// Una unidad: cuánto vale en la unidad base de su categoría.
/// Ej.: para longitud la base es el metro, así que `km` tiene `factor` 1000.
pub struct Unit {
    pub symbol: &'static str,
    pub category: Category,
    factor: f64,
    aliases: &'static [&'static str],
}

use Category::*;

macro_rules! unit {
    ($sym:literal, $cat:expr, $factor:expr, [$($alias:literal),*]) => {
        Unit { symbol: $sym, category: $cat, factor: $factor, aliases: &[$($alias),*] }
    };
}

static UNITS: &[Unit] = &[
    // Longitud (base: metro)
    unit!(
        "mm",
        Length,
        0.001,
        ["milimetro", "milimetros", "milímetro", "milímetros"]
    ),
    unit!(
        "cm",
        Length,
        0.01,
        ["centimetro", "centimetros", "centímetro", "centímetros"]
    ),
    unit!("m", Length, 1.0, ["metro", "metros", "meter", "meters"]),
    unit!(
        "km",
        Length,
        1000.0,
        ["kilometro", "kilometros", "kilómetro", "kilómetros"]
    ),
    unit!(
        "in",
        Length,
        0.0254,
        ["inch", "inches", "pulgada", "pulgadas", "\""]
    ),
    unit!("ft", Length, 0.3048, ["foot", "feet", "pie", "pies"]),
    unit!("yd", Length, 0.9144, ["yard", "yards", "yarda", "yardas"]),
    unit!("mi", Length, 1609.344, ["mile", "miles", "milla", "millas"]),
    // Masa (base: kilogramo)
    unit!("mg", Mass, 1e-6, ["miligramo", "miligramos"]),
    unit!("g", Mass, 0.001, ["gramo", "gramos", "gr"]),
    unit!(
        "kg",
        Mass,
        1.0,
        ["kilo", "kilos", "kilogramo", "kilogramos"]
    ),
    unit!("t", Mass, 1000.0, ["tonelada", "toneladas", "ton"]),
    unit!(
        "oz",
        Mass,
        0.028_349_523_125,
        ["onza", "onzas", "ounce", "ounces"]
    ),
    unit!(
        "lb",
        Mass,
        0.453_592_37,
        ["lbs", "libra", "libras", "pound", "pounds"]
    ),
    // Volumen (base: litro)
    unit!("ml", Volume, 0.001, ["mililitro", "mililitros"]),
    unit!("l", Volume, 1.0, ["litro", "litros", "liter", "liters"]),
    unit!(
        "gal",
        Volume,
        3.785_411_784,
        ["galon", "galones", "galón", "gallon", "gallons"]
    ),
    unit!("floz", Volume, 0.029_573_529_562_5, ["fl oz"]),
    unit!("taza", Volume, 0.236_588_236_5, ["tazas", "cup", "cups"]),
    // Tiempo (base: segundo)
    unit!("ms", Time, 0.001, ["milisegundo", "milisegundos"]),
    unit!(
        "s",
        Time,
        1.0,
        ["seg", "segundo", "segundos", "sec", "second", "seconds"]
    ),
    unit!(
        "min",
        Time,
        60.0,
        ["minuto", "minutos", "minute", "minutes"]
    ),
    unit!("h", Time, 3600.0, ["hora", "horas", "hr", "hour", "hours"]),
    unit!(
        "d",
        Time,
        86_400.0,
        ["dia", "dias", "día", "días", "day", "days"]
    ),
    unit!(
        "sem",
        Time,
        604_800.0,
        ["semana", "semanas", "week", "weeks", "wk"]
    ),
    unit!("año", Time, 31_557_600.0, ["años", "anio", "year", "years"]),
    // Datos (base: byte; múltiplos de 1024 como en Windows)
    unit!("B", Data, 1.0, ["byte", "bytes"]),
    unit!("KB", Data, 1024.0, ["kib", "kilobyte", "kilobytes"]),
    unit!(
        "MB",
        Data,
        1_048_576.0,
        ["mib", "megabyte", "megabytes", "megas"]
    ),
    unit!(
        "GB",
        Data,
        1_073_741_824.0,
        ["gib", "gigabyte", "gigabytes", "gigas"]
    ),
    unit!(
        "TB",
        Data,
        1_099_511_627_776.0,
        ["tib", "terabyte", "terabytes"]
    ),
    // Velocidad (base: m/s)
    unit!("m/s", Speed, 1.0, ["mps"]),
    unit!("km/h", Speed, 1.0 / 3.6, ["kmh", "kph"]),
    unit!("mph", Speed, 0.447_04, ["mi/h"]),
    unit!("nudos", Speed, 0.514_444, ["kn", "knots", "nudo"]),
    // Área (base: m²)
    unit!("m²", Area, 1.0, ["m2"]),
    unit!("km²", Area, 1e6, ["km2"]),
    unit!("ft²", Area, 0.092_903_04, ["ft2"]),
    unit!(
        "ha",
        Area,
        10_000.0,
        ["hectarea", "hectareas", "hectárea", "hectáreas"]
    ),
    unit!("acre", Area, 4_046.856_422_4, ["acres"]),
    // Temperatura: el factor no se usa (ver `convert`).
    unit!(
        "°C",
        Temperature,
        1.0,
        ["c", "celsius", "centigrados", "centígrados"]
    ),
    unit!("°F", Temperature, 1.0, ["f", "fahrenheit"]),
    unit!("K", Temperature, 1.0, ["kelvin"]),
];

/// Busca una unidad por símbolo o nombre (sin importar mayúsculas).
pub fn find(name: &str) -> Option<&'static Unit> {
    let name = name.trim();
    let lower = name.to_lowercase();
    let lower = lower.trim_start_matches('°');
    UNITS.iter().find(|u| {
        u.symbol.to_lowercase().trim_start_matches('°') == lower || u.aliases.contains(&lower)
    })
}

/// Convierte `value` de `from` a `to`. `None` si son de categorías distintas.
pub fn convert(value: f64, from: &Unit, to: &Unit) -> Option<f64> {
    if from.category != to.category {
        return None;
    }
    if from.category == Temperature {
        let celsius = match from.symbol {
            "°F" => (value - 32.0) * 5.0 / 9.0,
            "K" => value - 273.15,
            _ => value,
        };
        return Some(match to.symbol {
            "°F" => celsius * 9.0 / 5.0 + 32.0,
            "K" => celsius + 273.15,
            _ => celsius,
        });
    }
    Some(value * from.factor / to.factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(v: f64, a: &str, b: &str) -> f64 {
        convert(v, find(a).unwrap(), find(b).unwrap()).unwrap()
    }

    #[test]
    fn conversiones_basicas() {
        assert!((conv(1.0, "km", "m") - 1000.0).abs() < 1e-9);
        assert!((conv(1.0, "mi", "km") - 1.609_344).abs() < 1e-9);
        assert!((conv(100.0, "c", "f") - 212.0).abs() < 1e-9);
        assert!((conv(1.0, "GB", "mb") - 1024.0).abs() < 1e-9);
        assert!((conv(2.0, "libras", "kg") - 0.907_184_74).abs() < 1e-9);
        assert!((conv(90.0, "minutos", "h") - 1.5).abs() < 1e-9);
    }

    #[test]
    fn categorias_distintas_no_convierten() {
        assert!(convert(1.0, find("km").unwrap(), find("kg").unwrap()).is_none());
    }
}
