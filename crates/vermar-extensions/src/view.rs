//! Qué muestra la vista abierta y con qué forma: qué filas se ven, la
//! cuadrícula con sus medidas y la pantalla vacía.

use std::path::Path;

use serde_json::Value;
use vermar_core::{Accessory, Fuzzy, Icon, t};

use crate::tree::{self, Node};

/// Lo que se dibuja.
#[derive(Debug, Clone)]
pub enum Screen {
    List,
    /// La lista a la izquierda y el detalle de la fila elegida a la derecha.
    Split,
    Grid(Vec<GridSection>),
    Detail,
    Form,
    Empty(Empty),
}

/// Sin nada que mostrar: un ícono y un texto en el centro.
#[derive(Debug, Clone, Default)]
pub struct Empty {
    pub icon: Icon,
    pub round: bool,
    pub title: String,
    pub description: String,
}

/// Una sección de la cuadrícula, con sus medidas.
#[derive(Debug, Clone)]
pub struct GridSection {
    pub title: String,
    pub note: String,
    pub columns: usize,
    /// Ancho entre alto de cada ficha.
    pub ratio: f32,
    /// La imagen llena la ficha (o se achica hasta caber).
    pub fill: bool,
    /// El margen de la imagen, de 0 a 1 del ancho de la ficha.
    pub inset: f32,
    pub cells: Vec<GridCell>,
}

/// Una ficha. Va en el mismo orden que las filas de la vista.
#[derive(Debug, Clone)]
pub struct GridCell {
    pub title: String,
    pub subtitle: String,
    pub content: Icon,
    pub round: bool,
    /// Un color en vez de una imagen.
    pub color: Option<u32>,
    pub accessory: Option<Accessory>,
}

/// Los ítems de una lista o cuadrícula, con su sección.
pub fn items(root: &Node) -> impl Iterator<Item = (&Node, Option<&Node>)> {
    root.children.iter().flat_map(|child| {
        let section = child.ty.ends_with(".Section").then_some(child);
        let own = section.is_none().then_some(child);
        own.into_iter()
            .chain(section.into_iter().flat_map(|s| &s.children))
            .filter(|item| item.ty.ends_with(".Item"))
            .map(move |item| (item, section))
    })
}

/// Los que se ven: si la extensión no busca por su cuenta, los que coinciden
/// con lo escrito.
pub fn shown<'a>(root: &'a Node, text: &str) -> Vec<(&'a Node, Option<&'a Node>)> {
    let filtering = root.props.get("filtering");
    let filter = match filtering {
        Some(Value::Bool(on)) => *on,
        Some(Value::Object(_)) => true,
        _ => !root.listens("onSearchTextChange"),
    };
    let text = text.trim();
    if !filter || text.is_empty() {
        return items(root).collect();
    }
    let mut fuzzy = Fuzzy::new();
    fuzzy.set_query(text);
    items(root)
        .filter(|(item, _)| {
            let words = item.props.get("keywords").and_then(Value::as_array);
            let mut hay = [item.text("title"), item.text("subtitle")]
                .into_iter()
                .flatten()
                .chain(words.into_iter().flatten().filter_map(tree::text_of));
            hay.any(|h| fuzzy.score(&h).is_some())
        })
        .collect()
}

pub fn empty_node(root: &Node) -> Option<&Node> {
    root.children.iter().find(|c| c.ty.ends_with(".EmptyView"))
}

pub fn screen(root: &Node, text: &str, assets: &Path) -> Screen {
    match root.ty.as_str() {
        "Detail" => Screen::Detail,
        "Form" => Screen::Form,
        "List" | "Grid" => {
            let rows = shown(root, text);
            if rows.is_empty() && !root.flag("isLoading") {
                return Screen::Empty(empty(empty_node(root), assets));
            }
            if root.ty == "Grid" {
                Screen::Grid(grid(root, &rows, assets))
            } else if root.flag("isShowingDetail") {
                Screen::Split
            } else {
                Screen::List
            }
        }
        _ => Screen::List,
    }
}

fn empty(node: Option<&Node>, assets: &Path) -> Empty {
    let Some(node) = node else {
        return Empty {
            icon: tree::icon(Some(&"magnifying-glass-16".into()), assets).0,
            title: t("Sin resultados", "No Results").into(),
            ..Default::default()
        };
    };
    let (icon, round) = tree::icon(node.props.get("icon"), assets);
    let icon = match icon {
        Icon::None if !node.props.contains_key("icon") => tree::icon(Some(&"magnifying-glass-16".into()), assets).0,
        icon => icon,
    };
    Empty {
        icon,
        round,
        title: node.text("title").unwrap_or_default(),
        description: node.text("description").unwrap_or_default(),
    }
}

fn grid(root: &Node, rows: &[(&Node, Option<&Node>)], assets: &Path) -> Vec<GridSection> {
    let mut out: Vec<GridSection> = Vec::new();
    let mut last = None;
    for (item, section) in rows {
        let id = section.map(|s| s.id);
        if out.is_empty() || last != Some(id) {
            last = Some(id);
            out.push(grid_section(root, *section));
        }
        if let Some(section) = out.last_mut() {
            section.cells.push(grid_cell(item, assets));
        }
    }
    out
}

