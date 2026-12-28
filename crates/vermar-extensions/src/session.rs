//! El proceso del puente (`node bridge/host.js …`) de un comando abierto:
//! lo arranca, lee lo que manda y le escribe los eventos.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

use serde_json::Value;
use vermar_core::{i18n, t};

use crate::manifest::Extension;

/// Dónde está el puente: junto a `vermar.exe` (`bridge\host.js`), o el de la
/// carpeta del proyecto mientras se programa. `VERMAR_BRIDGE` lo cambia.
pub fn bridge_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VERMAR_BRIDGE") {
        return Some(PathBuf::from(dir));
    }
    let next_to_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("bridge")));
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("bridge");
    [next_to_exe, Some(dev)]
        .into_iter()
        .flatten()
        .find(|d| d.join("host.js").is_file())
}

/// Un comando corriendo.
pub struct Session {
    child: Child,
    stdin: ChildStdin,
}

impl Session {
    /// Arranca el comando. `on_line` recibe cada mensaje del puente (en otro
    /// hilo) y `on_exit` se llama cuando el proceso termina, con lo último
    /// que escribió en sus registros.
    pub fn start(
        ext: &Extension,
        command: &str,
        launch: &Value,
        on_line: impl Fn(Value) + Send + 'static,
        on_exit: impl FnOnce(String) + Send + 'static,
    ) -> Result<Session, String> {
        let bridge = bridge_dir().ok_or_else(|| {
            t(
                "No encuentro el puente de extensiones (bridge\\host.js).",
                "Extension bridge not found (bridge\\host.js).",
            )
            .to_string()
        })?;
        let data = crate::manifest::data_dir(&ext.name).ok_or_else(|| {
            t("No encuentro la carpeta de datos.", "Data folder not found.").to_string()
        })?;
        let mut cmd = Command::new("node");
        // Las contraseñas no van en un archivo ni en la línea de comandos.
        match crate::preferences::Saved::read(&ext.name).secrets() {
            Some(secrets) => cmd.env("VERMAR_SECRETS", secrets),
            None => cmd.env_remove("VERMAR_SECRETS"),
        };
        cmd.env("VERMAR_LAUNCH", launch.to_string());
        cmd.env("VERMAR_THEME", if crate::tree::is_light() { "light" } else { "dark" });
        cmd.env("VERMAR_LOGIN", crate::login::for_bridge(&ext.name, &ext.preferences));
        cmd.arg(bridge.join("host.js"))
            .arg("--ext")
            .arg(&ext.dir)
            .arg("--command")
            .arg(command)
            .arg("--support")
            .arg(data.join("support"))
            .arg("--cache")
            .arg(data.join("build"))
            .arg("--prefs")
            .arg(crate::preferences::plain_file(&data))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Sin la ventana negra de la consola.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                t(
                    "Para usar extensiones hace falta Node.js (nodejs.org).",
                    "Using extensions requires Node.js (nodejs.org).",
                )
                .to_string()
            } else if i18n::is_en() {
                format!("Could not open the extension: {e}")
            } else {
                format!("No se pudo abrir la extensión: {e}")
            }
        })?;
        let stdin = child.stdin.take().ok_or(t("sin entrada", "no stdin"))?;
        let stdout = child.stdout.take().ok_or(t("sin salida", "no stdout"))?;
        let stderr = child.stderr.take().ok_or(t("sin registros", "no stderr"))?;
        // Los registros: se guardan los últimos renglones por si falla.
        let log = std::thread::Builder::new()
            .name("ext-log".into())
            .spawn(move || {
                let mut last: Vec<String> = Vec::new();
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if line.contains("DeprecationWarning") || line.contains("--trace-deprecation") {
                        continue;
                    }
                    last.push(line);
                    if last.len() > 8 {
                        last.remove(0);
                    }
                }
                last.join("\n")
            })
            .map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name("ext-bridge".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Ok(value) = serde_json::from_str::<Value>(&line) {
                        on_line(value);
                    }
                }
                on_exit(log.join().unwrap_or_default());
            })
            .map_err(|e| e.to_string())?;
        Ok(Session { child, stdin })
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Le manda un mensaje al puente.
    pub fn send(&mut self, message: &Value) {
        let mut line = message.to_string();
        line.push('\n');
        let _ = self.stdin.write_all(line.as_bytes());
        let _ = self.stdin.flush();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El API que usan las extensiones tiene que cargar: un error ahí las
    /// tumba a todas.
    #[test]
    fn el_puente_carga() {
        let Some(bridge) = bridge_dir().filter(|d| d.join("node_modules").is_dir()) else {
            return;
        };
        let run = Command::new("node")
            .args(["-e", "const a = require('./src/api'); if (!a.List || !a.Action.Push || !a.ActionPanel.Item) process.exit(3)"])
            .current_dir(bridge)
            .output();
        // Sin Node no hay qué probar.
        if let Ok(out) = run {
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
    }
}
