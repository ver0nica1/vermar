//! Colores de los bloques de código (como Raycast Notes): cada lenguaje
//! sabe qué son sus palabras clave, sus comentarios y sus textos, y el
//! código se pinta con eso. «Auto» adivina el lenguaje por el contenido.
//!
//! No es un analizador completo (eso pesaría megas): es un lector de
//! "fichas" por lenguaje que acierta en lo que se ve — comentarios, textos,
//! números, palabras clave, tipos, funciones, etiquetas y atributos — que es
//! lo que hace que el código se lea bien.
//!
//! [`to_markdown`] arma el texto con colores para el editor (que lo muestra
//! con el lector de Markdown de Slint): respeta la sangría, las líneas vacías
//! y los símbolos.

/// Qué es cada pedazo del código (cada uno tiene su color).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Keyword,
    String,
    Comment,
    Number,
    Type,
    Function,
    /// Etiquetas de HTML/XML y variables de Bash/PowerShell/PHP.
    Tag,
    /// Atributos de HTML, claves de JSON/YAML, propiedades de CSS.
    Attribute,
    /// Líneas agregadas en un diff.
    Inserted,
    /// Líneas quitadas en un diff.
    Deleted,
}

/// Un pedazo con color: `start..end` en bytes del código.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub token: Token,
}

/// Los lenguajes del selector: (id que se guarda después de ```, nombre).
/// El primero, «Auto», se guarda vacío.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("", "Auto"),
    ("bash", "Bash"),
    ("c", "C"),
    ("cpp", "C++"),
    ("csharp", "C#"),
    ("css", "CSS"),
    ("diff", "Diff"),
    ("go", "Go"),
    ("html", "HTML"),
    ("java", "Java"),
    ("javascript", "JavaScript"),
    ("json", "JSON"),
    ("kotlin", "Kotlin"),
    ("markdown", "Markdown"),
    ("php", "PHP"),
    ("powershell", "PowerShell"),
    ("python", "Python"),
    ("ruby", "Ruby"),
    ("rust", "Rust"),
    ("sql", "SQL"),
    ("swift", "Swift"),
    ("typescript", "TypeScript"),
    ("xml", "XML"),
    ("yaml", "YAML"),
    ("text", "Texto plano"),
];

/// El id de un lenguaje escrito a mano después de ``` (`js` → `javascript`).
/// Desconocido: tal cual en minúsculas.
pub fn normalize(lang: &str) -> String {
    let l = lang.trim().to_lowercase();
    let id = match l.as_str() {
        "sh" | "shell" | "zsh" | "console" => "bash",
        "c++" | "cc" | "cxx" | "hpp" | "h++" => "cpp",
        "cs" | "c#" => "csharp",
        "js" | "jsx" | "mjs" | "node" => "javascript",
        "ts" | "tsx" => "typescript",
        "py" | "python3" => "python",
        "rb" => "ruby",
        "rs" => "rust",
        "kt" | "kts" => "kotlin",
        "ps" | "ps1" | "pwsh" => "powershell",
        "yml" => "yaml",
        "md" => "markdown",
        "htm" => "html",
        "svg" => "xml",
        "golang" => "go",
        "patch" => "diff",
        "txt" | "plain" | "plaintext" => "text",
        "auto" => "",
        other => other,
    };
    id.to_string()
}

/// El nombre para mostrar («Auto» si no tiene; el id si no es conocido).
pub fn label(lang: &str) -> String {
    let id = normalize(lang);
    if id == "text" {
        return vermar_core::t("Texto plano", "Plain text").to_string();
    }
    LANGUAGES
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, l)| l.to_string())
        .unwrap_or(lang.trim().to_string())
}

// ---------------------------------------------------------------------------
// Cómo es cada lenguaje
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Rules {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    /// Palabras con mayúscula inicial = tipos (Rust, Java, C#, Swift…).
    capital_types: bool,
    /// Palabras clave sin importar mayúsculas (SQL).
    ignore_case: bool,
    /// `$variable` (Bash, PowerShell, PHP).
    dollar_vars: bool,
    /// `@decorador` / `#[atributo]`.
    at_attributes: bool,
}

const C_LIKE_TYPES: &[&str] = &[
    "int", "char", "float", "double", "void", "long", "short", "unsigned", "signed", "bool",
    "size_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t",
    "int64_t", "string", "auto",
];

