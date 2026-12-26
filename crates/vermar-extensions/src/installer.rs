//! Descarga, instala y desinstala extensiones de Raycast desde el fork de
//! GitHub (`ver0nica1/raycast-extensions`).
//!
//! 1. Pide el árbol de archivos de `extensions/<slug>` (una sola llamada al API
//!    de GitHub).
//! 2. Descarga solo los archivos necesarios desde `raw.githubusercontent.com`
//!    (saltando capturas de `metadata/`, `media/`, etc.) en una carpeta temporal.
//! 3. Corre `bridge/install.js` para limpiar el `package.json`, bajar sus
//!    dependencias (sin `@raycast/api` ni `@raycast/utils`) y moverla a
//!    `%LOCALAPPDATA%\vermar\extensions\<slug>`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use vermar_core::{i18n, t};

use crate::catalog::{BRANCH, REPO, encode_path, raw_url};
use crate::manifest;
use crate::session::bridge_dir;

#[derive(Deserialize)]
struct GitTree {
    #[serde(default)]
    tree: Vec<TreeEntry>,
}

#[derive(Deserialize)]
struct TreeEntry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct InstallReply {
    ok: bool,
    #[serde(default)]
    code: Option<String>,
    error: Option<String>,
}

struct Cleanup(Vec<PathBuf>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        for dir in &self.0 {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn http_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(25)))
        .http_status_as_error(false)
        .build();
    ureq::Agent::new_with_config(config)
}

/// Valida que `slug` sea un nombre de carpeta seguro (sin rutas ni `..`).
pub fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && !slug.starts_with('.')
        && !slug.contains("..")
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// ¿Esta ruta dentro de la extensión es segura para escribirla en disco?
fn is_safe_rel_path(rel: &str) -> bool {
    if rel.is_empty() || rel.starts_with('/') || rel.starts_with('\\') {
        return false;
    }
    for part in rel.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') {
            return false;
        }
    }
    true
}

/// Archivos que no hacen falta para correr la extensión (capturas grandes, lockfiles…).
fn should_skip_path(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or(rel);
    if matches!(
        first,
        "metadata" | "media" | "node_modules" | ".git" | ".vermar"
    ) {
        return true;
    }
    matches!(
        rel.rsplit('/').next().unwrap_or(rel),
        "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml" | ".DS_Store"
    )
}

/// Descarga e instala la extensión `slug` desde el fork en GitHub.
/// Bloquea el hilo actual: llamarla desde un hilo en segundo plano.
pub fn install(slug: &str) -> Result<(), String> {
    if !is_valid_slug(slug) {
        return Err(t("Nombre de extensión no válido.", "Invalid extension name.").into());
    }
    let bridge = bridge_dir().ok_or_else(|| {
        t(
            "No encuentro el puente de extensiones (bridge\\install.js).",
            "Extension bridge not found (bridge\\install.js).",
        )
        .to_string()
    })?;
    let install_js = bridge.join("install.js");
    if !install_js.is_file() {
        return Err(t(
            "No encuentro bridge\\install.js.",
            "bridge\\install.js not found.",
        )
        .into());
    }
    let ext_root = manifest::extensions_dir().ok_or_else(|| {
        t(
            "No encuentro la carpeta de extensiones de Vermar.",
            "Vermar extensions folder not found.",
        )
        .to_string()
    })?;
    std::fs::create_dir_all(&ext_root).map_err(|e| {
        if i18n::is_en() {
            format!("Could not create extensions folder: {e}")
        } else {
            format!("No se pudo crear la carpeta de extensiones: {e}")
        }
    })?;

    let agent = http_agent();
    let files = list_extension_files(&agent, slug)?;
    if !files.iter().any(|p| p == "package.json") {
        return Err(t(
            "La extensión en GitHub no tiene package.json.",
            "The extension on GitHub has no package.json.",
        )
        .into());
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let staging = ext_root.join(".staging");
    let download_dir = staging.join(format!("{slug}-src-{}-{stamp}", std::process::id()));
    let build_dir = staging.join(format!("{slug}-out-{}-{stamp}", std::process::id()));
    let _cleanup = Cleanup(vec![download_dir.clone(), build_dir.clone()]);

    std::fs::create_dir_all(&download_dir).map_err(|e| {
        if i18n::is_en() {
            format!("Could not prepare download: {e}")
        } else {
            format!("No se pudo preparar la descarga: {e}")
        }
    })?;

    download_files(&agent, slug, &files, &download_dir)?;
    run_bridge_installer(&install_js, &download_dir, &build_dir, slug)?;

    let final_dir = ext_root.join(slug);
    if final_dir.exists() {
        std::fs::remove_dir_all(&final_dir).map_err(|e| {
            if i18n::is_en() {
                format!("Could not replace the previous version: {e}")
            } else {
                format!("No se pudo reemplazar la versión anterior: {e}")
            }
        })?;
    }
    std::fs::rename(&build_dir, &final_dir).map_err(|e| {
        if i18n::is_en() {
            format!("Could not finish installing the extension: {e}")
        } else {
            format!("No se pudo terminar de instalar la extensión: {e}")
        }
    })?;
    Ok(())
}

/// Desinstala la extensión `slug` y borra su caché y datos guardados.
pub fn uninstall(slug: &str) -> Result<(), String> {
    if !is_valid_slug(slug) {
        return Err(t("Nombre de extensión no válido.", "Invalid extension name.").into());
    }
    let ext_root = manifest::extensions_dir().ok_or_else(|| {
        t(
            "No encuentro la carpeta de extensiones de Vermar.",
            "Vermar extensions folder not found.",
        )
        .to_string()
    })?;
    let dir = ext_root.join(slug);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| {
            if i18n::is_en() {
                format!("Could not remove the extension: {e}")
            } else {
                format!("No se pudo borrar la extensión: {e}")
            }
        })?;
    }
    if let Some(data) = manifest::data_dir(slug)
        && data.exists()
    {
        let _ = std::fs::remove_dir_all(data);
    }
    Ok(())
}

