//! Una nota es una lista de **bloques**: cada párrafo, título, elemento de
//! lista, cita, bloque de código, separador o imagen es uno.
//!
//! En disco la nota es Markdown normal (se puede abrir con cualquier editor).
//! [`parse`] lo convierte en bloques y [`serialize`] hace lo contrario, de
//! modo que abrir y guardar una nota no cambia lo que escribiste.
//!
//! Dentro de cada bloque el texto lleva el formato en línea de Markdown tal
//! cual (`**negrita**`, `_cursiva_`, `~~tachado~~`, `` `código` ``,
//! `[enlace](url)`, `<u>subrayado</u>`); el editor lo muestra con formato
//! cuando el bloque no se está editando.

/// Qué es un bloque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Paragraph,
    Heading1,
    Heading2,
    Heading3,
    Bullet,
    Numbered,
    Task,
    Quote,
    Code,
    Divider,
    Image,
}

impl Kind {
    /// Nombre corto que usa la interfaz (`ui/notes.slint`).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Paragraph => "p",
            Kind::Heading1 => "h1",
            Kind::Heading2 => "h2",
            Kind::Heading3 => "h3",
            Kind::Bullet => "bullet",
            Kind::Numbered => "number",
            Kind::Task => "task",
            Kind::Quote => "quote",
            Kind::Code => "code",
            Kind::Divider => "divider",
            Kind::Image => "image",
        }
    }

    pub fn from_name(name: &str) -> Kind {
        match name {
            "h1" => Kind::Heading1,
            "h2" => Kind::Heading2,
            "h3" => Kind::Heading3,
            "bullet" => Kind::Bullet,
            "number" => Kind::Numbered,
            "task" => Kind::Task,
            "quote" => Kind::Quote,
            "code" => Kind::Code,
            "divider" => Kind::Divider,
            "image" => Kind::Image,
            _ => Kind::Paragraph,
        }
    }

    /// Elementos de lista: se pueden sangrar y Enter crea otro igual.
    pub fn is_list(self) -> bool {
        matches!(self, Kind::Bullet | Kind::Numbered | Kind::Task)
    }

    /// Bloques con texto que se edita (no el separador ni la imagen).
    pub fn has_text(self) -> bool {
        !matches!(self, Kind::Divider | Kind::Image)
    }
}

/// Un bloque de la nota.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Block {
    pub kind: Kind,
    /// El texto con su formato en línea. En una imagen es el texto
    /// alternativo; en el código, las líneas separadas por `\n`.
    pub text: String,
    /// Nivel de sangría de un elemento de lista (0 = sin sangría).
    pub indent: u8,
    /// Tarea hecha (`- [x]`).
    pub checked: bool,
    /// Lenguaje de un bloque de código (lo que va después de ```).
    pub lang: String,
    /// Ruta o URL de una imagen.
    pub src: String,
    /// Color de letra y resaltador (fuera del texto: no se ven etiquetas al
    /// escribir). Ver [`crate::marks`].
    pub marks: Vec<crate::marks::Mark>,
}

impl Block {
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            ..Default::default()
        }
    }

    pub fn paragraph(text: impl Into<String>) -> Self {
        Self::new(Kind::Paragraph, text)
    }

    /// Cambia el texto y corre las marcas de color con él.
    pub fn set_text(&mut self, new: impl Into<String>) {
        let new = new.into();
        crate::marks::shift(&mut self.marks, &self.text, &new);
        self.text = new;
    }

    pub fn image(src: impl Into<String>, alt: impl Into<String>) -> Self {
        Self {
            kind: Kind::Image,
            text: alt.into(),
            src: src.into(),
            ..Default::default()
        }
    }
}

/// Sangría máxima de las listas.
pub const MAX_INDENT: u8 = 6;

// ---------------------------------------------------------------------------
// Leer Markdown
// ---------------------------------------------------------------------------

/// Una línea de Markdown como bloque (sin los bloques de código, que ocupan
/// varias líneas). `spaces` son los espacios al inicio.
struct Line {
    block: Block,
    spaces: usize,
    /// Ancho de la marca de lista (`- ` = 2, `1. ` = 3), para calcular la
    /// sangría de los hijos.
    marker: usize,
}

