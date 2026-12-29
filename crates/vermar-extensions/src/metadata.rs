//! Metadatos bajo demanda de cada extensión de Raycast para la página de
//! detalle de la Tienda (capturas de pantalla en `extensions/<slug>/metadata`).
//!
//! Se consultan solo al abrir el detalle de una extensión y se guardan en
//! `%LOCALAPPDATA%\vermar\extensions-data\_store\<slug>.json` para no volver
//! a pedirlos. La ficha de la tienda de Raycast (última actualización y nombres
//! de las personas) va aparte, en `<slug>.info.json`, y se renueva cada día.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::catalog::{BRANCH, REPO, encode_path, github_avatar_url, github_profile_url, raw_url};

const MAX_SCREENSHOTS: usize = 6;
/// Cada cuánto se vuelve a pedir la ficha de una extensión.
const INFO_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Si no se pudo bajar, cuánto esperar para volver a intentarlo.
const INFO_RETRY: Duration = Duration::from_secs(10 * 60);

type Ready = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CachedMeta {
    #[serde(default)]
    screenshots: Vec<String>,
}

#[derive(Deserialize)]
struct ContentItem {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    download_url: Option<String>,
}

struct State {
    requested: HashSet<String>,
    /// Fichas pedidas: cuándo, y si ya terminó.
    info: HashMap<String, (Instant, bool)>,
    on_ready: Vec<Ready>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            requested: HashSet::new(),
            info: HashMap::new(),
            on_ready: Vec::new(),
        })
    })
}

/// Avisa cuando llegan las capturas o la ficha de la extensión `slug`.
pub fn on_ready(f: Ready) {
    state().lock().unwrap().on_ready.push(f);
}

fn cache_file(slug: &str) -> Option<PathBuf> {
    store_file(slug, "json")
}

fn store_file(slug: &str, ext: &str) -> Option<PathBuf> {
    if !crate::installer::is_valid_slug(slug) {
        return None;
    }
    std::env::var_os("LOCALAPPDATA").map(|p| {
        PathBuf::from(p)
            .join("vermar")
            .join("extensions-data")
            .join("_store")
            .join(format!("{slug}.{ext}"))
    })
}

fn read_cache(slug: &str) -> Option<CachedMeta> {
    let path = cache_file(slug)?;
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_cache(slug: &str, meta: &CachedMeta) {
    if let (Some(path), Ok(json)) = (cache_file(slug), serde_json::to_string(meta)) {
        write_file(&path, &json);
    }
}

fn write_file(path: &std::path::Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn is_image_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
}

/// URLs de las capturas de `slug` si ya están en caché; si no, las pide en
/// segundo plano y avisa con [`on_ready`].
pub fn screenshots(slug: &str) -> Option<Vec<String>> {
    if let Some(meta) = read_cache(slug) {
        return Some(meta.screenshots);
    }
    if !crate::installer::is_valid_slug(slug) {
        return Some(Vec::new());
    }
    let mut s = state().lock().unwrap();
    if !s.requested.insert(slug.to_string()) {
        return None;
    }
    drop(s);

    let slug = slug.to_string();
    let _ = std::thread::Builder::new()
        .name(format!("ext-meta-{slug}"))
        .spawn(move || fetch_screenshots(&slug));
    None
}

fn fetch_screenshots(slug: &str) {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let url = format!(
        "https://api.github.com/repos/{REPO}/contents/extensions/{}/metadata?ref={BRANCH}",
        encode_path(slug)
    );
    let Ok(mut response) = agent
        .get(&url)
        .header("User-Agent", "vermar")
        .header("Accept", "application/vnd.github+json")
        .call()
    else {
        return;
    };
    let status = response.status().as_u16();
    let screenshots = if status == 404 {
        Vec::new()
    } else if status == 200 {
        let Ok(body) = response
            .body_mut()
            .with_config()
            .limit(2 << 20)
            .read_to_string()
        else {
            return;
        };
        let Ok(mut items) = serde_json::from_str::<Vec<ContentItem>>(&body) else {
            return;
        };
        items.sort_by(|a, b| a.name.cmp(&b.name));
        items
            .into_iter()
            .filter(|i| i.kind == "file" && is_image_name(&i.name))
            .take(MAX_SCREENSHOTS)
            .map(|i| {
                i.download_url
                    .unwrap_or_else(|| raw_url(slug, &format!("metadata/{}", i.name)))
            })
            .collect()
    } else {
        // 403 / 429 / 5xx: no guardar en caché para reintentar luego.
        return;
    };

    write_cache(slug, &CachedMeta { screenshots });
    notify(slug);
}

fn notify(slug: &str) {
    let listeners = state().lock().unwrap().on_ready.clone();
    for notify in listeners {
        notify(slug);
    }
}

// --- Ficha de la tienda de Raycast ---

/// Una persona, como sale en la tienda de Raycast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    /// Su usuario en Raycast, que puede no ser el mismo de GitHub.
    pub handle: String,
    #[serde(default)]
    github: Option<String>,
    #[serde(default)]
    avatar: Option<String>,
}

