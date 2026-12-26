//! La pantalla de detalle de una extensión (`Detail`): su texto en markdown,
//! por bloques, y los datos que van al lado (`Detail.Metadata`).

use std::path::Path;

use vermar_core::Icon;

use crate::tree::{self, Node};

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// Un título: 1 el más grande, 3 el más chico.
    Heading(u8, String),
    Text(String),
    Bullet(String),
    Quote(String),
    Code(String),
    Rule,
    Image {
        /// Dónde está; `None` mientras se baja.
        file: Option<String>,
        /// El tamaño que pide la extensión, si pide alguno.
        width: Option<f32>,
        height: Option<f32>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Tag {
    pub text: String,
    pub color: Option<u32>,
    pub icon: Icon,
    pub round: bool,
}

/// Un dato del costado.
#[derive(Debug, Clone)]
pub enum Fact {
    Value {
        title: String,
        text: String,
        color: Option<u32>,
        icon: Icon,
        round: bool,
        /// El color del ícono.
        tint: Option<u32>,
        /// A dónde lleva, si es un enlace.
        url: String,
    },
    Tags { title: String, tags: Vec<Tag> },
    Separator,
}

#[derive(Debug, Clone, Default)]
pub struct Page {
    pub blocks: Vec<Block>,
    pub facts: Vec<Fact>,
}

pub fn page(root: &Node, assets: &Path) -> Page {
    Page {
        blocks: blocks(&root.text("markdown").unwrap_or_default(), assets),
        facts: root.slot("metadata").map(|m| facts(m, assets)).unwrap_or_default(),
    }
}

fn facts(metadata: &Node, assets: &Path) -> Vec<Fact> {
    let mut out = Vec::new();
    for node in &metadata.children {
        let title = node.text("title").unwrap_or_default();
        let object = |key: &str| node.props.get(key).and_then(|v| v.as_object());
        match node.ty.as_str() {
            "Metadata.Label" | "Metadata.Link" => {
                let (mut icon, round) = tree::icon(node.props.get("icon"), assets);
                let name = object("icon").and_then(|i| i.get("source")).or(node.props.get("icon"));
                if name.and_then(|n| n.as_str()) == Some("clock-16") {
                    icon = Icon::Builtin("clock");
                }
                out.push(Fact::Value {
                    title,
                    text: node.text("text").unwrap_or_default(),
                    color: object("text").and_then(|t| tree::color(t.get("color"))),
                    icon,
                    round,
                    tint: object("icon").and_then(|i| tree::color(i.get("tintColor"))),
                    url: node.text("target").unwrap_or_default(),
                });
            }
            "Metadata.TagList" => {
                let tags = node
                    .children
                    .iter()
                    .map(|tag| {
                        let (icon, round) = tree::icon(tag.props.get("icon"), assets);
                        Tag {
                            text: tag.text("text").unwrap_or_default(),
                            color: tree::color(tag.props.get("color")),
                            icon,
                            round,
                        }
                    })
                    .collect();
                out.push(Fact::Tags { title, tags });
            }
            "Metadata.Separator" => out.push(Fact::Separator),
            _ => {}
        }
    }
    out
}

/// El markdown por bloques. Los renglones seguidos son el mismo párrafo,
/// salvo que terminen con dos espacios.
fn blocks(markdown: &str, assets: &Path) -> Vec<Block> {
    let mut out = Vec::new();
    let mut paragraph = String::new();
    let mut code: Option<String> = None;
    for line in markdown.lines() {
        let text = line.trim();
        if text.starts_with("```") || text.starts_with("~~~") {
            match code.take() {
                Some(done) => out.push(Block::Code(done)),
                None => {
                    flush(&mut paragraph, &mut out);
                    code = Some(String::new());
                }
            }
            continue;
        }
        if let Some(code) = &mut code {
            if !code.is_empty() {
                code.push('\n');
            }
            code.push_str(line);
            continue;
        }
        if text.is_empty() {
            flush(&mut paragraph, &mut out);
            continue;
        }
        // Las tablas, tal como vienen, con letra de ancho fijo.
        if text.starts_with('|') {
            flush(&mut paragraph, &mut out);
            if text.chars().all(|c| "|-: ".contains(c)) {
                continue;
            }
            let row = text.trim_matches('|').split('|').map(|c| plain(c.trim())).collect::<Vec<_>>().join("   ");
            match out.last_mut() {
                Some(Block::Code(table)) => {
                    table.push('\n');
                    table.push_str(&row);
                }
                _ => out.push(Block::Code(row)),
            }
            continue;
        }
        let rule: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if rule.len() >= 3 && ['-', '*', '_'].iter().any(|r| rule.chars().all(|c| c == *r)) {
            flush(&mut paragraph, &mut out);
            out.push(Block::Rule);
            continue;
        }
        let (images, text) = take_images(text, assets);
        let special = special(&text);
        if special.is_some() || !images.is_empty() {
            flush(&mut paragraph, &mut out);
        }
        if let Some(block) = special {
            out.push(block);
        } else if !text.trim().is_empty() {
            if !paragraph.is_empty() && !paragraph.ends_with('\n') {
                paragraph.push(' ');
            }
            let (text, cut) = match text.trim_end().strip_suffix('\\') {
                Some(text) => (text, true),
                None => (text.as_str(), line.ends_with("  ")),
            };
            paragraph.push_str(&plain(text.trim()));
            if cut {
                paragraph.push('\n');
            }
        }
        if !images.is_empty() {
            flush(&mut paragraph, &mut out);
            out.extend(images);
        }
    }
    flush(&mut paragraph, &mut out);
    out.extend(code.map(Block::Code));
    out
}

fn flush(paragraph: &mut String, out: &mut Vec<Block>) {
    let text = std::mem::take(paragraph);
    if !text.trim().is_empty() {
        out.push(Block::Text(text.trim().to_string()));
    }
}

/// Un título, un punto de una lista o una cita.
fn special(text: &str) -> Option<Block> {
    let level = text.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&level)
        && let Some(title) = text[level..].strip_prefix(' ')
    {
        let title = plain(title.trim().trim_end_matches('#').trim());
        return (!title.is_empty()).then(|| Block::Heading(level.min(3) as u8, title));
    }
    if let Some(item) = ["- ", "* ", "+ "].iter().find_map(|mark| text.strip_prefix(mark)) {
        let item = item.trim();
        let item = item
            .strip_prefix("[ ] ")
            .map(|t| format!("☐ {t}"))
            .or_else(|| item.strip_prefix("[x] ").map(|t| format!("☑ {t}")))
            .unwrap_or_else(|| item.to_string());
        return Some(Block::Bullet(plain(&item)));
    }
    let quote = text.strip_prefix('>')?;
    Some(Block::Quote(plain(quote.trim())))
}