fn leading_spaces(line: &str) -> usize {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// `1. ` o `12) ` al inicio: devuelve el ancho de la marca.
fn number_marker(rest: &str) -> Option<usize> {
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let after = &rest[digits..];
    let mut chars = after.chars();
    match chars.next() {
        Some('.') | Some(')') => {}
        _ => return None,
    }
    match chars.next() {
        None => Some(digits + 1),
        Some(' ') => Some(digits + 2),
        _ => None,
    }
}

/// `![alt](src)` ocupando toda la línea.
fn image_of(rest: &str) -> Option<(String, String)> {
    let inner = rest.trim_end().strip_prefix("![")?.strip_suffix(')')?;
    let (alt, src) = inner.split_once("](")?;
    if src.contains(['(', ')']) || alt.contains(']') {
        return None;
    }
    // `![](ruta "título")`: el título no se usa.
    let src = src.split(" \"").next().unwrap_or(src).trim();
    Some((alt.to_string(), src.to_string()))
}

fn parse_line(line: &str) -> Line {
    let spaces = leading_spaces(line);
    let rest = line.trim_start();
    let make = |kind: Kind, text: &str, marker: usize| Line {
        block: Block::new(kind, text),
        spaces,
        marker,
    };

    // Un párrafo que empieza con algo que parece una marca se guarda escapado.
    if let Some(escaped) = rest.strip_prefix('\\')
        && looks_like_block(escaped)
    {
        return make(Kind::Paragraph, escaped, 0);
    }
    for (marker, kind) in [
        ("### ", Kind::Heading3),
        ("## ", Kind::Heading2),
        ("# ", Kind::Heading1),
    ] {
        if let Some(text) = rest.strip_prefix(marker) {
            return make(kind, text.trim_start_matches('#').trim_start(), 0);
        }
    }
    if rest.starts_with("#### ") || rest.starts_with("##### ") || rest.starts_with("###### ") {
        let text = rest.trim_start_matches('#').trim_start();
        return make(Kind::Heading3, text, 0);
    }
    let trimmed = rest.trim_end();
    if trimmed.len() >= 3
        && (trimmed.chars().all(|c| c == '-')
            || trimmed.chars().all(|c| c == '*')
            || trimmed.chars().all(|c| c == '_'))
    {
        return make(Kind::Divider, "", 0);
    }
    if let Some(text) = rest.strip_prefix('>') {
        return make(Kind::Quote, text.strip_prefix(' ').unwrap_or(text), 0);
    }
    for bullet in ["- ", "* ", "+ "] {
        if let Some(after) = rest.strip_prefix(bullet) {
            for (mark, checked) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
                if let Some(text) = after.strip_prefix(mark)
                    && (text.is_empty() || text.starts_with(' '))
                {
                    let mut l = make(Kind::Task, text.strip_prefix(' ').unwrap_or(text), 2);
                    l.block.checked = checked;
                    return l;
                }
            }
            return make(Kind::Bullet, after, 2);
        }
    }
    if matches!(trimmed, "-" | "*" | "+") {
        return make(Kind::Bullet, "", 2);
    }
    if let Some(width) = number_marker(rest) {
        let text = rest.get(width..).unwrap_or("");
        return make(Kind::Numbered, text, width);
    }
    if let Some((alt, src)) = image_of(rest) {
        let mut l = make(Kind::Image, "", 0);
        l.block = Block::image(src, alt);
        return l;
    }
    make(Kind::Paragraph, rest, 0)
}

/// ¿Este texto, puesto al inicio de una línea, se leería como otro bloque?
/// (Entonces un párrafo con ese texto se guarda con `\` delante.)
pub fn looks_like_block(text: &str) -> bool {
    let rest = text.trim_start();
    rest.starts_with("```") || rest.starts_with("~~~") || {
        let line = parse_line(text);
        line.block.kind != Kind::Paragraph
    }
}