fn rules(lang: &str) -> Option<Rules> {
    let c_comments = (&["//"][..], Some(("/*", "*/")));
    let r = match lang {
        "rust" => Rules {
            line_comments: c_comments.0,
            block_comment: c_comments.1,
            quotes: &['"'],
            keywords: &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
                "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
                "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct",
                "super", "trait", "true", "type", "unsafe", "use", "where", "while",
            ],
            types: &[
                "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128",
                "usize", "f32", "f64", "bool", "char", "str", "String", "Vec", "Option", "Result",
                "Box",
            ],
            capital_types: true,
            at_attributes: true,
            ..Default::default()
        },
        "c" | "cpp" => Rules {
            line_comments: c_comments.0,
            block_comment: c_comments.1,
            quotes: &['"', '\''],
            keywords: &[
                "if",
                "else",
                "for",
                "while",
                "do",
                "switch",
                "case",
                "default",
                "break",
                "continue",
                "return",
                "goto",
                "struct",
                "union",
                "enum",
                "typedef",
                "static",
                "const",
                "extern",
                "volatile",
                "sizeof",
                "inline",
                "class",
                "public",
                "private",
                "protected",
                "virtual",
                "override",
                "template",
                "typename",
                "namespace",
                "using",
                "new",
                "delete",
                "this",
                "true",
                "false",
                "nullptr",
                "NULL",
                "try",
                "catch",
                "throw",
                "constexpr",
                "#include",
                "#define",
                "#ifdef",
                "#ifndef",
                "#endif",
                "#if",
                "#else",
                "#pragma",
                "std",
            ],
            types: C_LIKE_TYPES,
            capital_types: lang == "cpp",
            ..Default::default()
        },
        "csharp" | "java" | "kotlin" | "swift" | "go" => Rules {
            line_comments: c_comments.0,
            block_comment: c_comments.1,
            quotes: &['"', '\''],
            keywords: &[
                "abstract",
                "as",
                "async",
                "await",
                "base",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "default",
                "do",
                "else",
                "enum",
                "extends",
                "final",
                "finally",
                "for",
                "foreach",
                "func",
                "fun",
                "go",
                "if",
                "implements",
                "import",
                "in",
                "interface",
                "internal",
                "is",
                "let",
                "namespace",
                "new",
                "null",
                "nil",
                "object",
                "override",
                "package",
                "private",
                "protected",
                "public",
                "readonly",
                "return",
                "sealed",
                "static",
                "struct",
                "super",
                "switch",
                "this",
                "throw",
                "throws",
                "true",
                "false",
                "try",
                "using",
                "val",
                "var",
                "void",
                "when",
                "where",
                "while",
                "defer",
                "chan",
                "select",
                "range",
                "type",
                "guard",
                "self",
                "init",
                "extension",
                "protocol",
                "data",
                "companion",
                "suspend",
                "virtual",
            ],
            types: &[
                "int", "long", "short", "byte", "char", "float", "double", "boolean", "bool",
                "string", "String", "Int", "Long", "Double", "Float", "Boolean", "Unit", "Any",
                "error", "rune", "uint", "int64", "int32", "float64", "decimal", "object",
            ],
            capital_types: true,
            at_attributes: true,
            ..Default::default()
        },
        "javascript" | "typescript" => Rules {
            line_comments: c_comments.0,
            block_comment: c_comments.1,
            quotes: &['"', '\'', '`'],
            keywords: &[
                "async",
                "await",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "default",
                "delete",
                "do",
                "else",
                "export",
                "extends",
                "false",
                "finally",
                "for",
                "from",
                "function",
                "if",
                "import",
                "in",
                "instanceof",
                "let",
                "new",
                "null",
                "of",
                "return",
                "static",
                "super",
                "switch",
                "this",
                "throw",
                "true",
                "try",
                "typeof",
                "undefined",
                "var",
                "void",
                "while",
                "yield",
                "interface",
                "type",
                "enum",
                "implements",
                "private",
                "public",
                "protected",
                "readonly",
                "as",
                "declare",
                "namespace",
                "abstract",
                "keyof",
            ],
            types: &[
                "string", "number", "boolean", "any", "unknown", "never", "object", "Promise",
                "Array", "Map", "Set", "Record",
            ],
            capital_types: true,
            at_attributes: true,
            ..Default::default()
        },
        "python" => Rules {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def",
                "del", "elif", "else", "except", "False", "finally", "for", "from", "global", "if",
                "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise",
                "return", "True", "try", "while", "with", "yield", "self", "match", "case",
            ],
            types: &[
                "int", "float", "str", "bool", "list", "dict", "set", "tuple", "bytes", "object",
            ],
            capital_types: true,
            at_attributes: true,
            ..Default::default()
        },
        "ruby" => Rules {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: &[
                "alias",
                "and",
                "begin",
                "break",
                "case",
                "class",
                "def",
                "do",
                "else",
                "elsif",
                "end",
                "ensure",
                "false",
                "for",
                "if",
                "in",
                "module",
                "next",
                "nil",
                "not",
                "or",
                "redo",
                "require",
                "rescue",
                "retry",
                "return",
                "self",
                "super",
                "then",
                "true",
                "unless",
                "until",
                "when",
                "while",
                "yield",
                "puts",
                "attr_accessor",
            ],
            capital_types: true,
            ..Default::default()
        },
        "php" => Rules {
            line_comments: &["//", "#"],
            block_comment: c_comments.1,
            quotes: &['"', '\''],
            keywords: &[
                "abstract",
                "array",
                "as",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "default",
                "do",
                "echo",
                "else",
                "elseif",
                "extends",
                "false",
                "final",
                "finally",
                "for",
                "foreach",
                "function",
                "if",
                "implements",
                "include",
                "interface",
                "namespace",
                "new",
                "null",
                "private",
                "protected",
                "public",
                "require",
                "return",
                "static",
                "switch",
                "throw",
                "true",
                "try",
                "use",
                "while",
                "fn",
                "match",
                "<?php",
                "?>",
            ],
            capital_types: true,
            dollar_vars: true,
            ..Default::default()
        },
        "bash" => Rules {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: &[
                "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case",
                "esac", "in", "function", "return", "local", "export", "echo", "exit", "source",
                "set", "unset", "sudo", "cd", "true", "false", "read", "shift",
            ],
            dollar_vars: true,
            ..Default::default()
        },
        "powershell" => Rules {
            line_comments: &["#"],
            block_comment: Some(("<#", "#>")),
            quotes: &['"', '\''],
            keywords: &[
                "if", "else", "elseif", "foreach", "for", "while", "do", "until", "switch",
                "function", "param", "return", "try", "catch", "finally", "throw", "begin",
                "process", "end", "in", "-eq", "-ne", "-gt", "-lt", "-ge", "-le", "-like",
                "-match", "-and", "-or", "-not", "$true", "$false", "$null",
            ],
            dollar_vars: true,
            ignore_case: true,
            ..Default::default()
        },
        "sql" => Rules {
            line_comments: &["--"],
            block_comment: c_comments.1,
            quotes: &['\'', '"'],
            keywords: &[
                "select",
                "from",
                "where",
                "and",
                "or",
                "not",
                "insert",
                "into",
                "values",
                "update",
                "set",
                "delete",
                "create",
                "table",
                "drop",
                "alter",
                "add",
                "join",
                "left",
                "right",
                "inner",
                "outer",
                "full",
                "on",
                "as",
                "group",
                "by",
                "order",
                "having",
                "limit",
                "offset",
                "distinct",
                "union",
                "all",
                "null",
                "is",
                "in",
                "like",
                "between",
                "exists",
                "case",
                "when",
                "then",
                "else",
                "end",
                "primary",
                "key",
                "foreign",
                "references",
                "index",
                "view",
                "default",
                "asc",
                "desc",
                "count",
                "sum",
                "avg",
                "min",
                "max",
                "with",
                "true",
                "false",
            ],
            types: &[
                "int",
                "integer",
                "bigint",
                "smallint",
                "varchar",
                "char",
                "text",
                "date",
                "datetime",
                "timestamp",
                "boolean",
                "decimal",
                "numeric",
                "float",
                "real",
                "serial",
                "uuid",
                "json",
            ],
            ignore_case: true,
            ..Default::default()
        },
        "css" => Rules {
            block_comment: c_comments.1,
            quotes: &['"', '\''],
            keywords: &[
                "!important",
                "@media",
                "@import",
                "@keyframes",
                "@font-face",
            ],
            ..Default::default()
        },
        "markdown" | "text" => return None,
        // JSON, YAML, HTML, XML, Diff: ver más abajo (tienen su propio lector).
        _ => Rules {
            line_comments: &["//", "#"],
            block_comment: c_comments.1,
            quotes: &['"', '\''],
            ..Default::default()
        },
    };
    Some(r)
}