/// El texto sin marcas: negritas, código, enlaces y etiquetas HTML.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let tag = &rest[open + 1..];
        let is_tag = tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        match tag.find('>').filter(|_| is_tag) {
            Some(close) => {
                out.push_str(&rest[..open]);
                if tag[..close].trim_end_matches(['/', ' ']).eq_ignore_ascii_case("br") {
                    out.push('\n');
                } else if tag.starts_with("http") {
                    out.push_str(&tag[..close]);
                }
                rest = &tag[close + 1..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = tag;
            }
        }
    }
    out.push_str(rest);
    let out = tree::links(&out).replace("**", "").replace("__", "").replace("~~", "").replace('`', "");
    for mark in ['*', '_'] {
        if let Some(inner) = out.strip_prefix(mark).and_then(|t| t.strip_suffix(mark))
            && !inner.contains(mark)
        {
            return inner.to_string();
        }
    }
    out
}

/// Saca las imágenes (`![texto](dirección)` o `<img>`) de un renglón.
fn take_images(line: &str, assets: &Path) -> (Vec<Block>, String) {
    let mut images = Vec::new();
    let mut text = line.to_string();
    while let Some(start) = text.find("![") {
        let Some(open) = text[start..].find("](").map(|i| start + i + 2) else {
            break;
        };
        let Some(end) = closing(&text[open..]).map(|i| open + i) else {
            break;
        };
        // `(dirección "título")`
        let address = text[open..end].split(" \"").next().unwrap_or_default().trim();
        images.push(image(address, None, None, assets));
        text.replace_range(start..=end, "");
    }
    while let Some(start) = text.find("<img") {
        let Some(end) = text[start..].find('>').map(|i| start + i) else {
            break;
        };
        let tag = &text[start..end];
        let attribute = |name: &str| {
            let from = tag.find(&format!(" {name}="))? + name.len() + 2;
            let quote = tag[from..].chars().next()?;
            match quote {
                '"' | '\'' => tag[from + 1..].split(quote).next(),
                _ => tag[from..].split([' ', '/']).next(),
            }
        };
        let size = |name: &str| attribute(name)?.trim_end_matches("px").parse().ok();
        if let Some(address) = attribute("src") {
            images.push(image(address, size("width"), size("height"), assets));
        }
        text.replace_range(start..=end, "");
    }
    // `[![imagen](…)](enlace)`: queda el enlace sin nada adentro.
    if !images.is_empty() && text.starts_with("[](") {
        text.clear();
    }
    (images, text)
}

