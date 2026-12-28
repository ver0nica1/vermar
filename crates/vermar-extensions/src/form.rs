//! Los formularios de las extensiones (`Form`): sus campos, tal como los
//! dibuja Vermar. Lo que se escribe vuelve a la extensión campo por campo.

use std::path::Path;

use serde_json::Value;

use crate::tree::{self, Choice, Node};

#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    Text,
    Password,
    /// Varios renglones.
    Area,
    /// Una casilla para marcar, con su texto al lado.
    Checkbox { label: String },
    Date { time: bool },
    Dropdown,
    /// Varias opciones a la vez.
    Tags,
    Files { many: bool, files: bool, folders: bool },
    /// Solo texto.
    Description,
    Separator,
}

#[derive(Debug, Clone)]
pub struct Field {
    /// El nodo, para avisarle lo que se escribe.
    pub node: u64,
    pub kind: FieldKind,
    pub title: String,
    /// La explicación que sale al pasar el mouse por la «i».
    pub info: String,
    pub placeholder: String,
    /// Lo que está mal, debajo o al lado del campo.
    pub error: String,
    pub value: Value,
    pub choices: Vec<Choice>,
    pub focus: bool,
}

impl Field {
    /// El valor como texto.
    pub fn text(&self) -> String {
        tree::text_of(&self.value).unwrap_or_default()
    }

    /// Los valores elegidos (etiquetas y archivos).
    pub fn list(&self) -> Vec<Value> {
        match &self.value {
            Value::Array(list) => list.clone(),
            Value::Null => Vec::new(),
            one => vec![one.clone()],
        }
    }

    pub fn checked(&self) -> bool {
        self.value.as_bool().unwrap_or(false)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Form {
    pub fields: Vec<Field>,
    /// El enlace de arriba a la derecha: `(texto, dirección)`.
    pub link: Option<(String, String)>,
}

pub fn form(root: &Node, assets: &Path) -> Form {
    let link = root
        .slot("searchBarAccessory")
        .filter(|n| n.ty == "Form.LinkAccessory")
        .and_then(|n| Some((n.text("text")?, n.text("target")?)));
    Form { fields: root.children.iter().filter_map(|n| field(n, assets)).collect(), link }
}

fn field(node: &Node, assets: &Path) -> Option<Field> {
    let kind = match node.ty.as_str() {
        "Form.TextField" => FieldKind::Text,
        "Form.PasswordField" => FieldKind::Password,
        "Form.TextArea" => FieldKind::Area,
        "Form.Checkbox" => FieldKind::Checkbox { label: node.text("label").unwrap_or_default() },
        "Form.DatePicker" => FieldKind::Date { time: node.str("type") != Some("date") },
        "Form.Dropdown" => FieldKind::Dropdown,
        "Form.TagPicker" => FieldKind::Tags,
        "Form.FilePicker" => FieldKind::Files {
            many: node.props.get("allowMultipleSelection").and_then(Value::as_bool).unwrap_or(true),
            files: node.props.get("canChooseFiles").and_then(Value::as_bool).unwrap_or(true),
            folders: node.flag("canChooseDirectories"),
        },
        "Form.Description" => FieldKind::Description,
        "Form.Separator" => FieldKind::Separator,
        _ => return None,
    };
    let choices = match kind {
        FieldKind::Dropdown | FieldKind::Tags => tree::choices(node, assets),
        _ => Vec::new(),
    };
    let value = match kind {
        FieldKind::Description => node.props.get("text"),
        _ => node.props.get("value"),
    };
    Some(Field {
        node: node.id,
        kind,
        title: node.text("title").unwrap_or_default(),
        info: node.text("info").unwrap_or_default(),
        placeholder: node.text("placeholder").unwrap_or_default(),
        error: node.text("error").unwrap_or_default(),
        value: value.cloned().unwrap_or(Value::Null),
        choices,
        focus: node.flag("autoFocus"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn campos() {
        let root: Node = serde_json::from_value(json!({"id": 1, "type": "Form", "children": [
            {"id": 2, "type": "Form.TextField", "props": {"title": "Nombre", "value": "Ana", "error": "Muy corto"}},
            {"id": 3, "type": "Form.Separator"},
            {"id": 4, "type": "Form.Dropdown", "props": {"title": "Color", "value": "r"}, "children": [
                {"id": 5, "type": "Form.Dropdown.Item", "props": {"title": "Rojo", "value": "r"}}]},
            {"id": 6, "type": "Form.TagPicker", "props": {"value": ["a", "b"]}, "children": [
                {"id": 7, "type": "Form.TagPicker.Item", "props": {"title": "A", "value": "a"}}]},
            {"id": 8, "type": "Form.Checkbox", "props": {"label": "Acepto", "value": true}},
            {"id": 9, "type": "Form.DatePicker", "props": {"type": "date"}},
            {"id": 10, "type": "Form.FilePicker", "props": {"canChooseDirectories": true, "canChooseFiles": false}},
            {"id": 11, "type": "Form.Description", "props": {"title": "Ojo", "text": "Hola"}}
        ], "slots": {"searchBarAccessory": {"id": 12, "type": "Form.LinkAccessory", "props": {"text": "Ayuda", "target": "https://a.b"}}}}))
        .unwrap();
        let form = form(&root, Path::new("."));
        let kinds: Vec<_> = form.fields.iter().map(|f| f.kind.clone()).collect();
        assert_eq!(
            kinds,
            [
                FieldKind::Text,
                FieldKind::Separator,
                FieldKind::Dropdown,
                FieldKind::Tags,
                FieldKind::Checkbox { label: "Acepto".into() },
                FieldKind::Date { time: false },
                FieldKind::Files { many: true, files: false, folders: true },
                FieldKind::Description,
            ]
        );
        assert_eq!((form.fields[0].text(), form.fields[0].error.as_str()), ("Ana".into(), "Muy corto"));
        assert_eq!(form.fields[2].choices.len(), 1);
        assert_eq!(form.fields[3].list().len(), 2);
        assert!(form.fields[4].checked());
        assert_eq!(form.fields[7].text(), "Hola");
        assert_eq!(form.link.unwrap().0, "Ayuda");
    }
}
