//! Comandos propios sin recompilar: cada archivo `.ps1`, `.bat`, `.cmd` o
//! `.py` de `%APPDATA%\vermar\scripts` aparece como un comando.
//!
//! - Se buscan por título y palabras clave, como las apps.
//! - Si el script pide un argumento, se escribe después de su palabra clave:
//!   `nota comprar pan`.
//! - Modos: `silent` (sin ventana; avisa si falla), `terminal` (consola
//!   visible) y `copy` (copia al portapapeles lo que imprime).
//!
//! La carpeta se vuelve a leer cada vez que se abre el launcher, así que los
//! scripts nuevos o editados aparecen sin reiniciar.

mod script;

use std::io::ErrorKind;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use vermar_core::{Action, Icon, Outcome, Provider, Query, ResultItem, score};
use windows::Win32::Globalization::{GetOEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

pub use script::{Kind, Mode, Script};

/// Función para mostrar un aviso (título, texto). La app la conecta a la
/// notificación del ícono de la bandeja.
pub type Notify = Arc<dyn Fn(String, String) + Send + Sync>;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

const RUN: u32 = 0;
const RUN_WITH_ARGS: u32 = 1;
const EDIT: u32 = 2;
const REVEAL: u32 = 3;

/// Ejemplos que se crean la primera vez (solo si la carpeta no existe).
const EXAMPLES: &[(&str, &str)] = &[
    (
        "copiar-fecha.ps1",
        "# @vermar.title Copiar fecha y hora
# @vermar.description Copia la fecha y hora actuales (2026-11-16 14:05)
# @vermar.keywords timestamp hoy
# @vermar.mode copy
Get-Date -Format \"yyyy-MM-dd HH:mm\"
",
    ),
    (
        "agregar-nota.ps1",
        "# @vermar.title Agregar nota
# @vermar.description Agrega una línea con la fecha a Documentos\\notas.txt
# @vermar.keyword nota
# @vermar.argument Texto de la nota
# @vermar.mode silent
param([string]$Texto)
$archivo = Join-Path ([Environment]::GetFolderPath(\"MyDocuments\")) \"notas.txt\"
Add-Content -Path $archivo -Value (\"{0:yyyy-MM-dd HH:mm}  {1}\" -f (Get-Date), $Texto) -Encoding UTF8
",
    ),
    (
        "ver-mi-ip.bat",
        ":: @vermar.title Ver mi IP
:: @vermar.description Muestra la configuracion de red (ipconfig)
:: @vermar.keywords red internet direccion
:: @vermar.mode terminal
@echo off
ipconfig
pause
",
    ),
];

pub struct ScriptsProvider {
    dir: PathBuf,
    scripts: Vec<Script>,
    notify: Notify,
    /// Argumento escrito en la última búsqueda (`nota comprar pan` → `comprar pan`).
    args: String,
}

impl ScriptsProvider {
    /// Lee los scripts de `dir`. Si la carpeta no existe, la crea con ejemplos.
    pub fn new(dir: PathBuf, notify: Notify) -> Self {
        if !dir.exists() && std::fs::create_dir_all(&dir).is_ok() {
            for (name, body) in EXAMPLES {
                // Con BOM: PowerShell 5 lee así las tildes de los .ps1.
                let bytes = if name.ends_with(".ps1") {
                    [b"\xEF\xBB\xBF".as_slice(), body.as_bytes()].concat()
                } else {
                    body.replace('\n', "\r\n").into_bytes()
                };
                let _ = std::fs::write(dir.join(name), bytes);
            }
        }
        let scripts = script::scan(&dir);
        Self {
            dir,
            scripts,
            notify,
            args: String::new(),
        }
    }

    fn item(script: &Script, score: u32) -> ResultItem {
        let file = script
            .path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut subtitle = if script.description.is_empty() {
            format!("{} · {file}", script.kind.label())
        } else {
            script.description.clone()
        };
        if let Some(arg) = &script.argument {
            subtitle.push_str(&format!(
                " · escribe «{} {}»",
                script.keyword,
                arg.to_lowercase()
            ));
        }
        ResultItem::new(
            format!("script:{}", script.path.display()),
            script.title.clone(),
            Action::Custom(RUN),
        )
        .subtitle(subtitle)
        .icon(Icon::Builtin("script"))
        .kind("Script")
        .primary_label("Ejecutar")
        .score(score)
        .extra("Editar script", Action::Custom(EDIT))
        .extra("Mostrar en la carpeta", Action::Custom(REVEAL))
    }

    fn find(&self, item: &ResultItem) -> Option<&Script> {
        let path = item.key.strip_prefix("script:")?;
        self.scripts
            .iter()
            .find(|s| s.path.as_os_str() == std::ffi::OsStr::new(path))
    }
}

impl Provider for ScriptsProvider {
    fn name(&self) -> &'static str {
        "scripts"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let text = query.text;
        if text.is_empty() {
            return;
        }
        if let Some(s) = query
            .fuzzy
            .best_score(["Carpeta de scripts", "scripts comandos propios"])
        {
            out.push(
                ResultItem::new(
                    "scripts:folder",
                    "Carpeta de scripts",
                    Action::Open(self.dir.to_string_lossy().into_owned()),
                )
                .subtitle("Tus scripts como comandos")
                .icon(Icon::Builtin("folder"))
                .kind("Comando")
                .score(score::FUZZY_BASE + s),
            );
        }

        // "palabra argumento": el script con esa palabra va primero.
        let (first, rest) = text
            .split_once(' ')
            .map(|(a, b)| (a, b.trim()))
            .unwrap_or((text, ""));
        self.args.clear();
        for script in &self.scripts {
            if script.argument.is_some()
                && !rest.is_empty()
                && first.eq_ignore_ascii_case(&script.keyword)
            {
                self.args = rest.to_string();
                let mut item = Self::item(script, score::TOP);
                item.action = Action::Custom(RUN_WITH_ARGS);
                item.subtitle = format!("Enter ejecuta con: {rest}");
                out.push(item);
                continue;
            }
            let haystacks = [
                script.title.as_str(),
                script.keyword.as_str(),
                script.keywords.as_str(),
            ];
            if let Some(s) = query
                .fuzzy
                .best_score(haystacks.into_iter().filter(|h| !h.is_empty()))
            {
                out.push(Self::item(script, score::FUZZY_BASE + s));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(
            self.scripts
                .iter()
                .map(|s| Self::item(s, 0).subtitle("Scripts")),
        );
        out.push(
            ResultItem::new(
                "scripts:folder",
                "Carpeta de scripts",
                Action::Open(self.dir.to_string_lossy().into_owned()),
            )
            .subtitle("Scripts")
            .icon(Icon::Builtin("folder"))
            .kind("Comando"),
        );
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        let script = self
            .find(item)
            .ok_or("el script ya no está en la carpeta")?
            .clone();
        match id {
            // Si pide argumento y no lo escribiste, te deja escribiéndolo.
            RUN if script.argument.is_some() => {
                Ok(Outcome::SetQuery(format!("{} ", script.keyword)))
            }
            RUN => run(&script, None, self.notify.clone()).map(|_| Outcome::Hide),
            RUN_WITH_ARGS => {
                let args = self.args.clone();
                run(&script, Some(&args), self.notify.clone()).map(|_| Outcome::Hide)
            }
            EDIT => {
                Command::new("notepad.exe")
                    .arg(&script.path)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::Hide)
            }
            REVEAL => {
                Command::new("explorer.exe")
                    .raw_arg(format!("/select,\"{}\"", script.path.display()))
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::Hide)
            }
            _ => Ok(Outcome::Hide),
        }
    }

    fn on_show(&mut self) {
        // Son pocos archivos y solo se lee el inicio de cada uno: < 1 ms.
        self.scripts = script::scan(&self.dir);
    }
}

/// Arma el comando para ejecutar `script`. `python` es el programa a usar
/// para `.py` (primero se intenta con el lanzador `py`).
fn command(script: &Script, arg: Option<&str>, python: &str) -> Command {
    let mut cmd = match script.kind {
        Kind::PowerShell => {
            let mut c = Command::new("powershell.exe");
            c.args(["-NoProfile", "-ExecutionPolicy", "Bypass"]);
            if script.mode == Mode::Terminal {
                c.arg("-NoExit"); // que la consola no se cierre al terminar
            }
            c.arg("-File").arg(&script.path);
            c
        }
        // Rust escapa los argumentos de los .bat de forma segura (o falla al
        // ejecutar si no se puede), así que se pueden llamar directo.
        Kind::Batch => Command::new(&script.path),
        Kind::Python => {
            let mut c = Command::new(python);
            c.arg(&script.path).env("PYTHONIOENCODING", "utf-8");
            c
        }
    };
    if let Some(arg) = arg {
        cmd.arg(arg);
    }
    if let Some(dir) = script.path.parent() {
        cmd.current_dir(dir);
    }
    match script.mode {
        Mode::Terminal => {
            cmd.creation_flags(CREATE_NEW_CONSOLE);
        }
        Mode::Silent => {
            cmd.creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
        }
        Mode::Copy => {
            cmd.creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        }
    }
    cmd
}

fn spawn(script: &Script, arg: Option<&str>) -> Result<Child, String> {
    match command(script, arg, "py").spawn() {
        Err(e) if e.kind() == ErrorKind::NotFound && script.kind == Kind::Python => {
            command(script, arg, "python").spawn()
        }
        other => other,
    }
    .map_err(|e| format!("no se pudo ejecutar «{}»: {e}", script.title))
}

/// Ejecuta el script. En los modos sin ventana, un hilo espera a que termine
/// para avisar si falló o copiar lo que imprimió.
pub fn run(script: &Script, arg: Option<&str>, notify: Notify) -> Result<(), String> {
    let child = spawn(script, arg)?;
    if script.mode == Mode::Terminal {
        return Ok(());
    }
    let title = script.title.clone();
    let mode = script.mode;
    let _ = std::thread::Builder::new()
        .name("script".into())
        .spawn(move || {
            let Ok(output) = child.wait_with_output() else {
                return;
            };
            if !output.status.success() {
                let err = decode(&output.stderr);
                let detail = err
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("terminó con código {:?}", output.status.code()));
                notify(format!("«{title}» falló"), detail);
                return;
            }
            if mode == Mode::Copy {
                let text = decode(&output.stdout).trim_end().to_string();
                if text.is_empty() {
                    notify(format!("«{title}» no imprimió nada"), String::new());
                } else if let Err(e) = vermar_clipboard::set_text(&text) {
                    notify(format!("«{title}»: no se pudo copiar"), e);
                } else {
                    notify(format!("«{title}»: copiado"), preview(&text, 120));
                }
            }
        });
    Ok(())
}

/// Texto que imprimió un programa: UTF-8 si lo es; si no, la página de
/// códigos de la consola (la que usan `cmd` y PowerShell 5, p. ej. 850).
pub fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.replace("\r\n", "\n");
    }
    // SAFETY: MultiByteToWideChar solo lee `bytes` y escribe en `wide`, cuyo
    // tamaño le pasamos (primero pedimos cuánto necesita).
    let wide = unsafe {
        let cp = GetOEMCP();
        let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
        let len = MultiByteToWideChar(cp, flags, bytes, None);
        let mut wide = vec![0u16; len.max(0) as usize];
        MultiByteToWideChar(cp, flags, bytes, Some(&mut wide));
        wide
    };
    String::from_utf16_lossy(&wide).replace("\r\n", "\n")
}

