//! Envoltorio pequeño sobre `nucleo-matcher` para que los proveedores no
//! tengan que conocer sus detalles.

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// Matcher difuso reutilizable. Se crea una vez y se reutiliza en cada tecla
/// porque guarda buffers internos (así no pide memoria nueva cada vez).
pub struct Fuzzy {
    matcher: Matcher,
    pattern: Pattern,
    buf: Vec<char>,
}

impl Default for Fuzzy {
    fn default() -> Self {
        Self::new()
    }
}

impl Fuzzy {
    pub fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT),
            pattern: Pattern::default(),
            buf: Vec::new(),
        }
    }

    /// Prepara el patrón para una nueva consulta.
    pub fn set_query(&mut self, text: &str) {
        // `Normalization::Smart` hace que "cancion" encuentre "Canción".
        self.pattern = Pattern::new(
            text,
            CaseMatching::Ignore,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );
    }

    /// Puntaje de `haystack` contra la consulta actual, o `None` si no coincide.
    pub fn score(&mut self, haystack: &str) -> Option<u32> {
        self.pattern
            .score(Utf32Str::new(haystack, &mut self.buf), &mut self.matcher)
    }

    /// Mejor puntaje entre varios textos (p. ej. nombre y palabras clave).
    pub fn best_score<'s>(&mut self, haystacks: impl IntoIterator<Item = &'s str>) -> Option<u32> {
        haystacks.into_iter().filter_map(|h| self.score(h)).max()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignora_tildes_y_mayusculas() {
        let mut f = Fuzzy::new();
        f.set_query("cancion");
        assert!(f.score("Canción").is_some());
    }

    #[test]
    fn prefiere_coincidencias_compactas() {
        let mut f = Fuzzy::new();
        f.set_query("chr");
        let chrome = f.score("Google Chrome").unwrap();
        let other = f.score("Character Map Reader").unwrap_or(0);
        assert!(chrome > other);
    }
}
