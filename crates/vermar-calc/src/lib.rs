//! Proveedor de calculadora: resuelve expresiones (`2+3*4`), unidades
//! (`10 km a mi`) y monedas (`100 usd`, `50 eur en cop`) mientras escribes.

mod currency;
mod expr;
mod units;

use std::path::PathBuf;

use vermar_core::{Action, Icon, Provider, Query, ResultItem, score};

pub use currency::RateStore;

pub struct CalcProvider {
    rates: RateStore,
    base_currency: String,
}

impl CalcProvider {
    /// `rates_cache`: dónde guardar las tasas. `base_currency`: moneda destino
    /// cuando no se escribe una (p. ej. "COP"). Las tasas se renuevan en
    /// segundo plano al abrir el launcher (`on_show`), no al arrancar Windows.
    pub fn new(rates_cache: Option<PathBuf>, base_currency: &str) -> Self {
        let rates = RateStore::new(rates_cache);
        Self {
            rates,
            base_currency: base_currency.to_uppercase(),
        }
    }

    fn result_item(&self, value: f64, unit: &str, subtitle: String) -> ResultItem {
        let shown = format_number(value);
        let title = if unit.is_empty() {
            shown.clone()
        } else {
            format!("{shown} {unit}")
        };
        let plain = format_plain(value);
        ResultItem::new("calc", title, Action::Copy(shown.replace('.', "")))
            .subtitle(subtitle)
            .icon(Icon::Builtin("calculator"))
            .kind("Calculadora")
            .score(score::TOP)
            .extra("Copiar con punto decimal", Action::Copy(plain))
    }

    fn try_conversion(&self, text: &str) -> Option<ResultItem> {
        let (left, target) = split_conversion(text);
        let (amount_expr, from) = split_trailing_unit(left)?;
        let amount = expr::eval(amount_expr)?;

        // ¿Unidad física?
        if let Some(from_unit) = units::find(from) {
            let to_unit = units::find(target?)?;
            let value = units::convert(amount, from_unit, to_unit)?;
            let sub = format!(
                "{} {} → {}",
                format_number(amount),
                from_unit.symbol,
                to_unit.symbol
            );
            return Some(self.result_item(value, to_unit.symbol, sub));
        }

        // ¿Moneda?
        let from_code = currency::normalize(from)?;
        let to_code = match target {
            Some(t) => currency::normalize(t)?,
            // Sin destino: a la moneda base, o a USD si ya está en la base.
            None if from_code == self.base_currency => "USD".to_string(),
            None => self.base_currency.clone(),
        };
        let Some(rates) = self.rates.get() else {
            let mut item = ResultItem::new(
                "calc",
                "Descargando tasas de cambio…",
                Action::Copy(String::new()),
            );
            item.kind = "Monedas";
            item.icon = Icon::Builtin("currency");
            item.score = score::TOP;
            return Some(item);
        };
        // Dinero: 2 decimales (lo mostrado y lo copiado coinciden).
        let value = (rates.convert(amount, &from_code, &to_code)? * 100.0).round() / 100.0;
        let sub = format!(
            "{} {from_code} → {to_code} · tasa del {}",
            format_number(amount),
            currency::format_date(rates.updated)
        );
        let mut item = self.result_item(value, &to_code, sub);
        item.kind = "Monedas";
        item.icon = Icon::Builtin("currency");
        Some(item)
    }
}

impl Provider for CalcProvider {
    fn name(&self) -> &'static str {
        "calc"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let text = query.text.trim_start_matches('=').trim();
        if text.is_empty() {
            return;
        }
        if let Some(item) = self.try_conversion(text) {
            out.push(item);
        } else if expr::looks_like_math(text)
            && let Some(value) = expr::eval(text).or_else(|| expr::eval(without_trailing_op(text)?))
        {
            out.push(self.result_item(value, "", format!("= {text}")));
        }
    }

    fn on_show(&mut self) {
        self.rates.refresh_if_stale();
    }

    fn resolve(&mut self, _key: &str) -> Option<ResultItem> {
        None
    }
}

/// Mientras se escribe "8+8+" (como Raycast) se muestra lo de antes del
/// último operador: `Some("8+8")`. `None` si no termina en un operador.
fn without_trailing_op(text: &str) -> Option<&str> {
    const OPS: &[char] = &['+', '-', '*', '/', '^', '×', '÷', '−'];
    let trimmed = text.trim_end().trim_end_matches(OPS).trim_end();
    (trimmed.len() < text.trim_end().len() && !trimmed.is_empty()).then_some(trimmed)
}

/// Separa "10 km a mi" en ("10 km", Some("mi")). Busca la última palabra
/// separadora para que "10 a" (sin destino) no se confunda.
fn split_conversion(text: &str) -> (&str, Option<&str>) {
    const SEPARATORS: [&str; 7] = [" to ", " in ", " en ", " a ", " -> ", " → ", " = "];
    let lower = text.to_lowercase();
    let best = SEPARATORS
        .iter()
        .filter_map(|sep| lower.rfind(sep).map(|i| (i, sep.len())))
        .max_by_key(|(i, _)| *i);
    match best {
        // `to_lowercase` puede cambiar longitudes en casos raros; verificamos
        // que el índice siga siendo válido en el texto original.
        Some((i, len)) if text.is_char_boundary(i) && text.is_char_boundary(i + len) => {
            let target = text[i + len..].trim();
            if target.is_empty() {
                (text, None)
            } else {
                (text[..i].trim(), Some(target))
            }
        }
        _ => (text, None),
    }
}