// ---------------------------------------------------------------------------
// Adivinar el lenguaje (Auto)
// ---------------------------------------------------------------------------

/// El lenguaje más probable del código (`""` si no se nota ninguno).
pub fn detect(code: &str) -> &'static str {
    let t = code.trim_start();
    let has = |s: &str| code.contains(s);
    let lower = code.to_lowercase();
    if t.starts_with("<?php") {
        return "php";
    }
    if t.starts_with("<?xml") {
        return "xml";
    }
    if t.starts_with('<')
        && (lower.contains("<html")
            || lower.contains("<div")
            || lower.contains("<!doctype")
            || lower.contains("<p>")
            || lower.contains("<body"))
    {
        return "html";
    }
    if t.starts_with('<') && t.contains("</") {
        return "xml";
    }
    if (t.starts_with('{') || t.starts_with('['))
        && t.contains('"')
        && t.contains(':')
        && !has(";")
        && !has("function")
    {
        return "json";
    }
    if t.starts_with("diff ")
        || t.starts_with("--- ")
        || t.starts_with("@@")
        || code.lines().any(|l| l.starts_with("@@ "))
    {
        return "diff";
    }
    if t.starts_with("#!") && (t.contains("bash") || t.contains("/sh")) {
        return "bash";
    }
    if has("fn ") && (has("let ") || has("->") || has("::")) || has("impl ") || has("println!") {
        return "rust";
    }
    if has("package main") || (has("func ") && has(":=")) {
        return "go";
    }
    if has("#include") {
        return if has("std::") || has("cout") || has("class ") {
            "cpp"
        } else {
            "c"
        };
    }
    if has("using System") || has("namespace ") && has("public class") {
        return "csharp";
    }
    if has("public static void main")
        || has("System.out.")
        || (has("public class") && has("import java"))
    {
        return "java";
    }
    if has("fun ") && (has("val ") || has("println(")) {
        return "kotlin";
    }
    if has("func ")
        && (has("let ") || has("var ") || has("import SwiftUI") || has("import Foundation"))
    {
        return "swift";
    }
    if (has("def ") || has("import ") || has("print("))
        && code.lines().any(|l| l.trim_end().ends_with(':'))
        || has("elif ")
        || has("__init__")
    {
        return "python";
    }
    if has(": string") || has(": number") || has("interface ") && has("{") || has(" as const") {
        return "typescript";
    }
    if has("function ")
        || has("const ")
        || has("=>")
        || has("console.log")
        || has("let ") && has(";")
    {
        return "javascript";
    }
    if has("def ") && has("end") || has("puts ") {
        return "ruby";
    }
    if [
        "select ",
        "insert into",
        "create table",
        "update ",
        "delete from",
    ]
    .iter()
    .any(|k| lower.contains(k))
        && (lower.contains(" from ") || lower.contains("table") || lower.contains(" set "))
    {
        return "sql";
    }
    if has("Get-") || has("Write-Host") || has("$env:") || lower.contains(" -eq ") {
        return "powershell";
    }
    if has("echo ") || has("sudo ") || has("apt ") || has("npm ") || has("cd ") || has("export ") {
        return "bash";
    }
    if code.lines().any(|l| {
        let l = l.trim();
        l.ends_with('{') && !l.contains('(')
    }) && has(":")
        && has(";")
    {
        return "css";
    }
    if code.lines().filter(|l| !l.trim().is_empty()).all(|l| {
        let l = l.trim_start();
        l.starts_with('#') || l.starts_with("- ") || l.contains(": ") || l.ends_with(':')
    }) && has(":")
    {
        return "yaml";
    }
    ""
}

