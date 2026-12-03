//! Traducir mientras escribes (como "Translate" de Raycast).
//!
//! `tr hola mundo` (o `traducir hola mundo`) muestra la traducción en la lista:
//! del español al inglés, y de cualquier otro idioma al español. Para elegir el
//! idioma: `tr gracias >fr`, `tr gracias >francés` o `tr fr: gracias`.
//!
//! - Enter copia la traducción; Ctrl+Enter la pega en la ventana de antes.
//! - Ctrl+K: copiar el original o abrir en Google Traductor.
//!
//! Con una clave de DeepL (en Ajustes) traduce con DeepL, el servicio oficial
//! (ver [`deepl`]); sin clave, o si DeepL no tiene el idioma o falla, usa el
//! traductor gratuito de Google (sin clave; no es un servicio oficial).
//! Las consultas van en un hilo aparte y esperan a que dejes de escribir un
//! momento, para no mandar una por cada tecla.

pub mod deepl;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vermar_core::{Action, Icon, Outcome, Provider, Query, ResultItem, score, strip_prefix};

pub const PREFIX: &str = "tr";
const LONG_PREFIX: &str = "traducir";
/// Espera tras la última tecla antes de consultar.
const DEBOUNCE: Duration = Duration::from_millis(300);
const TIMEOUT: Duration = Duration::from_secs(6);

const OPEN_MODE: u32 = 0;
const NOTHING: u32 = 1;

/// Lo que se pide traducir: (texto, idioma de destino o `None` = automático).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Request {
    pub text: String,
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Translation {
    pub text: String,
    /// Idioma que se detectó y al que se tradujo (códigos de Google).
    pub from: String,
    pub to: String,
    /// Quién tradujo: "DeepL" o "Google".
    pub engine: &'static str,
}

#[derive(Debug, Clone)]
enum Answer {
    Pending,
    Done(Translation),
    Failed(String),
}

/// Idiomas de Google Translate (códigos).
const CODES: &[&str] = &[
    "af", "am", "ar", "az", "be", "bg", "bn", "bs", "ca", "ceb", "co", "cs", "cy", "da", "de",
    "el", "en", "eo", "es", "et", "eu", "fa", "fi", "fr", "fy", "ga", "gd", "gl", "gu", "ha",
    "haw", "he", "hi", "hmn", "hr", "ht", "hu", "hy", "id", "ig", "is", "it", "ja", "jv", "ka",
    "kk", "km", "kn", "ko", "ku", "ky", "la", "lb", "lo", "lt", "lv", "mg", "mi", "mk", "ml", "mn",
    "mr", "ms", "mt", "my", "ne", "nl", "no", "ny", "or", "pa", "pl", "ps", "pt", "ro", "ru", "rw",
    "sd", "si", "sk", "sl", "sm", "sn", "so", "sq", "sr", "st", "su", "sv", "sw", "ta", "te", "tg",
    "th", "tk", "tl", "tr", "tt", "ug", "uk", "ur", "uz", "vi", "xh", "yi", "yo", "zh-CN", "zh-TW",
    "zu",
];

/// Nombres en español de los idiomas más usados (sin tildes) → código.
const NAMES: &[(&str, &str)] = &[
    ("ingles", "en"),
    ("espanol", "es"),
    ("castellano", "es"),
    ("frances", "fr"),
    ("portugues", "pt"),
    ("aleman", "de"),
    ("italiano", "it"),
    ("japones", "ja"),
    ("chino", "zh-CN"),
    ("coreano", "ko"),
    ("ruso", "ru"),
    ("arabe", "ar"),
    ("hindi", "hi"),
    ("turco", "tr"),
    ("neerlandes", "nl"),
    ("holandes", "nl"),
    ("griego", "el"),
    ("polaco", "pl"),
    ("sueco", "sv"),
    ("catalan", "ca"),
    ("latin", "la"),
    ("hebreo", "he"),
    ("ucraniano", "uk"),
    ("vietnamita", "vi"),
    ("tailandes", "th"),
];

/// "fr", "FR", "francés" → "fr"; `None` si no es un idioma conocido.
pub fn resolve_language(word: &str) -> Option<&'static str> {
    let plain: String = word
        .chars()
        .map(|c| match c {
            'á' | 'Á' => 'a',
            'é' | 'É' => 'e',
            'í' | 'Í' => 'i',
            'ó' | 'Ó' => 'o',
            'ú' | 'Ú' | 'ü' | 'Ü' => 'u',
            'ñ' | 'Ñ' => 'n',
            c => c.to_ascii_lowercase(),
        })
        .collect();
    NAMES
        .iter()
        .find(|(name, _)| *name == plain)
        .map(|(_, code)| *code)
        .or_else(|| CODES.iter().find(|c| c.eq_ignore_ascii_case(word)).copied())
}