/// Convierte Markdown en bloques.
///
/// Cada línea es un bloque (salvo los bloques de código). Entre dos bloques va
/// una línea en blanco; las líneas en blanco de más son párrafos vacíos (los
/// renglones vacíos que dejaste con Enter).
pub fn parse(markdown: &str) -> Vec<Block> {
    let mut blocks = parse_raw(markdown);
    for b in &mut blocks {
        if b.kind.has_text() && b.kind != Kind::Code {
            let (text, marks) = crate::marks::extract(&b.text);
            b.text = text;
            b.marks = marks;
        }
    }
    blocks
}

fn parse_raw(markdown: &str) -> Vec<Block> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut out: Vec<Block> = Vec::new();
    // Columnas donde empieza el texto de los elementos de lista abiertos, para
    // saber el nivel de sangría de cada uno.
    let mut list_stack: Vec<usize> = Vec::new();
    let mut blanks = 0usize;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            blanks += 1;
            i += 1;
            continue;
        }
        let empties = if out.is_empty() {
            blanks / 2
        } else {
            blanks.saturating_sub(1) / 2
        };
        out.extend((0..empties).map(|_| Block::paragraph("")));
        if empties > 0 {
            list_stack.clear();
        }
        blanks = 0;

        let rest = line.trim_start();
        if let Some(fence) = ["```", "~~~"].into_iter().find(|f| rest.starts_with(f)) {
            let lang = rest[fence.len()..].trim().to_string();
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                code.push(lines[i]);
                i += 1;
            }
            i += 1; // la valla de cierre
            out.push(Block {
                kind: Kind::Code,
                text: code.join("\n"),
                lang,
                ..Default::default()
            });
            list_stack.clear();
            continue;
        }

        let Line {
            mut block,
            spaces,
            marker,
        } = parse_line(line);
        if block.kind.is_list() {
            while list_stack.last().is_some_and(|&col| spaces < col) {
                list_stack.pop();
            }
            block.indent = (list_stack.len() as u8).min(MAX_INDENT);
            list_stack.push(spaces + marker);
        } else {
            list_stack.clear();
        }
        out.push(block);
        i += 1;
    }
    // Renglones vacíos al final (el archivo termina con un salto de línea).
    out.extend((0..blanks / 2).map(|_| Block::paragraph("")));
    out
}

// ---------------------------------------------------------------------------
// Escribir Markdown
// ---------------------------------------------------------------------------

/// El número de cada elemento de lista numerada (0 en los demás bloques).
/// Cuenta por nivel de sangría y vuelve a empezar después de otro bloque.
pub fn numbers(blocks: &[Block]) -> Vec<u32> {
    let mut counters = [0u32; MAX_INDENT as usize + 1];
    blocks
        .iter()
        .map(|b| {
            let level = b.indent.min(MAX_INDENT) as usize;
            if !b.kind.is_list() {
                counters = [0; MAX_INDENT as usize + 1];
                return 0;
            }
            for c in counters.iter_mut().skip(level + 1) {
                *c = 0;
            }
            if b.kind == Kind::Numbered {
                counters[level] += 1;
                counters[level]
            } else {
                counters[level] = 0;
                0
            }
        })
        .collect()
}

