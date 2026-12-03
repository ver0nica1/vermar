//! DeepL: el traductor oficial con clave (la gratuita da 500.000 caracteres
//! al mes). Si hay clave, Vermar traduce con DeepL; si DeepL no tiene el
//! idioma, se queda sin cupo o falla, usa Google como antes.

use std::time::Duration;

/// Las claves gratuitas terminan en `:fx` y van a otro servidor.
fn base(key: &str) -> &'static str {
    if key.trim().ends_with(":fx") {
        "https://api-free.deepl.com/v2"
    } else {
        "https://api.deepl.com/v2"
    }
}

/// El código de DeepL para un idioma de destino (los de Google: `en`,
/// `pt`, `zh-CN`…). `None` si DeepL no lo tiene.
pub fn target(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" => "EN-US",
        "pt" => "PT-BR",
        "zh-CN" | "zh" => "ZH-HANS",
        "zh-TW" => "ZH-HANT",
        "no" => "NB",
        "ar" => "AR",
        "bg" => "BG",
        "cs" => "CS",
        "da" => "DA",
        "de" => "DE",
        "el" => "EL",
        "es" => "ES",
        "et" => "ET",
        "fi" => "FI",
        "fr" => "FR",
        "he" => "HE",
        "hu" => "HU",
        "id" => "ID",
        "it" => "IT",
        "ja" => "JA",
        "ko" => "KO",
        "lt" => "LT",
        "lv" => "LV",
        "nl" => "NL",
        "pl" => "PL",
        "ro" => "RO",
        "ru" => "RU",
        "sk" => "SK",
        "sl" => "SL",
        "sv" => "SV",
        "th" => "TH",
        "tr" => "TR",
        "uk" => "UK",
        "vi" => "VI",
        _ => return None,
    })
}

/// El idioma que detectó DeepL (`EN`, `PT`, `ZH`) con el código de Google.
fn source_code(deepl: &str) -> String {
    match deepl.to_ascii_uppercase().as_str() {
        "ZH" => "zh-CN".into(),
        "NB" => "no".into(),
        other => other.split('-').next().unwrap_or(other).to_ascii_lowercase(),
    }
}

/// Un fallo de DeepL, para decidir si se usa Google en su lugar.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// La clave no sirve (403).
    BadKey,
    /// Se acabó el cupo del mes (456).
    Quota,
    /// Otro error (red, servidor).
    Other(String),
}

impl Error {
    pub fn message(&self) -> String {
        match self {
            Error::BadKey => "La clave de DeepL no es válida".into(),
            Error::Quota => "Se acabó el cupo de DeepL de este mes".into(),
            Error::Other(e) => e.clone(),
        }
    }
}

fn status_error(e: ureq::Error) -> Error {
    match e {
        ureq::Error::StatusCode(401 | 403) => Error::BadKey,
        ureq::Error::StatusCode(456) => Error::Quota,
        ureq::Error::StatusCode(429) => Error::Other("DeepL pidió esperar un momento".into()),
        ureq::Error::StatusCode(code) => Error::Other(format!("DeepL respondió con un error ({code})")),
        _ => Error::Other("Sin conexión a internet (o DeepL no respondió)".into()),
    }
}

/// Lee `{"translations":[{"detected_source_language":"ES","text":"…"}]}`:
/// (traducción, idioma detectado con el código de Google).
pub fn parse_response(json: &serde_json::Value) -> Option<(String, String)> {
    let first = json.get("translations")?.get(0)?;
    let text = first.get("text")?.as_str()?.trim().to_string();
    let from = first
        .get("detected_source_language")
        .and_then(|v| v.as_str())
        .map(source_code)
        .unwrap_or_default();
    (!text.is_empty()).then_some((text, from))
}

/// Traduce `text` a `to` (código de Google). Devuelve (traducción, idioma
/// detectado).
pub fn fetch(agent: &ureq::Agent, key: &str, text: &str, to: &str) -> Result<(String, String), Error> {
    let lang = target(to).ok_or_else(|| Error::Other("DeepL no tiene ese idioma".into()))?;
    let body = serde_json::json!({ "text": [text], "target_lang": lang });
    let mut response = agent
        .post(format!("{}/translate", base(key)))
        .header("Authorization", format!("DeepL-Auth-Key {}", key.trim()))
        .send_json(&body)
        .map_err(status_error)?;
    let json: serde_json::Value = response
        .body_mut()
        .read_json()
        .map_err(|_| Error::Other("DeepL devolvió una respuesta que no se entiende".into()))?;
    parse_response(&json).ok_or_else(|| Error::Other("DeepL no devolvió ninguna traducción".into()))
}

/// Cuánto se usó de la clave este mes: (caracteres usados, límite).
pub fn usage(key: &str) -> Result<(u64, u64), Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .http_status_as_error(true)
        .build()
        .into();
    let mut response = agent
        .get(format!("{}/usage", base(key)))
        .header("Authorization", format!("DeepL-Auth-Key {}", key.trim()))
        .call()
        .map_err(status_error)?;
    let json: serde_json::Value = response
        .body_mut()
        .read_json()
        .map_err(|_| Error::Other("DeepL devolvió una respuesta que no se entiende".into()))?;
    let used = json.get("character_count").and_then(|v| v.as_u64()).unwrap_or(0);
    let limit = json.get("character_limit").and_then(|v| v.as_u64()).unwrap_or(0);
    Ok((used, limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servidor_segun_la_clave() {
        assert_eq!(base("abc-123:fx"), "https://api-free.deepl.com/v2");
        assert_eq!(base("abc-123"), "https://api.deepl.com/v2");
    }

    #[test]
    fn idiomas() {
        assert_eq!(target("en"), Some("EN-US"));
        assert_eq!(target("zh-TW"), Some("ZH-HANT"));
        assert_eq!(target("haw"), None);
        assert_eq!(source_code("EN"), "en");
        assert_eq!(source_code("ZH"), "zh-CN");
    }

    #[test]
    fn lee_la_respuesta() {
        let json = serde_json::json!({
            "translations": [{ "detected_source_language": "ES", "text": " Hello world " }]
        });
        assert_eq!(parse_response(&json), Some(("Hello world".into(), "es".into())));
        assert_eq!(parse_response(&serde_json::json!({ "translations": [] })), None);
    }
}
