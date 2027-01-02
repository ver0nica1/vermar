//! Actualizaciones automáticas: una vez al día mira si hay una versión nueva
//! publicada en GitHub, baja su instalador, comprueba su huella SHA-256 y lo
//! abre en silencio cuando nadie está usando el PC ni Vermar. El instalador
//! reemplaza el programa (la configuración no se toca) y lo vuelve a abrir.
//!
//! Solo lo hace el Vermar instalado, no uno compilado para probar.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use vermar_core::i18n::is_en;
use vermar_core::t;

use crate::{APP, config, notes, settings, welcome, win};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/ver0nica1/vermar/releases/latest";
const DOWNLOADS: &str = "https://github.com/ver0nica1/vermar/releases/download/";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Si no hubo internet, cuánto espera para volver a mirar.
const RETRY: Duration = Duration::from_secs(60 * 60);
/// Cuánto tiene que llevar el PC sin uso para instalar.
const IDLE: Duration = Duration::from_secs(2 * 60);
/// Lo mismo, cuando la actualización ya lleva un día esperando: hay equipos
/// que casi nunca se quedan quietos (algo los «toca» solo) y también les
/// tiene que llegar.
const IDLE_LATE: Duration = Duration::from_secs(20);
/// Cada cuánto se mira si toca revisar, y si ya se puede instalar.
const TICK_CHECK: Duration = Duration::from_secs(60);
const TICK_READY: Duration = Duration::from_secs(5);
/// Cuántas veces intenta instalar sola una misma versión (una por día).
const MAX_ATTEMPTS: u32 = 3;
/// Un instalador más grande que esto no es el nuestro.
const MAX_SIZE: u64 = 300 * 1024 * 1024;
/// Espacio libre que pide para instalar.
const MIN_FREE: u64 = 500 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
enum State {
    /// Todavía no se ha mirado.
    Unknown,
    Checking,
    Downloading(String),
    /// Bajada y comprobada, lista para instalar.
    Ready(Ready),
    UpToDate,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
struct Ready {
    version: String,
    file: PathBuf,
    sha256: String,
}

/// Una versión publicada.
#[derive(Debug, PartialEq)]
struct Release {
    version: String,
    url: String,
    sha256: String,
}

static STATE: Mutex<State> = Mutex::new(State::Unknown);
static BUSY: AtomicBool = AtomicBool::new(false);
/// Vermar se acaba de actualizar: se cuenta la próxima vez que se abra.
static JUST_UPDATED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static TICK: slint::Timer = slint::Timer::default();
}

fn state() -> State {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_state(new: State) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = new;
}

/// `%LOCALAPPDATA%\vermar\update`: el instalador bajado y las marcas.
fn dir() -> Option<PathBuf> {
    config::cache_dir().map(|d| d.join("update"))
}

/// Al arrancar: mira cómo salió la última actualización y empieza a revisar.
pub fn start() {
    if !installed() {
        return;
    }
    let Some(dir) = dir() else {
        return;
    };
    if let Some((version, _)) = read_attempt(&dir) {
        if is_newer(&version, CURRENT) {
            set_state(State::Failed(not_installed(&version)));
        } else {
            JUST_UPDATED.store(version == CURRENT, Ordering::Relaxed);
            let _ = fs::remove_dir_all(&dir);
        }
    }
    TICK.with(|t| t.start(slint::TimerMode::Repeated, TICK_CHECK, tick));
}

/// «Vermar se actualizó a la 0.3.0», una sola vez.
pub fn take_news() -> Option<String> {
    JUST_UPDATED.swap(false, Ordering::Relaxed).then(|| {
        if is_en() {
            format!("Vermar was updated to {CURRENT}")
        } else {
            format!("Vermar se actualizó a la {CURRENT}")
        }
    })
}

/// Cuánta quietud hace falta, según cuánto lleva esperando el instalador.
fn idle_needed(waiting: Option<Duration>) -> Duration {
    if waiting.is_some_and(|w| w >= DAY) {
        IDLE_LATE
    } else {
        IDLE
    }
}

/// Cada tanto: revisa si toca, o instala lo que ya bajó si nadie está usando
/// el PC.
fn tick() {
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    if !app.config.borrow().auto_update {
        return;
    }
    let Some(dir) = dir() else {
        return;
    };
    let now = state();
    let pace = if matches!(now, State::Ready(_)) {
        TICK_READY
    } else {
        TICK_CHECK
    };
    TICK.with(|t| {
        if t.interval() != pace {
            t.set_interval(pace);
        }
    });
    if let State::Ready(ready) = now {
        let busy = *app.visible.borrow()
            || settings::hwnd().is_some()
            || notes::hwnd().is_some()
            || welcome::pending();
        if !busy && win::idle_time() >= idle_needed(age(&ready.file)) && may_try(&dir, &ready.version) {
            install(ready);
        }
    } else if due(&dir) {
        check();
    }
}