/// Convierte bloques en Markdown (sin salto de línea final).
pub fn serialize(blocks: &[Block]) -> String {
    let numbers = numbers(blocks);
    let mut out = String::new();
    // Columna del texto de cada nivel de lista abierto.
    let mut cols: Vec<usize> = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        let tagged;
        let block = if block.marks.is_empty() || block.kind == Kind::Code {
            block
        } else {
            tagged = Block {
                text: crate::marks::apply(&block.text, &block.marks),
                marks: Vec::new(),
                ..block.clone()
            };
            &tagged
        };
        if i > 0 {
            let prev = &blocks[i - 1];
            out.push_str(if prev.kind.is_list() && block.kind.is_list() {
                "\n"
            } else {
                "\n\n"
            });
        }
        if !block.kind.is_list() {
            cols.clear();
        }
        match block.kind {
            Kind::Paragraph => {
                if looks_like_block(&block.text) {
                    out.push('\\');
                }
                out.push_str(block.text.trim_start());
            }
            Kind::Heading1 => push_prefixed(&mut out, "# ", &block.text),
            Kind::Heading2 => push_prefixed(&mut out, "## ", &block.text),
            Kind::Heading3 => push_prefixed(&mut out, "### ", &block.text),
            Kind::Quote => push_prefixed(&mut out, "> ", &block.text),
            Kind::Bullet | Kind::Numbered | Kind::Task => {
                let level = (block.indent as usize).min(cols.len());
                cols.truncate(level);
                let spaces = cols.last().copied().unwrap_or(0);
                let marker = match block.kind {
                    Kind::Numbered => format!("{}. ", numbers[i].max(1)),
                    _ => "- ".to_string(),
                };
                cols.push(spaces + marker.len());
                out.extend(std::iter::repeat_n(' ', spaces));
                out.push_str(&marker);
                if block.kind == Kind::Task {
                    out.push_str(if block.checked { "[x] " } else { "[ ] " });
                }
                out.push_str(&block.text);
            }
            Kind::Code => {
                out.push_str("```");
                out.push_str(&block.lang);
                out.push('\n');
                if !block.text.is_empty() {
                    out.push_str(&block.text);
                    out.push('\n');
                }
                out.push_str("```");
            }
            Kind::Divider => out.push_str("---"),
            Kind::Image => {
                out.push_str("![");
                out.push_str(&block.text);
                out.push_str("](");
                out.push_str(&block.src);
                out.push(')');
            }
        }
    }
    out
}

fn push_prefixed(out: &mut String, prefix: &str, text: &str) {
    out.push_str(prefix);
    out.push_str(text);
}

// ---------------------------------------------------------------------------
// Texto plano y formato para mostrar
// ---------------------------------------------------------------------------

/// El texto de un bloque listo para `StyledText` de Slint: escapa lo que
/// Markdown leería como otro bloque (un párrafo que empieza con «1. »).
pub fn display_markdown(text: &str) -> String {
    let text = text.trim_start();
    if !looks_like_block(text) {
        return text.to_string();
    }
    // En «12. algo» el escape va antes del punto; en lo demás, al inicio.
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        format!("{}\\{}", &text[..digits], &text[digits..])
    } else {
        format!("\\{text}")
    }
}