// ---------------------------------------------------------------------------
// Pintar
// ---------------------------------------------------------------------------

/// Los pedazos con color de `code` en el lenguaje `lang` (`""` = Auto).
pub fn highlight(code: &str, lang: &str) -> Vec<Span> {
    let mut id = normalize(lang);
    if id.is_empty() {
        id = detect(code).to_string();
    }
    match id.as_str() {
        "json" => json(code),
        "yaml" => yaml(code),
        "html" | "xml" => markup(code),
        "diff" => diff(code),
        "markdown" => markdown(code),
        "" | "text" => Vec::new(),
        other => match rules(other) {
            Some(r) => generic(code, &r),
            None => Vec::new(),
        },
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Un texto entre comillas que empieza en `start` (con `\` para escapar).
/// Devuelve dónde termina (o el fin de la línea).
fn string_end(code: &str, start: usize, quote: char) -> usize {
    let mut escaped = false;
    for (off, c) in code[start + quote.len_utf8()..].char_indices() {
        let at = start + quote.len_utf8() + off;
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
        } else if c == quote {
            return at + c.len_utf8();
        } else if c == '\n' && quote != '`' {
            return at;
        }
    }
    code.len()
}

fn number_end(code: &str, start: usize) -> usize {
    let bytes = code.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b == b'.' || b == b'_' {
            // "1..5": el segundo punto ya no es del número.
            if b == b'.' && bytes.get(i + 1) == Some(&b'.') {
                break;
            }
            i += 1;
        } else {
            break;
        }
    }
    i
}

