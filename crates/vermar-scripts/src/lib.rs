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
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vermar_core::{
    Action, ActionStyle, Icon, Outcome, Provider, Query, ResultItem, i18n, score, t,
};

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

/// Ejemplos en inglés (si el idioma activo es inglés la primera vez).
const EXAMPLES_EN: &[(&str, &str)] = &[
    (
        "copy-date.ps1",
        "# @vermar.title Copy Date and Time
# @vermar.description Copies the current date and time (2026-11-16 14:05)
# @vermar.keywords timestamp today
# @vermar.mode copy
Get-Date -Format \"yyyy-MM-dd HH:mm\"
",
    ),
    (
        "add-note.ps1",
        "# @vermar.title Add Note
# @vermar.description Appends a timestamped line to Documents\\notes.txt
# @vermar.keyword note
# @vermar.argument Note text
# @vermar.mode silent
param([string]$Text)
$file = Join-Path ([Environment]::GetFolderPath(\"MyDocuments\")) \"notes.txt\"
Add-Content -Path $file -Value (\"{0:yyyy-MM-dd HH:mm}  {1}\" -f (Get-Date), $Text) -Encoding UTF8
",
    ),
    (
        "show-my-ip.bat",
        ":: @vermar.title Show My IP
:: @vermar.description Shows network configuration (ipconfig)
:: @vermar.keywords network internet address
:: @vermar.mode terminal
@echo off
ipconfig
pause
",
    ),
];

pub struct ScriptsProvider {
    dir: PathBuf,
    scripts: Arc<Mutex<Vec<Script>>>,
    scanning: Arc<AtomicBool>,
    last_scan: Arc<Mutex<Option<Instant>>>,
    notify: Notify,
    /// Argumento escrito en la última búsqueda (`nota comprar pan` → `comprar pan`).
    args: String,
}

fn ensure_examples(dir: &Path, en: bool) {
    if !dir.exists() && std::fs::create_dir_all(dir).is_ok() {
        let examples = if en { EXAMPLES_EN } else { EXAMPLES };
        for (name, body) in examples {
            // Con BOM: PowerShell 5 lee así las tildes de los .ps1.
            let bytes = if name.ends_with(".ps1") {
                [b"\xEF\xBB\xBF".as_slice(), body.as_bytes()].concat()
            } else {
                body.replace('\n', "\r\n").into_bytes()
            };
            let _ = std::fs::write(dir.join(name), bytes);
        }
    }
}

impl ScriptsProvider {
    /// Lee los scripts de `dir`. Si la carpeta no existe, la crea con ejemplos.
    pub fn new(dir: PathBuf, notify: Notify) -> Self {
        ensure_examples(&dir, i18n::is_en());
        let scripts = script::scan(&dir);
        Self {
            dir,
            scripts: Arc::new(Mutex::new(scripts)),
            scanning: Arc::new(AtomicBool::new(false)),
            last_scan: Arc::new(Mutex::new(Some(Instant::now()))),
            notify,
            args: String::new(),
        }
    }

    /// Igual que [`Self::new`], pero lee la carpeta en un hilo de baja prioridad
    /// para no bloquear el arranque ni la interfaz (sobre todo si Defender revisa
    /// los `.ps1` / `.bat` al encender el PC).
    pub fn new_async(dir: PathBuf, notify: Notify) -> Self {
        let provider = Self {
            dir,
            scripts: Arc::new(Mutex::new(Vec::new())),
            scanning: Arc::new(AtomicBool::new(false)),
            last_scan: Arc::new(Mutex::new(None)),
            notify,
            args: String::new(),
        };
        provider.start_scan(true);
        provider
    }

    fn start_scan(&self, create_examples: bool) {
        if self.scanning.swap(true, Ordering::AcqRel) {
            return;
        }
        let dir = self.dir.clone();
        let scripts = self.scripts.clone();
        let scanning = self.scanning.clone();
        let last_scan = self.last_scan.clone();
        let en = i18n::is_en();
        let spawned = std::thread::Builder::new()
            .name("scripts-scan".into())
            .spawn(move || {
                // SAFETY: solo baja la prioridad de este mismo hilo.
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::System::Threading::{
                        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                    };
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                if create_examples {
                    ensure_examples(&dir, en);
                }
                let found = script::scan(&dir);
                *scripts.lock().unwrap_or_else(|e| e.into_inner()) = found;
                *last_scan.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
                scanning.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            self.scanning.store(false, Ordering::Release);
        }
    }

    fn snapshot(&self) -> Vec<Script> {
        self.scripts.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn folder_item(&self, subtitle: &'static str) -> ResultItem {
        ResultItem::new(
            "scripts:folder",
            t("Carpeta de scripts", "Scripts Folder"),
            Action::Open(self.dir.to_string_lossy().into_owned()),
        )
        .alt_title(t("Scripts Folder", "Carpeta de scripts"))
        .subtitle(subtitle)
        .icon(Icon::Builtin("folder"))
        .command()
        .primary_label(t("Abrir", "Open"))
        .primary_icon("folder")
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
            if i18n::is_en() {
                subtitle.push_str(&format!(
                    " · type \"{} {}\"",
                    script.keyword,
                    arg.to_lowercase()
                ));
            } else {
                subtitle.push_str(&format!(
                    " · escribe «{} {}»",
                    script.keyword,
                    arg.to_lowercase()
                ));
            }
        }
        ResultItem::new(
            format!("script:{}", script.path.display()),
            script.title.clone(),
            Action::Custom(RUN),
        )
        .subtitle(subtitle)
        .icon(Icon::Builtin("script"))
        .kind("Script")
        .primary_label(t("Ejecutar", "Run"))
        .primary_icon("run")
        .score(score)
        .extra_styled(
            t("Editar script", "Edit Script"),
            Action::Custom(EDIT),
            ActionStyle::new("pencil", 1),
        )
        .extra_styled(
            t("Mostrar en la carpeta", "Show in Folder"),
            Action::Custom(REVEAL),
            ActionStyle::new("folder", 2),
        )
    }

    fn find(&self, item: &ResultItem) -> Option<Script> {
        let path = item.key.strip_prefix("script:")?;
        self.scripts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|s| s.path.as_os_str() == std::ffi::OsStr::new(path))
            .cloned()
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
        if let Some(s) = query.fuzzy.best_score([
            "Carpeta de scripts",
            "Scripts Folder",
            "scripts folder custom commands comandos propios",
        ]) {
            out.push(
                self.folder_item(t("Tus scripts como comandos", "Your scripts as commands"))
                    .score(score::FUZZY_BASE + s),
            );
        }

        // "palabra argumento": el script con esa palabra va primero.
        let (first, rest) = text
            .split_once(' ')
            .map(|(a, b)| (a, b.trim()))
            .unwrap_or((text, ""));
        self.args.clear();
        for script in &self.snapshot() {
            if script.argument.is_some()
                && !rest.is_empty()
                && first.eq_ignore_ascii_case(&script.keyword)
            {
                self.args = rest.to_string();
                let mut item = Self::item(script, score::TOP);
                item.action = Action::Custom(RUN_WITH_ARGS);
                item.subtitle = if i18n::is_en() {
                    format!("Enter runs with: {rest}")
                } else {
                    format!("Enter ejecuta con: {rest}")
                };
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
            self.snapshot()
                .iter()
                .map(|s| Self::item(s, 0).subtitle("Scripts")),
        );
        out.push(self.folder_item("Scripts"));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if key == "scripts:folder" {
            return Some(self.folder_item("Scripts"));
        }
        let path = key.strip_prefix("script:")?;
        self.snapshot()
            .iter()
            .find(|s| s.path.as_os_str() == std::ffi::OsStr::new(path))
            .map(|s| Self::item(s, 0).subtitle("Scripts"))
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        let script = self.find(item).ok_or_else(|| {
            t(
                "el script ya no está en la carpeta",
                "the script is no longer in the folder",
            )
            .to_string()
        })?;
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
                vermar_core::os::reveal(&script.path.to_string_lossy())?;
                Ok(Outcome::Hide)
            }
            _ => Ok(Outcome::Hide),
        }
    }

    fn on_show(&mut self) {
        // Reescanea en segundo plano (nunca bloquea la apertura de Vermar).
        let stale = self
            .last_scan
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(2));
        if stale {
            self.start_scan(false);
        }
    }
}

/// Las opciones de ventana de Windows; en los demás sistemas no hay.
#[cfg(windows)]
fn creation_flags(cmd: &mut Command, flags: u32) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(flags);
}