/// El texto sin las marcas de formato (`**hola**` → `hola`).
pub fn plain(text: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser};
    let source = display_markdown(text);
    let mut out = String::with_capacity(source.len());
    for event in Parser::new_ext(&source, Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Text(t) | Event::Code(t) => out.push_str(&t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    out
}

/// El título de la nota: el texto del primer bloque que tenga algo.
pub fn title(blocks: &[Block]) -> String {
    blocks
        .iter()
        .filter(|b| b.kind.has_text())
        .map(|b| {
            if b.kind == Kind::Code {
                b.text.lines().next().unwrap_or("").trim().to_string()
            } else {
                plain(&b.text).trim().to_string()
            }
        })
        .find(|t| !t.is_empty())
        .map(|t| truncate(&t, 80))
        .unwrap_or_default()
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// Cuántos caracteres tiene la nota (sin contar las marcas de formato).
pub fn char_count(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|b| match b.kind {
            Kind::Code => b.text.chars().count(),
            Kind::Divider | Kind::Image => 0,
            _ => plain(&b.text).chars().count(),
        })
        .sum()
}

/// La nota como texto plano (para «Copiar como texto»).
pub fn plain_text(blocks: &[Block]) -> String {
    let numbers = numbers(blocks);
    let mut lines = Vec::with_capacity(blocks.len());
    for (i, b) in blocks.iter().enumerate() {
        let pad = "  ".repeat(b.indent as usize);
        let line = match b.kind {
            Kind::Bullet => format!("{pad}• {}", plain(&b.text)),
            Kind::Numbered => format!("{pad}{}. {}", numbers[i], plain(&b.text)),
            Kind::Task => format!(
                "{pad}{} {}",
                if b.checked { "☑" } else { "☐" },
                plain(&b.text)
            ),
            Kind::Code => b.text.clone(),
            Kind::Divider => "———".to_string(),
            Kind::Image => continue,
            _ => plain(&b.text),
        };
        lines.push(line);
    }
    lines.join("\n")
}

// ---------------------------------------------------------------------------
// Edición
// ---------------------------------------------------------------------------

/// Atajo de Markdown escrito al inicio de un párrafo (`# `, `- `, `1. `,
/// `[] `, `> `, ```` ``` ````, `---`): el tipo de bloque, cuántos bytes de la
/// marca quitar y si la tarea va marcada. Solo cuenta si el cursor quedó justo
/// después de la marca (`cursor`), o sea, si se acaba de escribir.
pub fn shortcut(text: &str, cursor: usize) -> Option<(Kind, usize, bool)> {
    let found = shortcut_marker(text)?;
    (found.1 == cursor).then_some(found)
}

fn shortcut_marker(text: &str) -> Option<(Kind, usize, bool)> {
    const MARKS: [(&str, Kind, bool); 15] = [
        ("# ", Kind::Heading1, false),
        ("## ", Kind::Heading2, false),
        ("### ", Kind::Heading3, false),
        ("- [ ] ", Kind::Task, false),
        ("- [x] ", Kind::Task, true),
        ("[ ] ", Kind::Task, false),
        ("[] ", Kind::Task, false),
        ("[x] ", Kind::Task, true),
        ("- ", Kind::Bullet, false),
        ("* ", Kind::Bullet, false),
        ("+ ", Kind::Bullet, false),
        ("> ", Kind::Quote, false),
        ("```", Kind::Code, false),
        ("~~~", Kind::Code, false),
        ("---", Kind::Divider, false),
    ];
    // La marca más larga primero ("- [ ] " antes que "- ").
    let mut best: Option<(Kind, usize, bool)> = None;
    for (mark, kind, checked) in MARKS {
        if text.starts_with(mark) && best.is_none_or(|(_, len, _)| mark.len() > len) {
            best = Some((kind, mark.len(), checked));
        }
    }
    if let Some(width) = number_marker(text)
        && text[..width].ends_with(' ')
    {
        return Some((Kind::Numbered, width, false));
    }
    best
}

/// Ajusta un desplazamiento en bytes al límite de carácter anterior.
pub fn floor_char(text: &str, offset: usize) -> usize {
    let mut i = offset.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Pone o quita marcas alrededor de la selección (`**` para negrita,
/// `<u>`/`</u>` para subrayado...). Devuelve el texto nuevo y la selección
/// nueva (ancla, cursor), en bytes.
pub fn toggle_wrap(
    text: &str,
    anchor: usize,
    cursor: usize,
    open: &str,
    close: &str,
) -> (String, usize, usize) {
    let a = floor_char(text, anchor.min(cursor));
    let b = floor_char(text, anchor.max(cursor));
    let selected = &text[a..b];
    // Ya está envuelta por fuera: **[sel]**
    if a >= open.len()
        && text[..a].ends_with(open)
        && text[b..].starts_with(close)
        && !(open == "*" && text[..a].ends_with("**") && !text[..a].ends_with("***"))
    {
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..a - open.len()]);
        out.push_str(selected);
        out.push_str(&text[b + close.len()..]);
        let start = a - open.len();
        return (out, start, start + selected.len());
    }
    // La selección incluye las marcas: [**sel**]
    if selected.len() >= open.len() + close.len()
        && selected.starts_with(open)
        && selected.ends_with(close)
    {
        let inner = &selected[open.len()..selected.len() - close.len()];
        let out = format!("{}{inner}{}", &text[..a], &text[b..]);
        return (out, a, a + inner.len());
    }
    let out = format!("{}{open}{selected}{close}{}", &text[..a], &text[b..]);
    let start = a + open.len();
    (out, start, start + selected.len())
}

// ---------------------------------------------------------------------------
// Color del texto
// ---------------------------------------------------------------------------

/// Los colores del texto: (id que se guarda, nombre). En el archivo queda
/// `<font color="rojo">…</font>` (Markdown con HTML, se lee en cualquier
/// editor); al mostrarlo, [`resolve_colors`] pone el tono del tema.
pub const COLORS: &[(&str, &str)] = &[
    ("rojo", "Rojo"),
    ("naranja", "Naranja"),
    ("amarillo", "Amarillo"),
    ("verde", "Verde"),
    ("azul", "Azul"),
    ("morado", "Morado"),
    ("rosa", "Rosa"),
    ("gris", "Gris"),
];

/// El tono de un color para el tema: más claros y vivos sobre fondo oscuro,
/// más oscuros sobre fondo claro (para que se lean en los dos).
pub fn color_hex(id: &str, dark: bool) -> Option<&'static str> {
    let (on_dark, on_light) = match id {
        "rojo" => ("#ff6b6b", "#d62828"),
        "naranja" => ("#ffa94d", "#d9480f"),
        "amarillo" => ("#ffd43b", "#a07800"),
        "verde" => ("#69db7c", "#2b8a3e"),
        "azul" => ("#4dabf7", "#1864ab"),
        "morado" => ("#b197fc", "#6741d9"),
        "rosa" => ("#f783ac", "#c2255c"),
        "gris" => ("#adb5bd", "#6c757d"),
        _ => return None,
    };
    Some(if dark { on_dark } else { on_light })
}

