//! Los grupos de "Organizar colores", como los de Raycast: un nombre, con
//! `/` para meter uno dentro de otro ("Trabajo/Calendario"), y las formas de
//! copiar varios colores juntos.

use std::cmp::Ordering;

use vermar_core::t;

use crate::Format;

/// Un nombre escrito, ordenado: sin espacios de sobra ni partes vacías.
/// " Trabajo / / Calendario" → "Trabajo/Calendario".
pub fn normalize(name: &str) -> String {
    name.split('/')
        .map(crate::clean_title)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// Como se muestra: "Trabajo / Calendario".
pub fn shown(group: &str) -> String {
    group.replace('/', " / ")
}

/// ¿`group` es `parent` o está dentro de él?
pub fn is_inside(group: &str, parent: &str) -> bool {
    group
        .strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// De la A a la Z, parte por parte (cada grupo, antes que los de adentro).
pub fn compare(a: &str, b: &str) -> Ordering {
    let parts = |g: &str| {
        g.to_lowercase()
            .split('/')
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    parts(a).cmp(&parts(b)).then_with(|| a.cmp(b))
}

/// Si al renombrar `from` como `to` (con los que tiene adentro) alguno
/// quedaría con el nombre de otro grupo que ya existe.
pub fn rename_taken(groups: &[String], from: &str, to: &str) -> bool {
    let (inside, others): (Vec<_>, Vec<_>) = groups.iter().partition(|g| is_inside(g, from));
    inside.iter().any(|g| {
        others
            .iter()
            .any(|o| **o == format!("{to}{}", &g[from.len()..]))
    })
}

/// Varios colores juntos, de las formas que tiene Raycast: (nombre, texto).
pub fn copies(colors: &[u32], format: Format) -> Vec<(String, String)> {
    let texts: Vec<String> = colors.iter().map(|c| format.apply(*c)).collect();
    let numbered = |line: &dyn Fn(usize, &str) -> String, between: &str| {
        texts
            .iter()
            .enumerate()
            .map(|(i, text)| line(i + 1, text))
            .collect::<Vec<_>>()
            .join(between)
    };
    // Ningún formato lleva comillas ni barras invertidas: no hay que escaparlas.
    let quoted: Vec<String> = texts.iter().map(|t| format!("    \"{t}\"")).collect();
    vec![
        (
            t("Copiar al portapapeles", "Copy to Clipboard").into(),
            texts.join(";"),
        ),
        (
            t("Copiar colores como JSON", "Copy Colors as JSON").into(),
            format!("{{\n  \"colors\": [\n{}\n  ]\n}}", quoted.join(",\n")),
        ),
        (
            t(
                "Copiar colores como clases CSS",
                "Copy Colors as CSS Classes",
            )
            .into(),
            numbered(&|i, c| format!(".color-{i} {{\n  color: {c};\n}}"), "\n\n"),
        ),
        (
            t(
                "Copiar colores como variables CSS",
                "Copy Colors as CSS Variables",
            )
            .into(),
            format!(
                ":root {{\n{}\n}}",
                numbered(&|i, c| format!("  --color-{i}: {c};"), "\n")
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_de_grupos() {
        assert_eq!(
            normalize("  Trabajo / /  Calendario  nuevo/"),
            "Trabajo/Calendario nuevo"
        );
        assert_eq!(normalize(" / "), "");
        assert_eq!(shown("Trabajo/Calendario"), "Trabajo / Calendario");
        assert!(is_inside("Trabajo", "Trabajo"));
        assert!(is_inside("Trabajo/Calendario", "Trabajo"));
        assert!(!is_inside("Trabajos", "Trabajo"));
        let mut list = vec!["casa", "Trabajo/Web", "Trabajo", "Animales"];
        list.sort_by(|a, b| compare(a, b));
        assert_eq!(list, ["Animales", "casa", "Trabajo", "Trabajo/Web"]);
    }

    #[test]
    fn renombrar_sin_pisar_otro() {
        let groups = ["A", "A/x", "B/x", "C"].map(String::from);
        assert!(rename_taken(&groups, "A", "C"));
        assert!(rename_taken(&groups, "A", "B")); // A/x quedaría como B/x
        assert!(!rename_taken(&groups, "A", "D"));
        assert!(!rename_taken(&groups, "A", "A"));
    }

    #[test]
    fn copiar_varios() {
        use vermar_core::{Lang, i18n};
        i18n::with_lang(Lang::Es, || {
            let all = copies(&[0xFF8800, 0x112233], Format::Hex);
            assert_eq!(all[0].0, "Copiar al portapapeles");
            assert_eq!(all[1].0, "Copiar colores como JSON");
            assert_eq!(all[2].0, "Copiar colores como clases CSS");
            assert_eq!(all[3].0, "Copiar colores como variables CSS");
            assert_eq!(all[0].1, "#FF8800;#112233");
            assert_eq!(
                all[1].1,
                "{\n  \"colors\": [\n    \"#FF8800\",\n    \"#112233\"\n  ]\n}"
            );
            assert_eq!(
                all[2].1,
                ".color-1 {\n  color: #FF8800;\n}\n\n.color-2 {\n  color: #112233;\n}"
            );
            assert_eq!(
                all[3].1,
                ":root {\n  --color-1: #FF8800;\n  --color-2: #112233;\n}"
            );
        });
        i18n::with_lang(Lang::En, || {
            let all = copies(&[0xFF8800, 0x112233], Format::Hex);
            assert_eq!(all[0].0, "Copy to Clipboard");
            assert_eq!(all[1].0, "Copy Colors as JSON");
            assert_eq!(all[2].0, "Copy Colors as CSS Classes");
            assert_eq!(all[3].0, "Copy Colors as CSS Variables");
        });
    }
}