/// Nombre del idioma para mostrar ("en" → "Inglés").
pub fn language_name(code: &str) -> String {
    let name = match code {
        "es" => "Español",
        "en" => "Inglés",
        "fr" => "Francés",
        "pt" => "Portugués",
        "de" => "Alemán",
        "it" => "Italiano",
        "ja" => "Japonés",
        "zh-CN" | "zh" => "Chino",
        "zh-TW" => "Chino tradicional",
        "ko" => "Coreano",
        "ru" => "Ruso",
        "ar" => "Árabe",
        "hi" => "Hindi",
        "tr" => "Turco",
        "nl" => "Neerlandés",
        "el" => "Griego",
        "pl" => "Polaco",
        "sv" => "Sueco",
        "ca" => "Catalán",
        "la" => "Latín",
        "he" | "iw" => "Hebreo",
        "uk" => "Ucraniano",
        "vi" => "Vietnamita",
        "th" => "Tailandés",
        "gl" => "Gallego",
        "eu" => "Euskera",
        other => return other.to_uppercase(),
    };
    name.to_string()
}

/// Separa el texto del idioma elegido: `gracias >fr`, `gracias >francés` o
/// `fr: gracias`. Un `>` seguido de algo que no es un idioma no cuenta
/// (`el precio es > 100`).
pub fn parse(input: &str) -> Request {
    let input = input.trim();
    if let Some((text, lang)) = input.rsplit_once('>') {
        let (text, lang) = (text.trim(), lang.trim());
        if !text.is_empty()
            && !lang.contains(char::is_whitespace)
            && let Some(code) = resolve_language(lang)
        {
            return Request {
                text: text.to_string(),
                target: Some(code.to_string()),
            };
        }
    }
    if let Some((lang, text)) = input.split_once(':')
        && let Some(code) = resolve_language(lang.trim()).filter(|_| lang.len() <= 6)
        && !text.trim().is_empty()
    {
        return Request {
            text: text.trim().to_string(),
            target: Some(code.to_string()),
        };
    }
    Request {
        text: input.to_string(),
        target: None,
    }
}

/// "gracias >zz": un `>` al final con algo que parece idioma pero no lo es.
fn unknown_language(input: &str) -> Option<String> {
    let (text, lang) = input.trim().rsplit_once('>')?;
    let lang = lang.trim();
    let looks_like_language = !text.trim().is_empty()
        && (2..=12).contains(&lang.chars().count())
        && lang.chars().all(char::is_alphabetic);
    (looks_like_language && resolve_language(lang).is_none()).then(|| lang.to_string())
}

/// Lee la respuesta de Google: `[[["traducción", "original", …], …], null, "idioma"]`.
pub fn parse_response(json: &serde_json::Value) -> Option<(String, String)> {
    let parts = json.get(0)?.as_array()?;
    let text: String = parts
        .iter()
        .filter_map(|p| p.get(0).and_then(|t| t.as_str()))
        .collect();
    let from = json
        .get(2)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some((text, from))
}

fn fetch(agent: &ureq::Agent, text: &str, to: &str) -> Result<(String, String), String> {
    let mut response = agent
        .get("https://translate.googleapis.com/translate_a/single")
        .query("client", "gtx")
        .query("sl", "auto")
        .query("dt", "t")
        .query("tl", to)
        .query("q", text)
        .header("User-Agent", "Mozilla/5.0")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(429) => {
                "Google limitó las traducciones por ahora; prueba en unos minutos".to_string()
            }
            ureq::Error::StatusCode(code) => format!("Google respondió con un error ({code})"),
            _ => "Sin conexión a internet (o Google no respondió)".to_string(),
        })?;
    let json: serde_json::Value = response
        .body_mut()
        .read_json()
        .map_err(|_| "Google devolvió una respuesta que no se entiende".to_string())?;
    parse_response(&json).ok_or_else(|| "Google no devolvió ninguna traducción".to_string())
}

/// Traduce con DeepL si hay clave y tiene el idioma; si no (o si falla), con
/// Google. Devuelve (traducción, idioma detectado, quién tradujo).
fn fetch_any(
    agent: &ureq::Agent,
    key: Option<&str>,
    text: &str,
    to: &str,
) -> Result<(String, String, &'static str), String> {
    if let Some(key) = key
        && deepl::target(to).is_some()
        && let Ok((t, from)) = deepl::fetch(agent, key, text, to)
    {
        return Ok((t, from, "DeepL"));
    }
    fetch(agent, text, to).map(|(t, from)| (t, from, "Google"))
}

