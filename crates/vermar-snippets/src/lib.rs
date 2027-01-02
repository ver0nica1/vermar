//! Textos guardados (snippets) y selector de emoji.
//!
//! - **Snippets**: se definen en `config.toml`, en la sección `[snippets]`
//!   (`palabra = "texto"`). Aparecen al buscar su palabra clave, y `s` los
//!   lista todos. Enter pega el texto en la ventana donde estabas.
//!   `{fecha}` y `{hora}` se reemplazan al pegar.
//! - **Emoji**: `e corazón` busca emoji por nombre en español (los más
//!   usados) o en inglés (todos). Enter lo pega.

mod es;

use std::collections::HashMap;
use std::sync::OnceLock;

use vermar_core::{
    Action, ActionStyle, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, i18n, score,
    strip_prefix, t,
};

pub const SNIPPETS_PREFIX: &str = "s";
pub const EMOJI_PREFIX: &str = "e";

const OPEN_MODE: u32 = 0;
const MAX_EMOJI: usize = 40;

/// Un texto guardado: `palabra = "texto"` en `config.toml`.
#[derive(Debug, Clone)]
pub struct Snippet {
    pub keyword: String,
    pub text: String,
}

pub struct SnippetsProvider {
    snippets: Vec<Snippet>,
    config_file: String,
    fuzzy: Fuzzy,
}

impl SnippetsProvider {
    pub fn new(snippets: Vec<Snippet>, config_file: String) -> Self {
        Self {
            snippets,
            config_file,
            fuzzy: Fuzzy::new(),
        }
    }

    fn item(snippet: &Snippet, score: u32) -> ResultItem {
        let text = expand(&snippet.text);
        ResultItem::new(
            format!("snippet:{}", snippet.keyword),
            snippet.keyword.clone(),
            Action::Paste(text.clone()),
        )
        .subtitle(preview(&text, 90))
        .icon(Icon::Builtin("text"))
        .kind("Snippet")
        .primary_style(ActionStyle::new("clipboard", 0))
        .score(score)
        .extra_styled(
            t("Copiar", "Copy"),
            Action::Copy(text),
            ActionStyle::new("clipboard", 1),
        )
    }
}

