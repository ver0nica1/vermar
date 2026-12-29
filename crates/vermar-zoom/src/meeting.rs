//! Reconocer una reunión de Zoom en lo que se escribe o se pega: un enlace,
//! la invitación entera o solo el número.
//!
//! Nunca se abre el texto pegado tal cual: de él se sacan el servidor (que
//! tiene que ser de Zoom), el número y el código, y con eso se arma un enlace
//! nuevo. Así un texto cualquiera no puede abrir otra página ni pasarle nada
//! raro a la app de Zoom.

/// Los dominios de Zoom; valen ellos y sus subdominios (`us02web.zoom.us`).
const DOMAINS: &[&str] = &["zoom.us", "zoom.com", "zoomgov.com", "zoom.com.cn"];

/// Una reunión a la que se puede entrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meeting {
    /// `zoom.us`, o el de la organización (`us02web.zoom.us`).
    host: String,
    /// Lo que va después del servidor: `j/12345678901`, `my/ana`…
    path: String,
    /// El número. Un enlace personal con nombre (`/my/ana`) no lo dice.
    id: Option<String>,
    /// `pwd` (el código) y `tk` (la inscripción a un seminario), si venían.
    extras: Vec<(&'static str, String)>,
}

impl Meeting {
    fn from_id(id: String) -> Self {
        Self {
            host: "zoom.us".into(),
            path: format!("j/{id}"),
            id: Some(id),
            extras: Vec::new(),
        }
    }

    /// El enlace para compartir o abrir con el navegador.
    pub fn link(&self) -> String {
        self.with_extras(format!("https://{}/{}", self.host, self.path), '?')
    }

    /// Para entrar sin la app, en una pestaña del navegador.
    pub fn browser_link(&self) -> Option<String> {
        let id = self.id.as_ref()?;
        Some(self.with_extras(format!("https://{}/wc/join/{id}", self.host), '?'))
    }

    /// Para que lo abra directo la app de Zoom, sin pasar por el navegador.
    pub fn app_link(&self) -> Option<String> {
        let id = self.id.as_ref()?;
        Some(self.with_extras(
            format!("zoommtg://{}/join?action=join&confno={id}", self.host),
            '&',
        ))
    }

    fn with_extras(&self, mut url: String, first: char) -> String {
        for (i, (key, value)) in self.extras.iter().enumerate() {
            url.push(if i == 0 { first } else { '&' });
            url.push_str(key);
            url.push('=');
            url.push_str(value);
        }
        url
    }

    /// Cómo se muestra: `123 4567 8901`, o el nombre del enlace personal.
    pub fn label(&self) -> String {
        match &self.id {
            Some(id) => spaced(id),
            None => self.path.rsplit('/').next().unwrap_or_default().to_string(),
        }
    }

    /// Para el historial de uso: no lleva el código.
    pub fn key(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.path)
    }
}

/// `12345678901` → `123 4567 8901`, como lo muestra Zoom.
fn spaced(id: &str) -> String {
    let middle = if id.len() == 11 { 7 } else { 6 };
    match (id.get(..3), id.get(3..middle), id.get(middle..)) {
        (Some(a), Some(b), Some(c)) => format!("{a} {b} {c}"),
        _ => id.to_string(),
    }
}

fn is_id(text: &str) -> bool {
    (9..=11).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// Un enlace de Zoom en cualquier parte de `text` (p. ej. la invitación entera).
pub fn find_link(text: &str) -> Option<Meeting> {
    text.split(|c: char| c.is_whitespace() || "<>\"'()[]".contains(c))
        .find_map(parse_link)
}

fn parse_link(word: &str) -> Option<Meeting> {
    let word = word.trim_end_matches(['.', ',', ';']);
    // El fragmento (`#success`) no le sirve a nadie.
    let word = word.split('#').next()?;
    let rest = match word.split_once("://") {
        Some((scheme, rest)) => ["https", "http"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
            .then_some(rest)?,
        None => word,
    };
    let (host, rest) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let host_ok = host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && DOMAINS.iter().any(|d| {
            host.strip_suffix(d)
                .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
        });
    if !host_ok {
        return None;
    }
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let (path, id) = match parts[..] {
        // Una reunión, la que uno mismo empieza y un seminario.
        [kind @ ("j" | "s" | "w"), id, ..] if is_id(id) => (format!("{kind}/{id}"), Some(id)),
        // Las del navegador: se entra como a cualquier otra.
        ["wc", "join", id, ..] | ["wc", id, ..] if is_id(id) => (format!("j/{id}"), Some(id)),
        ["my", name, ..]
            if name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) =>
        {
            (format!("my/{name}"), None)
        }
        _ => return None,
    };
    let extras = ["pwd", "tk"]
        .into_iter()
        .filter_map(|key| {
            let value = query
                .split('&')
                .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))?;
            let ok = !value.is_empty()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.~%=".contains(&b));
            ok.then(|| (key, value.to_string()))
        })
        .collect();
    Some(Meeting {
        host,
        path,
        id: id.map(Into::into),
        extras,
    })
}