/// ¿Ya pasó un día desde la última vez (o una hora, si falló)? Con un
/// instalador ya bajado se mira enseguida, para retomarlo.
fn due(dir: &Path) -> bool {
    let older = |name: &str, limit: Duration| age(&dir.join(name)).is_none_or(|a| a >= limit);
    older("failed", RETRY)
        && (older("checked", DAY) || (state() == State::Unknown && has_installer(dir)))
}

fn has_installer(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|files| {
        files
            .flatten()
            .any(|f| f.path().extension().is_some_and(|e| e == "exe"))
    })
}

/// Hace cuánto se escribió el archivo. Con el reloj atrasado cuenta como viejo.
fn age(file: &Path) -> Option<Duration> {
    fs::metadata(file).ok()?.modified().ok()?.elapsed().ok()
}

/// Revisa ahora, en otro hilo (el botón de Ajustes, o la revisión diaria).
pub fn check() {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    set_state(State::Checking);
    let spawned = std::thread::Builder::new().name("update".into()).spawn(|| {
        crate::ready::set_background_thread();
        let result = dir()
            .ok_or_else(|| t("no hay dónde guardarla", "nowhere to save it").to_string())
            .and_then(|dir| find_and_download(&dir));
        set_state(result.unwrap_or_else(State::Failed));
        BUSY.store(false, Ordering::SeqCst);
    });
    if spawned.is_err() {
        set_state(State::Unknown);
        BUSY.store(false, Ordering::SeqCst);
    }
}

fn find_and_download(dir: &Path) -> Result<State, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let result = latest().and_then(|release| {
        if !is_newer(&release.version, CURRENT) {
            remove_installers(dir, None);
            return Ok(State::UpToDate);
        }
        set_state(State::Downloading(release.version.clone()));
        let file = download(dir, &release)?;
        Ok(State::Ready(Ready {
            version: release.version,
            file,
            sha256: release.sha256,
        }))
    });
    let (mark, old) = if result.is_ok() {
        ("checked", "failed")
    } else {
        ("failed", "checked")
    };
    let _ = fs::write(dir.join(mark), "");
    if mark == "checked" {
        let _ = fs::remove_file(dir.join(old));
    }
    result
}

/// De dónde se leen las versiones. `VERMAR_UPDATE_URL` es para probar la
/// actualización con un servidor propio.
fn source() -> (String, bool) {
    match std::env::var("VERMAR_UPDATE_URL") {
        Ok(url) => (url, true),
        Err(_) => (LATEST.into(), false),
    }
}

fn no_connection() -> String {
    t(
        "No se pudo revisar. Mira tu conexión a internet.",
        "Couldn't check. Check your internet connection.",
    )
    .into()
}

fn latest() -> Result<Release, String> {
    let (url, testing) = source();
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build();
    let text = ureq::Agent::new_with_config(config)
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| no_connection())?
        .body_mut()
        .read_to_string()
        .map_err(|_| no_connection())?;
    parse_release(&text, testing).ok_or_else(|| {
        t(
            "La versión publicada no se pudo leer.",
            "Couldn't read the published version.",
        )
        .into()
    })
}

/// La versión, su instalador y su huella, de la respuesta de GitHub. Solo
/// acepta instaladores de nuestro repositorio.
fn parse_release(text: &str, any_url: bool) -> Option<Release> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let tag = json["tag_name"].as_str()?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    numbers(version)?;
    let name = format!("Vermar-Setup-{version}.exe");
    let asset = json["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"].as_str() == Some(name.as_str()))?;
    let url = asset["browser_download_url"].as_str()?;
    if !any_url && !url.starts_with(DOWNLOADS) {
        return None;
    }
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Release {
        version: version.into(),
        url: url.into(),
        sha256: sha256.to_ascii_lowercase(),
    })
}

/// "0.3.0" → (0, 3, 0). Nada más: ni "beta" ni rutas.
fn numbers(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.').map(|p| {
        p.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| p.parse::<u32>().ok())
            .flatten()
    });
    let result = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(result)
}

fn is_newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

