//! Tasas de cambio de open.er-api.com (gratis, sin API key, incluye COP).
//!
//! Se guardan en `%LOCALAPPDATA%\vermar\rates.json` y se actualizan como
//! máximo cada 12 horas, en un hilo que solo existe mientras descarga.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const URL: &str = "https://open.er-api.com/v6/latest/USD";
const MAX_AGE_SECS: u64 = 12 * 3600;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rates {
    /// Cuántas unidades de cada moneda vale 1 USD.
    pub rates: HashMap<String, f64>,
    /// Fecha de la tasa según el proveedor (segundos desde 1970).
    #[serde(rename = "time_last_update_unix")]
    pub updated: u64,
}

impl Rates {
    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<f64> {
        let from_rate = self.rates.get(from)?;
        let to_rate = self.rates.get(to)?;
        Some(amount / from_rate * to_rate)
    }
}

/// Tasas compartidas entre el hilo de la interfaz y el de descarga.
///
/// `Arc` es como `Rc` pero seguro entre hilos, y `Mutex` asegura que solo un
/// hilo a la vez lea o escriba las tasas.
#[derive(Clone)]
pub struct RateStore {
    rates: Arc<Mutex<Option<Rates>>>,
    fetching: Arc<AtomicBool>,
    cache_file: Option<PathBuf>,
}

impl RateStore {
    pub fn new(cache_file: Option<PathBuf>) -> Self {
        let cached = cache_file
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok());
        Self {
            rates: Arc::new(Mutex::new(cached)),
            fetching: Arc::new(AtomicBool::new(false)),
            cache_file,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_rates(rates: Rates) -> Self {
        Self {
            rates: Arc::new(Mutex::new(Some(rates))),
            fetching: Arc::new(AtomicBool::new(false)),
            cache_file: None,
        }
    }

    /// Copia de las tasas actuales (clonar un mapa de ~160 monedas es trivial).
    pub fn get(&self) -> Option<Rates> {
        self.rates.lock().ok()?.clone()
    }

    /// Descarga tasas nuevas en segundo plano si las actuales son viejas.
    pub fn refresh_if_stale(&self) {
        let stale = match self.get() {
            Some(r) => now().saturating_sub(r.updated) > MAX_AGE_SECS,
            None => true,
        };
        // `swap` marca "descargando" y nos dice si ya lo estaba, en un solo paso.
        if !stale || self.fetching.swap(true, Ordering::SeqCst) {
            return;
        }
        let store = self.clone();
        std::thread::spawn(move || {
            if let Ok(rates) = download() {
                if let Some(path) = &store.cache_file {
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    if let Ok(json) = serde_json::to_string(&rates) {
                        let _ = std::fs::write(path, json);
                    }
                }
                if let Ok(mut guard) = store.rates.lock() {
                    *guard = Some(rates);
                }
            }
            store.fetching.store(false, Ordering::SeqCst);
        });
    }
}

fn download() -> Result<Rates, String> {
    let rates: Rates = ureq::get(URL)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    Ok(rates)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Las monedas que se llaman "peso".
const PESOS: &[&str] = &["ARS", "CLP", "COP", "CUP", "DOP", "MXN", "PHP", "UYU"];

/// Traduce nombres comunes a códigos ISO ("dolares" → "USD").
/// Si ya es un código de 3 letras, lo devuelve en mayúsculas. "Pesos" son los
/// de la moneda base (`base`) si ella es un peso; si no, los colombianos.
pub fn normalize(name: &str, base: &str) -> Option<String> {
    let lower = name.trim().to_lowercase();
    let code = match lower.as_str() {
        "$" | "dolar" | "dolares" | "dólar" | "dólares" | "dollar" | "dollars" | "usd" => "USD",
        "peso" | "pesos" if PESOS.contains(&base) => base,
        "peso" | "pesos" | "cop" => "COP",
        "euro" | "euros" | "€" | "eur" => "EUR",
        "£" | "gbp" => "GBP",
        "yen" | "yenes" | "¥" | "jpy" => "JPY",
        "real" | "reales" | "brl" => "BRL",
        _ if lower.len() == 3 && lower.chars().all(|c| c.is_ascii_alphabetic()) => {
            return Some(lower.to_uppercase());
        }
        _ => return None,
    };
    Some(code.to_string())
}

/// Fecha corta (UTC) según el idioma activo (`dd/mm/aaaa` o `mm/dd/aaaa`).
pub fn format_date(unix: u64) -> String {
    let (year, month, day) = vermar_core::i18n::civil_from_days((unix / 86_400) as i64);
    vermar_core::i18n::format_date(year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fecha() {
        vermar_core::i18n::with_lang(vermar_core::Lang::Es, || {
            assert_eq!(format_date(0), "01/01/1970");
            assert_eq!(format_date(1_763_251_200), "16/11/2025");
        });
        vermar_core::i18n::with_lang(vermar_core::Lang::En, || {
            assert_eq!(format_date(0), "01/01/1970");
            assert_eq!(format_date(1_763_251_200), "11/16/2025");
        });
    }

    #[test]
    fn nombres() {
        assert_eq!(normalize("dólares", "COP").as_deref(), Some("USD"));
        assert_eq!(normalize("mxn", "COP").as_deref(), Some("MXN"));
        assert_eq!(normalize("kilos", "COP"), None);
        // "Pesos" depende del país.
        assert_eq!(normalize("pesos", "COP").as_deref(), Some("COP"));
        assert_eq!(normalize("pesos", "MXN").as_deref(), Some("MXN"));
        assert_eq!(normalize("pesos", "EUR").as_deref(), Some("COP"));
    }

    #[test]
    fn conversion_cruzada() {
        let r = Rates {
            rates: HashMap::from([
                ("USD".into(), 1.0),
                ("COP".into(), 4000.0),
                ("EUR".into(), 0.5),
            ]),
            updated: 0,
        };
        assert_eq!(r.convert(10.0, "USD", "COP"), Some(40_000.0));
        assert_eq!(r.convert(1.0, "EUR", "COP"), Some(8000.0));
    }
}
