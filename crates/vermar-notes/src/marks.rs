//! Formato en línea como "marcas" fuera del texto de un bloque.
//!
//! El texto que se edita no lleva etiquetas ni símbolos (`<u>`, `**`, `~~`,
//! `<font …>`, `<mark …>`): cada marca dice desde dónde hasta dónde (bytes del
//! texto) y qué estilo tiene. Al escribir, borrar, partir o unir renglones,
//! las marcas se corren con el texto ([`shift`], [`split`], [`join`]).
//!
//! En el archivo se guardan como Markdown/HTML estándar que cualquier editor
//! entiende (`**negrita**`, `*cursiva*`, `<u>subrayado</u>`, `~~tachado~~`,
//! `` `código` ``, `<font color="rojo">…</font>`, `<mark color="amarillo">…</mark>`).
//! [`extract`] las saca del texto al abrir la nota y [`apply`] las vuelve a
//! poner al guardar o al renderizar.

/// Qué estilo aplica la marca.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    /// Color de la letra (`<font color="…">`).
    Color,
    /// Fondo de color, como un resaltador (`<mark color="…">`).
    Highlight,
    /// Negrita (`**…**`).
    Bold,
    /// Cursiva (`*…*`).
    Italic,
    /// Subrayado (`<u>…</u>`).
    Underline,
    /// Tachado (`~~…~~`).
    Strike,
    /// Código en línea (`` `…` ``).
    Code,
}

/// Orden fijo de anidado (de afuera hacia adentro) al serializar a Markdown.
const ORDER: [MarkKind; 7] = [
    MarkKind::Highlight,
    MarkKind::Color,
    MarkKind::Underline,
    MarkKind::Strike,
    MarkKind::Bold,
    MarkKind::Italic,
    MarkKind::Code,
];

/// Una marca: `start..end` en bytes del texto del bloque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub start: usize,
    pub end: usize,
    pub kind: MarkKind,
    /// Id del color (`rojo`, `amarillo`…; ver [`crate::blocks::COLORS`]) o vacío
    /// para estilos booleanos (negrita, cursiva, subrayado, tachado, código).
    pub color: String,
}

fn floor(text: &str, pos: usize) -> usize {
    let mut p = pos.min(text.len());
    while !text.is_char_boundary(p) {
        p -= 1;
    }
    p
}

/// El color de una etiqueta `<font color="x">` / `<mark color="x">`.
fn attr_color(tag: &str) -> Option<String> {
    let at = tag.find("color=")? + "color=".len();
    let rest = &tag[at..];
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let end = rest[1..].find(quote)?;
        Some(rest[1..1 + end].trim().to_string())
    } else {
        let end = rest.find(['>', ' ']).unwrap_or(rest.len());
        Some(rest[..end].to_string())
    }
}

/// Si `s` empieza con un enlace Markdown `[etiqueta](url)`, devuelve su largo.
fn link_prefix_len(s: &str) -> Option<usize> {
    if !s.starts_with('[') {
        return None;
    }
    let close_b = s[1..].find(']')? + 1;
    let after = &s[close_b + 1..];
    if !after.starts_with('(') {
        return None;
    }
    let close_p = after[1..].find(')')? + 1;
    if close_p <= 1 {
        return None;
    }
    Some(close_b + 1 + close_p + 1)
}

/// ¿Hay un cierre `needle` adelante en `s` (sin quedar vacío)?
fn has_ahead(s: &str, needle: &str) -> bool {
    let Some(pos) = s.find(needle) else {
        return false;
    };
    pos > 0
}

/// ¿Hay un cierre `needle` (insensible a mayúsculas) adelante en `s`?
fn has_ahead_ci(s: &str, needle: &str) -> bool {
    let Some(pos) = s.to_ascii_lowercase().find(needle) else {
        return false;
    };
    pos > 0
}

/// ¿Hay un `*` de cierre válido para cursiva (no precedido por espacio)?
fn has_italic_close(s: &str) -> bool {
    // El primer carácter después del `*` de apertura no debe ser espacio.
    let Some(first) = s.chars().next() else {
        return false;
    };
    if first.is_whitespace() || first == '*' {
        return false;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'*' {
            // Ignora pares `**` (negrita) salvo que sea `***` (cierra cursiva + negrita).
            let stars = bytes[i..].iter().take_while(|&&b| b == b'*').count();
            if stars != 2 && i > 0 {
                let prev = s[..i].chars().next_back().unwrap_or(' ');
                if !prev.is_whitespace() {
                    return true;
                }
            }
            i += stars;
            continue;
        }
        i += 1;
    }
    false
}