fn generic(code: &str, r: &Rules) -> Vec<Span> {
    let mut out = Vec::new();
    let mut i = 0;
    let push = |out: &mut Vec<Span>, start: usize, end: usize, token: Token| {
        if end > start {
            out.push(Span { start, end, token });
        }
    };
    let matches_kw = |word: &str, list: &[&str]| {
        if r.ignore_case {
            list.iter().any(|k| k.eq_ignore_ascii_case(word))
        } else {
            list.contains(&word)
        }
    };
    while i < code.len() {
        let rest = &code[i..];
        let c = rest.chars().next().unwrap_or(' ');
        // Comentarios.
        if let Some((open, close)) = r.block_comment
            && rest.starts_with(open)
        {
            let end = rest[open.len()..]
                .find(close)
                .map_or(code.len(), |p| i + open.len() + p + close.len());
            push(&mut out, i, end, Token::Comment);
            i = end;
            continue;
        }
        if r.line_comments.iter().any(|lc| rest.starts_with(lc))
            // "#include" no es comentario en C; "#[derive]" tampoco en Rust.
            && !(rest.starts_with('#') && r.keywords.iter().any(|k| k.starts_with('#') && rest.starts_with(k)))
        {
            let end = rest.find('\n').map_or(code.len(), |p| i + p);
            push(&mut out, i, end, Token::Comment);
            i = end;
            continue;
        }
        // Textos.
        if r.quotes.contains(&c) {
            // En Rust, 'a es una "vida", no un texto.
            let end = string_end(code, i, c);
            push(&mut out, i, end, Token::String);
            i = end;
            continue;
        }
        // Atributos: @algo, #[algo].
        if r.at_attributes && (c == '@' || rest.starts_with("#[")) {
            let end = if c == '@' {
                i + 1
                    + rest[1..]
                        .find(|ch: char| !is_ident(ch) && ch != '.')
                        .unwrap_or(rest.len() - 1)
            } else {
                rest.find(']').map_or(code.len(), |p| i + p + 1)
            };
            push(&mut out, i, end, Token::Attribute);
            i = end;
            continue;
        }
        // Variables con $.
        if r.dollar_vars && c == '$' {
            let end = i
                + 1
                + rest[1..]
                    .find(|ch: char| !(is_ident(ch) || ch == ':' || ch == '{' || ch == '}'))
                    .unwrap_or(rest.len() - 1);
            if end > i + 1 {
                // $true, $false, $null son palabras clave en PowerShell.
                let token = if matches_kw(&code[i..end], r.keywords) {
                    Token::Keyword
                } else {
                    Token::Tag
                };
                push(&mut out, i, end, token);
                i = end;
                continue;
            }
        }
        // Números.
        if c.is_ascii_digit() {
            let end = number_end(code, i);
            push(&mut out, i, end, Token::Number);
            i = end;
            continue;
        }
        // Palabras (y "#include", "-eq", "!important"…).
        if is_ident_start(c)
            || ((c == '#' || c == '-' || c == '!' || c == '<')
                && r.keywords
                    .iter()
                    .any(|k| k.starts_with(c) && rest.starts_with(k)))
        {
            let first = c.len_utf8();
            let end = i
                + first
                + rest[first..]
                    .find(|ch: char| !(is_ident(ch) || ch == '-' && c == '-'))
                    .unwrap_or(rest.len() - first);
            let word = &code[i..end];
            let next = code[end..].trim_start_matches([' ', '\t']).chars().next();
            let token = if matches_kw(word, r.keywords) {
                Some(Token::Keyword)
            } else if matches_kw(word, r.types)
                || (r.capital_types
                    && word.chars().next().is_some_and(char::is_uppercase)
                    && word.chars().any(char::is_lowercase))
            {
                Some(Token::Type)
            } else if next == Some('(') || (next == Some('!') && r.at_attributes) {
                Some(Token::Function)
            } else {
                None
            };
            if let Some(t) = token {
                push(&mut out, i, end, t);
            }
            i = end;
            continue;
        }
        // CSS: "propiedad:" y "#colores".
        if r.keywords.contains(&"!important") && c == '#' {
            let end = i
                + 1
                + rest[1..]
                    .find(|ch: char| !ch.is_ascii_hexdigit())
                    .unwrap_or(rest.len() - 1);
            push(&mut out, i, end, Token::Number);
            i = end.max(i + 1);
            continue;
        }
        i += c.len_utf8();
    }
    if r.keywords.contains(&"!important") {
        css_properties(code, &mut out);
    }
    out.sort_by_key(|s| s.start);
    out
}