fn list_extension_files(agent: &ureq::Agent, slug: &str) -> Result<Vec<String>, String> {
    let url = format!(
        "https://api.github.com/repos/{REPO}/git/trees/{BRANCH}:extensions/{}?recursive=1",
        encode_path(slug)
    );
    let mut response = agent
        .get(&url)
        .header("User-Agent", "vermar")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| {
            t(
                "Sin conexión con GitHub. Revisa tu internet.",
                "Could not connect to GitHub. Check your internet connection.",
            )
            .to_string()
        })?;
    let status = response.status().as_u16();
    if status == 404 {
        return Err(t(
            "No encontré esa extensión en el repositorio.",
            "Could not find that extension in the repository.",
        )
        .into());
    }
    if status == 403 || status == 429 {
        return Err(t(
            "GitHub limitó las descargas por ahora. Intenta en unos minutos.",
            "GitHub rate-limited downloads for now. Try again in a few minutes.",
        )
        .into());
    }
    if status >= 400 {
        return Err(if i18n::is_en() {
            format!("GitHub returned an error ({status}).")
        } else {
            format!("GitHub devolvió un error ({status}).")
        });
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(4 << 20)
        .read_to_string()
        .map_err(|_| {
            t(
                "No se pudo leer la respuesta de GitHub.",
                "Could not read GitHub's response.",
            )
            .to_string()
        })?;
    let tree: GitTree = serde_json::from_str(&body).map_err(|_| {
        t(
            "Respuesta inesperada de GitHub.",
            "Unexpected response from GitHub.",
        )
        .to_string()
    })?;
    let files: Vec<String> = tree
        .tree
        .into_iter()
        .filter(|e| e.kind == "blob" && is_safe_rel_path(&e.path) && !should_skip_path(&e.path))
        .map(|e| e.path)
        .collect();
    if files.is_empty() {
        return Err(t(
            "La carpeta de la extensión está vacía.",
            "The extension folder is empty.",
        )
        .into());
    }
    Ok(files)
}

fn download_files(
    agent: &ureq::Agent,
    slug: &str,
    files: &[String],
    dest: &Path,
) -> Result<(), String> {
    let queue = Mutex::new(files.iter().map(String::as_str).collect::<Vec<_>>());
    let first_err: Mutex<Option<String>> = Mutex::new(None);
    let workers = files.len().clamp(1, 6);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if first_err.lock().unwrap().is_some() {
                    break;
                }
                let Some(rel) = queue.lock().unwrap().pop() else {
                    break;
                };
                if let Err(e) = download_one(agent, slug, rel, dest) {
                    let mut err = first_err.lock().unwrap();
                    if err.is_none() {
                        *err = Some(e);
                    }
                    break;
                }
            });
        }
    });

    if let Some(e) = first_err.into_inner().unwrap() {
        return Err(e);
    }
    Ok(())
}

fn download_one(agent: &ureq::Agent, slug: &str, rel: &str, dest: &Path) -> Result<(), String> {
    let url = raw_url(slug, rel);
    let mut response = agent
        .get(&url)
        .header("User-Agent", "vermar")
        .call()
        .map_err(|_| {
            if i18n::is_en() {
                format!("Could not download {rel}.")
            } else {
                format!("No se pudo descargar {rel}.")
            }
        })?;
    let status = response.status().as_u16();
    if status >= 400 {
        return Err(if i18n::is_en() {
            format!("Could not download {rel} (HTTP {status}).")
        } else {
            format!("No se pudo descargar {rel} (HTTP {status}).")
        });
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(16 << 20)
        .read_to_vec()
        .map_err(|_| {
            if i18n::is_en() {
                format!("Error reading {rel}.")
            } else {
                format!("Error al leer {rel}.")
            }
        })?;
    let mut out_path = dest.to_path_buf();
    for part in rel.split('/') {
        out_path.push(part);
    }
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            if i18n::is_en() {
                format!("Could not create folder for {rel}: {e}")
            } else {
                format!("No se pudo crear carpeta para {rel}: {e}")
            }
        })?;
    }
    std::fs::write(&out_path, &bytes).map_err(|e| {
        if i18n::is_en() {
            format!("Could not save {rel}: {e}")
        } else {
            format!("No se pudo guardar {rel}: {e}")
        }
    })?;
    Ok(())
}