/// Cambia los nombres de color (`color="rojo"`) por su tono en el tema.
pub fn resolve_colors(md: &str, dark: bool) -> String {
    if !md.contains("<font") {
        return md.to_string();
    }
    let mut out = md.to_string();
    for (id, _) in COLORS {
        if let Some(hex) = color_hex(id, dark) {
            out = out.replace(&format!("color=\"{id}\""), &format!("color=\"{hex}\""));
        }
    }
    out
}

/// El tono del resaltador para el tema (con transparencia sobre fondo
/// oscuro, para que la letra se siga leyendo): (r, g, b, a).
pub fn highlight_rgba(id: &str, dark: bool) -> (u8, u8, u8, u8) {
    if dark {
        match id {
            "rojo" => (255, 107, 107, 80),
            "naranja" => (255, 169, 77, 90),
            "verde" => (105, 219, 124, 80),
            "azul" => (77, 171, 247, 85),
            "morado" => (177, 151, 252, 90),
            "rosa" => (247, 131, 172, 85),
            "gris" => (173, 181, 189, 75),
            _ => (255, 212, 59, 95),
        }
    } else {
        match id {
            "rojo" => (255, 201, 201, 255),
            "naranja" => (255, 216, 168, 255),
            "verde" => (178, 242, 187, 255),
            "azul" => (165, 216, 255, 255),
            "morado" => (208, 191, 255, 255),
            "rosa" => (252, 194, 215, 255),
            "gris" => (222, 226, 230, 255),
            _ => (255, 236, 153, 255),
        }
    }
}

/// Lo que se ve de un bloque cuando no se edita (sin `**`, `[ ](…)`…) y,
/// para cada byte del texto, dónde queda en eso. Sirve para dibujar el
/// resaltador detrás del texto con formato.
pub fn view_map(text: &str) -> (String, Vec<usize>) {
    use pulldown_cmark::{Event, Options, Parser};
    let trimmed = text.trim_start();
    let lead = text.len() - trimmed.len();
    let md = display_markdown(text);
    // display_markdown pudo agregar un "\" (en `extra`).
    let extra = (md.len() > trimmed.len()).then(|| {
        md.bytes()
            .zip(trimmed.bytes())
            .position(|(a, b)| a != b)
            .unwrap_or(trimmed.len())
    });
    let to_raw = |p: usize| {
        lead + if extra.is_some_and(|e| p > e) {
            p - 1
        } else {
            p
        }
    };
    let mut plain = String::with_capacity(text.len());
    // (desde, hasta en el texto; dónde empieza en lo que se ve; ¿mismo largo?)
    let mut segments: Vec<(usize, usize, usize, bool)> = Vec::new();
    for (event, range) in Parser::new_ext(&md, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
        match event {
            Event::Text(t) | Event::Code(t) => {
                let src = &md[range.clone()];
                // En `código` el texto va sin las comillas invertidas.
                let (start, same) = match src.find(&*t) {
                    Some(off) => (range.start + off, true),
                    None => (range.start, false),
                };
                let end = if same { start + t.len() } else { range.end };
                segments.push((to_raw(start), to_raw(end), plain.len(), same));
                plain.push_str(&t);
            }
            Event::SoftBreak | Event::HardBreak => plain.push('\n'),
            _ => {}
        }
    }
    let mut map = vec![plain.len(); text.len() + 1];
    let mut next_plain = plain.len();
    // De atrás para adelante: lo que no se ve (marcas de formato) toma el
    // lugar del texto visible que sigue.
    let mut seg = segments.len();
    for x in (0..=text.len()).rev() {
        while seg > 0 && segments[seg - 1].0 > x {
            seg -= 1;
            next_plain = segments[seg].2;
        }
        let pos = match segments.get(seg.wrapping_sub(1)) {
            Some(&(a, b, p, same)) if x >= a && x < b => {
                if same {
                    p + (x - a)
                } else {
                    p
                }
            }
            Some(&(_, b, p, same)) if x == b && seg > 0 => {
                if same {
                    p + (b - segments[seg - 1].0)
                } else {
                    p
                }
            }
            _ => next_plain,
        };
        map[x] = pos.min(plain.len());
    }
    (plain, map)
}

