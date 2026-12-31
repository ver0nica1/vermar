//! Proveedor de calculadora: resuelve expresiones (`2+3*4`), unidades
//! (`10 km a mi`) y monedas (`100 usd`, `50 eur en cop`) mientras escribes.

mod currency;
mod expr;
mod units;

use std::path::PathBuf;

use vermar_core::{Action, ActionStyle, Icon, Provider, Query, ResultItem, i18n, score, t};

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
        let primary_copy = shown.replace(i18n::thousands_sep(), "");
        let (alt_label, alt_copy) = if i18n::is_en() {
            ("Copy with comma decimal", plain.replace('.', ","))
        } else {
            ("Copiar con punto decimal", plain)
        };
        ResultItem::new("calc", title, Action::Copy(primary_copy))
            .subtitle(subtitle)
            .icon(Icon::Builtin("calculator"))
            .kind(t("Calculadora", "Calculator"))
            .primary_style(ActionStyle::new("clipboard", 0))
            .score(score::TOP)
            .extra_styled(
                alt_label,
                Action::Copy(alt_copy),
                ActionStyle::new("clipboard", 1),
            )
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
                from_unit.symbol(),
                to_unit.symbol()
            );
            return Some(self.result_item(value, to_unit.symbol(), sub));
        }

        // ¿Moneda?
        let from_code = currency::normalize(from, &self.base_currency)?;
        let to_code = match target {
            Some(t) => currency::normalize(t, &self.base_currency)?,
            // Sin destino: a la moneda base; si ya está en la base, a USD, o a
            // EUR si la base es USD.
            None if from_code == "USD" && self.base_currency == "USD" => "EUR".to_string(),
            None if from_code == self.base_currency => "USD".to_string(),
            None => self.base_currency.clone(),
        };
        let Some(rates) = self.rates.get() else {
            let mut item = ResultItem::new(
                "calc:currency",
                t("Descargando tasas de cambio…", "Downloading exchange rates…"),
                Action::Copy(String::new()),
            );
            item.kind = t("Monedas", "Currency");
            item.icon = Icon::Builtin("currency");
            item.primary_style = ActionStyle::new("clipboard", 0);
            item.score = score::TOP;
            return Some(item);
        };
        // Dinero: 2 decimales (lo mostrado y lo copiado coinciden).
        let value = (rates.convert(amount, &from_code, &to_code)? * 100.0).round() / 100.0;
        let date = currency::format_date(rates.updated);
        let sub = if i18n::is_en() {
            format!(
                "{} {from_code} → {to_code} · rate from {date}",
                format_number(amount)
            )
        } else {
            format!(
                "{} {from_code} → {to_code} · tasa del {date}",
                format_number(amount)
            )
        };
        let mut item = self.result_item(value, &to_code, sub);
        item.key = "calc:currency".into();
        item.kind = t("Monedas", "Currency");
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