fn grid_section(root: &Node, section: Option<&Node>) -> GridSection {
    // Lo que no dice la sección lo dice la cuadrícula.
    let prop = |key: &str| section.and_then(|s| s.props.get(key)).or_else(|| root.props.get(key));
    let size = root.str("itemSize").map(|size| match size {
        "small" => 8,
        "large" => 3,
        _ => 5,
    });
    let ratio = match prop("aspectRatio") {
        Some(Value::String(text)) => text.split_once('/').and_then(|(w, h)| Some(w.trim().parse::<f32>().ok()? / h.trim().parse::<f32>().ok()?)),
        other => other.and_then(Value::as_f64).map(|r| r as f32),
    };
    GridSection {
        title: section.and_then(|s| s.text("title")).unwrap_or_default(),
        note: section.and_then(|s| s.text("subtitle")).unwrap_or_default(),
        columns: prop("columns").and_then(Value::as_u64).map(|c| c as usize).or(size).unwrap_or(5).clamp(1, 8),
        ratio: ratio.filter(|r| r.is_finite()).unwrap_or(1.0).clamp(0.4, 4.0),
        fill: prop("fit").and_then(Value::as_str) == Some("fill"),
        inset: match prop("inset").and_then(Value::as_str) {
            Some("small") => 0.06,
            Some("medium") => 0.14,
            Some("large") => 0.24,
            _ => 0.0,
        },
        cells: Vec::new(),
    }
}

fn grid_cell(item: &Node, assets: &Path) -> GridCell {
    let content = item.props.get("content");
    // `{ value: …, tooltip }`, y adentro una imagen o `{ color }`.
    let inner = content.and_then(|c| c.get("value")).or(content);
    let color = inner.and_then(|c| tree::color(c.get("color")));
    let (icon, round) = match color {
        Some(_) => (Icon::None, false),
        None => tree::icon(inner, assets),
    };
    let accessory = item.props.get("accessory").map(|a| {
        let (icon, round) = tree::icon(a.get("icon"), assets);
        let tooltip = a.get("tooltip").and_then(tree::text_of).unwrap_or_default();
        Accessory { icon, round, tooltip, ..Default::default() }
    });
    GridCell {
        title: item.text("title").unwrap_or_default(),
        subtitle: item.text("subtitle").unwrap_or_default(),
        content: icon,
        round,
        color,
        accessory: accessory.filter(|a| a.icon != Icon::None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(value: Value) -> Node {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn cuadricula() {
        let root = node(json!({"id": 1, "type": "Grid", "props": {"columns": 4, "inset": "medium"}, "children": [
            {"id": 2, "type": "Grid.Item", "props": {"title": "Uno", "content": {"color": "#ff0000"}}},
            {"id": 3, "type": "Grid.Section", "props": {"title": "Más", "subtitle": "2", "columns": 2, "aspectRatio": "16/9", "fit": "fill"}, "children": [
                {"id": 4, "type": "Grid.Item", "props": {"title": "Dos", "content": {"value": "heart-16", "tooltip": "x"}}},
                {"id": 5, "type": "Grid.Item", "props": {"title": "Tres", "content": "star-16", "accessory": {"icon": "pin-16"}}}
            ]}
        ]}));
        let Screen::Grid(sections) = screen(&root, "", Path::new(".")) else { panic!() };
        assert_eq!(sections.len(), 2);
        assert_eq!((sections[0].columns, sections[0].ratio, sections[0].inset), (4, 1.0, 0.14));
        assert_eq!(sections[0].cells[0].color, Some(0xFF0000));
        let second = &sections[1];
        assert_eq!((second.columns, second.fill, second.note.as_str()), (2, true, "2"));
        assert!((second.ratio - 1.777).abs() < 0.01);
        assert!(matches!(&second.cells[0].content, Icon::Image(p) if p.starts_with("rc:heart")));
        assert!(second.cells[1].accessory.is_some());
        // El orden es el de las filas, también al buscar.
        assert_eq!(shown(&root, "tres").len(), 1);
    }

    #[test]
    fn vacia() {
        let list = |loading: bool| {
            node(json!({"id": 1, "type": "List", "props": {"isLoading": loading}, "children": [
                {"id": 2, "type": "List.EmptyView", "props": {"title": "Nada", "description": "Prueba otra cosa", "icon": "star-16"}}
            ]}))
        };
        let Screen::Empty(empty) = screen(&list(false), "", Path::new(".")) else { panic!() };
        assert_eq!((empty.title.as_str(), empty.description.as_str()), ("Nada", "Prueba otra cosa"));
        assert!(matches!(screen(&list(true), "", Path::new(".")), Screen::List));
        // Con filas pero ninguna que coincida, también.
        let some = node(json!({"id": 1, "type": "List", "props": {"isShowingDetail": true}, "children": [
            {"id": 2, "type": "List.Item", "props": {"title": "Hola"}}
        ]}));
        assert!(matches!(screen(&some, "", Path::new(".")), Screen::Split));
        assert!(matches!(screen(&some, "zzz", Path::new(".")), Screen::Empty(_)));
    }
}