/// Traduce `request` (con la regla automática si no trae idioma).
fn translate(
    agent: &ureq::Agent,
    key: Option<&str>,
    request: &Request,
) -> Result<Translation, String> {
    let to = request.target.as_deref().unwrap_or("es");
    let (text, from, engine) = fetch_any(agent, key, &request.text, to)?;
    if request.target.is_none() && from == "es" {
        // Ya estaba en español: al inglés.
        let (text, _, engine) = fetch_any(agent, key, &request.text, "en")?;
        return Ok(Translation {
            text,
            from,
            to: "en".into(),
            engine,
        });
    }
    Ok(Translation {
        text,
        from,
        to: to.to_string(),
        engine,
    })
}

struct Shared {
    answers: Mutex<HashMap<Request, Answer>>,
    /// Clave de DeepL (si la pusiste en Ajustes).
    deepl_key: Mutex<Option<String>>,
    /// Llegó una traducción nueva (el launcher la vuelve a mostrar).
    changed: AtomicBool,
}

/// Para el launcher: saber si llegó una traducción nueva que mostrar.
#[derive(Clone)]
pub struct TranslateControl {
    shared: Arc<Shared>,
}

impl TranslateControl {
    /// ¿Llegó algo desde la última vez que se preguntó?
    pub fn take_changed(&self) -> bool {
        self.shared.changed.swap(false, Ordering::SeqCst)
    }

    /// Cambia la clave de DeepL (`None`: solo Google). Lo ya traducido se
    /// olvida para que se vuelva a traducir con el traductor nuevo.
    pub fn set_deepl_key(&self, key: Option<String>) {
        let key = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        if let Ok(mut current) = self.shared.deepl_key.lock() {
            if *current == key {
                return;
            }
            *current = key;
        }
        if let Ok(mut answers) = self.shared.answers.lock() {
            answers.clear();
        }
    }
}

pub struct TranslateProvider {
    shared: Arc<Shared>,
    requests: Sender<Request>,
}

impl Default for TranslateProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl TranslateProvider {
    pub fn new() -> Self {
        let shared = Arc::new(Shared {
            answers: Mutex::new(HashMap::new()),
            deepl_key: Mutex::new(None),
            changed: AtomicBool::new(false),
        });
        let (tx, rx) = channel();
        let worker = shared.clone();
        let _ = std::thread::Builder::new()
            .name("translate".into())
            .spawn(move || work(rx, worker));
        Self {
            shared,
            requests: tx,
        }
    }

    pub fn control(&self) -> TranslateControl {
        TranslateControl {
            shared: self.shared.clone(),
        }
    }
}

/// Hilo de las consultas: espera a que dejes de escribir y traduce solo lo
/// último que pediste.
fn work(rx: Receiver<Request>, shared: Arc<Shared>) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(true)
        .build()
        .into();
    while let Ok(mut request) = rx.recv() {
        // Si llegan más pedidos seguidos (vas escribiendo), vale el último.
        loop {
            match rx.recv_timeout(DEBOUNCE) {
                Ok(newer) => request = newer,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        let key = shared.deepl_key.lock().ok().and_then(|k| k.clone());
        let answer = match translate(&agent, key.as_deref(), &request) {
            Ok(t) => Answer::Done(t),
            Err(e) => Answer::Failed(e),
        };
        if let Ok(mut answers) = shared.answers.lock() {
            // Que la caché no crezca sin límite en una sesión larga.
            if answers.len() > 200 {
                answers.retain(|_, a| matches!(a, Answer::Pending));
            }
            answers.insert(request, answer);
        }
        shared.changed.store(true, Ordering::SeqCst);
    }
}

fn info(title: impl Into<String>, subtitle: impl Into<String>) -> ResultItem {
    ResultItem::new("translate:info", title, Action::Custom(NOTHING))
        .subtitle(subtitle)
        .icon(Icon::Builtin("translate"))
        .kind("Traducir")
        .no_usage()
        .score(score::TOP)
}

fn open_item() -> ResultItem {
    ResultItem::new("translate:open", "Traducir", Action::Custom(OPEN_MODE))
        .icon(Icon::Builtin("translate"))
        .kind("Comando")
        .primary_label("Abrir")
}

/// `https://translate.google.com/?sl=auto&tl=en&text=…`
fn google_url(text: &str, to: &str) -> String {
    let mut encoded = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(b as char)
            }
            _ => encoded.push_str(&format!("%{b:02X}")),
        }
    }
    format!("https://translate.google.com/?sl=auto&tl={to}&text={encoded}&op=translate")
}