/// Dónde cierra el paréntesis (la dirección puede tener otros adentro).
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(i),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// La imagen, con el tamaño que Raycast deja pedir en la dirección
/// (`?raycast-width=250&raycast-height=250`).
fn image(address: &str, mut width: Option<f32>, mut height: Option<f32>, assets: &Path) -> Block {
    let mut address = address.to_string();
    if let Some((base, query)) = address.split_once('?').filter(|(_, q)| q.contains("raycast-")) {
        let mut others = Vec::new();
        for pair in query.split('&') {
            match pair.split_once('=') {
                Some(("raycast-width", v)) => width = v.parse().ok(),
                Some(("raycast-height", v)) => height = v.parse().ok(),
                Some((name, _)) if name.starts_with("raycast-") => {}
                _ => others.push(pair),
            }
        }
        address = match others.is_empty() {
            true => base.to_string(),
            false => format!("{base}?{}", others.join("&")),
        };
    }
    let file = match tree::icon_source(&address, assets) {
        Icon::Image(path) => Some(path),
        _ => None,
    };
    Block::Image { file, width, height }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cancion_que_suena() {
        let root: Node = serde_json::from_value(json!({
            "id": 1, "type": "Detail",
            "props": {"markdown": "# Baby Come Back\nby Player\n\n![x](falta.png?raycast-width=250&raycast-height=250)"},
            "slots": {"metadata": {"id": 2, "type": "Metadata", "children": [
                {"id": 3, "type": "Metadata.Label", "props": {"title": "Liked", "text": "Yes",
                    "icon": {"source": "heart-16", "tintColor": "raycast-red"}}},
                {"id": 4, "type": "Metadata.Separator"},
                {"id": 5, "type": "Metadata.TagList", "props": {"title": "In Playlists"}, "children": [
                    {"id": 6, "type": "Metadata.TagList.Item", "props": {"text": "Salsa", "color": "#ff0000"}}
                ]},
                {"id": 7, "type": "Metadata.Link", "props": {"title": "Web", "text": "Abrir", "target": "https://a.b"}}
            ]}}
        }))
        .unwrap();
        let page = page(&root, Path::new("."));
        assert_eq!(
            page.blocks,
            vec![
                Block::Heading(1, "Baby Come Back".into()),
                Block::Text("by Player".into()),
                Block::Image { file: None, width: Some(250.0), height: Some(250.0) },
            ]
        );
        assert_eq!(page.facts.len(), 4);
        let Fact::Value { title, text, icon, tint, .. } = &page.facts[0] else { panic!() };
        assert_eq!((title.as_str(), text.as_str()), ("Liked", "Yes"));
        assert_eq!((icon, *tint), (&Icon::Builtin("heart"), Some(0xFF6363)));
        assert!(matches!(&page.facts[1], Fact::Separator));
        assert!(matches!(&page.facts[2], Fact::Tags { tags, .. } if tags[0].text == "Salsa" && tags[0].color == Some(0xFF0000)));
        assert!(matches!(&page.facts[3], Fact::Value { url, .. } if url == "https://a.b"));
    }

    #[test]
    fn markdown() {
        let of = |text: &str| blocks(text, Path::new("."));
        let text = |t: &str| Block::Text(t.into());
        assert_eq!(of("uno\ndos  \ntres\n\n**cuatro** y [cinco](http://x)"), vec![text("uno dos\ntres"), text("cuatro y cinco")]);
        assert_eq!(
            of("### Lista\n- a\n* `b`\n- [x] c\n---\n> cita"),
            vec![
                Block::Heading(3, "Lista".into()),
                Block::Bullet("a".into()),
                Block::Bullet("b".into()),
                Block::Bullet("☑ c".into()),
                Block::Rule,
                Block::Quote("cita".into()),
            ]
        );
        assert_eq!(of("```js\nlet a = 1;\n\n  b\n```"), vec![Block::Code("let a = 1;\n\n  b".into())]);
        assert_eq!(of("| a | b |\n|---|:-:|\n| 1 | 2 |"), vec![Block::Code("a   b\n1   2".into())]);
        assert_eq!(of("2 < 3 y <b>sí</b><br/>no"), vec![text("2 < 3 y sí\nno")]);
        assert_eq!(of("#hashtag"), vec![text("#hashtag")]);
        let picture = |width, height| Block::Image { file: None, width, height };
        assert_eq!(of("ver ![a](x(1).png) esto"), vec![text("ver  esto"), picture(None, None)]);
        assert_eq!(of("[![a](x.png)](http://b)"), vec![picture(None, None)]);
        assert_eq!(of("<img src=\"x.png\" width=\"40\" height=20 />"), vec![picture(Some(40.0), Some(20.0))]);
        assert_eq!(of("```\nsin cerrar"), vec![Block::Code("sin cerrar".into())]);
    }
}