/// Baja el instalador (o usa el que ya estaba) y comprueba su huella.
fn download(dir: &Path, release: &Release) -> Result<PathBuf, String> {
    let file = dir.join(format!("Vermar-Setup-{}.exe", release.version));
    remove_installers(dir, Some(&file));
    if hash_file(&file).is_ok_and(|h| h == release.sha256) {
        return Ok(file);
    }
    let part = file.with_extension("part");
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20 * 60)))
        .build();
    let mut response = ureq::Agent::new_with_config(config)
        .get(&release.url)
        .call()
        .map_err(|_| no_connection())?;
    let copied = (|| -> std::io::Result<()> {
        let mut out = fs::File::create(&part)?;
        let mut body = response.body_mut().as_reader().take(MAX_SIZE);
        std::io::copy(&mut body, &mut out)?;
        out.flush()?;
        out.sync_all()
    })();
    let good = copied.is_ok() && hash_file(&part).is_ok_and(|h| h == release.sha256);
    if !good || fs::rename(&part, &file).is_err() {
        let _ = fs::remove_file(&part);
        return Err(t(
            "La descarga no llegó completa. Se intentará más tarde.",
            "The download was incomplete. Vermar will try again later.",
        )
        .into());
    }
    Ok(file)
}

/// Borra los instaladores bajados antes, menos `keep`.
fn remove_installers(dir: &Path, keep: Option<&Path>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let ours = path.extension().is_some_and(|e| e == "exe" || e == "part");
        if ours && Some(path.as_path()) != keep {
            let _ = fs::remove_file(path);
        }
    }
}

/// La huella SHA-256 de un archivo, en hexadecimal.
#[cfg(not(windows))]
fn hash_file(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// La huella SHA-256 de un archivo, en hexadecimal.
#[cfg(windows)]
fn hash_file(path: &Path) -> std::io::Result<String> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
        BCryptFinishHash, BCryptHashData,
    };
    let mut file = fs::File::open(path)?;
    let mut hash = BCRYPT_HASH_HANDLE::default();
    let mut digest = [0u8; 32];
    // SAFETY: el hash se crea, se usa y se destruye aquí; los búferes viven
    // durante cada llamada.
    unsafe {
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0)
            .ok()
            .map_err(std::io::Error::other)?;
        let result = (|| {
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                BCryptHashData(hash, &buffer[..n], 0)
                    .ok()
                    .map_err(std::io::Error::other)?;
            }
            BCryptFinishHash(hash, &mut digest, 0)
                .ok()
                .map_err(std::io::Error::other)
        })();
        let _ = BCryptDestroyHash(hash);
        result?;
    }
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// ¿Es el Vermar que puso el instalador? Las actualizaciones solo saben
/// instalarse en Windows por ahora.
#[cfg(not(windows))]
fn installed() -> bool {
    false
}

/// ¿Es el Vermar que puso el instalador?
#[cfg(windows)]
fn installed() -> bool {
    let target = std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("Programs\\Vermar\\vermar.exe"));
    match (std::env::current_exe(), target) {
        (Ok(exe), Some(target)) => exe
            .to_string_lossy()
            .eq_ignore_ascii_case(&target.to_string_lossy()),
        _ => false,
    }
}

/// El último intento de instalar: la versión y cuántas veces van.
fn read_attempt(dir: &Path) -> Option<(String, u32)> {
    let text = fs::read_to_string(dir.join("attempt")).ok()?;
    let (version, count) = text.trim().split_once(' ')?;
    Some((version.into(), count.parse().ok()?))
}

/// ¿Se puede intentar sola? Si ya falló, espera un día; tras tres intentos
/// deja de insistir con esa versión.
fn may_try(dir: &Path, version: &str) -> bool {
    match read_attempt(dir) {
        Some((tried, count)) if tried == version => {
            count < MAX_ATTEMPTS && age(&dir.join("attempt")).is_none_or(|a| a >= DAY)
        }
        _ => true,
    }
}

fn not_installed(version: &str) -> String {
    if is_en() {
        format!("Couldn't install version {version}.")
    } else {
        format!("No se pudo instalar la versión {version}.")
    }
}

/// Abre el instalador en silencio y cierra Vermar; el instalador lo vuelve a
/// abrir al terminar (también si algo falla).
fn install(ready: Ready) {
    let Some(dir) = dir() else {
        return;
    };
    if win::free_space(&dir).is_some_and(|free| free < MIN_FREE) {
        set_state(State::Failed(
            t(
                "No hay espacio en el disco para actualizar.",
                "There isn't enough disk space to update.",
            )
            .into(),
        ));
        let _ = fs::write(dir.join("failed"), "");
        return;
    }
    // Otra vez, justo antes de abrirlo: pudo cambiar en el disco.
    if !hash_file(&ready.file).is_ok_and(|h| h == ready.sha256) {
        let _ = fs::remove_file(&ready.file);
        set_state(State::Unknown);
        let _ = fs::remove_file(dir.join("checked"));
        return;
    }
    let count = match read_attempt(&dir) {
        Some((version, count)) if version == ready.version => count + 1,
        _ => 1,
    };
    let marked = fs::write(dir.join("attempt"), format!("{} {count}", ready.version));
    let started = marked.and_then(|()| {
        std::process::Command::new(&ready.file)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
            .spawn()
    });
    match started {
        Ok(_) => {
            let _ = slint::quit_event_loop();
        }
        Err(_) => set_state(State::Failed(not_installed(&ready.version))),
    }
}