impl Person {
    /// Su perfil de GitHub o, si no lo dio, el de Raycast.
    pub fn profile_url(&self) -> String {
        match &self.github {
            Some(user) => github_profile_url(user),
            None => format!("https://www.raycast.com/{}", encode_path(&self.handle)),
        }
    }

    /// Dónde está su foto, en orden: la de Raycast (en pequeño, como la pide su
    /// página: la original llega a pesar 1 MB) y, si falla, la de GitHub.
    pub fn avatar_urls(&self) -> Vec<String> {
        let small = self.avatar.as_ref().map(|url| {
            let url = encode_path(url).replace('/', "%2F");
            format!("https://www.raycast.com/_next/image?url={url}&w=64&q=70")
        });
        small.into_iter().chain(self.github.as_deref().and_then(github_avatar_url)).collect()
    }
}

/// Lo que la tienda de Raycast sabe de una extensión y el catálogo no.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreInfo {
    /// Última actualización, en segundos desde 1970.
    pub updated: i64,
    /// Quien la publica: una persona o una organización.
    pub owner: Person,
    /// Quien la hizo y después los demás.
    pub people: Vec<Person>,
}

pub enum Info {
    Loading,
    /// No se pudo bajar: valen los datos del catálogo.
    Missing,
    Ready(StoreInfo),
}

#[derive(Deserialize)]
struct RawPerson {
    name: Option<String>,
    handle: Option<String>,
    github_handle: Option<String>,
    avatar: Option<String>,
}

#[derive(Deserialize)]
struct RawInfo {
    updated_at: i64,
    author: RawPerson,
    owner: Option<RawPerson>,
    #[serde(default)]
    contributors: Vec<RawPerson>,
}

fn person(raw: RawPerson) -> Option<Person> {
    let clean = |text: Option<String>| text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let handle = clean(raw.handle)?;
    // Cada quien lo escribe a su manera: «ana», «@ana», «https://github.com/ana».
    let github = clean(raw.github_handle).and_then(|text| {
        let user = text.trim_end_matches('/').rsplit('/').next()?.trim_start_matches('@').to_string();
        let ok = !user.is_empty() && user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        ok.then_some(user)
    });
    Some(Person {
        name: clean(raw.name).unwrap_or_else(|| handle.clone()),
        handle,
        github,
        avatar: clean(raw.avatar).filter(|url| url.starts_with("https://")),
    })
}

fn parse_info(text: &str) -> Option<StoreInfo> {
    let raw: RawInfo = serde_json::from_str(text).ok()?;
    let author = person(raw.author)?;
    // El dueño viene sin GitHub: si es quien la hizo, valen sus datos.
    let owner = raw
        .owner
        .and_then(person)
        .filter(|o| o.handle != author.handle)
        .unwrap_or_else(|| author.clone());
    let mut people = vec![author];
    for one in raw.contributors.into_iter().filter_map(person) {
        if people.iter().all(|p| p.handle != one.handle) {
            people.push(one);
        }
    }
    Some(StoreInfo { updated: raw.updated_at, owner, people })
}