/// En CSS, las palabras antes de ":" dentro de llaves son propiedades.
fn css_properties(code: &str, out: &mut Vec<Span>) {
    let mut offset = 0;
    for line in code.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let lead = line.len() - trimmed.len();
        if let Some(colon) = trimmed.find(':') {
            let name = &trimmed[..colon];
            if !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !trimmed.trim_end().ends_with('{')
            {
                let start = offset + lead;
                let end = start + name.len();
                if !out.iter().any(|s| s.start < end && s.end > start) {
                    out.push(Span {
                        start,
                        end,
                        token: Token::Attribute,
                    });
                }
            }
        }
        offset += line.len();
    }
}

fn json(code: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < code.len() {
        let rest = &code[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if c == '"' {
            let end = string_end(code, i, '"');
            // Una clave: el texto va seguido de ":".
            let is_key = code[end..].trim_start().starts_with(':');
            out.push(Span {
                start: i,
                end,
                token: if is_key {
                    Token::Attribute
                } else {
                    Token::String
                },
            });
            i = end;
        } else if c.is_ascii_digit()
            || (c == '-' && rest[1..].starts_with(|d: char| d.is_ascii_digit()))
        {
            let end = number_end(code, i + c.len_utf8());
            out.push(Span {
                start: i,
                end,
                token: Token::Number,
            });
            i = end;
        } else if let Some(w) = ["true", "false", "null"]
            .iter()
            .find(|w| rest.starts_with(**w))
        {
            out.push(Span {
                start: i,
                end: i + w.len(),
                token: Token::Keyword,
            });
            i += w.len();
        } else {
            i += c.len_utf8();
        }
    }
    out
}

fn yaml(code: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut offset = 0;
    for line in code.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim_start();
        let lead = body.len() - trimmed.len();
        if trimmed.starts_with('#') {
            out.push(Span {
                start: offset + lead,
                end: offset + body.len(),
                token: Token::Comment,
            });
        } else {
            let item = if trimmed.starts_with("- ") { 2 } else { 0 };
            let content = &trimmed[item..];
            if let Some(colon) = content.find(':')
                && !content[..colon].contains(['"', '\'', ' '])
            {
                let start = offset + lead + item;
                out.push(Span {
                    start,
                    end: start + colon,
                    token: Token::Attribute,
                });
                let value = content[colon + 1..].trim();
                if !value.is_empty() {
                    let vstart = offset + body.len() - (content.len() - colon - 1)
                        + (content[colon + 1..].len() - content[colon + 1..].trim_start().len());
                    let vend = vstart + value.len();
                    let token = if value.starts_with(['"', '\'']) {
                        Some(Token::String)
                    } else if value.parse::<f64>().is_ok() {
                        Some(Token::Number)
                    } else if ["true", "false", "null", "yes", "no", "~"].contains(&value) {
                        Some(Token::Keyword)
                    } else {
                        None
                    };
                    if let Some(token) = token {
                        out.push(Span {
                            start: vstart,
                            end: vend,
                            token,
                        });
                    }
                }
            }
        }
        offset += line.len();
    }
    out
}