/// La página de DeepL con el texto: `https://www.deepl.com/translator#auto/en/hola`.
fn deepl_url(text: &str, to: &str) -> String {
    let mut out = format!(
        "https://www.deepl.com/translator#auto/{}/",
        to.split('-').next().unwrap_or(to).to_ascii_lowercase()
    );
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

impl Provider for TranslateProvider {
    fn name(&self) -> &'static str {
        "translate"
    }

    fn claims(&self, raw: &str) -> bool {
        filter_of(raw).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let Some(input) = filter_of(query.raw) else {
            if !query.text.is_empty()
                && let Some(s) = query
                    .fuzzy
                    .best_score(["Traducir", "translate traductor idioma ingles español"])
            {
                out.push(
                    open_item()
                        .subtitle("Traduce mientras escribes")
                        .score(score::FUZZY_BASE + s),
                );
            }
            return;
        };
        if input.is_empty() {
            out.push(info(
                "Escribe el texto a traducir",
                "Del español al inglés; de otro idioma al español. «>fr» elige el idioma",
            ));
            return;
        }
        if let Some(lang) = unknown_language(input) {
            out.push(info(
                format!("No conozco el idioma «{lang}»"),
                "Usa su código (en, fr, pt…) o su nombre en español (>francés)",
            ));
            return;
        }
        let request = parse(input);
        let answer = self
            .shared
            .answers
            .lock()
            .ok()
            .and_then(|a| a.get(&request).cloned());
        match answer {
            Some(Answer::Done(t)) => {
                let subtitle = format!(
                    "{} → {} · {}",
                    language_name(&t.from),
                    language_name(&t.to),
                    t.engine
                );
                out.push(
                    ResultItem::new(
                        format!("translate:{}", t.text),
                        t.text.clone(),
                        Action::Copy(t.text.clone()),
                    )
                    .subtitle(subtitle)
                    .icon(Icon::Builtin("translate"))
                    .kind("Traducción")
                    .no_usage()
                    .score(score::TOP)
                    .extra("Pegar", Action::Paste(t.text.clone()))
                    .extra("Copiar el original", Action::Copy(request.text.clone()))
                    .extra(
                        "Abrir en Google Traductor",
                        Action::Open(google_url(&request.text, &t.to)),
                    )
                    .extra(
                        "Abrir en DeepL",
                        Action::Open(deepl_url(&request.text, &t.to)),
                    ),
                );
            }
            Some(Answer::Failed(e)) => out.push(info(e, "Revisa la conexión y vuelve a escribir")),
            Some(Answer::Pending) => out.push(info("Traduciendo…", request.text.clone())),
            None => {
                if let Ok(mut answers) = self.shared.answers.lock() {
                    answers.insert(request.clone(), Answer::Pending);
                }
                let _ = self.requests.send(request.clone());
                out.push(info("Traduciendo…", request.text));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(open_item().subtitle("Google"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "translate:open").then(|| open_item().subtitle("Google"))
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            OPEN_MODE => Ok(Outcome::SetQuery(format!("{PREFIX} "))),
            _ => Ok(Outcome::Message(String::new())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(text: &str, target: Option<&str>) -> Request {
        Request {
            text: text.into(),
            target: target.map(Into::into),
        }
    }

    #[test]
    fn separa_el_idioma_del_texto() {
        assert_eq!(parse("hola mundo"), req("hola mundo", None));
        assert_eq!(parse("gracias >fr"), req("gracias", Some("fr")));
        assert_eq!(parse("gracias > francés"), req("gracias", Some("fr")));
        assert_eq!(
            parse("buenos días >Japonés"),
            req("buenos días", Some("ja"))
        );
        assert_eq!(parse("pt: buenas noches"), req("buenas noches", Some("pt")));
        assert_eq!(parse("zh-CN: hola"), req("hola", Some("zh-CN")));
        // No son idiomas.
        assert_eq!(parse("el precio es > 100"), req("el precio es > 100", None));
        assert_eq!(parse("nota: comprar pan"), req("nota: comprar pan", None));
    }

    #[test]
    fn avisa_si_el_idioma_no_existe() {
        assert_eq!(unknown_language("hola >zz").as_deref(), Some("zz"));
        assert_eq!(unknown_language("hola >fr"), None);
        assert_eq!(unknown_language("el precio es > 100"), None);
    }

    #[test]
    fn lee_la_respuesta_de_google() {
        let json: serde_json::Value = serde_json::from_str(
            r#"[[["Hello ","Hola ",null,null,10],["world","mundo",null,null,10]],null,"es",null]"#,
        )
        .unwrap();
        assert_eq!(
            parse_response(&json),
            Some(("Hello world".to_string(), "es".to_string()))
        );
        assert_eq!(parse_response(&serde_json::json!([[], null, "es"])), None);
    }

    #[test]
    fn el_prefijo_es_tr_o_traducir() {
        let p = TranslateProvider::new();
        assert!(p.claims("tr hola"));
        assert!(p.claims("traducir hola"));
        assert!(!p.claims("tren"));
        assert!(!p.claims("tr"));
    }

    #[test]
    fn nombres_de_idiomas() {
        assert_eq!(language_name("en"), "Inglés");
        assert_eq!(language_name("xx"), "XX");
        assert!(google_url("¿qué?", "en").contains("text=%C2%BFqu%C3%A9%3F"));
    }
}