/// Separa "10+5 km" en ("10+5", "km"). La unidad es el bloque final de
/// letras/símbolos; los dígitos solo cuentan si siguen a una letra ("m2").
fn split_trailing_unit(text: &str) -> Option<(&str, &str)> {
    let text = text.trim();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut start = text.len();
    for (k, &(i, c)) in chars.iter().enumerate().rev() {
        let unit_char = c.is_alphabetic() || "/°²³$€£¥\"".contains(c);
        let digit_after_letter =
            c.is_ascii_digit() && k > 0 && chars[k - 1].1.is_alphabetic() && i + 1 == text.len();
        if unit_char || digit_after_letter {
            start = i;
        } else {
            break;
        }
    }
    let (num, unit) = text.split_at(start);
    let (num, unit) = (num.trim(), unit.trim());
    // Permite "$100" además de "100 $".
    if unit.is_empty() {
        if let Some(rest) = num.strip_prefix('$') {
            return Some((rest.trim(), "$"));
        }
        return None;
    }
    if num.is_empty() {
        return None;
    }
    Some((num, unit))
}

/// Formato colombiano: punto para miles y coma decimal ("1.234.567,89").
pub fn format_number(value: f64) -> String {
    let plain = format_plain(value);
    let (int_part, dec_part) = match plain.split_once('.') {
        Some((i, d)) => (i, Some(d)),
        None => (plain.as_str(), None),
    };
    let (sign, digits) = match int_part.strip_prefix('-') {
        Some(d) => ("-", d),
        None => ("", int_part),
    };
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    match dec_part {
        Some(d) => format!("{sign}{grouped},{d}"),
        None => format!("{sign}{grouped}"),
    }
}

/// Número con punto decimal y sin separador de miles, con unas 12 cifras
/// significativas y sin ceros sobrantes. Redondear así oculta el ruido de
/// los decimales binarios: "0.1 + 0.2" muestra 0.3 y no 0.30000000000000004.
fn format_plain(value: f64) -> String {
    if value.abs() >= 1e15 || (value != 0.0 && value.abs() < 1e-9) {
        return format!("{value:e}");
    }
    let int_digits = if value.abs() < 1.0 {
        1
    } else {
        value.abs().log10().floor() as usize + 1
    };
    let decimals = 12usize.saturating_sub(int_digits).min(10);
    let s = format!("{value:.decimals$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vermar_core::Fuzzy;

    #[test]
    fn operador_al_final_como_raycast() {
        assert_eq!(without_trailing_op("8+8+"), Some("8+8"));
        assert_eq!(without_trailing_op("2 * 3 / "), Some("2 * 3"));
        assert_eq!(without_trailing_op("8+8"), None);
        assert_eq!(without_trailing_op("+"), None);
        assert_eq!(expr::eval(without_trailing_op("8+8+").unwrap()), Some(16.0));
    }

    fn first(p: &mut CalcProvider, text: &str) -> Option<String> {
        let mut fuzzy = Fuzzy::new();
        let mut q = Query {
            text,
            raw: text,
            fuzzy: &mut fuzzy,
        };
        let mut out = Vec::new();
        p.query(&mut q, &mut out);
        out.first().map(|r| r.title.clone())
    }

    fn provider() -> CalcProvider {
        // Sin caché ni descarga: `rates` vacío.
        CalcProvider {
            rates: RateStore::new(None),
            base_currency: "COP".into(),
        }
    }

    #[test]
    fn formato_colombiano() {
        assert_eq!(format_number(1_234_567.891), "1.234.567,891");
        assert_eq!(format_number(-1000.0), "-1.000");
        assert_eq!(format_number(0.1 + 0.2), "0,3");
    }

    #[test]
    fn calculos_y_unidades() {
        let mut p = provider();
        assert_eq!(first(&mut p, "2+2").as_deref(), Some("4"));
        assert_eq!(first(&mut p, "10 km a m").as_deref(), Some("10.000 m"));
        assert_eq!(first(&mut p, "100 c to f").as_deref(), Some("212 °F"));
        assert_eq!(first(&mut p, "5 km2 en ha").as_deref(), Some("500 ha"));
        assert_eq!(first(&mut p, "chrome"), None);
        assert_eq!(first(&mut p, "42"), None);
    }

    #[test]
    fn separa_conversiones() {
        assert_eq!(split_conversion("10 km a mi"), ("10 km", Some("mi")));
        assert_eq!(split_conversion("100 usd"), ("100 usd", None));
        assert_eq!(split_trailing_unit("10+5 km"), Some(("10+5", "km")));
        assert_eq!(split_trailing_unit("$100"), Some(("100", "$")));
    }
}