fn markup(code: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < code.len() {
        let rest = &code[i..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(code.len(), |p| i + p + 3);
            out.push(Span {
                start: i,
                end,
                token: Token::Comment,
            });
            i = end;
            continue;
        }
        if let Some(after_lt) = rest.strip_prefix('<') {
            // El nombre de la etiqueta.
            let name_start = i + after_lt
                .find(|c: char| c != '/' && c != '!' && c != '?')
                .map_or(1, |p| p + 1);
            let name_end = name_start
                + code[name_start..]
                    .find(|c: char| !(c.is_alphanumeric() || c == '-' || c == ':' || c == '_'))
                    .unwrap_or(code.len() - name_start);
            if name_end > name_start {
                out.push(Span {
                    start: name_start,
                    end: name_end,
                    token: Token::Tag,
                });
            }
            // Atributos y sus valores, hasta el ">".
            let close = code[i..].find('>').map_or(code.len(), |p| i + p);
            let mut j = name_end;
            while j < close {
                let c = code[j..].chars().next().unwrap_or(' ');
                if c == '"' || c == '\'' {
                    let end = string_end(code, j, c).min(close);
                    out.push(Span {
                        start: j,
                        end,
                        token: Token::String,
                    });
                    j = end;
                } else if is_ident_start(c) {
                    let end = j + code[j..close]
                        .find(|ch: char| !(is_ident(ch) || ch == '-' || ch == ':'))
                        .unwrap_or(close - j);
                    out.push(Span {
                        start: j,
                        end,
                        token: Token::Attribute,
                    });
                    j = end;
                } else {
                    j += c.len_utf8();
                }
            }
            i = close.max(i + 1);
            continue;
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out
}

fn diff(code: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut offset = 0;
    for line in code.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let token =
            if body.starts_with("+++") || body.starts_with("---") || body.starts_with("diff ") {
                Some(Token::Keyword)
            } else if body.starts_with("@@") {
                Some(Token::Function)
            } else if body.starts_with('+') {
                Some(Token::Inserted)
            } else if body.starts_with('-') {
                Some(Token::Deleted)
            } else {
                None
            };
        if let Some(token) = token {
            out.push(Span {
                start: offset,
                end: offset + body.len(),
                token,
            });
        }
        offset += line.len();
    }
    out
}

fn markdown(code: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut offset = 0;
    for line in code.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let t = body.trim_start();
        let lead = body.len() - t.len();
        if t.starts_with('#') {
            out.push(Span {
                start: offset + lead,
                end: offset + body.len(),
                token: Token::Keyword,
            });
        } else if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("> ") {
            out.push(Span {
                start: offset + lead,
                end: offset + lead + 1,
                token: Token::Tag,
            });
        }
        offset += line.len();
    }
    out
}

// ---------------------------------------------------------------------------
// Para el editor
// ---------------------------------------------------------------------------

/// El código con colores como Markdown para Slint: `color` da el color de
/// cada ficha (`#rrggbb`, o `None` para dejarla sin color). Cada línea queda
/// en su renglón, con su sangría (espacios que no se pierden) y los símbolos
/// escapados para que no se lean como formato.
pub fn to_markdown(
    code: &str,
    lang: &str,
    color: impl Fn(Token) -> Option<&'static str>,
) -> String {
    let spans = highlight(code, lang);
    let mut out = String::with_capacity(code.len() * 2);
    let mut pos = 0;
    let write_plain = |out: &mut String, text: &str| escape_into(out, text);
    for s in &spans {
        if s.start < pos {
            continue;
        }
        write_plain(&mut out, &code[pos..s.start]);
        match color(s.token) {
            Some(hex) => {
                // Una ficha puede cruzar líneas (un comentario /* */): se
                // abre y cierra el color en cada línea.
                for (n, part) in code[s.start..s.end].split('\n').enumerate() {
                    if n > 0 {
                        write_plain(&mut out, "\n");
                    }
                    if !part.is_empty() {
                        out.push_str("<font color=\"");
                        out.push_str(hex);
                        out.push_str("\">");
                        escape_into(&mut out, part);
                        out.push_str("</font>");
                    }
                }
            }
            None => write_plain(&mut out, &code[s.start..s.end]),
        }
        pos = s.end;
    }
    write_plain(&mut out, &code[pos..]);
    out
}