#[cfg(not(windows))]
fn creation_flags(_cmd: &mut Command, _flags: u32) {}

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
            creation_flags(&mut cmd, CREATE_NEW_CONSOLE);
        }
        Mode::Silent => {
            creation_flags(&mut cmd, CREATE_NO_WINDOW);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
        }
        Mode::Copy => {
            creation_flags(&mut cmd, CREATE_NO_WINDOW);
            cmd.stdin(Stdio::null())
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
    .map_err(|e| {
        if i18n::is_en() {
            format!("could not run \"{}\": {e}", script.title)
        } else {
            format!("no se pudo ejecutar «{}»: {e}", script.title)
        }
    })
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
    let en = i18n::is_en();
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
                    .unwrap_or_else(|| {
                        if en {
                            format!("exited with code {:?}", output.status.code())
                        } else {
                            format!("terminó con código {:?}", output.status.code())
                        }
                    });
                let heading = if en {
                    format!("\"{title}\" failed")
                } else {
                    format!("«{title}» falló")
                };
                notify(heading, detail);
                return;
            }
            if mode == Mode::Copy {
                let text = decode(&output.stdout).trim_end().to_string();
                if text.is_empty() {
                    let heading = if en {
                        format!("\"{title}\" printed nothing")
                    } else {
                        format!("«{title}» no imprimió nada")
                    };
                    notify(heading, String::new());
                } else if let Err(e) = vermar_clipboard::set_text(&text) {
                    let heading = if en {
                        format!("\"{title}\": could not copy")
                    } else {
                        format!("«{title}»: no se pudo copiar")
                    };
                    notify(heading, e);
                } else {
                    let heading = if en {
                        format!("\"{title}\": copied")
                    } else {
                        format!("«{title}»: copiado")
                    };
                    notify(heading, preview(&text, 120));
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
    decode_console(bytes).replace("\r\n", "\n")
}

/// Con la página de códigos de la consola.
#[cfg(windows)]
fn decode_console(bytes: &[u8]) -> String {
    use windows::Win32::Globalization::{
        GetOEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar,
    };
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
    String::from_utf16_lossy(&wide)
}

#[cfg(not(windows))]
fn decode_console(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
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
        i18n::with_lang(vermar_core::Lang::Es, || {
            let dir = temp_dir("ejemplos");
            let mut p = provider(&dir);
            assert_eq!(p.snapshot().len(), EXAMPLES.len());

            let out = run_query(&mut p, "copiar fecha");
            assert_eq!(out[0].title, "Copiar fecha y hora");
            assert_eq!(out[0].primary_label, Some("Ejecutar"));
            assert_eq!(out[0].primary_style, ActionStyle::icon("run"));
            assert_eq!(out[0].extra_actions[0].label, "Editar script");
            assert_eq!(out[0].extra_actions[0].style, ActionStyle::new("pencil", 1));
            assert_eq!(out[0].extra_actions[1].label, "Mostrar en la carpeta");
            assert_eq!(out[0].extra_actions[1].style, ActionStyle::new("folder", 2));

            // Palabra clave + argumento.
            let out = run_query(&mut p, "nota comprar pan");
            assert_eq!(out[0].title, "Agregar nota");
            assert_eq!(out[0].action, Action::Custom(RUN_WITH_ARGS));
            assert_eq!(out[0].subtitle, "Enter ejecuta con: comprar pan");
            assert_eq!(p.args, "comprar pan");

            // Sin argumento, Enter deja escribiéndolo.
            let out = run_query(&mut p, "agregar nota");
            let outcome = p.run_custom(&out[0], RUN).unwrap();
            assert_eq!(outcome, Outcome::SetQuery("nota ".into()));
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[test]
    fn crea_ejemplos_en_ingles_y_estilos() {
        i18n::with_lang(vermar_core::Lang::En, || {
            let dir = temp_dir("examples-en");
            let mut p = provider(&dir);
            assert_eq!(p.snapshot().len(), EXAMPLES_EN.len());

            let out = run_query(&mut p, "copy date");
            assert_eq!(out[0].title, "Copy Date and Time");
            assert_eq!(out[0].primary_label, Some("Run"));
            assert_eq!(out[0].primary_style, ActionStyle::icon("run"));
            assert_eq!(out[0].extra_actions[0].label, "Edit Script");
            assert_eq!(out[0].extra_actions[0].style, ActionStyle::new("pencil", 1));
            assert_eq!(out[0].extra_actions[1].label, "Show in Folder");
            assert_eq!(out[0].extra_actions[1].style, ActionStyle::new("folder", 2));

            let out = run_query(&mut p, "note buy bread");
            assert_eq!(out[0].title, "Add Note");
            assert_eq!(out[0].action, Action::Custom(RUN_WITH_ARGS));
            assert_eq!(out[0].subtitle, "Enter runs with: buy bread");
            assert_eq!(p.args, "buy bread");

            let out = run_query(&mut p, "add note");
            let outcome = p.run_custom(&out[0], RUN).unwrap();
            assert_eq!(outcome, Outcome::SetQuery("note ".into()));

            let out = run_query(&mut p, "scripts folder");
            assert_eq!(out[0].title, "Scripts Folder");
            assert_eq!(out[0].alt_title.as_deref(), Some("Carpeta de scripts"));
            assert_eq!(out[0].kind, "Command");
            assert!(out[0].is_command);
            assert_eq!(out[0].primary_label, Some("Open"));
            assert_eq!(out[0].primary_style, ActionStyle::icon("folder"));

            let missing = ResultItem::new("script:missing", "Missing", Action::Custom(RUN));
            assert_eq!(
                p.run_custom(&missing, RUN).unwrap_err(),
                "the script is no longer in the folder"
            );

            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[cfg(windows)]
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
        #[cfg(windows)]
        if unsafe { windows::Win32::Globalization::GetOEMCP() } == 850 {
            assert_eq!(decode(b"caf\x82"), "café");
        }
    }
}