/// El botón de Ajustes: instala lo que ya bajó, o revisa.
pub fn button_clicked() {
    match state() {
        State::Ready(ready) => install(ready),
        _ => check(),
    }
}

/// Para Ajustes: qué está pasando, el texto del botón y si se puede tocar.
pub fn status() -> (String, &'static str, bool) {
    let look = t("Buscar actualizaciones", "Check for updates");
    if !installed() {
        let text = t(
            "Solo funciona con el Vermar instalado.",
            "Only works with the installed Vermar.",
        );
        return (text.into(), look, false);
    }
    match state() {
        State::Unknown => (String::new(), look, true),
        State::Checking => (t("Revisando…", "Checking…").into(), look, false),
        State::Downloading(v) if is_en() => (format!("Downloading version {v}…"), look, false),
        State::Downloading(v) => (format!("Bajando la versión {v}…"), look, false),
        State::Ready(r) => (
            if is_en() {
                format!("Version {} is ready to install.", r.version)
            } else {
                format!("La versión {} está lista para instalar.", r.version)
            },
            t("Instalar ahora", "Install now"),
            true,
        ),
        State::UpToDate => (
            t("Tienes la última versión.", "You have the latest version.").into(),
            look,
            true,
        ),
        State::Failed(text) => (text, look, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vermar-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn release(tag: &str, url: &str, digest: &str) -> String {
        let name = format!("Vermar-Setup-{}.exe", tag.trim_start_matches('v'));
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"name":"otro.zip"}},
            {{"name":"{name}","browser_download_url":"{url}","digest":"{digest}"}}]}}"#
        )
    }

    #[test]
    fn compara_versiones_por_numero() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.0"));
        assert!(!is_newer("0.2.1", "0.2.1"));
        assert!(!is_newer("0.2.0", "0.2.1"));
        for bad in ["", "0.3", "0.3.0.1", "0.3.0-beta", "..\\0.3", "+1.0.0"] {
            assert!(!is_newer(bad, "0.0.1"), "{bad}");
        }
    }

    #[test]
    fn solo_acepta_instaladores_del_repositorio_con_huella() {
        let good = format!("{DOWNLOADS}v0.3.0/Vermar-Setup-0.3.0.exe");
        let digest = format!("sha256:{HASH}");
        let found = parse_release(&release("v0.3.0", &good, &digest), false).unwrap();
        assert_eq!(
            (found.version.as_str(), found.sha256.as_str()),
            ("0.3.0", HASH)
        );
        let other = "https://example.com/Vermar-Setup-0.3.0.exe";
        assert_eq!(
            parse_release(&release("v0.3.0", other, &digest), false),
            None
        );
        assert_eq!(parse_release(&release("v0.3.0", &good, ""), false), None);
        assert_eq!(
            parse_release(&release("v../x", &good, &digest), false),
            None
        );
        assert_eq!(parse_release(r#"{"message":"rate limit"}"#, false), None);
    }

    #[test]
    fn la_huella_es_sha256() {
        let dir = temp("huella");
        fs::write(dir.join("a"), "abc").unwrap();
        assert_eq!(hash_file(&dir.join("a")).unwrap(), HASH);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn no_insiste_si_acaba_de_fallar() {
        let dir = temp("intentos");
        assert!(may_try(&dir, "0.3.0"));
        fs::write(dir.join("attempt"), "0.3.0 1").unwrap();
        assert!(!may_try(&dir, "0.3.0"));
        assert!(may_try(&dir, "0.3.1"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn tras_un_dia_esperando_pide_menos_quietud() {
        assert_eq!(idle_needed(None), IDLE);
        assert_eq!(idle_needed(Some(DAY / 2)), IDLE);
        assert_eq!(idle_needed(Some(DAY)), IDLE_LATE);
    }

    #[test]
    fn borra_los_instaladores_viejos() {
        let dir = temp("viejos");
        for name in [
            "Vermar-Setup-0.2.0.exe",
            "Vermar-Setup-0.3.0.exe",
            "checked",
        ] {
            fs::write(dir.join(name), "").unwrap();
        }
        remove_installers(&dir, Some(&dir.join("Vermar-Setup-0.3.0.exe")));
        assert!(!dir.join("Vermar-Setup-0.2.0.exe").exists());
        assert!(dir.join("Vermar-Setup-0.3.0.exe").exists() && dir.join("checked").exists());
        let _ = fs::remove_dir_all(dir);
    }
}
