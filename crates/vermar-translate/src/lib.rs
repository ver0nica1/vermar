//! Traducir (como "Google Translate" de Raycast).
//!
//! Vistas (el launcher esconde su prefijo en la barra):
//! - **Traducir** (`tr hola`): la traducción con el conjunto de idiomas
//!   elegido arriba a la derecha. Con un solo idioma de destino sale también
//!   la traducción de vuelta; con varios, una fila por idioma. Debajo de cada
//!   una, su pronunciación si Google la da.
//! - **Traducción rápida** (`trrapida hola`): el texto a los idiomas de
//!   Ajustes > Traducir, cada uno en su fila; arriba se elige el de origen.
//! - **Formulario de traducción**: un formulario con el texto, los dos
//!   idiomas, la traducción y la pronunciación (lo dibuja el launcher).
//!
//! Y comandos sin ventana: traducir lo seleccionado en cualquier programa y
//! copiarlo, pegarlo en su lugar o verlo en un aviso (los hace la app con
//! [`Outcome::App`], porque necesitan el teclado y la ventana de antes).
//!
//! Traduce con el traductor gratuito de Google (sin clave; no es un servicio
//! oficial).
//! Las consultas van en un hilo aparte y, mientras escribes, esperan a que
//! pares un momento; lo pegado se traduce enseguida.

pub mod speak;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vermar_core::{
    Action, ActionStyle, Icon, Outcome, Provider, Query, ResultItem, i18n, score, strip_prefix, t,
};

pub const PREFIX: &str = "tr";
const LONG_PREFIX: &str = "traducir";
const EN_PREFIX: &str = "translate";
/// Prefijo (por dentro) de la Traducción rápida.
pub const QUICK_PREFIX: &str = "trrapida";
/// Prefijo (por dentro) del Formulario de traducción.
pub const FORM_PREFIX: &str = "trform";
/// "Detectar el idioma".
pub const AUTO: &str = "auto";
/// Espera tras la última tecla antes de consultar (como Raycast).
const DEBOUNCE: Duration = Duration::from_millis(250);
const TIMEOUT: Duration = Duration::from_secs(6);
/// Más largo que esto no se manda (el límite de Google).
pub const MAX_CHARS: usize = 5000;

const OPEN_TRANSLATE: u32 = 0;
const NOTHING: u32 = 1;
const OPEN_QUICK: u32 = 2;
const OPEN_QUICK_VIEW: u32 = 3;
const OPEN_FORM: u32 = 4;
const INSTANT_COPY: u32 = 5;
const INSTANT_PASTE: u32 = 6;
const INSTANT_VIEW: u32 = 7;
const PREV_SET: u32 = 8;
const NEXT_SET: u32 = 9;
const MANAGE: u32 = 10;
const SWAP: u32 = 11;
const PICK_FROM: u32 = 12;
const PICK_TO: u32 = 13;
/// Ver la fila `FULL + n` entera, en el formulario.
const FULL: u32 = 200;
/// Escuchar la fila `SPEAK + n`.
const SPEAK: u32 = 100;

/// Lo que hace la app (no el proveedor) para cada comando: leer lo
/// seleccionado en el programa de antes, el formulario o el aviso flotante.
pub mod app {
    pub const TRANSLATE: &str = "translate:open";
    pub const QUICK: &str = "translate:quick";
    pub const QUICK_VIEW: &str = "translate:quick-view";
    pub const FORM: &str = "translate:form";
    pub const INSTANT_COPY: &str = "translate:instant-copy";
    pub const INSTANT_PASTE: &str = "translate:instant-paste";
    pub const INSTANT_VIEW: &str = "translate:instant-view";
    /// Escuchar: `translate:speak` (la app lee [`super::TranslateControl::take_speech`]).
    pub const SPEAK: &str = "translate:speak";
    /// Cambió el conjunto de idiomas elegido (hay que guardarlo).
    pub const SET_CHANGED: &str = "translate:set-changed";
    /// Abrir Ajustes > Traducir.
    pub const MANAGE: &str = "translate:manage";
    /// Formulario: elegir el idioma de origen o el de destino.
    pub const PICK_FROM: &str = "translate:pick-from";
    pub const PICK_TO: &str = "translate:pick-to";
    /// Abrir el formulario con un texto (lo da [`super::TranslateControl::take_form_text`]).
    pub const FORM_WITH: &str = "translate:form-with";
}

// --- Idiomas ---

/// Los idiomas de Google Translate: (código, nombre en español), ordenados.
const LANGUAGES_ES: &[(&str, &str)] = &[
    ("af", "Afrikáans"),
    ("sq", "Albanés"),
    ("de", "Alemán"),
    ("am", "Amárico"),
    ("ar", "Árabe"),
    ("hy", "Armenio"),
    ("az", "Azerí"),
    ("bn", "Bengalí"),
    ("be", "Bielorruso"),
    ("my", "Birmano"),
    ("bs", "Bosnio"),
    ("bg", "Búlgaro"),
    ("km", "Camboyano"),
    ("kn", "Canarés"),
    ("ca", "Catalán"),
    ("ceb", "Cebuano"),
    ("cs", "Checo"),
    ("ny", "Chichewa"),
    ("zh-CN", "Chino"),
    ("zh-TW", "Chino tradicional"),
    ("si", "Cingalés"),
    ("ko", "Coreano"),
    ("co", "Corso"),
    ("ht", "Criollo haitiano"),
    ("hr", "Croata"),
    ("da", "Danés"),
    ("sk", "Eslovaco"),
    ("sl", "Esloveno"),
    ("es", "Español"),
    ("eo", "Esperanto"),
    ("et", "Estonio"),
    ("eu", "Euskera"),
    ("fi", "Finés"),
    ("fr", "Francés"),
    ("fy", "Frisón"),
    ("gd", "Gaélico escocés"),
    ("cy", "Galés"),
    ("gl", "Gallego"),
    ("ka", "Georgiano"),
    ("el", "Griego"),
    ("gu", "Guyaratí"),
    ("ha", "Hausa"),
    ("haw", "Hawaiano"),
    ("he", "Hebreo"),
    ("hi", "Hindi"),
    ("hmn", "Hmong"),
    ("hu", "Húngaro"),
    ("ig", "Igbo"),
    ("id", "Indonesio"),
    ("en", "Inglés"),
    ("ga", "Irlandés"),
    ("is", "Islandés"),
    ("it", "Italiano"),
    ("ja", "Japonés"),
    ("jv", "Javanés"),
    ("kk", "Kazajo"),
    ("rw", "Kinyarwanda"),
    ("ky", "Kirguís"),
    ("ku", "Kurdo"),
    ("lo", "Lao"),
    ("la", "Latín"),
    ("lv", "Letón"),
    ("lt", "Lituano"),
    ("lb", "Luxemburgués"),
    ("mk", "Macedonio"),
    ("ml", "Malayalam"),
    ("ms", "Malayo"),
    ("mg", "Malgache"),
    ("mt", "Maltés"),
    ("mi", "Maorí"),
    ("mr", "Maratí"),
    ("mn", "Mongol"),
    ("nl", "Neerlandés"),
    ("ne", "Nepalí"),
    ("no", "Noruego"),
    ("or", "Oriya"),
    ("pa", "Panyabí"),
    ("ps", "Pastún"),
    ("fa", "Persa"),
    ("pl", "Polaco"),
    ("pt", "Portugués"),
    ("ro", "Rumano"),
    ("ru", "Ruso"),
    ("sm", "Samoano"),
    ("sr", "Serbio"),
    ("st", "Sesoto"),
    ("sn", "Shona"),
    ("sd", "Sindi"),
    ("so", "Somalí"),
    ("sw", "Suajili"),
    ("sv", "Sueco"),
    ("su", "Sundanés"),
    ("tl", "Tagalo"),
    ("th", "Tailandés"),
    ("ta", "Tamil"),
    ("tt", "Tártaro"),
    ("tg", "Tayiko"),
    ("te", "Telugu"),
    ("tr", "Turco"),
    ("tk", "Turkmeno"),
    ("uk", "Ucraniano"),
    ("ug", "Uigur"),
    ("ur", "Urdu"),
    ("uz", "Uzbeko"),
    ("vi", "Vietnamita"),
    ("xh", "Xhosa"),
    ("yi", "Yidis"),
    ("yo", "Yoruba"),
    ("zu", "Zulú"),
];