/// Escapa `text` para el Markdown de Slint, línea por línea: los espacios de
/// la sangría pasan a espacios que no se pierden, una línea vacía lleva uno
/// (si no, desaparecería) y los símbolos van con `\`.
fn escape_into(out: &mut String, text: &str) {
    let mut at_line_start = out.is_empty() || out.ends_with('\n');
    for c in text.chars() {
        match c {
            '\n' => {
                if at_line_start {
                    out.push('\u{a0}');
                }
                out.push('\n');
                at_line_start = true;
                continue;
            }
            '\r' => continue,
            ' ' if at_line_start || out.ends_with(' ') || out.ends_with('\u{a0}') => {
                out.push('\u{a0}')
            }
            '\t' => out.push_str("\u{a0}\u{a0}\u{a0}\u{a0}"),
            c if c.is_ascii_punctuation() => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
        if c != ' ' && c != '\t' {
            at_line_start = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(code: &str, lang: &str) -> Vec<(String, Token)> {
        highlight(code, lang)
            .into_iter()
            .map(|s| (code[s.start..s.end].to_string(), s.token))
            .collect()
    }

    #[test]
    fn rust_basico() {
        let t = tokens(
            "fn main() {\n    let x: u32 = 5; // hola\n    println!(\"hi\");\n}",
            "rust",
        );
        assert!(t.contains(&("fn".into(), Token::Keyword)));
        assert!(t.contains(&("main".into(), Token::Function)));
        assert!(t.contains(&("u32".into(), Token::Type)));
        assert!(t.contains(&("5".into(), Token::Number)));
        assert!(t.contains(&("// hola".into(), Token::Comment)));
        assert!(t.contains(&("\"hi\"".into(), Token::String)));
    }

    #[test]
    fn json_claves_y_valores() {
        let t = tokens("{\"nombre\": \"Ana\", \"edad\": 30, \"ok\": true}", "json");
        assert!(t.contains(&("\"nombre\"".into(), Token::Attribute)));
        assert!(t.contains(&("\"Ana\"".into(), Token::String)));
        assert!(t.contains(&("30".into(), Token::Number)));
        assert!(t.contains(&("true".into(), Token::Keyword)));
    }

    #[test]
    fn html_etiquetas() {
        let t = tokens("<div class=\"a\"><!-- x --></div>", "html");
        assert!(t.contains(&("div".into(), Token::Tag)));
        assert!(t.contains(&("class".into(), Token::Attribute)));
        assert!(t.contains(&("\"a\"".into(), Token::String)));
        assert!(t.contains(&("<!-- x -->".into(), Token::Comment)));
    }

    #[test]
    fn sql_sin_importar_mayusculas_y_python() {
        let t = tokens("SELECT name FROM users -- todos", "sql");
        assert!(t.contains(&("SELECT".into(), Token::Keyword)));
        assert!(t.contains(&("-- todos".into(), Token::Comment)));
        let t = tokens("def hola():\n    return None  # nada", "python");
        assert!(t.contains(&("def".into(), Token::Keyword)));
        assert!(t.contains(&("hola".into(), Token::Function)));
        assert!(t.contains(&("# nada".into(), Token::Comment)));
    }

    #[test]
    fn auto_adivina() {
        assert_eq!(detect("fn main() {\n    let a = 1;\n}"), "rust");
        assert_eq!(detect("def f(x):\n    return x"), "python");
        assert_eq!(detect("{\"a\": 1}"), "json");
        assert_eq!(detect("<div>hola</div>"), "html");
        assert_eq!(detect("SELECT * FROM t WHERE id = 1"), "sql");
        assert_eq!(detect("const a = () => 1;\nconsole.log(a);"), "javascript");
        assert_eq!(detect("#include <stdio.h>\nint main() {}"), "c");
        assert_eq!(detect("hola mundo"), "");
    }

    #[test]
    fn nombres_de_lenguajes() {
        assert_eq!(normalize("js"), "javascript");
        assert_eq!(normalize("C++"), "cpp");
        assert_eq!(label("py"), "Python");
        assert_eq!(label(""), "Auto");
        vermar_core::i18n::with_lang(vermar_core::Lang::Es, || {
            assert_eq!(label("txt"), "Texto plano");
        });
        vermar_core::i18n::with_lang(vermar_core::Lang::En, || {
            assert_eq!(label("txt"), "Plain text");
        });
    }

    #[test]
    fn markdown_respeta_sangria_y_lineas_vacias() {
        let md = to_markdown(
            "if x:\n\n    # nota\n    y = \"*a*\"",
            "python",
            |t| match t {
                Token::Keyword => Some("#ff0000"),
                Token::String => Some("#00ff00"),
                _ => None,
            },
        );
        // La línea vacía lleva un espacio fijo; la sangría, espacios fijos.
        assert!(md.contains("\n\u{a0}\n"), "{md:?}");
        assert!(md.contains("\u{a0}\u{a0}\u{a0}\u{a0}\\#"), "{md:?}");
        assert!(md.contains("<font color=\"#ff0000\">if</font>"), "{md:?}");
        // Los asteriscos van escapados para que no sean cursiva.
        assert!(md.contains("\\*a\\*"), "{md:?}");
    }
}