/// Los problemas que el instalador reconoce, en el idioma elegido.
fn known_problem(code: &str) -> Option<&'static str> {
    Some(match code {
        "mac-only" => t("Esta extensión es solo para Mac.", "This extension is Mac only."),
        "oauth" => t(
            "Todavía no es compatible: pide iniciar sesión con una cuenta de Raycast.",
            "Not supported yet: it requires signing in through Raycast.",
        ),
        "rust-missing" => t(
            "Tiene una parte en Rust que todavía no está compilada. Para usarla hace falta Rust (rustup.rs).",
            "Part of it is written in Rust and isn't compiled yet. Using it requires Rust (rustup.rs).",
        ),
        _ => return None,
    })
}

fn run_bridge_installer(
    install_js: &Path,
    from: &Path,
    to: &Path,
    slug: &str,
) -> Result<(), String> {
    let mut cmd = Command::new("node");
    cmd.arg(install_js)
        .arg(from)
        .arg(to)
        .arg(slug)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            t(
                "Para instalar extensiones hace falta Node.js (nodejs.org).",
                "Installing extensions requires Node.js (nodejs.org).",
            )
            .to_string()
        } else if i18n::is_en() {
            format!("Could not run the installer: {e}")
        } else {
            format!("No se pudo correr el instalador: {e}")
        }
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(reply) = stdout
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<InstallReply>(line).ok())
    {
        return if reply.ok {
            Ok(())
        } else if let Some(known) = reply.code.as_deref().and_then(known_problem) {
            Err(known.into())
        } else {
            Err(reply.error.unwrap_or_else(|| {
                t(
                    "No se pudo instalar la extensión.",
                    "Could not install the extension.",
                )
                .into()
            }))
        };
    }

    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let last = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_else(|| {
            t(
                "No se pudo instalar la extensión.",
                "Could not install the extension.",
            )
        });
    Err(last.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_slugs_y_rutas() {
        assert!(is_valid_slug("http-status-codes"));
        assert!(is_valid_slug("hacker_news.v2"));
        assert!(!is_valid_slug(""));
        assert!(!is_valid_slug(".staging"));
        assert!(!is_valid_slug("../otro"));
        assert!(!is_valid_slug("a/b"));

        assert!(is_safe_rel_path("src/index.tsx"));
        assert!(is_safe_rel_path("assets/logo/icon.png"));
        assert!(!is_safe_rel_path("../secreto"));
        assert!(!is_safe_rel_path("/etc/passwd"));
        assert!(!is_safe_rel_path("C:/windows/win.ini"));

        assert!(should_skip_path("metadata/screenshot-1.png"));
        assert!(should_skip_path("media/demo.mp4"));
        assert!(should_skip_path("package-lock.json"));
        assert!(!should_skip_path("package.json"));
        assert!(!should_skip_path("src/index.tsx"));
        assert!(!should_skip_path("assets/icon.png"));
    }

    #[test]
    fn errores_de_instalador_en_ambos_idiomas() {
        i18n::with_lang(vermar_core::Lang::Es, || {
            assert_eq!(install("../bad").unwrap_err(), "Nombre de extensión no válido.");
            assert_eq!(uninstall("../bad").unwrap_err(), "Nombre de extensión no válido.");
        });
        i18n::with_lang(vermar_core::Lang::En, || {
            assert_eq!(install("../bad").unwrap_err(), "Invalid extension name.");
            assert_eq!(uninstall("../bad").unwrap_err(), "Invalid extension name.");
        });
    }

    #[test]
    #[ignore = "requiere red y Node.js; prueba real contra el fork en GitHub"]
    fn instala_y_desinstala_desde_github() {
        let dir = manifest::extensions_dir().expect("LOCALAPPDATA");
        install("uuid-generator").expect("instalación desde GitHub");
        let ext = manifest::read(&dir.join("uuid-generator")).expect("manifiesto instalado");
        assert_eq!(ext.title, "UUID Generator");
        assert!(!ext.commands.is_empty());
        assert!(ext.icon.is_some());
        uninstall("uuid-generator").expect("desinstalación");
        assert!(!dir.join("uuid-generator").exists());
    }
}