/// Lo que se escribió en la casilla o después de `zoom `: un enlace, o el
/// número con espacios o guiones donde sea.
pub fn parse(text: &str) -> Option<Meeting> {
    if let Some(meeting) = find_link(text) {
        return Some(meeting);
    }
    let digits: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    is_id(&digits).then(|| Meeting::from_id(digits))
}

/// Lo mismo en la búsqueda normal, donde un número puede ser una cuenta: solo
/// si está separado como lo escribe Zoom (`123 4567 8901`).
pub fn parse_in_search(text: &str) -> Option<Meeting> {
    if let Some(meeting) = find_link(text) {
        return Some(meeting);
    }
    let digits = text.replace(' ', "");
    (is_id(&digits) && spaced(&digits) == text).then(|| Meeting::from_id(digits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enlaces() {
        let m = parse("https://us02web.zoom.us/j/12345678901?pwd=aB3.x-1&from=addon#success").unwrap();
        assert_eq!(m.label(), "123 4567 8901");
        assert_eq!(m.link(), "https://us02web.zoom.us/j/12345678901?pwd=aB3.x-1");
        assert_eq!(
            m.app_link().unwrap(),
            "zoommtg://us02web.zoom.us/join?action=join&confno=12345678901&pwd=aB3.x-1"
        );
        assert_eq!(
            m.browser_link().unwrap(),
            "https://us02web.zoom.us/wc/join/12345678901?pwd=aB3.x-1"
        );
        // Sin `https://`, en mayúsculas y con una diagonal al final.
        assert_eq!(parse("Zoom.us/j/123456789/").unwrap().key(), "123456789");
        // La del navegador.
        assert_eq!(
            parse("https://app.zoom.us/wc/1234567890/join").unwrap().link(),
            "https://app.zoom.us/j/1234567890"
        );
        // Un seminario con inscripción conserva las dos cosas.
        assert_eq!(
            parse("https://zoom.us/w/12345678901?tk=T1&pwd=P2").unwrap().link(),
            "https://zoom.us/w/12345678901?pwd=P2&tk=T1"
        );
    }

    #[test]
    fn personal_con_nombre() {
        let m = parse("https://empresa.zoom.us/my/ana.perez?pwd=1").unwrap();
        assert_eq!(m.label(), "ana.perez");
        assert_eq!(m.link(), "https://empresa.zoom.us/my/ana.perez?pwd=1");
        assert_eq!(m.app_link(), None);
    }

    #[test]
    fn invitacion_entera() {
        let text = "Ana está invitando a una reunión. Entrar Zoom Reunión \
            <https://us05web.zoom.us/j/81234567890?pwd=abc.1>. ID de reunión: 812 3456 7890";
        assert_eq!(parse(text).unwrap().key(), "81234567890");
        assert_eq!(parse_in_search(text), parse(text));
    }

    #[test]
    fn numeros() {
        for text in ["12345678901", "123 4567 8901", "123-4567-8901", " 123 456789 01 "] {
            assert_eq!(parse(text).unwrap().key(), "12345678901", "{text}");
        }
        assert_eq!(parse("123 456 7890").unwrap().label(), "123 456 7890");
        assert_eq!(parse("123456789").unwrap().label(), "123 456 789");
        for text in ["", "12345678", "123456789012", "12345678x01", "clase"] {
            assert_eq!(parse(text), None, "{text}");
        }
        // En la búsqueda normal, un número suelto o una resta no son reuniones.
        assert!(parse_in_search("123 4567 8901").is_some());
        assert!(parse_in_search("123 456 7890").is_some());
        for text in ["12345678901", "123-456-7890", "1234 567 890"] {
            assert_eq!(parse_in_search(text), None, "{text}");
        }
    }

    #[test]
    fn solo_de_zoom() {
        for text in [
            "https://nozoom.us/j/12345678901",
            "https://zoom.us.malo.com/j/12345678901",
            "https://malo.com@zoom.us/j/12345678901",
            "https://zoom.us:8080/j/12345678901",
            "https://malo.com/zoom.us/j/12345678901",
            "file://zoom.us/j/12345678901",
            "https://zoom.us/signin",
            "https://zoom.us/j/abc",
            "https://zoom.us/my/ana%22",
            "https://zoom.us/",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
        // Un código con algo raro no pasa, pero se puede entrar igual.
        let m = parse("https://zoom.us/j/12345678901?pwd=a|b").unwrap();
        assert_eq!(m.link(), "https://zoom.us/j/12345678901");
    }
}
