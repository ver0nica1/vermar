//! Un script de la carpeta y sus datos, leídos de los comentarios del inicio.
//!
//! ```powershell
//! # @vermar.title Agregar nota
//! # @vermar.description Guarda una línea en Documentos\notas.txt
//! # @vermar.keyword nota
//! # @vermar.argument Texto de la nota
//! # @vermar.mode silent
//! ```
//!
//! Todo es opcional. En `.bat`/`.cmd` se usa `:: @vermar.title ...` o `REM`.

use std::path::{Path, PathBuf};

use vermar_core::t;

/// Cómo se ejecuta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Sin ventana. Si falla, avisa con una notificación.
    Silent,
    /// En una consola visible (para ver lo que imprime).
    Terminal,
    /// Sin ventana; lo que imprima se copia al portapapeles.
    Copy,
}

/// Con qué programa se ejecuta, según la extensión.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    PowerShell,
    Batch,
    Python,
}

impl Kind {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
        match ext.as_str() {
            "ps1" => Some(Kind::PowerShell),
            "bat" | "cmd" => Some(Kind::Batch),
            "py" => Some(Kind::Python),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::PowerShell => "PowerShell",
            Kind::Batch => "Batch",
            Kind::Python => "Python",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Script {
    pub path: PathBuf,
    pub kind: Kind,
    pub title: String,
    pub description: String,
    /// Palabra para llamarlo con argumento: `nota comprar pan`.
    pub keyword: String,
    /// Palabras extra para la búsqueda difusa.
    pub keywords: String,
    /// Si pide un argumento, su descripción.
    pub argument: Option<String>,
    pub mode: Mode,
}

impl Script {
    /// Lee un script. Devuelve `None` si la extensión no es compatible.
    pub fn load(path: &Path) -> Option<Self> {
        let kind = Kind::from_path(path)?;
        // Solo el inicio: ahí van los comentarios @vermar.
        let bytes = std::fs::read(path).ok()?;
        let head = &bytes[..bytes.len().min(8 * 1024)];
        let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head); // BOM de UTF-8
        let text = String::from_utf8_lossy(head);
        Some(Self::parse(path, kind, &text))
    }

    pub fn parse(path: &Path, kind: Kind, text: &str) -> Self {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut script = Script {
            path: path.to_path_buf(),
            kind,
            title: default_title(&stem),
            description: String::new(),
            keyword: stem.to_lowercase().replace(' ', "-"),
            keywords: String::new(),
            argument: None,
            mode: Mode::Silent,
        };
        for line in text.lines().take(60) {
            let Some(at) = line.find("@vermar.") else {
                continue;
            };
            let rest = &line[at + "@vermar.".len()..];
            let (key, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let value = value.trim();
            match key.to_lowercase().as_str() {
                "title" | "titulo" | "título" if !value.is_empty() => {
                    script.title = value.to_string()
                }
                "description" | "descripcion" | "descripción" => {
                    script.description = value.to_string()
                }
                "keyword" | "palabra" if !value.is_empty() => {
                    script.keyword = value.to_lowercase();
                }
                "keywords" | "palabras" => script.keywords = value.to_string(),
                "argument" | "argumento" => {
                    script.argument = Some(if value.is_empty() {
                        t("argumento", "argument").to_string()
                    } else {
                        value.to_string()
                    });
                }
                "mode" | "modo" => {
                    script.mode = match value.to_lowercase().as_str() {
                        "terminal" | "consola" => Mode::Terminal,
                        "copy" | "copiar" => Mode::Copy,
                        _ => Mode::Silent,
                    }
                }
                _ => {}
            }
        }
        script
    }
}

/// "copiar-fecha_hoy" → "Copiar fecha hoy".
fn default_title(stem: &str) -> String {
    let spaced = stem.replace(['-', '_'], " ");
    let mut chars = spaced.trim().chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Todos los scripts compatibles de `dir`, ordenados por título.
pub fn scan(dir: &Path) -> Vec<Script> {
    let mut scripts: Vec<Script> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| Script::load(&e.path()))
        .collect();
    scripts.sort_by_key(|s| s.title.to_lowercase());
    scripts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_los_comentarios() {
        let text = "# @vermar.title Agregar nota\r\n\
                    # @vermar.description Guarda una línea\n\
                    # @vermar.keyword Nota\n\
                    # @vermar.argument Texto de la nota\n\
                    # @vermar.mode copiar\n\
                    Write-Output $args[0]";
        let s = Script::parse(Path::new(r"C:\s\agregar-nota.ps1"), Kind::PowerShell, text);
        assert_eq!(s.title, "Agregar nota");
        assert_eq!(s.description, "Guarda una línea");
        assert_eq!(s.keyword, "nota");
        assert_eq!(s.argument.as_deref(), Some("Texto de la nota"));
        assert_eq!(s.mode, Mode::Copy);
    }

    #[test]
    fn valores_por_defecto() {
        let s = Script::parse(
            Path::new(r"C:\s\ver_mi-ip.bat"),
            Kind::Batch,
            ":: @vermar.mode terminal\nipconfig",
        );
        assert_eq!(s.title, "Ver mi ip");
        assert_eq!(s.keyword, "ver_mi-ip");
        assert_eq!(s.argument, None);
        assert_eq!(s.mode, Mode::Terminal);
        assert_eq!(Kind::from_path(Path::new("x.CMD")), Some(Kind::Batch));
        assert_eq!(Kind::from_path(Path::new("x.txt")), None);
    }

    #[test]
    fn argumento_por_defecto_segun_idioma() {
        vermar_core::i18n::with_lang(vermar_core::Lang::Es, || {
            let s = Script::parse(Path::new(r"C:\s\a.ps1"), Kind::PowerShell, "# @vermar.argument\n");
            assert_eq!(s.argument.as_deref(), Some("argumento"));
        });
        vermar_core::i18n::with_lang(vermar_core::Lang::En, || {
            let s = Script::parse(Path::new(r"C:\s\a.ps1"), Kind::PowerShell, "# @vermar.argument\n");
            assert_eq!(s.argument.as_deref(), Some("argument"));
        });
    }
}