/// Formatea un número según el idioma activo:
/// ES: punto para miles y coma decimal ("1.234.567,89").
/// EN: coma para miles y punto decimal ("1,234,567.89").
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
    let sep = i18n::thousands_sep();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(sep);
        }
        grouped.push(c);
    }
    match dec_part {
        Some(d) => format!("{sign}{grouped}{}{d}", i18n::decimal_sep()),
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
    use std::collections::HashMap;

    use super::*;
    use vermar_core::{Fuzzy, Lang};

    #[test]
    fn operador_al_final_como_raycast() {
        assert_eq!(without_trailing_op("8+8+"), Some("8+8"));
        assert_eq!(without_trailing_op("2 * 3 / "), Some("2 * 3"));
        assert_eq!(without_trailing_op("8+8"), None);
        assert_eq!(without_trailing_op("+"), None);
        assert_eq!(expr::eval(without_trailing_op("8+8+").unwrap()), Some(16.0));
    }

    fn first_item(p: &mut CalcProvider, text: &str) -> Option<ResultItem> {
        let mut fuzzy = Fuzzy::new();
        let mut q = Query {
            text,
            raw: text,
            fuzzy: &mut fuzzy,
        };
        let mut out = Vec::new();
        p.query(&mut q, &mut out);
        out.into_iter().next()
    }

    fn first(p: &mut CalcProvider, text: &str) -> Option<String> {
        first_item(p, text).map(|r| r.title)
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
        i18n::with_lang(Lang::Es, || {
            assert_eq!(format_number(1_234_567.891), "1.234.567,891");
            assert_eq!(format_number(-1000.0), "-1.000");
            assert_eq!(format_number(0.1 + 0.2), "0,3");
        });
    }

    #[test]
    fn formato_ingles_y_copiado() {
        let mut p = provider();
        i18n::with_lang(Lang::En, || {
            assert_eq!(format_number(1_234_567.891), "1,234,567.891");
            assert_eq!(format_number(-1000.0), "-1,000");
            assert_eq!(format_number(0.1 + 0.2), "0.3");

            let item = first_item(&mut p, "1234567 + 0.891").unwrap();
            assert_eq!(item.key, "calc");
            assert_eq!(item.title, "1,234,567.891");
            assert_eq!(item.kind, "Calculator");
            assert_eq!(item.action, Action::Copy("1234567.891".into()));
            assert_eq!(item.primary_style, ActionStyle::new("clipboard", 0));
            assert_eq!(item.extra_actions.len(), 1);
            assert_eq!(item.extra_actions[0].label, "Copy with comma decimal");
            assert_eq!(
                item.extra_actions[0].action,
                Action::Copy("1234567,891".into())
            );
            assert_eq!(
                item.extra_actions[0].style,
                ActionStyle::new("clipboard", 1)
            );
        });

        i18n::with_lang(Lang::Es, || {
            let item = first_item(&mut p, "1234567 + 0.891").unwrap();
            assert_eq!(item.key, "calc");
            assert_eq!(item.title, "1.234.567,891");
            assert_eq!(item.kind, "Calculadora");
            assert_eq!(item.action, Action::Copy("1234567,891".into()));
            assert_eq!(item.primary_style, ActionStyle::new("clipboard", 0));
            assert_eq!(item.extra_actions[0].label, "Copiar con punto decimal");
            assert_eq!(
                item.extra_actions[0].action,
                Action::Copy("1234567.891".into())
            );
            assert_eq!(
                item.extra_actions[0].style,
                ActionStyle::new("clipboard", 1)
            );
        });
    }

    #[test]
    fn calculos_y_unidades() {
        let mut p = provider();
        i18n::with_lang(Lang::Es, || {
            assert_eq!(first(&mut p, "2+2").as_deref(), Some("4"));
            assert_eq!(first(&mut p, "10 km a m").as_deref(), Some("10.000 m"));
            assert_eq!(first(&mut p, "100 c to f").as_deref(), Some("212 °F"));
            assert_eq!(first(&mut p, "5 km2 en ha").as_deref(), Some("500 ha"));
            assert_eq!(first(&mut p, "chrome"), None);
            assert_eq!(first(&mut p, "42"), None);
        });
    }

    #[test]
    fn unidades_en_ingles() {
        let mut p = provider();
        i18n::with_lang(Lang::En, || {
            assert_eq!(first(&mut p, "10 km to m").as_deref(), Some("10,000 m"));
            assert_eq!(first(&mut p, "2 tazas to cup").as_deref(), Some("2 cup"));
            assert_eq!(first(&mut p, "14 days to wk").as_deref(), Some("2 wk"));
            assert_eq!(
                first(&mut p, "365.25 days to year").as_deref(),
                Some("1 yr")
            );
            assert_eq!(first(&mut p, "10 knots to knot").as_deref(), Some("10 kn"));
            assert_eq!(
                first(&mut p, "1000 millimeters to meter").as_deref(),
                Some("1 m")
            );
            assert_eq!(
                first(&mut p, "2 tonnes to kilograms").as_deref(),
                Some("2,000 kg")
            );
        });
    }

    #[test]
    fn monedas_clave_y_formato() {
        let mut empty = provider();
        i18n::with_lang(Lang::Es, || {
            let item = first_item(&mut empty, "100 usd").unwrap();
            assert_eq!(item.key, "calc:currency");
            assert_eq!(item.title, "Descargando tasas de cambio…");
            assert_eq!(item.kind, "Monedas");
        });
        i18n::with_lang(Lang::En, || {
            let item = first_item(&mut empty, "100 usd").unwrap();
            assert_eq!(item.key, "calc:currency");
            assert_eq!(item.title, "Downloading exchange rates…");
            assert_eq!(item.kind, "Currency");
        });

        let mut loaded = CalcProvider {
            rates: RateStore::with_rates(currency::Rates {
                rates: HashMap::from([("USD".into(), 1.0), ("COP".into(), 4000.5)]),
                updated: 1_763_251_200,
            }),
            base_currency: "COP".into(),
        };
        i18n::with_lang(Lang::Es, || {
            let item = first_item(&mut loaded, "1 usd").unwrap();
            assert_eq!(item.key, "calc:currency");
            assert_eq!(item.title, "4.000,5 COP");
            assert_eq!(item.subtitle, "1 USD → COP · tasa del 16/11/2025");
            assert_eq!(item.kind, "Monedas");
            assert_eq!(item.action, Action::Copy("4000,5".into()));
        });
        i18n::with_lang(Lang::En, || {
            let item = first_item(&mut loaded, "1 usd").unwrap();
            assert_eq!(item.key, "calc:currency");
            assert_eq!(item.title, "4,000.5 COP");
            assert_eq!(item.subtitle, "1 USD → COP · rate from 11/16/2025");
            assert_eq!(item.kind, "Currency");
            assert_eq!(item.action, Action::Copy("4000.5".into()));
            assert_eq!(item.extra_actions[0].action, Action::Copy("4000,5".into()));
        });
    }

    #[test]
    fn sin_destino_segun_la_moneda_base() {
        let rates = [("USD", 1.0), ("COP", 4000.0), ("EUR", 0.5), ("MXN", 20.0)];
        let title = |base: &str, text: &str| {
            let mut p = CalcProvider {
                rates: RateStore::with_rates(currency::Rates {
                    rates: rates.iter().map(|(c, r)| (c.to_string(), *r)).collect(),
                    updated: 1_763_251_200,
                }),
                base_currency: base.into(),
            };
            i18n::with_lang(Lang::Es, || first(&mut p, text).unwrap())
        };
        assert_eq!(title("COP", "100 usd"), "400.000 COP");
        assert_eq!(title("COP", "4000 pesos"), "1 USD");
        assert_eq!(title("MXN", "100 usd"), "2.000 MXN");
        assert_eq!(title("MXN", "20 pesos"), "1 USD");
        assert_eq!(title("EUR", "100 usd"), "50 EUR");
        assert_eq!(title("USD", "100 usd"), "50 EUR");
        assert_eq!(title("USD", "100 eur"), "200 USD");
    }

    #[test]
    fn separa_conversiones() {
        assert_eq!(split_conversion("10 km a mi"), ("10 km", Some("mi")));
        assert_eq!(split_conversion("100 usd"), ("100 usd", None));
        assert_eq!(split_trailing_unit("10+5 km"), Some(("10+5", "km")));
        assert_eq!(split_trailing_unit("$100"), Some(("100", "$")));
    }
}