/// La ficha de `slug`, publicada por `owner`. Si falta o tiene más de un día
/// se pide en segundo plano (mientras, vale la guardada) y avisa con [`on_ready`].
pub fn info(slug: &str, owner: &str) -> Info {
    let Some(file) = store_file(slug, "info.json") else {
        return Info::Missing;
    };
    let saved = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok());
    let fresh = file
        .metadata()
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < INFO_AGE));
    if let (Some(info), true) = (&saved, fresh) {
        return Info::Ready(StoreInfo::clone(info));
    }

    let mut s = state().lock().unwrap();
    let recent = s.info.get(slug).filter(|(when, _)| when.elapsed() < INFO_RETRY).map(|(_, done)| *done);
    if recent.is_none() {
        s.info.insert(slug.to_string(), (Instant::now(), false));
        let (slug, owner) = (slug.to_string(), owner.to_string());
        let _ = std::thread::Builder::new().name(format!("ext-info-{slug}")).spawn(move || {
            let url = format!(
                "https://backend.raycast.com/api/v1/extensions/{}/{}",
                encode_path(&owner),
                encode_path(&slug)
            );
            if let Some(json) = fetch_info(&url).and_then(|info| serde_json::to_string(&info).ok()) {
                write_file(&file, &json);
            }
            if let Some(entry) = state().lock().unwrap().info.get_mut(&slug) {
                entry.1 = true;
            }
            notify(&slug);
        });
    }
    match saved {
        Some(info) => Info::Ready(info),
        None if recent == Some(true) => Info::Missing,
        None => Info::Loading,
    }
}

fn fetch_info(url: &str) -> Option<StoreInfo> {
    let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build();
    let mut response = ureq::Agent::new_with_config(config).get(url).call().ok()?;
    let text = response.body_mut().with_config().limit(2 << 20).read_to_string().ok()?;
    parse_info(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: &str = r#"{"name":"Ana Ruiz ","handle":"ana","github_handle":"@ana-r","avatar":"https://f.co/a"}"#;

    #[test]
    fn lee_la_ficha() {
        let info = parse_info(&format!(
            r#"{{"updated_at":1797525786,"author":{ANA},
                "owner":{{"name":"Equipo","handle":"equipo","avatar":null}},
                "contributors":[{ANA},
                  {{"name":null,"handle":"leo.b","github_handle":"","avatar":"https://f.co/l"}},
                  {{"name":"Sin usuario","handle":" "}},
                  {{"name":"Eva","handle":"eva","github_handle":"https://github.com/evita/"}}]}}"#
        ))
        .unwrap();
        assert_eq!(info.updated, 1_797_525_786);
        assert_eq!(info.owner.name, "Equipo");
        // Quien la hizo va de primero y no se repite.
        let names: Vec<&str> = info.people.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Ana Ruiz", "leo.b", "Eva"]);
        let urls: Vec<String> = info.people.iter().map(Person::profile_url).collect();
        assert_eq!(urls, ["https://github.com/ana-r", "https://www.raycast.com/leo.b", "https://github.com/evita"]);
        let small = |id: &str| format!("https://www.raycast.com/_next/image?url=https%3A%2F%2Ff.co%2F{id}&w=64&q=70");
        assert_eq!(
            info.people[0].avatar_urls(),
            [small("a"), "https://github.com/ana-r.png?size=64".to_string()]
        );
        assert_eq!(info.people[1].avatar_urls(), [small("l")]);
        assert_eq!(info.people[2].avatar_urls(), ["https://github.com/evita.png?size=64"]);
        assert!(info.owner.avatar_urls().is_empty());
    }

    #[test]
    fn el_dueno_que_la_hizo_conserva_su_github() {
        let info = parse_info(&format!(
            r#"{{"updated_at":1,"author":{ANA},"owner":{{"name":"Ana Ruiz","handle":"ana"}}}}"#
        ))
        .unwrap();
        assert_eq!(info.owner.profile_url(), "https://github.com/ana-r");
        assert_eq!(info.people.len(), 1);
    }

    #[test]
    fn otra_respuesta_no_es_una_ficha() {
        assert_eq!(parse_info("<html>"), None);
        assert_eq!(parse_info(r#"{"error":"not found"}"#), None);
    }
}
