//! Búsqueda web. Con prefijo ("yt lofi") va directo a ese buscador; sin
//! prefijo, ofrece buscar en el primero de la lista como último resultado.
//! También abre direcciones escritas a mano ("github.com/rust-lang").

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use vermar_core::{Action, ActionStyle, Icon, Provider, Query, ResultItem, i18n, score, t};

/// Un buscador configurado.
#[derive(Debug, Clone)]
pub struct Engine {
    pub prefix: String,
    pub name: String,
    /// URL con `{q}` donde va la búsqueda.
    pub url: String,
}

pub struct WebProvider {
    engines: Vec<Engine>,
    /// Buscador para el resultado de respaldo (sin prefijo).
    fallback: Option<usize>,
}

impl WebProvider {
    pub fn new(engines: Vec<Engine>) -> Self {
        // Respaldo: Google si existe, si no el primero.
        let fallback = engines
            .iter()
            .position(|e| e.prefix == "g")
            .or(if engines.is_empty() { None } else { Some(0) });
        Self { engines, fallback }
    }

    fn search_item(&self, engine: &Engine, terms: &str, score: u32) -> ResultItem {
        let encoded = utf8_percent_encode(terms, NON_ALPHANUMERIC).to_string();
        let url = engine.url.replace("{q}", &encoded);
        let title = if i18n::is_en() {
            format!("Search “{terms}” on {}", engine.name)
        } else {
            format!("Buscar «{terms}» en {}", engine.name)
        };
        let subtitle = if i18n::is_en() {
            format!("Prefix: {}", engine.prefix)
        } else {
            format!("Prefijo: {}", engine.prefix)
        };
        ResultItem::new(
            format!("web:{}", engine.prefix),
            title,
            Action::Open(url.clone()),
        )
        .subtitle(subtitle)
        .icon(Icon::Builtin("web"))
        .kind("Web")
        .primary_icon("web")
        .score(score)
        .extra_styled(
            t("Copiar URL", "Copy URL"),
            Action::Copy(url),
            ActionStyle::new("clipboard", 1),
        )
    }
}

impl Provider for WebProvider {
    fn name(&self) -> &'static str {
        "web"
    }

    /// "yt algo" se queda con la búsqueda (solo si `yt` es un buscador configurado).
    fn claims(&self, raw: &str) -> bool {
        raw.trim_end()
            .split_once(' ')
            .is_some_and(|(prefix, terms)| {
                !terms.trim().is_empty()
                    && self
                        .engines
                        .iter()
                        .any(|e| e.prefix.eq_ignore_ascii_case(prefix))
            })
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let text = query.text;
        if text.is_empty() {
            return;
        }

        // "prefijo términos": búsqueda directa, primer resultado.
        if let Some((prefix, terms)) = text.split_once(' ') {
            let terms = terms.trim();
            if let Some(engine) = self
                .engines
                .iter()
                .find(|e| e.prefix.eq_ignore_ascii_case(prefix))
                && !terms.is_empty()
            {
                out.push(self.search_item(engine, terms, score::TOP));
                return;
            }
        }

        // ¿Parece una dirección web? (tiene un punto, sin espacios)
        if looks_like_url(text) {
            let url = if text.starts_with("http://") || text.starts_with("https://") {
                text.to_string()
            } else {
                format!("https://{text}")
            };
            let title = if i18n::is_en() {
                format!("Open {text}")
            } else {
                format!("Abrir {text}")
            };
            out.push(
                ResultItem::new("web:url", title, Action::Open(url))
                    .icon(Icon::Builtin("link"))
                    .kind("Web")
                    .primary_icon("web")
                    .score(score::FUZZY_BASE + 500),
            );
        }

        // Respaldo al final de la lista.
        if let Some(engine) = self.fallback.and_then(|i| self.engines.get(i)) {
            out.push(self.search_item(engine, text, score::FALLBACK));
        }
    }
}

fn looks_like_url(text: &str) -> bool {
    if text.contains(' ') {
        return false;
    }
    if text.starts_with("http://") || text.starts_with("https://") {
        return true;
    }
    // dominio.tld con un TLD de letras, p. ej. "github.com" o "docs.rs/serde".
    let host = text.split('/').next().unwrap_or("");
    match host.rsplit_once('.') {
        Some((name, tld)) => {
            !name.is_empty() && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vermar_core::Fuzzy;

    fn provider() -> WebProvider {
        WebProvider::new(vec![
            Engine {
                prefix: "g".into(),
                name: "Google".into(),
                url: "https://www.google.com/search?q={q}".into(),
            },
            Engine {
                prefix: "yt".into(),
                name: "YouTube".into(),
                url: "https://www.youtube.com/results?search_query={q}".into(),
            },
        ])
    }

    fn run(text: &str) -> Vec<ResultItem> {
        let mut fuzzy = Fuzzy::new();
        let mut q = Query {
            text,
            raw: text,
            fuzzy: &mut fuzzy,
        };
        let mut out = Vec::new();
        provider().query(&mut q, &mut out);
        out
    }

    #[test]
    fn prefijo_directo() {
        let out = run("yt música lofi");
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].action,
            Action::Open("https://www.youtube.com/results?search_query=m%C3%BAsica%20lofi".into())
        );
    }

    #[test]
    fn respaldo_y_urls() {
        let out = run("docs.rs");
        assert_eq!(out[0].action, Action::Open("https://docs.rs".into()));
        assert_eq!(out.last().unwrap().score, score::FALLBACK);
        assert!(!looks_like_url("2.5"));
    }

    #[test]
    fn textos_y_estilos_bilingues() {
        use vermar_core::Lang;

        i18n::with_lang(Lang::Es, || {
            let out = run("yt lofi");
            assert_eq!(out[0].title, "Buscar «lofi» en YouTube");
            assert_eq!(out[0].subtitle, "Prefijo: yt");
            assert_eq!(out[0].primary_style, ActionStyle::icon("web"));
            assert_eq!(out[0].extra_actions[0].label, "Copiar URL");
            assert_eq!(
                out[0].extra_actions[0].style,
                ActionStyle::new("clipboard", 1)
            );

            let out = run("docs.rs");
            assert_eq!(out[0].title, "Abrir docs.rs");
            assert_eq!(out[0].primary_style, ActionStyle::icon("web"));
        });

        i18n::with_lang(Lang::En, || {
            let out = run("yt lofi");
            assert_eq!(out[0].title, "Search “lofi” on YouTube");
            assert_eq!(out[0].subtitle, "Prefix: yt");
            assert_eq!(out[0].primary_style, ActionStyle::icon("web"));
            assert_eq!(out[0].extra_actions[0].label, "Copy URL");
            assert_eq!(
                out[0].extra_actions[0].style,
                ActionStyle::new("clipboard", 1)
            );

            let out = run("docs.rs");
            assert_eq!(out[0].title, "Open docs.rs");
            assert_eq!(out[0].primary_style, ActionStyle::icon("web"));
        });
    }
}