/// Convierte la selección en un enlace `[texto](url)`. Sin selección inserta
/// `[](url)`. Deja seleccionado lo que falta escribir: la URL si no se dio, o
/// el texto si no había.
pub fn insert_link(
    text: &str,
    anchor: usize,
    cursor: usize,
    url: Option<&str>,
) -> (String, usize, usize) {
    let a = floor_char(text, anchor.min(cursor));
    let b = floor_char(text, anchor.max(cursor));
    let selected = &text[a..b];
    let label = if selected.is_empty() {
        vermar_core::t("texto", "text")
    } else {
        selected
    };
    let url_text = url.unwrap_or("url");
    let out = format!("{}[{label}]({url_text}){}", &text[..a], &text[b..]);
    if url.is_none() {
        // Seleccionar "url" para escribir encima.
        let start = a + 1 + label.len() + 2;
        (out, start, start + url_text.len())
    } else {
        let start = a + 1;
        (out, start, start + label.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_marcas_se_guardan_y_se_leen() {
        let md = "Hola <font color=\"rojo\">mundo</font>\n\n- <mark color=\"amarillo\">tarea</mark> lista";
        let blocks = parse(md);
        assert_eq!(blocks[0].text, "Hola mundo");
        assert_eq!(blocks[0].marks.len(), 1);
        assert_eq!(blocks[1].text, "tarea lista");
        assert_eq!(serialize(&blocks), md);
    }

    #[test]
    fn lo_que_se_ve_sin_formato() {
        let (plain, map) = view_map("Hola **mundo** y `x`");
        assert_eq!(plain, "Hola mundo y x");
        // "mundo" empieza en el byte 7 del texto (después de "**").
        assert_eq!(map[7], 5);
        assert_eq!(map[12], 10);
        assert_eq!(map[18], 13);
    }

    #[test]
    fn colores_segun_el_tema() {
        let md = "<font color=\"rojo\">a</font>";
        assert_eq!(resolve_colors(md, true), "<font color=\"#ff6b6b\">a</font>");
        assert_eq!(
            resolve_colors(md, false),
            "<font color=\"#d62828\">a</font>"
        );
    }

    fn roundtrip(md: &str) {
        let blocks = parse(md);
        assert_eq!(serialize(&blocks), md, "bloques: {blocks:#?}");
    }

    #[test]
    fn roundtrip_basico() {
        roundtrip("# Título\n\nUn párrafo con **negrita**.\n\n- uno\n- dos\n  - hijo\n- tres");
        roundtrip("1. a\n2. b\n   1. b.1\n3. c");
        roundtrip("- [ ] pendiente\n- [x] hecha");
        roundtrip("> una cita\n\n---\n\n![logo](assets/a.png)");
        roundtrip("```rust\nfn main() {}\n\n// fin\n```\n\nDespués");
    }

    #[test]
    fn renglones_vacios() {
        let blocks = vec![
            Block::paragraph("a"),
            Block::paragraph(""),
            Block::paragraph(""),
            Block::paragraph("b"),
            Block::paragraph(""),
        ];
        let md = serialize(&blocks);
        assert_eq!(parse(&format!("{md}\n")), blocks);
        let blocks = vec![Block::paragraph(""), Block::paragraph("a")];
        assert_eq!(parse(&format!("{}\n", serialize(&blocks))), blocks);
    }

    #[test]
    fn parrafo_que_parece_marca() {
        let blocks = vec![
            Block::paragraph("1. no es lista"),
            Block::paragraph("# tampoco"),
        ];
        let md = serialize(&blocks);
        assert_eq!(md, "\\1. no es lista\n\n\\# tampoco");
        assert_eq!(parse(&md), blocks);
        assert_eq!(display_markdown("1. no es lista"), "1\\. no es lista");
    }

    #[test]
    fn sangria_de_listas() {
        let blocks = parse("- a\n  - b\n    - c\n- d\n1. x\n   - y");
        let indents: Vec<u8> = blocks.iter().map(|b| b.indent).collect();
        assert_eq!(indents, [0, 1, 2, 0, 0, 1]);
    }

    #[test]
    fn numeracion() {
        let mut blocks = parse("1. a\n1. b\n   1. b1\n   1. b2\n1. c\n\nx\n\n1. otra");
        assert_eq!(numbers(&blocks), [1, 2, 1, 2, 3, 0, 1]);
        blocks[1].kind = Kind::Bullet;
        assert_eq!(numbers(&blocks)[4], 1);
    }

    #[test]
    fn titulo_y_conteo() {
        let blocks = parse("\n\n## **Mi** nota\n\nhola _mundo_");
        assert_eq!(title(&blocks), "Mi nota");
        assert_eq!(char_count(&blocks), "Mi nota".len() + "hola mundo".len());
        assert_eq!(
            plain("[sitio](https://x.com) y `code` <u>sub</u>"),
            "sitio y code sub"
        );
    }

    #[test]
    fn atajos() {
        assert_eq!(shortcut("# ", 2), Some((Kind::Heading1, 2, false)));
        assert_eq!(shortcut("- [ ] tarea", 6), Some((Kind::Task, 6, false)));
        assert_eq!(shortcut("- [ ] tarea", 2), None);
        assert_eq!(shortcut("12. algo", 4), Some((Kind::Numbered, 4, false)));
        assert_eq!(shortcut("```", 3), Some((Kind::Code, 3, false)));
        assert_eq!(shortcut("hola", 4), None);
    }

    #[test]
    fn envolver() {
        assert_eq!(
            toggle_wrap("hola mundo", 5, 10, "**", "**"),
            ("hola **mundo**".into(), 7, 12)
        );
        assert_eq!(
            toggle_wrap("hola **mundo**", 7, 12, "**", "**"),
            ("hola mundo".into(), 5, 10)
        );
        assert_eq!(
            toggle_wrap("hola **mundo**", 5, 14, "**", "**"),
            ("hola mundo".into(), 5, 10)
        );
        assert_eq!(toggle_wrap("ab", 1, 1, "_", "_"), ("a__b".into(), 2, 2));
        // Cursiva dentro de negrita: no confunde * con **.
        assert_eq!(toggle_wrap("**x**", 2, 3, "*", "*").0, "***x***");
    }

    #[test]
    fn enlaces() {
        assert_eq!(
            insert_link("ver sitio", 4, 9, None),
            ("ver [sitio](url)".into(), 12, 15)
        );
        assert_eq!(
            insert_link("ver sitio", 4, 9, Some("https://a.b")),
            ("ver [sitio](https://a.b)".into(), 5, 10)
        );
        vermar_core::i18n::with_lang(vermar_core::Lang::Es, || {
            assert_eq!(
                insert_link("", 0, 0, Some("https://a.b")),
                ("[texto](https://a.b)".into(), 1, 6)
            );
        });
        vermar_core::i18n::with_lang(vermar_core::Lang::En, || {
            assert_eq!(
                insert_link("", 0, 0, Some("https://a.b")),
                ("[text](https://a.b)".into(), 1, 5)
            );
        });
    }
}