fn preview(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max {
        let cut: String = flat.chars().take(max - 1).collect();
        format!("{cut}…")
    } else {
        flat
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use vermar_core::Fuzzy;

    fn provider(dir: &Path) -> ScriptsProvider {
        ScriptsProvider::new(dir.to_path_buf(), Arc::new(|_, _| {}))
    }

    fn run_query(p: &mut ScriptsProvider, text: &str) -> Vec<ResultItem> {
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(text);
        let mut q = Query {
            text,
            raw: text,
            fuzzy: &mut fuzzy,
        };
        let mut out = Vec::new();
        p.query(&mut q, &mut out);
        out.sort_by_key(|r| std::cmp::Reverse(r.score));
        out
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vermar-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn crea_ejemplos_y_los_encuentra() {
        let dir = temp_dir("ejemplos");
        let mut p = provider(&dir);
        assert_eq!(p.scripts.len(), EXAMPLES.len());

        let out = run_query(&mut p, "copiar fecha");
        assert_eq!(out[0].title, "Copiar fecha y hora");

        // Palabra clave + argumento.
        let out = run_query(&mut p, "nota comprar pan");
        assert_eq!(out[0].title, "Agregar nota");
        assert_eq!(out[0].action, Action::Custom(RUN_WITH_ARGS));
        assert_eq!(p.args, "comprar pan");

        // Sin argumento, Enter deja escribiéndolo.
        let out = run_query(&mut p, "agregar nota");
        let outcome = p.run_custom(&out[0], RUN).unwrap();
        assert_eq!(outcome, Outcome::SetQuery("nota ".into()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copia_lo_que_imprime_un_bat() {
        let dir = temp_dir("bat");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hola.bat");
        std::fs::write(
            &path,
            ":: @vermar.mode copy\r\n@echo off\r\necho hola %1\r\n",
        )
        .unwrap();
        let script = Script::load(&path).unwrap();
        let output = command(&script, Some("mundo"), "py").output().unwrap();
        assert_eq!(decode(&output.stdout).trim(), "hola mundo");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decodifica_texto_de_consola() {
        assert_eq!(decode(b"hola\r\n"), "hola\n");
        // "é" en la página 850 es 0x82 (no es UTF-8 válido).
        if unsafe { GetOEMCP() } == 850 {
            assert_eq!(decode(b"caf\x82"), "café");
        }
    }
}