/// Saca las marcas de formato de `text`: devuelve el texto limpio (sin `<u>`,
/// `**`, `*`, `~~`, `` ` ``, `<font>`, `<mark>`) y la lista de marcas.
/// Conserva enlaces `[texto](url)` y texto sin par (`2 * 3`, `a < b`).
pub fn extract(text: &str) -> (String, Vec<Mark>) {
    if !text.contains(['<', '*', '~', '`']) {
        return (text.to_string(), Vec::new());
    }
    let mut out = String::with_capacity(text.len());
    let mut marks = Vec::new();
    // (tipo, color, inicio en `out`, cierre esperado en minúsculas)
    let mut open: Vec<(MarkKind, String, usize, &'static str)> = Vec::new();
    let mut rest = text;

    while !rest.is_empty() {
        // Dentro de código en línea solo buscamos el backtick de cierre.
        if let Some((MarkKind::Code, _, _, _)) = open.last() {
            if let Some(end) = rest.find('`') {
                out.push_str(&rest[..end]);
                let (kind, color, start, _) = open.pop().unwrap_or_else(|| unreachable!());
                if out.len() > start {
                    marks.push(Mark {
                        start,
                        end: out.len(),
                        kind,
                        color,
                    });
                }
                rest = &rest[end + 1..];
                continue;
            } else {
                out.push_str(rest);
                break;
            }
        }

        // 1. Si coincide con el cierre de la marca más interna abierta, cerrarla primero
        //    (esto hace que `***texto***` cierre `*` y luego `**` en orden).
        if let Some(&(_, _, _, close)) = open.last() {
            let matches_close = if close.starts_with('<') {
                rest.len() >= close.len()
                    && rest.is_char_boundary(close.len())
                    && rest[..close.len()].eq_ignore_ascii_case(close)
            } else {
                rest.starts_with(close)
            };
            if matches_close {
                let (kind, color, start, close) = open.pop().unwrap_or_else(|| unreachable!());
                if out.len() > start {
                    marks.push(Mark {
                        start,
                        end: out.len(),
                        kind,
                        color,
                    });
                }
                rest = &rest[close.len()..];
                continue;
            }
        }

        // 2. Enlace Markdown `[etiqueta](url)`: se copia íntegro para no romper la URL.
        if rest.starts_with('[')
            && let Some(len) = link_prefix_len(rest)
        {
            out.push_str(&rest[..len]);
            rest = &rest[len..];
            continue;
        }

        // 3. Etiquetas HTML soportadas.
        if rest.starts_with('<')
            && let Some(gt) = rest.find('>')
        {
            let tag = &rest[..=gt];
            let lower = tag.to_ascii_lowercase();
            // <u><font color="x"> de la versión anterior: resaltador.
            if lower == "<u>"
                && let Some(next_gt) = rest[gt + 1..].find('>')
            {
                let next = &rest[gt + 1..gt + 2 + next_gt];
                if next.to_ascii_lowercase().starts_with("<font ")
                    && let Some(color) = attr_color(next)
                    && has_ahead_ci(&rest[gt + 2 + next_gt..], "</font></u>")
                {
                    open.push((MarkKind::Highlight, color, out.len(), "</font></u>"));
                    rest = &rest[gt + 2 + next_gt..];
                    continue;
                }
            }
            if lower.starts_with("<font ") && has_ahead_ci(&rest[gt + 1..], "</font>") {
                let color = attr_color(tag).unwrap_or_else(|| "amarillo".into());
                open.push((MarkKind::Color, color, out.len(), "</font>"));
                rest = &rest[gt + 1..];
                continue;
            }
            if (lower == "<mark>" || lower.starts_with("<mark "))
                && has_ahead_ci(&rest[gt + 1..], "</mark>")
            {
                let color = attr_color(tag).unwrap_or_else(|| "amarillo".into());
                open.push((MarkKind::Highlight, color, out.len(), "</mark>"));
                rest = &rest[gt + 1..];
                continue;
            }
            if lower == "<u>" && has_ahead_ci(&rest[gt + 1..], "</u>") {
                open.push((MarkKind::Underline, String::new(), out.len(), "</u>"));
                rest = &rest[gt + 1..];
                continue;
            }
            // Cierre de una etiqueta abierta más afuera (cruce parcial).
            if let Some(idx) = open.iter().rposition(|(_, _, _, close)| {
                close.starts_with('<')
                    && rest.len() >= close.len()
                    && rest.is_char_boundary(close.len())
                    && rest[..close.len()].eq_ignore_ascii_case(close)
            }) {
                let (kind, color, start, close) = open.remove(idx);
                if out.len() > start {
                    marks.push(Mark {
                        start,
                        end: out.len(),
                        kind,
                        color,
                    });
                }
                rest = &rest[close.len()..];
                continue;
            }
        }

        // 4. Código en línea `` `…` ``.
        if rest.starts_with('`') && has_ahead(&rest[1..], "`") {
            open.push((MarkKind::Code, String::new(), out.len(), "`"));
            rest = &rest[1..];
            continue;
        }

        // 5. Tachado `~~…~~`.
        if rest.starts_with("~~") {
            if let Some(idx) = open.iter().rposition(|(k, _, _, _)| *k == MarkKind::Strike) {
                let (kind, color, start, _) = open.remove(idx);
                if out.len() > start {
                    marks.push(Mark {
                        start,
                        end: out.len(),
                        kind,
                        color,
                    });
                }
                rest = &rest[2..];
                continue;
            }
            if has_ahead(&rest[2..], "~~") {
                open.push((MarkKind::Strike, String::new(), out.len(), "~~"));
                rest = &rest[2..];
                continue;
            }
        }

        // 6. Negrita `**…**`.
        if rest.starts_with("**") {
            if let Some(idx) = open.iter().rposition(|(k, _, _, _)| *k == MarkKind::Bold) {
                let (kind, color, start, _) = open.remove(idx);
                if out.len() > start {
                    marks.push(Mark {
                        start,
                        end: out.len(),
                        kind,
                        color,
                    });
                }
                rest = &rest[2..];
                continue;
            }
            if has_ahead(&rest[2..], "**") {
                open.push((MarkKind::Bold, String::new(), out.len(), "**"));
                rest = &rest[2..];
                continue;
            }
        }

        // 7. Cursiva `*…*` (solo si hay par válido sin espacios sueltos).
        if rest.starts_with('*') && !rest.starts_with("**") {
            if let Some(idx) = open.iter().rposition(|(k, _, _, _)| *k == MarkKind::Italic) {
                let (kind, color, start, _) = open.remove(idx);
                if out.len() > start {
                    marks.push(Mark {
                        start,
                        end: out.len(),
                        kind,
                        color,
                    });
                }
                rest = &rest[1..];
                continue;
            }
            if has_italic_close(&rest[1..]) {
                open.push((MarkKind::Italic, String::new(), out.len(), "*"));
                rest = &rest[1..];
                continue;
            }
        }

        // Carácter normal.
        let ch = rest.chars().next().unwrap_or_else(|| unreachable!());
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }

    marks.sort_by_key(|m| (m.start, m.end));
    (out, marks)
}

fn push_open(out: &mut String, kind: MarkKind, color: &str) {
    match kind {
        MarkKind::Highlight => {
            out.push_str("<mark color=\"");
            out.push_str(color);
            out.push_str("\">");
        }
        MarkKind::Color => {
            out.push_str("<font color=\"");
            out.push_str(color);
            out.push_str("\">");
        }
        MarkKind::Underline => out.push_str("<u>"),
        MarkKind::Strike => out.push_str("~~"),
        MarkKind::Bold => out.push_str("**"),
        MarkKind::Italic => out.push('*'),
        MarkKind::Code => out.push('`'),
    }
}

fn push_close(out: &mut String, kind: MarkKind) {
    match kind {
        MarkKind::Highlight => out.push_str("</mark>"),
        MarkKind::Color => out.push_str("</font>"),
        MarkKind::Underline => out.push_str("</u>"),
        MarkKind::Strike => out.push_str("~~"),
        MarkKind::Bold => out.push_str("**"),
        MarkKind::Italic => out.push('*'),
        MarkKind::Code => out.push('`'),
    }
}

/// Pone las marcas como Markdown/HTML en el texto (para guardar o renderizar).
/// Usa transiciones mínimas en orden fijo (`ORDER`) para que todo quede siempre
/// bien anidado y sin etiquetas duplicadas.
pub fn apply(text: &str, marks: &[Mark]) -> String {
    if marks.is_empty() {
        return text.to_string();
    }
    let mut cuts: Vec<usize> = vec![0, text.len()];
    for m in marks {
        cuts.push(floor(text, m.start));
        cuts.push(floor(text, m.end));
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut out = String::with_capacity(text.len() + marks.len() * 16);
    let mut prev: [Option<&str>; 7] = [None; 7];

    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if a >= b {
            continue;
        }
        let mut curr: [Option<&str>; 7] = [None; 7];
        for (idx, &kind) in ORDER.iter().enumerate() {
            curr[idx] = marks
                .iter()
                .find(|m| m.kind == kind && m.start <= a && m.end >= b)
                .map(|m| m.color.as_str());
        }
        if let Some(diff) = (0..ORDER.len()).find(|&k| prev[k] != curr[k]) {
            for k in (diff..ORDER.len()).rev() {
                if prev[k].is_some() {
                    push_close(&mut out, ORDER[k]);
                }
            }
            for k in diff..ORDER.len() {
                if let Some(color) = curr[k] {
                    push_open(&mut out, ORDER[k], color);
                }
            }
            prev = curr;
        }
        out.push_str(&text[a..b]);
    }

    for k in (0..ORDER.len()).rev() {
        if prev[k].is_some() {
            push_close(&mut out, ORDER[k]);
        }
    }
    out
}

/// El texto pasó de `old` a `new` (se escribió, borró o pegó algo): las
/// marcas se corren. Lo que se escribe justo al final de una marca la
/// continúa (como en Word); lo que reemplaza texto marcado queda marcado.
pub fn shift(marks: &mut Vec<Mark>, old: &str, new: &str) {
    if marks.is_empty() || old == new {
        return;
    }
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .take_while(|((_, a), b)| a == b)
        .last()
        .map_or(0, |((i, a), _)| i + a.len_utf8());
    let max_suffix = old.len().min(new.len()) - prefix;
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .scan(0, |acc, l| {
            *acc += l;
            Some(*acc)
        })
        .take_while(|&n| n <= max_suffix)
        .last()
        .unwrap_or(0);
    let del_start = prefix;
    let del_end = old.len() - suffix;
    let inserted = new.len() - prefix - suffix;
    let pure_insert = del_start == del_end;
    let map = |pos: usize, is_end: bool, mark_start: usize| -> usize {
        if pure_insert {
            // Se escribió en `del_start`: lo que está después se corre. Justo
            // en el borde: el inicio de una marca se corre (lo escrito queda
            // antes) y el final la continúa (lo escrito queda adentro).
            if pos < del_start || (pos == del_start && is_end && mark_start == pos) {
                pos
            } else {
                pos + inserted
            }
        } else if pos <= del_start {
            pos
        } else if pos >= del_end {
            pos - (del_end - del_start) + inserted
        } else if is_end {
            // Se reemplazó texto marcado: lo nuevo queda marcado.
            del_start + inserted
        } else {
            del_start
        }
    };
    for m in marks.iter_mut() {
        let start = map(m.start, false, m.start);
        let end = map(m.end, true, m.start);
        m.start = start.min(new.len());
        m.end = end.min(new.len());
    }
    marks.retain(|m| m.start < m.end);
}

/// Parte las marcas en `at` (un renglón que se divide en dos): devuelve las
/// del pedazo de la derecha, contadas desde su inicio (`skip` bytes después
/// de `at` empieza el texto de la derecha). Las de la izquierda quedan.
pub fn split(marks: &mut Vec<Mark>, at: usize, skip: usize) -> Vec<Mark> {
    let from = at + skip;
    let mut right = Vec::new();
    for m in marks.iter() {
        if m.end > from {
            right.push(Mark {
                start: m.start.max(from) - from,
                end: m.end - from,
                kind: m.kind,
                color: m.color.clone(),
            });
        }
    }
    for m in marks.iter_mut() {
        m.end = m.end.min(at);
    }
    marks.retain(|m| m.start < m.end);
    right.retain(|m| m.start < m.end);
    right
}

/// Une las marcas de un renglón que se pega al final de otro de `left_len`
/// bytes.
pub fn join(left: &mut Vec<Mark>, left_len: usize, right: &[Mark]) {
    for m in right {
        left.push(Mark {
            start: m.start + left_len,
            end: m.end + left_len,
            kind: m.kind,
            color: m.color.clone(),
        });
    }
    left.sort_by_key(|m| (m.start, m.end));
}

/// ¿Todo el rango `a..b` está cubierto por una marca de tipo `kind`?
pub fn has_range(marks: &[Mark], a: usize, b: usize, kind: MarkKind) -> bool {
    if a >= b {
        return false;
    }
    let mut covered = a;
    let mut relevant: Vec<(usize, usize)> = marks
        .iter()
        .filter(|m| m.kind == kind && m.end > a && m.start < b)
        .map(|m| (m.start.max(a), m.end.min(b)))
        .collect();
    relevant.sort_unstable();
    for (s, e) in relevant {
        if s > covered {
            return false;
        }
        covered = covered.max(e);
        if covered >= b {
            return true;
        }
    }
    covered >= b
}

/// Activa o desactiva un estilo booleano (`Bold`, `Italic`, `Underline`,
/// `Strike`, `Code`) sobre `a..b`. Devuelve `true` si quedó activado.
pub fn toggle(marks: &mut Vec<Mark>, a: usize, b: usize, kind: MarkKind) -> bool {
    if a >= b {
        return false;
    }
    if has_range(marks, a, b, kind) {
        set(marks, a, b, kind, None);
        false
    } else {
        set(marks, a, b, kind, Some(""));
        true
    }
}

/// Pinta `a..b` con `color` (`None` = quita esa marca): lo que ya tenía otra
/// marca del mismo tipo se reemplaza.
pub fn set(marks: &mut Vec<Mark>, a: usize, b: usize, kind: MarkKind, color: Option<&str>) {
    if a >= b {
        return;
    }
    let mut out = Vec::new();
    for m in marks.drain(..) {
        if m.kind != kind || m.end <= a || m.start >= b {
            out.push(m);
            continue;
        }
        // Lo que sobra a los lados de la selección conserva su estilo.
        if m.start < a {
            out.push(Mark {
                end: a,
                ..m.clone()
            });
        }
        if m.end > b {
            out.push(Mark {
                start: b,
                ..m.clone()
            });
        }
    }
    if let Some(color) = color {
        out.push(Mark {
            start: a,
            end: b,
            kind,
            color: color.to_string(),
        });
    }
    out.sort_by_key(|m| (m.start, m.end));
    // Vecinas del mismo tipo y color: una sola.
    let mut merged: Vec<Mark> = Vec::new();
    for m in out {
        if let Some(last) = merged
            .iter_mut()
            .rev()
            .find(|l| l.kind == m.kind && l.color == m.color && l.end >= m.start)
        {
            last.end = last.end.max(m.end);
            continue;
        }
        merged.push(m);
    }
    merged.sort_by_key(|m| (m.start, m.end));
    *marks = merged;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(start: usize, end: usize, kind: MarkKind, color: &str) -> Mark {
        Mark {
            start,
            end,
            kind,
            color: color.into(),
        }
    }

    #[test]
    fn sacar_y_poner_marcas() {
        let (t, m) =
            extract("Hola <font color=\"rojo\">mundo</font> y <mark color=\"amarillo\">más</mark>");
        assert_eq!(t, "Hola mundo y más");
        assert_eq!(
            m,
            vec![
                mk(5, 10, MarkKind::Color, "rojo"),
                mk(13, 17, MarkKind::Highlight, "amarillo")
            ]
        );
        assert_eq!(
            apply(&t, &m),
            "Hola <font color=\"rojo\">mundo</font> y <mark color=\"amarillo\">más</mark>"
        );
        // El "subrayado de color" de antes pasa a resaltador.
        let (t, m) = extract("a <u><font color=\"verde\">b</font></u> c");
        assert_eq!(t, "a b c");
        assert_eq!(m, vec![mk(2, 3, MarkKind::Highlight, "verde")]);
        // Subrayado normal también sale del texto para editarlo sin etiquetas.
        let (t, m) = extract("hola <u>subrayado</u>!");
        assert_eq!(t, "hola subrayado!");
        assert_eq!(m, vec![mk(5, 14, MarkKind::Underline, "")]);
        assert_eq!(apply(&t, &m), "hola <u>subrayado</u>!");
    }

    #[test]
    fn estilos_markdown_sin_simbolos_y_roundtrip() {
        let sample = "a **neg** *cur* ~~tach~~ `cod` ***ambos*** y [web](https://a.b/x*y) 2 * 3";
        let (t, m) = extract(sample);
        assert_eq!(t, "a neg cur tach cod ambos y [web](https://a.b/x*y) 2 * 3");
        assert_eq!(apply(&t, &m), sample);
    }

    #[test]
    fn toggle_pone_y_quita_estilos() {
        let mut m = Vec::new();
        assert!(toggle(&mut m, 0, 4, MarkKind::Underline));
        assert_eq!(apply("hola mundo", &m), "<u>hola</u> mundo");
        assert!(toggle(&mut m, 0, 4, MarkKind::Bold));
        assert_eq!(apply("hola mundo", &m), "<u>**hola**</u> mundo");
        assert!(!toggle(&mut m, 0, 4, MarkKind::Underline));
        assert_eq!(apply("hola mundo", &m), "**hola** mundo");
    }

    #[test]
    fn marcas_cruzadas_quedan_bien_anidadas() {
        let m = vec![
            mk(0, 6, MarkKind::Highlight, "amarillo"),
            mk(3, 9, MarkKind::Color, "rojo"),
        ];
        let s = apply("abcdefghi", &m);
        assert_eq!(
            s,
            "<mark color=\"amarillo\">abc<font color=\"rojo\">def</font></mark><font color=\"rojo\">ghi</font>"
        );
        let (t, back) = extract(&s);
        assert_eq!(t, "abcdefghi");
        assert!(
            back.iter()
                .any(|x| x.kind == MarkKind::Highlight && x.start == 0 && x.end == 6)
        );
    }

    #[test]
    fn escribir_mueve_las_marcas() {
        // "Hola mundo" con "mundo" en rojo.
        let base = vec![mk(5, 10, MarkKind::Color, "rojo")];
        // Escribir al inicio: se corre.
        let mut m = base.clone();
        shift(&mut m, "Hola mundo", "¡Hola mundo");
        assert_eq!((m[0].start, m[0].end), (7, 12));
        // Escribir al final de la marca: la continúa.
        let mut m = base.clone();
        shift(&mut m, "Hola mundo", "Hola mundos");
        assert_eq!((m[0].start, m[0].end), (5, 11));
        // Escribir justo antes de la marca: no la toma.
        let mut m = base.clone();
        shift(&mut m, "Hola mundo", "Hola Xmundo");
        assert_eq!((m[0].start, m[0].end), (6, 11));
        // Borrar dentro: se achica.
        let mut m = base.clone();
        shift(&mut m, "Hola mundo", "Hola mdo");
        assert_eq!((m[0].start, m[0].end), (5, 8));
        // Borrar todo lo marcado: desaparece.
        let mut m = base.clone();
        shift(&mut m, "Hola mundo", "Hola ");
        assert!(m.is_empty());
    }

    #[test]
    fn partir_unir_y_pintar() {
        let mut m = vec![mk(2, 8, MarkKind::Highlight, "amarillo")];
        let right = split(&mut m, 5, 0);
        assert_eq!((m[0].start, m[0].end), (2, 5));
        assert_eq!((right[0].start, right[0].end), (0, 3));
        join(&mut m, 5, &right);
        assert_eq!(m.len(), 2);
        let mut m = vec![mk(0, 10, MarkKind::Color, "rojo")];
        set(&mut m, 3, 6, MarkKind::Color, Some("azul"));
        assert_eq!(
            m,
            vec![
                mk(0, 3, MarkKind::Color, "rojo"),
                mk(3, 6, MarkKind::Color, "azul"),
                mk(6, 10, MarkKind::Color, "rojo")
            ]
        );
        set(&mut m, 0, 10, MarkKind::Color, None);
        assert!(m.is_empty());
        // El resaltador no toca el color de la letra.
        let mut m = vec![mk(0, 4, MarkKind::Color, "rojo")];
        set(&mut m, 0, 4, MarkKind::Highlight, Some("amarillo"));
        assert_eq!(m.len(), 2);
    }
}