impl Provider for SnippetsProvider {
    fn name(&self) -> &'static str {
        "snippets"
    }

    fn claims(&self, raw: &str) -> bool {
        strip_prefix(raw, SNIPPETS_PREFIX).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let Some(filter) = strip_prefix(query.raw, SNIPPETS_PREFIX) else {
            if query.text.is_empty() {
                return;
            }
            // Fuera del modo `s`, cada snippet aparece al buscar su palabra.
            for snippet in &self.snippets {
                if let Some(s) = query.fuzzy.score(&snippet.keyword) {
                    out.push(Self::item(snippet, score::FUZZY_BASE + s));
                }
            }
            if let Some(s) = query.fuzzy.best_score([
                "Snippets",
                "textos guardados plantillas saved text templates",
            ]) {
                out.push(
                    snippets_open_item()
                        .subtitle(t("Tus textos guardados", "Your saved text snippets"))
                        .score(score::FUZZY_BASE + s),
                );
            }
            return;
        };

        if self.snippets.is_empty() {
            out.push(
                ResultItem::new(
                    "snippets:config",
                    t("Todavía no tienes snippets", "You have no snippets yet"),
                    Action::Open(self.config_file.clone()),
                )
                .subtitle(t(
                    "Enter abre config.toml: agrégalos en la sección [snippets]",
                    "Press Enter to open config.toml and add them under [snippets]",
                ))
                .icon(Icon::Builtin("info"))
                .kind("Snippet")
                .no_usage()
                .score(score::TOP),
            );
            return;
        }
        self.fuzzy.set_query(filter);
        for (rank, snippet) in self.snippets.iter().enumerate() {
            let score = if filter.is_empty() {
                Some(score::TOP - rank as u32)
            } else {
                self.fuzzy
                    .best_score([snippet.keyword.as_str(), snippet.text.as_str()])
                    .map(|s| score::TOP + s)
            };
            if let Some(score) = score {
                out.push(Self::item(snippet, score));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(snippets_open_item().subtitle("Snippets"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if key == "snippets:open" {
            return Some(snippets_open_item().subtitle("Snippets"));
        }
        let keyword = key.strip_prefix("snippet:")?;
        let snippet = self.snippets.iter().find(|s| s.keyword == keyword)?;
        Some(Self::item(snippet, 0))
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            OPEN_MODE => Ok(Outcome::SetQuery(format!("{SNIPPETS_PREFIX} "))),
            _ => Ok(Outcome::Hide),
        }
    }
}

/// El comando "Snippets" (escribe `s ` en la barra).
fn snippets_open_item() -> ResultItem {
    ResultItem::new("snippets:open", "Snippets", Action::Custom(OPEN_MODE))
        .icon(Icon::Builtin("text"))
        .command()
        .primary_label(t("Abrir", "Open"))
        .primary_icon("app")
}

/// El comando "Buscar emoji" (escribe `e ` en la barra).
fn emoji_open_item() -> ResultItem {
    ResultItem::new(
        "emoji:open",
        t("Buscar emoji", "Search Emoji"),
        Action::Custom(OPEN_MODE),
    )
    .alt_title(t("Search Emoji", "Buscar emoji"))
    .icon(Icon::Builtin("emoji"))
    .command()
    .primary_label(t("Abrir", "Open"))
    .primary_icon("app")
}

/// Reemplaza `{fecha}`/`{date}` (formato según idioma) y `{hora}`/`{time}` (14:05)
/// por la fecha y hora actuales.
pub fn expand(text: &str) -> String {
    if !text.contains('{') {
        return text.to_string();
    }
    let (year, month, day, hour, minute) = now();
    let date = i18n::format_date(year, month, day);
    let time = format!("{hour:02}:{minute:02}");
    text.replace("{fecha}", &date)
        .replace("{date}", &date)
        .replace("{hora}", &time)
        .replace("{time}", &time)
}

/// Año, mes, día, hora y minuto de ahora, en hora local.
#[cfg(windows)]
fn now() -> (i64, u32, u32, u32, u32) {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime solo lee el reloj del sistema.
    let now = unsafe { GetLocalTime() };
    (
        i64::from(now.wYear),
        u32::from(now.wMonth),
        u32::from(now.wDay),
        u32::from(now.wHour),
        u32::from(now.wMinute),
    )
}

#[cfg(not(windows))]
fn now() -> (i64, u32, u32, u32, u32) {
    let (year, month, day, hour, minute) = vermar_core::os::local_time(None);
    (year, month as u32, day as u32, hour as u32, minute as u32)
}

/// Vista previa de una línea: saltos de línea como `⏎`, recortada a `max`.
fn preview(text: &str, max: usize) -> String {
    let flat: String = text
        .trim()
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ⏎ ");
    if flat.chars().count() > max {
        let cut: String = flat.chars().take(max - 1).collect();
        format!("{cut}…")
    } else {
        flat
    }
}

/// Versión máxima de Unicode soportada por `Segoe UI Emoji` en Windows 11
/// (evita cuadros vacíos para emojis de Unicode 18.0).
const MAX_EMOJI_VERSION: emojis::EmojiVersion = emojis::EmojiVersion::new(17, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmojiCategory {
    All,
    Recent,
    SmileysAndPeople,
    AnimalsAndNature,
    FoodAndDrink,
    TravelAndPlaces,
    Activities,
    Objects,
    Symbols,
    Flags,
}

impl EmojiCategory {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Recent,
        Self::SmileysAndPeople,
        Self::AnimalsAndNature,
        Self::FoodAndDrink,
        Self::TravelAndPlaces,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
    ];

    const SECTIONS: &'static [Self] = &[
        Self::SmileysAndPeople,
        Self::AnimalsAndNature,
        Self::FoodAndDrink,
        Self::TravelAndPlaces,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => t("Todas las categorías", "All Categories"),
            Self::Recent => t("Usados recientemente", "Recently Used"),
            Self::SmileysAndPeople => t("Caras y personas", "Smileys & People"),
            Self::AnimalsAndNature => t("Animales y naturaleza", "Animals & Nature"),
            Self::FoodAndDrink => t("Comida y bebida", "Food & Drink"),
            Self::TravelAndPlaces => t("Viajes y lugares", "Travel & Places"),
            Self::Activities => t("Actividades", "Activities"),
            Self::Objects => t("Objetos", "Objects"),
            Self::Symbols => t("Símbolos", "Symbols"),
            Self::Flags => t("Banderas", "Flags"),
        }
    }

    fn from_group(group: emojis::Group) -> Self {
        match group {
            emojis::Group::SmileysAndEmotion | emojis::Group::PeopleAndBody => {
                Self::SmileysAndPeople
            }
            emojis::Group::AnimalsAndNature => Self::AnimalsAndNature,
            emojis::Group::FoodAndDrink => Self::FoodAndDrink,
            emojis::Group::TravelAndPlaces => Self::TravelAndPlaces,
            emojis::Group::Activities => Self::Activities,
            emojis::Group::Objects => Self::Objects,
            emojis::Group::Symbols => Self::Symbols,
            emojis::Group::Flags => Self::Flags,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EmojiEntry {
    pub emoji: &'static str,
    pub name: &'static str,
    pub english: &'static str,
    pub shortcode: Option<&'static str>,
}

pub struct EmojiSection {
    pub title: &'static str,
    pub items: Vec<EmojiEntry>,
}

struct SpanishCatalog {
    by_emoji: HashMap<&'static str, (&'static str, usize)>,
    popular: Vec<&'static emojis::Emoji>,
}

fn catalog() -> &'static SpanishCatalog {
    static CAT: OnceLock<SpanishCatalog> = OnceLock::new();
    CAT.get_or_init(|| {
        let mut by_emoji = HashMap::new();
        let mut popular = Vec::new();
        for (rank, (text, names)) in es::NAMES.iter().enumerate() {
            // `get` normaliza variantes (con o sin el selector U+FE0F).
            if let Some(emoji) = emojis::get(text) {
                by_emoji.insert(emoji.as_str(), (*names, rank));
                popular.push(emoji);
            }
        }
        SpanishCatalog { by_emoji, popular }
    })
}

fn supported(emoji: &emojis::Emoji) -> bool {
    emoji.emoji_version() <= MAX_EMOJI_VERSION
}

fn spanish_name(emoji: &'static emojis::Emoji) -> Option<&'static str> {
    catalog()
        .by_emoji
        .get(emoji.as_str())
        .and_then(|(n, _)| n.split(',').next())
}

fn entry_of(emoji: &'static emojis::Emoji) -> EmojiEntry {
    let name = if i18n::is_en() {
        emoji.name()
    } else {
        spanish_name(emoji).unwrap_or_else(|| emoji.name())
    };
    EmojiEntry {
        emoji: emoji.as_str(),
        name,
        english: emoji.name(),
        shortcode: emoji.shortcode(),
    }
}

fn emoji_score(fuzzy: &mut Fuzzy, emoji: &emojis::Emoji) -> Option<(u32, usize)> {
    let (spanish, rank) = catalog()
        .by_emoji
        .get(emoji.as_str())
        .copied()
        .unwrap_or(("", usize::MAX));
    let best = [spanish, emoji.name()]
        .into_iter()
        .chain(emoji.shortcodes())
        .filter(|h| !h.is_empty())
        .filter_map(|h| fuzzy.score(h))
        .max()?;
    Some((best, rank))
}

/// Secciones de la cuadrícula de emojis según la búsqueda, categoría y usos recientes.
pub fn emoji_sections(
    filter: &str,
    category: EmojiCategory,
    recent_keys: &[String],
) -> Vec<EmojiSection> {
    let filter = filter.trim();
    let recent: Vec<&'static emojis::Emoji> = recent_keys
        .iter()
        .filter_map(|k| k.strip_prefix("emoji:"))
        .filter_map(emojis::get)
        .filter(|e| supported(e))
        .collect();

    if filter.is_empty() {
        let mut sections = Vec::new();
        if matches!(category, EmojiCategory::All | EmojiCategory::Recent) && !recent.is_empty() {
            sections.push(EmojiSection {
                title: EmojiCategory::Recent.label(),
                items: recent.into_iter().map(entry_of).collect(),
            });
        }
        for &cat in EmojiCategory::SECTIONS {
            if category != EmojiCategory::All && category != cat {
                continue;
            }
            let items: Vec<EmojiEntry> = emojis::iter()
                .filter(|e| supported(e) && EmojiCategory::from_group(e.group()) == cat)
                .map(entry_of)
                .collect();
            if !items.is_empty() {
                sections.push(EmojiSection {
                    title: cat.label(),
                    items,
                });
            }
        }
        return sections;
    }

    let mut fuzzy = Fuzzy::new();
    fuzzy.set_query(filter);
    let mut found: Vec<(u32, usize, &'static emojis::Emoji)> = Vec::new();
    let candidates: Box<dyn Iterator<Item = &'static emojis::Emoji>> =
        if category == EmojiCategory::Recent {
            Box::new(recent.into_iter())
        } else {
            Box::new(emojis::iter().filter(|e| {
                supported(e)
                    && (category == EmojiCategory::All
                        || EmojiCategory::from_group(e.group()) == category)
            }))
        };
    for emoji in candidates {
        if let Some((s, rank)) = emoji_score(&mut fuzzy, emoji) {
            found.push((s, rank, emoji));
        }
    }
    found.sort_by_key(|&(s, rank, _)| (std::cmp::Reverse(s), rank));
    if found.is_empty() {
        return Vec::new();
    }
    vec![EmojiSection {
        title: t("Resultados", "Results"),
        items: found.into_iter().map(|(_, _, e)| entry_of(e)).collect(),
    }]
}

pub struct EmojiProvider {
    fuzzy: Fuzzy,
}

impl Default for EmojiProvider {
    fn default() -> Self {
        let _ = catalog();
        Self {
            fuzzy: Fuzzy::new(),
        }
    }
}

impl EmojiProvider {
    fn item(&self, emoji: &'static emojis::Emoji, score: u32) -> ResultItem {
        let entry = entry_of(emoji);
        let detail = if i18n::is_en() {
            match entry.shortcode {
                Some(code) => format!(":{code}:"),
                None => spanish_name(emoji)
                    .filter(|&es| !es.eq_ignore_ascii_case(entry.name))
                    .unwrap_or("")
                    .to_string(),
            }
        } else if entry.name.eq_ignore_ascii_case(entry.english) {
            entry
                .shortcode
                .map(|code| format!(":{code}:"))
                .unwrap_or_default()
        } else {
            match entry.shortcode {
                Some(code) => format!(":{code}: · {}", entry.english),
                None => entry.english.to_string(),
            }
        };
        ResultItem::new(
            format!("emoji:{}", entry.emoji),
            entry.name,
            Action::Paste(entry.emoji.to_string()),
        )
        .subtitle(detail)
        .icon(Icon::Text(entry.emoji.to_string()))
        .kind("Emoji")
        .primary_style(ActionStyle::new("clipboard", 0))
        .score(score)
        .extra_styled(
            t("Copiar", "Copy"),
            Action::Copy(entry.emoji.to_string()),
            ActionStyle::new("clipboard", 1),
        )
    }
}

impl Provider for EmojiProvider {
    fn name(&self) -> &'static str {
        "emoji"
    }

    fn claims(&self, raw: &str) -> bool {
        strip_prefix(raw, EMOJI_PREFIX).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let Some(filter) = strip_prefix(query.raw, EMOJI_PREFIX) else {
            if !query.text.is_empty()
                && let Some(s) = query.fuzzy.best_score([
                    "Buscar emoji",
                    "Search Emoji",
                    "emoji emoticones caritas emoticons smileys",
                ])
            {
                out.push(
                    emoji_open_item()
                        .subtitle(t("Busca y pega emojis", "Search and paste emojis"))
                        .score(score::FUZZY_BASE + s),
                );
            }
            return;
        };

        if filter.is_empty() {
            for (rank, emoji) in catalog().popular.iter().take(MAX_EMOJI).enumerate() {
                out.push(self.item(emoji, score::TOP - rank as u32));
            }
            return;
        }

        self.fuzzy.set_query(filter);
        let mut found: Vec<(u32, usize, &'static emojis::Emoji)> = Vec::new();
        for emoji in emojis::iter().filter(|e| supported(e)) {
            if let Some((s, rank)) = emoji_score(&mut self.fuzzy, emoji) {
                found.push((s, rank, emoji));
            }
        }
        // Mejor puntaje primero; con empate, los más usados (orden de la tabla
        // en español) y después el orden de Unicode.
        found.sort_by_key(|&(s, rank, _)| (std::cmp::Reverse(s), rank));
        for (s, _, emoji) in found.into_iter().take(MAX_EMOJI) {
            out.push(self.item(emoji, score::TOP + s));
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(emoji_open_item().subtitle("Emoji"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if key == "emoji:open" {
            return Some(emoji_open_item().subtitle("Emoji"));
        }
        let emoji = emojis::get(key.strip_prefix("emoji:")?)?;
        Some(self.item(emoji, 0))
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            OPEN_MODE => Ok(Outcome::SetQuery(format!("{EMOJI_PREFIX} "))),
            _ => Ok(Outcome::Hide),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(provider: &mut dyn Provider, text: &str) -> Vec<ResultItem> {
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(text);
        let mut q = Query {
            text: text.trim(),
            raw: text,
            fuzzy: &mut fuzzy,
        };
        let mut out = Vec::new();
        provider.query(&mut q, &mut out);
        out.sort_by_key(|r| std::cmp::Reverse(r.score));
        out
    }

    #[test]
    fn emoji_en_espanol_y_en_ingles() {
        let mut p = EmojiProvider::default();
        let out = run(&mut p, "e corazon roto");
        assert_eq!(out[0].action, Action::Paste("💔".into()));
        let out = run(&mut p, "e corazon");
        assert_eq!(out[0].action, Action::Paste("❤️".into()));
        let out = run(&mut p, "e pizza");
        assert_eq!(out[0].action, Action::Paste("🍕".into()));
        let out = run(&mut p, "e unicorn");
        assert!(out.iter().any(|r| r.action == Action::Paste("🦄".into())));
    }

    #[test]
    fn snippets_por_palabra_clave() {
        let mut p = SnippetsProvider::new(
            vec![Snippet {
                keyword: "gracias".into(),
                text: "¡Muchas gracias!\nSaludos".into(),
            }],
            String::new(),
        );
        let out = run(&mut p, "gracias");
        assert_eq!(
            out[0].action,
            Action::Paste("¡Muchas gracias!\nSaludos".into())
        );
        assert_eq!(out[0].subtitle, "¡Muchas gracias! ⏎ Saludos");
        assert_eq!(run(&mut p, "s ").len(), 1);
        assert!(!p.claims("s"));
        assert!(p.claims("s "));
    }

    #[test]
    fn expande_fecha_y_hora() {
        let text = expand("Hoy es {fecha} a las {hora}");
        assert!(!text.contains('{'));
        assert_eq!(expand("sin llaves"), "sin llaves");
    }

    #[test]
    fn secciones_y_categorias_de_emoji() {
        let recent = vec!["emoji:🍕".to_string()];
        let all = emoji_sections("", EmojiCategory::All, &recent);
        assert_eq!(all[0].title, "Usados recientemente");
        assert_eq!(all[0].items[0].emoji, "🍕");
        assert!(all.iter().any(|s| s.title == "Caras y personas"));
        // Filtra emojis de Unicode 18.0 no soportados en Windows 11.
        assert!(!all.iter().flat_map(|s| &s.items).any(|e| e.emoji == "🫫"));

        let flags = emoji_sections("", EmojiCategory::Flags, &recent);
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].title, "Banderas");

        let found = emoji_sections("pizza", EmojiCategory::All, &recent);
        assert_eq!(found[0].title, "Resultados");
        assert_eq!(found[0].items[0].emoji, "🍕");
    }

    #[test]
    fn textos_y_placeholders_en_ingles() {
        use vermar_core::Lang;

        i18n::with_lang(Lang::En, || {
            let expanded = expand("Today is {date} at {time} ({fecha} {hora})");
            assert!(!expanded.contains('{'));
            assert_eq!(expand("{fecha}"), expand("{date}"));
            assert_eq!(expand("{hora}"), expand("{time}"));

            let recent = vec!["emoji:🍕".to_string()];
            let all = emoji_sections("", EmojiCategory::All, &recent);
            assert_eq!(all[0].title, "Recently Used");
            assert_eq!(all[0].items[0].name, "pizza");
            assert!(all.iter().any(|s| s.title == "Smileys & People"));

            let flags = emoji_sections("", EmojiCategory::Flags, &recent);
            assert_eq!(flags[0].title, "Flags");

            let found = emoji_sections("corazon roto", EmojiCategory::All, &recent);
            assert_eq!(found[0].title, "Results");
            assert_eq!(found[0].items[0].emoji, "💔");
            assert_eq!(found[0].items[0].name, "broken heart");

            let mut ep = EmojiProvider::default();
            let out = run(&mut ep, "e corazon roto");
            assert_eq!(out[0].title, "broken heart");
            assert_eq!(out[0].subtitle, ":broken_heart:");
            assert_ne!(out[0].subtitle, out[0].title);
            assert_eq!(out[0].primary_style, ActionStyle::new("clipboard", 0));
            assert_eq!(out[0].extra_actions[0].label, "Copy");
            assert_eq!(
                out[0].extra_actions[0].style,
                ActionStyle::new("clipboard", 1)
            );

            let cmd = run(&mut ep, "search emoji");
            assert_eq!(cmd[0].title, "Search Emoji");
            assert_eq!(cmd[0].alt_title.as_deref(), Some("Buscar emoji"));
            assert_eq!(cmd[0].subtitle, "Search and paste emojis");
            assert!(cmd[0].is_command);
            assert_eq!(cmd[0].kind, "Command");
            assert_eq!(cmd[0].primary_label, Some("Open"));
            assert_eq!(cmd[0].primary_style, ActionStyle::icon("app"));

            let mut empty = SnippetsProvider::new(Vec::new(), "config.toml".into());
            let out = run(&mut empty, "s ");
            assert_eq!(out[0].title, "You have no snippets yet");
            assert!(out[0].subtitle.contains("[snippets]"));

            let mut sp = SnippetsProvider::new(
                vec![Snippet {
                    keyword: "hi".into(),
                    text: "Hello {date}".into(),
                }],
                String::new(),
            );
            let out = run(&mut sp, "hi");
            assert_eq!(out[0].primary_style, ActionStyle::new("clipboard", 0));
            assert_eq!(out[0].extra_actions[0].label, "Copy");
            assert_eq!(
                out[0].extra_actions[0].style,
                ActionStyle::new("clipboard", 1)
            );
            let cmds = run(&mut sp, "snippets");
            assert_eq!(cmds[0].title, "Snippets");
            assert!(cmds[0].is_command);
            assert_eq!(cmds[0].kind, "Command");
            assert_eq!(cmds[0].primary_label, Some("Open"));
            assert_eq!(cmds[0].primary_style, ActionStyle::icon("app"));
        });
    }
}