/// Los idiomas de Google Translate: (código, nombre en inglés), ordenados.
const LANGUAGES_EN: &[(&str, &str)] = &[
    ("af", "Afrikaans"),
    ("sq", "Albanian"),
    ("am", "Amharic"),
    ("ar", "Arabic"),
    ("hy", "Armenian"),
    ("az", "Azerbaijani"),
    ("eu", "Basque"),
    ("be", "Belarusian"),
    ("bn", "Bengali"),
    ("bs", "Bosnian"),
    ("bg", "Bulgarian"),
    ("my", "Burmese"),
    ("ca", "Catalan"),
    ("ceb", "Cebuano"),
    ("ny", "Chichewa"),
    ("zh-CN", "Chinese"),
    ("zh-TW", "Chinese (Traditional)"),
    ("co", "Corsican"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("eo", "Esperanto"),
    ("et", "Estonian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("fy", "Frisian"),
    ("gl", "Galician"),
    ("ka", "Georgian"),
    ("de", "German"),
    ("el", "Greek"),
    ("gu", "Gujarati"),
    ("ht", "Haitian Creole"),
    ("ha", "Hausa"),
    ("haw", "Hawaiian"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hmn", "Hmong"),
    ("hu", "Hungarian"),
    ("is", "Icelandic"),
    ("ig", "Igbo"),
    ("id", "Indonesian"),
    ("ga", "Irish"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("jv", "Javanese"),
    ("kn", "Kannada"),
    ("kk", "Kazakh"),
    ("km", "Khmer"),
    ("rw", "Kinyarwanda"),
    ("ko", "Korean"),
    ("ku", "Kurdish"),
    ("ky", "Kyrgyz"),
    ("lo", "Lao"),
    ("la", "Latin"),
    ("lv", "Latvian"),
    ("lt", "Lithuanian"),
    ("lb", "Luxembourgish"),
    ("mk", "Macedonian"),
    ("mg", "Malagasy"),
    ("ms", "Malay"),
    ("ml", "Malayalam"),
    ("mt", "Maltese"),
    ("mi", "Maori"),
    ("mr", "Marathi"),
    ("mn", "Mongolian"),
    ("ne", "Nepali"),
    ("no", "Norwegian"),
    ("or", "Odia"),
    ("ps", "Pashto"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("pa", "Punjabi"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sm", "Samoan"),
    ("gd", "Scots Gaelic"),
    ("sr", "Serbian"),
    ("st", "Sesotho"),
    ("sn", "Shona"),
    ("sd", "Sindhi"),
    ("si", "Sinhala"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("so", "Somali"),
    ("es", "Spanish"),
    ("su", "Sundanese"),
    ("sw", "Swahili"),
    ("sv", "Swedish"),
    ("tl", "Tagalog"),
    ("tg", "Tajik"),
    ("ta", "Tamil"),
    ("tt", "Tatar"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("tk", "Turkmen"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("ug", "Uyghur"),
    ("uz", "Uzbek"),
    ("vi", "Vietnamese"),
    ("cy", "Welsh"),
    ("xh", "Xhosa"),
    ("yi", "Yiddish"),
    ("yo", "Yoruba"),
    ("zu", "Zulu"),
];

/// Otros nombres con que se escribe un idioma (sin tildes) → código.
const ALIASES: &[(&str, &str)] = &[
    ("castellano", "es"),
    ("holandes", "nl"),
    ("chino simplificado", "zh-CN"),
    ("chinese simplified", "zh-CN"),
    ("chinese traditional", "zh-TW"),
    ("jemer", "km"),
    ("cambodian", "km"),
    ("filipino", "tl"),
    ("vasco", "eu"),
    ("oriya", "or"),
    ("farsi", "fa"),
    ("myanmar", "my"),
];

/// Los idiomas en orden alfabético en el idioma activo: (código, nombre).
pub fn languages() -> &'static [(&'static str, &'static str)] {
    if i18n::is_en() {
        LANGUAGES_EN
    } else {
        LANGUAGES_ES
    }
}

/// "fr", "FR", "francés", "french" → "fr"; `None` si no es un idioma conocido.
pub fn resolve_language(word: &str) -> Option<&'static str> {
    let trimmed = word.trim();
    let plain = i18n::fold(trimmed);
    LANGUAGES_ES
        .iter()
        .chain(LANGUAGES_EN)
        .find(|(code, name)| i18n::fold(name) == plain || code.eq_ignore_ascii_case(trimmed))
        .map(|(code, _)| *code)
        .or_else(|| ALIASES.iter().find(|(n, _)| *n == plain).map(|(_, c)| *c))
        .or(match plain.as_str() {
            "zh" => Some("zh-CN"),
            "iw" => Some("he"),
            "jw" => Some("jv"),
            _ => None,
        })
}

/// Nombre del idioma para mostrar ("en" → "Inglés" / "English", "auto" → "Detectar idioma" / "Detect language").
pub fn language_name(code: &str) -> String {
    if code == AUTO {
        return t("Detectar idioma", "Detect language").into();
    }
    match resolve_language(code).and_then(|c| languages().iter().find(|(k, _)| *k == c)) {
        Some((_, name)) => (*name).to_string(),
        None => code.to_uppercase(),
    }
}

/// ¿Es el mismo idioma? ("pt" y "pt-BR" sí).
pub fn same_language(a: &str, b: &str) -> bool {
    let base = |s: &str| s.split('-').next().unwrap_or(s).to_ascii_lowercase();
    !a.is_empty() && !b.is_empty() && base(a) == base(b)
}

// --- Conjuntos de idiomas y ajustes ---

/// Un conjunto de idiomas: de cuál (o `auto`) a cuáles.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LangSet {
    pub from: String,
    pub to: Vec<String>,
}

impl LangSet {
    /// "Detectar idioma → Inglés, Español".
    pub fn label(&self) -> String {
        let to: Vec<String> = self.to.iter().map(|c| language_name(c)).collect();
        format!("{} → {}", language_name(&self.from), to.join(", "))
    }

    /// Como se guarda en config.toml: `auto>en,es`.
    pub fn to_config(&self) -> String {
        format!("{}>{}", self.from, self.to.join(","))
    }

    /// Lee `auto>en,es`; `None` si algún idioma no existe.
    pub fn from_config(text: &str) -> Option<Self> {
        let (from, to) = text.split_once('>')?;
        let from = match from.trim() {
            AUTO => AUTO,
            other => resolve_language(other)?,
        };
        let to: Vec<String> = to
            .split(',')
            .filter(|t| !t.trim().is_empty())
            .map(|t| resolve_language(t).map(str::to_string))
            .collect::<Option<_>>()?;
        (!to.is_empty()).then(|| Self {
            from: from.to_string(),
            to,
        })
    }
}

/// Ajustes > Traducir (en config.toml, `[translate]`).
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Idioma de origen preferido (`auto`: detectarlo).
    pub from: String,
    /// Idioma principal y secundario: si el texto ya está en el principal,
    /// se traduce al secundario.
    pub lang1: String,
    pub lang2: String,
    /// Enter pega la traducción en vez de copiarla.
    pub paste_first: bool,
    /// Al abrir Traducir o Traducción rápida con su atajo, se llena con lo
    /// que tengas seleccionado.
    pub autofill: bool,
    /// En las listas con varios idiomas, la traducción al mismo idioma del
    /// texto (p. ej. Español → Español) va al final.
    pub cross_last: bool,
    /// Proxy HTTP para las traducciones (vacío: ninguno).
    pub proxy: String,
    /// Los conjuntos guardados.
    pub sets: Vec<LangSet>,
    /// El conjunto elegido en Traducir y en el formulario (`None`: de
    /// `from` a `lang1`).
    pub selected: Option<LangSet>,
    /// Traducción rápida: de qué idioma y a cuáles.
    pub quick_from: String,
    pub quick_to: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            from: AUTO.into(),
            lang1: "en".into(),
            lang2: "es".into(),
            paste_first: false,
            autofill: true,
            cross_last: false,
            proxy: String::new(),
            sets: Vec::new(),
            selected: None,
            quick_from: AUTO.into(),
            quick_to: vec!["en".into(), "es".into()],
        }
    }
}

impl Options {
    /// El conjunto de los ajustes: de `from` a los dos idiomas.
    pub fn preferences_set(&self) -> LangSet {
        let mut to = vec![self.lang1.clone()];
        if !same_language(&self.lang2, &self.lang1) {
            to.push(self.lang2.clone());
        }
        LangSet {
            from: self.from.clone(),
            to,
        }
    }

    /// El conjunto elegido ahora.
    pub fn current_set(&self) -> LangSet {
        self.selected.clone().unwrap_or_else(|| LangSet {
            from: self.from.clone(),
            to: vec![self.lang1.clone()],
        })
    }

    /// Los que se pueden elegir arriba a la derecha: el de los ajustes y los
    /// guardados (sin repetir).
    pub fn all_sets(&self) -> Vec<LangSet> {
        let mut all = vec![self.preferences_set()];
        for set in &self.sets {
            if !all.contains(set) {
                all.push(set.clone());
            }
        }
        all
    }
}

// --- Traducciones ---

/// Una traducción de `text` de un idioma (o `auto`) a otro.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub text: String,
    pub from: String,
    pub to: String,
}

impl Key {
    pub fn new(text: &str, from: &str, to: &str) -> Self {
        Self {
            text: text.to_string(),
            from: from.to_string(),
            to: to.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Translation {
    pub original: String,
    pub text: String,
    /// Cómo se pronuncia (la escritura latina de "Привіт" es "Pryvit"), si
    /// Google la da y no es igual a la traducción.
    pub pronunciation: Option<String>,
    /// Idioma que se detectó (o el que se pidió) y al que se tradujo.
    pub from: String,
    pub to: String,
}

impl Translation {
    /// "Inglés → Español".
    pub fn languages(&self) -> String {
        format!("{} → {}", language_name(&self.from), language_name(&self.to))
    }
}

#[derive(Debug, Clone)]
pub enum Answer {
    Done(Translation),
    Failed(String),
}

/// Lee la respuesta de Google: `[[["traducción", "original", …], …,
/// [null, null, "pronunciación", "del original"]], null, "idioma"]`.
pub fn parse_response(json: &serde_json::Value) -> Option<(String, String, Option<String>)> {
    let parts = json.get(0)?.as_array()?;
    let text: String = parts
        .iter()
        .filter_map(|p| p.get(0).and_then(|t| t.as_str()))
        .collect();
    // La pronunciación va en una parte sin texto: la de la traducción en [2]
    // o, si esa escritura no la necesita, la del original en [3].
    let pronunciation = parts
        .iter()
        .filter(|p| p.get(0).is_some_and(|t| t.is_null()))
        .find_map(|p| {
            [2, 3]
                .iter()
                .find_map(|&i| p.get(i).and_then(|v| v.as_str()))
                .map(|s| s.trim().to_string())
        })
        .filter(|s| !s.is_empty());
    let from = json.get(2).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some((text, from, pronunciation))
}

fn fetch_google(agent: &ureq::Agent, key: &Key) -> Result<Translation, String> {
    let mut response = agent
        .get("https://translate.googleapis.com/translate_a/single")
        .query("client", "gtx")
        .query("sl", &key.from)
        .query("tl", &key.to)
        .query("dt", "t")
        .query("dt", "rm")
        .query("q", &key.text)
        .header("User-Agent", "Mozilla/5.0")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(429) => t(
                "Google limitó las traducciones por ahora; prueba en unos minutos",
                "Google rate-limited translations for now; try again in a few minutes",
            )
            .to_string(),
            ureq::Error::StatusCode(code) if i18n::is_en() => {
                format!("Google returned an error ({code})")
            }
            ureq::Error::StatusCode(code) => format!("Google respondió con un error ({code})"),
            _ => t(
                "Sin conexión a internet (o Google no respondió)",
                "No internet connection (or Google did not respond)",
            )
            .to_string(),
        })?;
    let json: serde_json::Value = response.body_mut().read_json().map_err(|_| {
        t(
            "Google devolvió una respuesta que no se entiende",
            "Google returned an unreadable response",
        )
        .to_string()
    })?;
    let (text, detected, pronunciation) = parse_response(&json).ok_or_else(|| {
        t(
            "Google no devolvió ninguna traducción",
            "Google did not return a translation",
        )
        .to_string()
    })?;
    Ok(Translation {
        pronunciation: pronunciation.filter(|p| *p != text && *p != key.text),
        original: key.text.clone(),
        text,
        from: if key.from == AUTO { detected } else { key.from.clone() },
        to: key.to.clone(),
    })
}

/// Traduce con Google.
fn fetch(agent: &ureq::Agent, key: &Key) -> Result<Translation, String> {
    fetch_google(agent, key)
}

fn new_agent(proxy: &str) -> ureq::Agent {
    let mut config = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(true);
    if let Ok(proxy) = ureq::Proxy::new(proxy.trim()) {
        config = config.proxy(Some(proxy));
    }
    config.build().into()
}

/// ¿Se escribió (o borró) una sola letra? Entonces se espera a que pares;
/// lo pegado o seleccionado se traduce enseguida.
pub fn is_one_letter_edit(before: &str, after: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (before.chars().collect(), after.chars().collect());
    if a.len().abs_diff(b.len()) != 1 {
        return false;
    }
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    let start = short.iter().zip(&long).take_while(|(x, y)| x == y).count();
    short[start..] == long[start + 1..]
}

// --- Lo compartido con la app ---

/// Lo que hay que traducir ahora: si `urgent`, sin esperar a que pares.
struct Batch {
    keys: Vec<Key>,
    urgent: bool,
    at: Instant,
}

struct Shared {
    answers: Mutex<HashMap<Key, Answer>>,
    /// Las que se están consultando.
    busy: Mutex<HashSet<Key>>,
    batch: Mutex<Option<Batch>>,
    wake: Condvar,
    options: Mutex<Options>,
    agent: Mutex<ureq::Agent>,
    /// Llegó una traducción nueva (el launcher la vuelve a mostrar).
    changed: AtomicBool,
    /// Lo último que se pidió (para saber si fue una letra o un pegado).
    last_text: Mutex<String>,
    /// Lo que pidió escuchar la última acción: (texto, idioma).
    speech: Mutex<Option<(String, String)>>,
    /// El texto con que abrir el formulario ("Ver texto completo").
    form_text: Mutex<Option<String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Para el launcher, Ajustes y los comandos sin ventana.
#[derive(Clone)]
pub struct TranslateControl {
    shared: Arc<Shared>,
}

impl TranslateControl {
    /// ¿Llegó algo desde la última vez que se preguntó?
    pub fn take_changed(&self) -> bool {
        self.shared.changed.swap(false, Ordering::SeqCst)
    }

    /// Borra errores cacheados (p. ej. al cambiar el idioma de la interfaz).
    pub fn clear_failed(&self) {
        lock(&self.shared.answers).retain(|_, a| matches!(a, Answer::Done(_)));
    }

    pub fn options(&self) -> Options {
        lock(&self.shared.options).clone()
    }

    /// Los ajustes nuevos (de config.toml).
    pub fn set_options(&self, options: Options) {
        let mut current = lock(&self.shared.options);
        if current.proxy != options.proxy {
            *lock(&self.shared.agent) = new_agent(&options.proxy);
        }
        *current = options;
    }

    /// Elige el conjunto de idiomas (sin guardarlo: eso lo hace la app).
    pub fn select_set(&self, set: LangSet) {
        lock(&self.shared.options).selected = Some(set);
    }

    pub fn set_quick_from(&self, code: &str) {
        lock(&self.shared.options).quick_from = code.to_string();
    }

    /// La respuesta para `key`, si ya llegó.
    pub fn answer(&self, key: &Key) -> Option<Answer> {
        lock(&self.shared.answers).get(key).cloned()
    }

    /// Pide estas traducciones (las que falten). Reemplaza lo pedido antes:
    /// lo que ya no se ve no se consulta. Lo que es una letra más (o menos)
    /// que lo anterior espera a que pares de escribir.
    pub fn want(&self, text: &str, keys: Vec<Key>) {
        let urgent = {
            let mut last = lock(&self.shared.last_text);
            let typing = is_one_letter_edit(&last, text);
            *last = text.to_string();
            !typing
        };
        let keys: Vec<Key> = {
            let answers = lock(&self.shared.answers);
            let busy = lock(&self.shared.busy);
            keys.into_iter()
                .filter(|k| !k.text.trim().is_empty())
                .filter(|k| !answers.contains_key(k) && !busy.contains(k))
                .collect()
        };
        let mut batch = lock(&self.shared.batch);
        if keys.is_empty() {
            *batch = None;
            return;
        }
        if batch.as_ref().is_some_and(|b| b.keys == keys) {
            return; // ya pedido: que no vuelva a empezar la espera
        }
        *batch = Some(Batch {
            keys,
            urgent,
            at: Instant::now(),
        });
        self.shared.wake.notify_all();
    }

    /// Traduce ya, en este hilo (para los comandos sin ventana): con la
    /// regla de los dos idiomas.
    pub fn translate_now(&self, text: &str, from: &str, targets: &[String]) -> Result<Translation, String> {
        let agent = lock(&self.shared.agent).clone();
        let get = |key: Key| -> Result<Translation, String> {
            if let Some(Answer::Done(t)) = self.answer(&key) {
                return Ok(t);
            }
            let t = fetch(&agent, &key)?;
            lock(&self.shared.answers).insert(key, Answer::Done(t.clone()));
            Ok(t)
        };
        let resolved = smart(text, from, targets, |key| match get(key) {
            Ok(t) => Some(Ok(t)),
            Err(e) => Some(Err(e)),
        });
        match resolved {
            Smart::Done(t) => Ok(t),
            Smart::Failed(e) => Err(e),
            Smart::Waiting(_) => Err(t("No se pudo traducir", "Could not translate").into()),
        }
    }

    /// Para "Escuchar": lo que eligió la última acción.
    pub fn take_speech(&self) -> Option<(String, String)> {
        lock(&self.shared.speech).take()
    }

    /// La traducción "inteligente" para el formulario y las vistas: si ya
    /// está, la da; si falta, la pide (`want` se llama aparte con todo lo que
    /// la vista necesita).
    pub fn smart(&self, text: &str, from: &str, targets: &[String]) -> Smart {
        smart(text, from, targets, |key| self.answer(&key).map(|a| match a {
            Answer::Done(t) => Ok(t),
            Answer::Failed(e) => Err(e),
        }))
    }

    /// Para "Ver texto completo": el texto con que abrir el formulario.
    pub fn take_form_text(&self) -> Option<String> {
        lock(&self.shared.form_text).take()
    }

    /// Lo que muestra el formulario para `text`: del idioma elegido (o el
    /// detectado) al de destino, y la traducción si ya llegó.
    pub fn form(&self, text: &str) -> Form {
        let set = self.options().current_set();
        let to = set.to.first().cloned().unwrap_or_else(|| "en".into());
        let text = text.trim();
        let key = Key::new(text, &set.from, &to);
        let result = match text.is_empty() {
            true => None,
            false => self.answer(&key).map(|a| match a {
                Answer::Done(t) => Ok(t),
                Answer::Failed(e) => Err(e),
            }),
        };
        let detected = match &result {
            Some(Ok(t)) if set.from == AUTO && !t.from.is_empty() => Some(t.from.clone()),
            _ => None,
        };
        Form {
            key,
            from: set.from,
            to,
            detected,
            result,
        }
    }

    /// El agente HTTP (con el proxy de Ajustes), para "Escuchar".
    pub fn agent(&self) -> ureq::Agent {
        lock(&self.shared.agent).clone()
    }
}

/// Lo que muestra el formulario.
#[derive(Debug, Clone)]
pub struct Form {
    /// La consulta (para pedirla si falta).
    pub key: Key,
    pub from: String,
    pub to: String,
    /// El idioma que se detectó, si el de origen es "Detectar idioma".
    pub detected: Option<String>,
    /// `None`: no hay texto, o todavía no llega.
    pub result: Option<Result<Translation, String>>,
}

impl Form {
    /// "Inglés (detectado)" / "English (detected)", o el nombre del idioma elegido.
    pub fn from_label(&self) -> String {
        match &self.detected {
            Some(code) => format!(
                "{} ({})",
                language_name(code),
                t("detectado", "detected")
            ),
            None => language_name(&self.from),
        }
    }

    pub fn to_label(&self) -> String {
        language_name(&self.to)
    }

    /// El conjunto al intercambiar los idiomas (desde el detectado, si hay).
    pub fn swapped(&self) -> LangSet {
        let from = self.detected.clone().unwrap_or_else(|| self.from.clone());
        let to = if from == AUTO { "en".to_string() } else { from };
        LangSet {
            from: self.to.clone(),
            to: vec![to],
        }
    }
}

/// Cómo va una traducción "inteligente".
#[derive(Debug, Clone)]
pub enum Smart {
    Done(Translation),
    Failed(String),
    /// Falta esta consulta.
    Waiting(Key),
}

/// Con varios idiomas de destino, como Raycast: se traduce al primero; si el
/// texto ya estaba en ese idioma, al segundo. `get` da la respuesta de una
/// consulta, o `None` si todavía no está.
pub fn smart(
    text: &str,
    from: &str,
    targets: &[String],
    mut get: impl FnMut(Key) -> Option<Result<Translation, String>>,
) -> Smart {
    let Some(first) = targets.first() else {
        return Smart::Failed(t("No hay idioma de destino", "No target language").into());
    };
    let second = targets.get(1);
    let mut target = first;
    if from != AUTO
        && same_language(from, first)
        && let Some(second) = second
    {
        target = second;
    }
    let key = Key::new(text, from, target);
    let t = match get(key.clone()) {
        None => return Smart::Waiting(key),
        Some(Err(e)) => return Smart::Failed(e),
        Some(Ok(t)) => t,
    };
    if from == AUTO
        && same_language(&t.from, target)
        && let Some(second) = second
    {
        let key = Key::new(text, &t.from, second);
        return match get(key.clone()) {
            None => Smart::Waiting(key),
            Some(Err(e)) => Smart::Failed(e),
            Some(Ok(t)) => Smart::Done(t),
        };
    }
    Smart::Done(t)
}

/// Hilo de las consultas: espera a que dejes de escribir y traduce lo que se
/// esté viendo, todas las del momento a la vez.
fn work(shared: Arc<Shared>) {
    loop {
        let keys = {
            let mut batch = lock(&shared.batch);
            loop {
                match batch.as_ref() {
                    None => batch = shared.wake.wait(batch).unwrap_or_else(|e| e.into_inner()),
                    Some(b) if b.urgent || b.at.elapsed() >= DEBOUNCE => break,
                    Some(b) => {
                        let left = DEBOUNCE.saturating_sub(b.at.elapsed());
                        batch = shared
                            .wake
                            .wait_timeout(batch, left)
                            .unwrap_or_else(|e| e.into_inner())
                            .0;
                    }
                }
            }
            let keys = batch.take().map(|b| b.keys).unwrap_or_default();
            lock(&shared.busy).extend(keys.iter().cloned());
            keys
        };
        let agent = lock(&shared.agent).clone();
        let results: Vec<(Key, Answer)> = std::thread::scope(|s| {
            let handles: Vec<_> = keys
                .into_iter()
                .map(|key| {
                    let agent = &agent;
                    s.spawn(move || {
                        let answer = match fetch(agent, &key) {
                            Ok(t) => Answer::Done(t),
                            Err(e) => Answer::Failed(e),
                        };
                        (key, answer)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        {
            let mut answers = lock(&shared.answers);
            // Que la caché no crezca sin límite en una sesión larga.
            if answers.len() > 300 {
                answers.clear();
            }
            let mut busy = lock(&shared.busy);
            for (key, answer) in results {
                busy.remove(&key);
                answers.insert(key, answer);
            }
        }
        shared.changed.store(true, Ordering::SeqCst);
    }
}

// --- Vistas ---

/// Las vistas del traductor (el launcher esconde su prefijo en la barra).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Translate,
    Quick,
    Form,
}

impl View {
    pub fn prefix(self) -> &'static str {
        match self {
            View::Translate => PREFIX,
            View::Quick => QUICK_PREFIX,
            View::Form => FORM_PREFIX,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            View::Translate => t("Traducir", "Translate"),
            View::Quick => t("Traducción rápida", "Quick Translate"),
            View::Form => t("Traducir en formulario", "Translate Form"),
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            View::Form => "",
            _ => t("Escribe el texto a traducir…", "Enter text to translate…"),
        }
    }
}

/// ¿Es una vista del traductor? Devuelve cuál y lo que se escribió.
pub fn view_of(raw: &str) -> Option<(View, &str)> {
    if let Some(rest) = strip_prefix(raw, QUICK_PREFIX) {
        return Some((View::Quick, rest));
    }
    if let Some(rest) = strip_prefix(raw, FORM_PREFIX) {
        return Some((View::Form, rest));
    }
    strip_prefix(raw, LONG_PREFIX)
        .or_else(|| strip_prefix(raw, EN_PREFIX))
        .or_else(|| strip_prefix(raw, PREFIX))
        .map(|rest| (View::Translate, rest))
}

/// Lo que se elige en el selector de arriba a la derecha.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// Abrir Ajustes > Traducir.
    Manage,
    /// Traducir: este conjunto de idiomas.
    Set(LangSet),
    /// Traducción rápida: desde este idioma.
    QuickFrom(String),
}

impl TranslateControl {
    /// Las opciones del selector de la vista: (texto, ícono, qué hace).
    pub fn picks(&self, view: View) -> Vec<(String, &'static str, Pick)> {
        let options = self.options();
        match view {
            // El formulario tiene sus propias casillas de idioma.
            View::Form => Vec::new(),
            View::Translate => {
                let mut out = Vec::new();
                let current = options.current_set();
                let mut all = options.all_sets();
                if !all.contains(&current) {
                    all.insert(0, current);
                }
                out.extend(all.into_iter().map(|s| (s.label(), "language", Pick::Set(s))));
                out
            }
            View::Quick => {
                let to: Vec<String> = options.quick_to.iter().map(|c| language_name(c)).collect();
                let mut out = vec![(
                    format!("{} → {}", t("Traducir a", "Translate to"), to.join(", ")),
                    "pencil",
                    Pick::Manage,
                )];
                out.push((language_name(AUTO), "language", Pick::QuickFrom(AUTO.into())));
                out.extend(
                    languages()
                        .iter()
                        .map(|(c, n)| ((*n).to_string(), "language", Pick::QuickFrom((*c).into()))),
                );
                out
            }
        }
    }

    /// Cuál de [`picks`](Self::picks) está elegida.
    pub fn picked(&self, view: View) -> usize {
        let options = self.options();
        let picks = self.picks(view);
        let want = match view {
            View::Quick => Pick::QuickFrom(options.quick_from.clone()),
            _ => Pick::Set(options.current_set()),
        };
        picks.iter().position(|(_, _, p)| *p == want).unwrap_or(0)
    }
}

pub struct TranslateProvider {
    shared: Arc<Shared>,
    /// Lo que dice cada fila mostrada y en qué idioma (para "Escuchar").
    shown: Vec<(String, String)>,
    /// El texto original de cada fila (para "Ver texto completo").
    originals: Vec<String>,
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
            busy: Mutex::new(HashSet::new()),
            batch: Mutex::new(None),
            wake: Condvar::new(),
            options: Mutex::new(Options::default()),
            agent: Mutex::new(new_agent("")),
            changed: AtomicBool::new(false),
            last_text: Mutex::new(String::new()),
            speech: Mutex::new(None),
            form_text: Mutex::new(None),
        });
        let worker = shared.clone();
        let _ = std::thread::Builder::new()
            .name("translate".into())
            .spawn(move || work(worker));
        Self {
            shared,
            shown: Vec::new(),
            originals: Vec::new(),
        }
    }

    pub fn control(&self) -> TranslateControl {
        TranslateControl {
            shared: self.shared.clone(),
        }
    }

    fn control_ref(&self) -> TranslateControl {
        self.control()
    }
}

/// Los comandos de Traducir.
struct TranslateCommand {
    key: &'static str,
    title_es: &'static str,
    title_en: &'static str,
    id: u32,
    glyph: &'static str,
    words: &'static str,
}

const COMMANDS: &[TranslateCommand] = &[
    TranslateCommand {
        key: app::TRANSLATE,
        title_es: "Traducir",
        title_en: "Translate",
        id: OPEN_TRANSLATE,
        glyph: "translate",
        words: "translate traductor idioma ingles español google",
    },
    TranslateCommand {
        key: app::FORM,
        title_es: "Traducir en formulario",
        title_en: "Translate Form",
        id: OPEN_FORM,
        glyph: "translate",
        words: "translate form formulario traducir texto largo",
    },
    TranslateCommand {
        key: app::QUICK,
        title_es: "Traducción rápida",
        title_en: "Quick Translate",
        id: OPEN_QUICK,
        glyph: "translate",
        words: "quick translate rapida varios idiomas seleccionado",
    },
    TranslateCommand {
        key: app::INSTANT_COPY,
        title_es: "Traducir y copiar",
        title_en: "Translate & Copy",
        id: INSTANT_COPY,
        glyph: "translate",
        words: "instant translate copy instantanea copiar seleccionado",
    },
    TranslateCommand {
        key: app::INSTANT_PASTE,
        title_es: "Traducir y pegar",
        title_en: "Translate & Paste",
        id: INSTANT_PASTE,
        glyph: "translate",
        words: "instant translate paste instantanea pegar reemplazar seleccionado",
    },
    TranslateCommand {
        key: app::INSTANT_VIEW,
        title_es: "Traducir y ver",
        title_en: "Translate & View",
        id: INSTANT_VIEW,
        glyph: "translate",
        words: "instant translate view instantanea ver aviso seleccionado",
    },
];

fn command(key: &str) -> Option<(ResultItem, &'static TranslateCommand)> {
    let c = COMMANDS.iter().find(|c| c.key == key)?;
    let instant = c.id >= INSTANT_COPY;
    Some((
        ResultItem::new(c.key, t(c.title_es, c.title_en), Action::Custom(c.id))
            .alt_title(t(c.title_en, c.title_es))
            .icon(Icon::Builtin(c.glyph))
            .kind(t("Comando", "Command"))
            .command()
            .subtitle(t("Traducir", "Translate"))
            .primary_label(if instant {
                t("Traducir", "Translate")
            } else {
                t("Abrir", "Open")
            })
            .primary_style(ActionStyle::new(if instant { "run" } else { "app" }, 0)),
        c,
    ))
}

fn info(title: impl Into<String>, subtitle: impl Into<String>) -> ResultItem {
    ResultItem::new("translate:info", title, Action::Custom(NOTHING))
        .subtitle(subtitle)
        .icon(Icon::Builtin("translate"))
        .kind("")
        .primary_label("")
        .no_usage()
        .score(score::TOP)
}

/// `https://translate.google.com/?sl=auto&tl=en&text=…`
pub fn google_url(text: &str, from: &str, to: &str) -> String {
    format!(
        "https://translate.google.com/?sl={from}&tl={to}&text={}&op=translate",
        encode(text)
    )
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Separa el texto del idioma elegido a mano: `gracias >fr`, `gracias
/// >francés` o `fr: gracias`. Un `>` seguido de algo que no es un idioma no
/// cuenta (`el precio es > 100`).
pub fn parse(input: &str) -> (String, Option<&'static str>) {
    let input = input.trim();
    if let Some((text, lang)) = input.rsplit_once('>') {
        let (text, lang) = (text.trim(), lang.trim());
        if !text.is_empty()
            && !lang.contains(char::is_whitespace)
            && let Some(code) = resolve_language(lang)
        {
            return (text.to_string(), Some(code));
        }
    }
    if let Some((lang, text)) = input.split_once(':')
        && let Some(code) = resolve_language(lang.trim()).filter(|_| lang.len() <= 6)
        && !text.trim().is_empty()
    {
        return (text.trim().to_string(), Some(code));
    }
    (input.to_string(), None)
}

/// Una fila de traducción, con sus acciones (como las de Raycast).
fn row(
    n: usize,
    title: &str,
    tr: &Translation,
    original: &str,
    paste_first: bool,
    accessory: String,
) -> ResultItem {
    let (copy, paste) = (Action::Copy(title.to_string()), Action::Paste(title.to_string()));
    let copy_label = t("Copiar traducción", "Copy Translation");
    let paste_label = t("Pegar traducción", "Paste Translation");
    let (main, main_label, other, other_label) = if paste_first {
        (paste, paste_label, copy, copy_label)
    } else {
        (copy, copy_label, paste, paste_label)
    };
    let clip = ActionStyle::new("clipboard", 1);
    ResultItem::new(format!("translate:row:{n}"), title, main)
        .primary_label(main_label)
        .primary_style(clip)
        .icon(Icon::Builtin("none"))
        .kind("")
        .accessory(accessory)
        .no_usage()
        .score(score::TOP - n as u32)
        .extra_styled(other_label, other, clip)
        .extra_key_styled(
            t("Ver texto completo", "View Full Text"),
            Action::Custom(FULL + n as u32),
            "Ctrl+F",
            ActionStyle::new("info", 1),
        )
        .extra_key_styled(
            t("Escuchar", "Listen"),
            Action::Custom(SPEAK + n as u32),
            "Ctrl+T",
            ActionStyle::new("volume", 1),
        )
        .extra_key_styled(
            t("Abrir en Google Traductor", "Open in Google Translate"),
            Action::Open(google_url(original, &tr.from, &tr.to)),
            "Alt+Enter",
            ActionStyle::new("web", 2),
        )
        .extra_styled(
            t("Copiar el original", "Copy Original"),
            Action::Copy(original.to_string()),
            clip,
        )
}

impl TranslateProvider {
    /// La vista Traducir.
    fn translate_rows(&mut self, input: &str, out: &mut Vec<ResultItem>) {
        let control = self.control_ref();
        let options = control.options();
        let (text, chosen) = parse(input);
        // Sin texto, la lista vacía (como en Raycast).
        if text.is_empty() {
            return control.want("", Vec::new());
        }
        let mut set = options.current_set();
        if let Some(code) = chosen {
            set.to = vec![code.to_string()];
        }
        let mut need = Vec::new();
        let mut rows: Vec<(String, Translation, String)> = Vec::new();
        let mut failed = None;
        if set.to.len() == 1 {
            // Ida y vuelta: la traducción y, de nuevo, al idioma del texto.
            let to = &set.to[0];
            let mut from = set.from.clone();
            if from != AUTO && same_language(&from, to) {
                from = AUTO.into(); // no tiene sentido español → español
            }
            match control.answer(&Key::new(&text, &from, to)) {
                None => need.push(Key::new(&text, &from, to)),
                Some(Answer::Failed(e)) => failed = Some(e),
                Some(Answer::Done(t)) => {
                    let back = Key::new(&t.text, &t.to, &t.from);
                    rows.push((t.text.clone(), t.clone(), text.clone()));
                    match control.answer(&back) {
                        None => need.push(back),
                        Some(Answer::Done(b)) => rows.push((b.text.clone(), b, t.text.clone())),
                        Some(Answer::Failed(_)) => {}
                    }
                }
            }
        } else {
            for to in &set.to {
                let key = Key::new(&text, &set.from, to);
                match control.answer(&key) {
                    None => need.push(key),
                    Some(Answer::Failed(e)) => failed = Some(e),
                    Some(Answer::Done(t)) => rows.push((t.text.clone(), t, text.clone())),
                }
            }
            if options.cross_last {
                rows.sort_by_key(|(_, t, _)| same_language(&t.from, &t.to));
            }
        }
        let waiting = !need.is_empty();
        control.want(&text, need);
        self.show_rows(rows, options.paste_first, true, out);
        if let Some(e) = failed {
            out.push(info(
                e,
                t(
                    "Revisa la conexión y vuelve a escribir",
                    "Check your connection and try typing again",
                ),
            ));
        } else if waiting && out.is_empty() {
            out.push(info(t("Traduciendo…", "Translating…"), text));
        }
    }

    /// La vista Traducción rápida: una fila por idioma.
    fn quick_rows(&mut self, input: &str, out: &mut Vec<ResultItem>) {
        let control = self.control_ref();
        let options = control.options();
        let text = input.trim().to_string();
        if text.is_empty() {
            return control.want("", Vec::new());
        }
        let mut need = Vec::new();
        let mut rows = Vec::new();
        let mut failed = None;
        for to in &options.quick_to {
            let key = Key::new(&text, &options.quick_from, to);
            match control.answer(&key) {
                None => need.push(key),
                Some(Answer::Failed(e)) => failed = Some(e),
                Some(Answer::Done(t)) => rows.push((t.text.clone(), t, text.clone())),
            }
        }
        if options.cross_last {
            rows.sort_by_key(|(_, t, _)| same_language(&t.from, &t.to));
        }
        let waiting = !need.is_empty();
        control.want(&text, need);
        self.show_rows(rows, options.paste_first, false, out);
        if let Some(e) = failed {
            out.push(info(
                e,
                t(
                    "Revisa la conexión y vuelve a escribir",
                    "Check your connection and try typing again",
                ),
            ));
        } else if waiting && out.is_empty() {
            out.push(info(t("Traduciendo…", "Translating…"), text));
        }
    }

    /// Las filas: la traducción y, debajo, su pronunciación. `pair`: a la
    /// derecha "Inglés → Español" (si no, solo el idioma de destino).
    fn show_rows(
        &mut self,
        rows: Vec<(String, Translation, String)>,
        paste_first: bool,
        pair: bool,
        out: &mut Vec<ResultItem>,
    ) {
        self.shown.clear();
        self.originals.clear();
        for (title, tr, original) in rows {
            let accessory = if pair { tr.languages() } else { language_name(&tr.to) };
            let n = self.shown.len();
            self.shown.push((title.clone(), tr.to.clone()));
            self.originals.push(original.clone());
            out.push(row(n, &title, &tr, &original, paste_first, accessory.clone()));
            if let Some(p) = &tr.pronunciation {
                let n = self.shown.len();
                self.shown.push((p.clone(), tr.to.clone()));
                self.originals.push(original.clone());
                out.push(
                    row(n, p, &tr, &original, paste_first, accessory)
                        .subtitle(t("Pronunciación", "Pronunciation")),
                );
            }
        }
        // Cambiar de conjunto, como en Raycast (Ctrl+Shift+↑/↓).
        if pair {
            for item in out.iter_mut().filter(|i| i.key.starts_with("translate:row:")) {
                let taken = std::mem::replace(item, ResultItem::new("", "", Action::Custom(NOTHING)));
                *item = taken
                    .extra_key_styled(
                        t("Conjunto de idiomas anterior", "Previous Language Set"),
                        Action::Custom(PREV_SET),
                        "Ctrl+Shift+Up",
                        ActionStyle::new("previous", 12),
                    )
                    .extra_key_styled(
                        t("Conjunto de idiomas siguiente", "Next Language Set"),
                        Action::Custom(NEXT_SET),
                        "Ctrl+Shift+Down",
                        ActionStyle::new("next", 12),
                    );
            }
        }
    }
}

impl TranslateProvider {
    fn form_row(&mut self, input: &str, out: &mut Vec<ResultItem>) {
        let control = self.control_ref();
        let options = control.options();
        let form = control.form(input);
        let text = input.trim().to_string();
        if form.result.is_none() && !text.is_empty() {
            control.want(&text, vec![form.key.clone()]);
        } else {
            control.want(&text, Vec::new());
        }
        self.shown.clear();
        let done = match &form.result {
            Some(Ok(t)) => Some(t.clone()),
            _ => None,
        };
        let title = done.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        let clip = ActionStyle::new("clipboard", 1);
        let mut item = match &done {
            Some(tr) => {
                self.shown.push((tr.text.clone(), tr.to.clone()));
                let (copy, paste) = (
                    Action::Copy(tr.text.clone()),
                    Action::Paste(tr.text.clone()),
                );
                let copy_label = t("Copiar traducción", "Copy Translation");
                let paste_label = t("Pegar traducción", "Paste Translation");
                let (main, label, other, other_label) = match options.paste_first {
                    true => (paste, paste_label, copy, copy_label),
                    false => (copy, copy_label, paste, paste_label),
                };
                let mut item = ResultItem::new("translate:form", title.clone(), main)
                    .primary_label(label)
                    .primary_style(clip)
                    .extra_styled(other_label, other, clip)
                    .extra_key_styled(
                        t("Copiar el texto", "Copy Text"),
                        Action::Copy(text.clone()),
                        "Ctrl+Shift+C",
                        clip,
                    );
                if let Some(p) = &tr.pronunciation {
                    item = item.extra_key_styled(
                        t("Copiar la pronunciación", "Copy Pronunciation"),
                        Action::Copy(p.clone()),
                        "Ctrl+Shift+P",
                        clip,
                    );
                }
                item.extra_key_styled(
                    t("Escuchar", "Listen"),
                    Action::Custom(SPEAK),
                    "Ctrl+T",
                    ActionStyle::new("volume", 1),
                )
            }
            None => ResultItem::new("translate:form", "", Action::Custom(NOTHING))
                .primary_label(if text.is_empty() {
                    t("Escribe el texto", "Enter text")
                } else {
                    t("Traduciendo…", "Translating…")
                })
                .extra_key_styled(
                    t("Copiar el texto", "Copy Text"),
                    Action::Copy(text.clone()),
                    "Ctrl+Shift+C",
                    clip,
                ),
        };
        let swap_from = language_name(form.detected.as_deref().unwrap_or(&form.from));
        let swap = format!("{swap_from} ⇄ {}", form.to_label());
        item = item
            .extra_key_styled(
                t("Abrir en Google Traductor", "Open in Google Translate"),
                Action::Open(google_url(&text, &form.from, &form.to)),
                "Alt+Enter",
                ActionStyle::new("web", 2),
            )
            .extra_key_styled(
                swap,
                Action::Custom(SWAP),
                "Ctrl+Shift+S",
                ActionStyle::new("switch", 1),
            )
            .extra_key_styled(
                t("Cambiar el idioma de origen", "Change Source Language"),
                Action::Custom(PICK_FROM),
                "Ctrl+Shift+F",
                ActionStyle::new("switch", 1),
            )
            .extra_key_styled(
                t("Cambiar el idioma de destino", "Change Target Language"),
                Action::Custom(PICK_TO),
                "Ctrl+Shift+T",
                ActionStyle::new("switch", 1),
            );
        out.push(
            item.icon(Icon::Builtin("translate"))
                .kind(t("Traducción", "Translation"))
                .no_usage()
                .score(score::TOP),
        );
    }
}

impl Provider for TranslateProvider {
    fn name(&self) -> &'static str {
        "translate"
    }

    fn claims(&self, raw: &str) -> bool {
        view_of(raw).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let Some((view, input)) = view_of(query.raw) else {
            if !query.text.is_empty() {
                for c in COMMANDS {
                    if let Some((item, cmd)) = command(c.key)
                        && let Some(s) =
                            query.fuzzy.best_score([cmd.title_es, cmd.title_en, cmd.words])
                    {
                        out.push(item.score(score::FUZZY_BASE + s));
                    }
                }
            }
            return;
        };
        match view {
            View::Translate => self.translate_rows(input, out),
            View::Quick => self.quick_rows(input, out),
            // El formulario lo dibuja el launcher: aquí va su fila escondida,
            // con las acciones (Ctrl+K) y lo que hace Enter.
            View::Form => self.form_row(input, out),
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        for c in COMMANDS {
            if let Some((item, _)) = command(c.key) {
                out.push(item);
            }
        }
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        command(key).map(|(item, _)| item)
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            OPEN_TRANSLATE => Ok(Outcome::App(app::TRANSLATE)),
            OPEN_QUICK => Ok(Outcome::App(app::QUICK)),
            OPEN_QUICK_VIEW => Ok(Outcome::App(app::QUICK_VIEW)),
            OPEN_FORM => Ok(Outcome::App(app::FORM)),
            INSTANT_COPY => Ok(Outcome::App(app::INSTANT_COPY)),
            INSTANT_PASTE => Ok(Outcome::App(app::INSTANT_PASTE)),
            INSTANT_VIEW => Ok(Outcome::App(app::INSTANT_VIEW)),
            MANAGE => Ok(Outcome::App(app::MANAGE)),
            PICK_FROM => Ok(Outcome::App(app::PICK_FROM)),
            PICK_TO => Ok(Outcome::App(app::PICK_TO)),
            SWAP => {
                let control = self.control_ref();
                let text = lock(&self.shared.last_text).clone();
                control.select_set(control.form(&text).swapped());
                Ok(Outcome::App(app::SET_CHANGED))
            }
            id if id >= FULL => {
                let n = (id - FULL) as usize;
                let Some(original) = self.originals.get(n).cloned() else {
                    return Ok(Outcome::Message(String::new()));
                };
                *lock(&self.shared.form_text) = Some(original);
                Ok(Outcome::App(app::FORM_WITH))
            }
            PREV_SET | NEXT_SET => {
                let control = self.control_ref();
                let options = control.options();
                let all = options.all_sets();
                let now = all.iter().position(|s| *s == options.current_set());
                let n = all.len();
                let next = match (now, id == NEXT_SET) {
                    (Some(i), true) => (i + 1) % n,
                    (Some(i), false) => (i + n - 1) % n,
                    (None, _) => 0,
                };
                control.select_set(all[next].clone());
                Ok(Outcome::App(app::SET_CHANGED))
            }
            id if id >= SPEAK => {
                let n = (id - SPEAK) as usize;
                let Some((text, lang)) = self.shown.get(n).cloned() else {
                    return Ok(Outcome::Message(String::new()));
                };
                *lock(&self.shared.speech) = Some((text, lang));
                Ok(Outcome::App(app::SPEAK))
            }
            _ => Ok(Outcome::Message(String::new())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(text: &str, from: &str, to: &str) -> Translation {
        Translation {
            original: String::new(),
            text: text.into(),
            pronunciation: None,
            from: from.into(),
            to: to.into(),
        }
    }

    #[test]
    fn separa_el_idioma_del_texto() {
        assert_eq!(parse("hola mundo"), ("hola mundo".into(), None));
        assert_eq!(parse("gracias >fr"), ("gracias".into(), Some("fr")));
        assert_eq!(parse("gracias > francés"), ("gracias".into(), Some("fr")));
        assert_eq!(parse("buenos días >Japonés"), ("buenos días".into(), Some("ja")));
        assert_eq!(parse("pt: buenas noches"), ("buenas noches".into(), Some("pt")));
        assert_eq!(parse("zh-CN: hola"), ("hola".into(), Some("zh-CN")));
        assert_eq!(parse("el precio es > 100"), ("el precio es > 100".into(), None));
        assert_eq!(parse("nota: comprar pan"), ("nota: comprar pan".into(), None));
    }

    #[test]
    fn lee_la_respuesta_de_google_con_pronunciacion() {
        let json: serde_json::Value = serde_json::from_str(
            r#"[[["Привіт ","Hello ",null,null,10],["світ","world",null,null,10],[null,null,"Pryvit svit"]],null,"en",null]"#,
        )
        .unwrap();
        assert_eq!(
            parse_response(&json),
            Some(("Привіт світ".to_string(), "en".to_string(), Some("Pryvit svit".to_string())))
        );
        assert_eq!(parse_response(&serde_json::json!([[], null, "es"])), None);
    }

    #[test]
    fn idiomas_por_codigo_o_nombre() {
        use vermar_core::Lang;
        assert_eq!(resolve_language("FR"), Some("fr"));
        assert_eq!(resolve_language("francés"), Some("fr"));
        assert_eq!(resolve_language("French"), Some("fr"));
        assert_eq!(resolve_language("German"), Some("de"));
        assert_eq!(resolve_language("Castellano"), Some("es"));
        assert_eq!(resolve_language("zh"), Some("zh-CN"));
        assert_eq!(resolve_language("klingon"), None);
        assert!(same_language("pt", "pt-BR"));
        assert!(!same_language("pt", "es"));

        i18n::with_lang(Lang::Es, || {
            assert_eq!(language_name("en"), "Inglés");
            assert_eq!(language_name(AUTO), "Detectar idioma");
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(language_name("en"), "English");
            assert_eq!(language_name("es"), "Spanish");
            assert_eq!(language_name(AUTO), "Detect language");
        });

        // Ambas tablas tienen exactamente los mismos códigos y están ordenadas alfabéticamente.
        let mut codes_es: Vec<&str> = LANGUAGES_ES.iter().map(|(c, _)| *c).collect();
        let mut codes_en: Vec<&str> = LANGUAGES_EN.iter().map(|(c, _)| *c).collect();
        codes_es.sort();
        codes_en.sort();
        assert_eq!(codes_es, codes_en);
        for table in [LANGUAGES_ES, LANGUAGES_EN] {
            let names: Vec<String> = table.iter().map(|(_, n)| i18n::fold(n)).collect();
            let mut sorted = names.clone();
            sorted.sort();
            assert_eq!(names, sorted);
        }
    }

    #[test]
    fn conjuntos_en_la_configuracion() {
        use vermar_core::Lang;
        let set = LangSet::from_config("auto>en,es").unwrap();
        assert_eq!(set.to, ["en", "es"]);
        assert_eq!(set.to_config(), "auto>en,es");
        i18n::with_lang(Lang::Es, || {
            assert_eq!(set.label(), "Detectar idioma → Inglés, Español");
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(set.label(), "Detect language → English, Spanish");
        });
        assert_eq!(LangSet::from_config("es>francés").unwrap().to, ["fr"]);
        assert_eq!(LangSet::from_config("es>French").unwrap().to, ["fr"]);
        assert_eq!(LangSet::from_config("es>xx"), None);
        assert_eq!(LangSet::from_config("es>"), None);
        let options = Options::default();
        assert_eq!(options.current_set().to, ["en"]);
        assert_eq!(options.preferences_set().to, ["en", "es"]);
    }

    #[test]
    fn dos_idiomas_como_raycast() {
        let targets = vec!["en".to_string(), "es".to_string()];
        // Un texto en francés: al principal.
        let r = smart("bonjour", AUTO, &targets, |k| {
            Some(Ok(t("hello", "fr", &k.to)))
        });
        assert!(matches!(r, Smart::Done(t) if t.to == "en"));
        // Ya estaba en inglés: al secundario, desde el idioma detectado.
        let r = smart("hello", AUTO, &targets, |k| {
            Some(Ok(if k.to == "en" { t("hello", "en", "en") } else { t("hola", &k.from, "es") }))
        });
        assert!(matches!(r, Smart::Done(t) if t.to == "es" && t.from == "en"));
        // Falta la respuesta: dice cuál.
        let r = smart("hello", AUTO, &targets, |_| None);
        assert!(matches!(r, Smart::Waiting(k) if k.to == "en"));
        // Con el idioma de origen fijo, ni pregunta por el principal.
        let r = smart("hello", "en", &targets, |k| Some(Ok(t("hola", "en", &k.to))));
        assert!(matches!(r, Smart::Done(t) if t.to == "es"));
    }

    #[test]
    fn una_letra_espera_lo_pegado_no() {
        assert!(is_one_letter_edit("hol", "hola"));
        assert!(is_one_letter_edit("hola", "hol"));
        assert!(is_one_letter_edit("hla", "hola"));
        assert!(!is_one_letter_edit("", "hola mundo"));
        assert!(!is_one_letter_edit("hola", "hola"));
        assert!(!is_one_letter_edit("hola", "hora"));
    }

    #[test]
    fn vistas_y_prefijos() {
        assert_eq!(view_of("tr hola"), Some((View::Translate, "hola")));
        assert_eq!(view_of("traducir hola"), Some((View::Translate, "hola")));
        assert_eq!(view_of("translate hello"), Some((View::Translate, "hello")));
        assert_eq!(view_of("trrapida hola"), Some((View::Quick, "hola")));
        assert_eq!(view_of("trform "), Some((View::Form, "")));
        assert_eq!(view_of("tren"), None);
        let p = TranslateProvider::new();
        assert!(p.claims("tr hola"));
        assert!(p.claims("translate hello"));
        assert!(!p.claims("tr"));
        assert!(google_url("¿qué?", AUTO, "en").contains("text=%C2%BFqu%C3%A9%3F"));
    }
}
