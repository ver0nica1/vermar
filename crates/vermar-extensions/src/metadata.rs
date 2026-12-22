//! Metadatos bajo demanda de cada extensión de Raycast para la página de
//! detalle de la Tienda (capturas de pantalla en `extensions/<slug>/metadata`).
//!
//! Se consultan solo al abrir el detalle de una extensión y se guardan en
//! `%LOCALAPPDATA%\vermar\extensions-data\_store\<slug>.json` para no volver
//! a pedirlos.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::catalog::{BRANCH, REPO, encode_path, raw_url};

const MAX_SCREENSHOTS: usize = 6;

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
    on_ready: Vec<Ready>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            requested: HashSet::new(),
            on_ready: Vec::new(),
        })
    })
}

/// Avisa cuando llegan las capturas de la extensión `slug`.
pub fn on_ready(f: Ready) {
    state().lock().unwrap().on_ready.push(f);
}

fn cache_file(slug: &str) -> Option<PathBuf> {
    if !crate::installer::is_valid_slug(slug) {
        return None;
    }
    std::env::var_os("LOCALAPPDATA").map(|p| {
        PathBuf::from(p)
            .join("vermar")
            .join("extensions-data")
            .join("_store")
            .join(format!("{slug}.json"))
    })
}

fn read_cache(slug: &str) -> Option<CachedMeta> {
    let path = cache_file(slug)?;
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_cache(slug: &str, meta: &CachedMeta) {
    let Some(path) = cache_file(slug) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(meta) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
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
    let listeners = state().lock().unwrap().on_ready.clone();
    for notify in listeners {
        notify(slug);
    }
}
