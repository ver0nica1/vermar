//! Los comandos de Spotify que necesitan la cuenta conectada (la API web):
//! me gusta, agregar o quitar de una playlist, buscar, tu biblioteca, la
//! cola, los dispositivos y reproducir algo.
//!
//! Desde febrero de 2026 Spotify solo acepta, para guardar y quitar,
//! `/me/library` y `/playlists/{id}/items` (antes `/me/tracks` y
//! `/playlists/{id}/tracks`, que ahora responden "Forbidden").
//!
//! Cada llamada crea su cliente y lee los tokens guardados; sin cuenta
//! conectada no sale ninguna petición.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::web::{self, TOKENS_FILE};

const API: &str = "https://api.spotify.com/v1";

/// Por qué no se pudo.
#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// No hay cuenta conectada.
    NotConnected,
    /// La cuenta se conectó antes de que Vermar pidiera este permiso.
    NeedsReconnect,
    /// Reproducir, la cola y elegir dispositivo son solo para Premium.
    Premium,
    /// No hay ningún Spotify abierto con la cuenta.
    NoDevice,
    Other(String),
}

impl ApiError {
    /// El mensaje para mostrar abajo en el launcher.
    pub fn message(&self) -> String {
        match self {
            ApiError::NotConnected => {
                "Conecta tu cuenta de Spotify en Ajustes > Spotify".into()
            }
            ApiError::NeedsReconnect => {
                "Vuelve a conectar Spotify en Ajustes (hay permisos nuevos)".into()
            }
            ApiError::Premium => "Spotify solo lo permite con Premium".into(),
            ApiError::NoDevice => "Abre Spotify en algún dispositivo".into(),
            ApiError::Other(m) => m.clone(),
        }
    }
}

/// Algo de Spotify en una lista: canción, artista, álbum, playlist, podcast
/// o dispositivo.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// "track", "artist", "album", "playlist", "show", "episode", "device",
    /// "liked" (Tus me gusta).
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    /// `spotify:track:...`, o el id del dispositivo.
    pub uri: String,
    /// La página en open.spotify.com.
    pub url: String,
    /// La carátula más pequeña (para descargar y mostrar en la fila).
    pub image: Option<String>,
    /// Dispositivo: ¿es el activo? Cola: ¿es lo que suena?
    pub flag: bool,
    /// Lo que va a la derecha: la duración de una canción o un episodio.
    pub detail: String,
    /// Playlist: su versión (cambia cuando cambian sus canciones).
    pub snapshot: String,
}

/// La canción que suena según la cuenta.
#[derive(Debug, Clone)]
pub struct Track {
    pub id: String,
    pub uri: String,
    pub url: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}

pub struct Api {
    dir: PathBuf,
    agent: ureq::Agent,
}

enum Method {
    Get,
    Put,
    Post,
    Delete,
}

impl Api {
    /// `dir`: la carpeta de Spotify en la caché (donde están los tokens).
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            agent: web::shared_agent(),
        }
    }

    /// ¿Hay cuenta conectada? (sin red)
    pub fn connected(dir: &Path) -> bool {
        web::migrate_legacy(dir);
        dir.join(TOKENS_FILE).is_file()
    }

    fn token(&self, force: bool) -> Result<String, ApiError> {
        web::migrate_legacy(&self.dir);
        let path = self.dir.join(TOKENS_FILE);
        let mut tokens = web::load_tokens(&path).ok_or(ApiError::NotConnected)?;
        if !web::ensure_fresh_token(&self.agent, &path, &mut tokens, force) {
            return Err(ApiError::NotConnected);
        }
        Ok(tokens.access_token)
    }

    /// Una llamada a la API. `Ok(None)` si respondió sin contenido.
    fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Option<Value>, ApiError> {
        let url = if path.starts_with("https://") {
            path.to_string()
        } else {
            format!("{API}{path}")
        };
        let mut retried = false;
        loop {
            let token = self.token(retried)?;
            let auth = format!("Bearer {token}");
            let sent = match (&method, &body) {
                (Method::Get, _) => self.agent.get(&url).header("Authorization", &auth).call(),
                (Method::Delete, None) => self.agent.delete(&url).header("Authorization", &auth).call(),
                (Method::Delete, Some(b)) => self
                    .agent
                    .delete(&url)
                    .header("Authorization", &auth)
                    .force_send_body()
                    .send_json(b),
                (Method::Put, Some(b)) => self.agent.put(&url).header("Authorization", &auth).send_json(b),
                (Method::Put, None) => self.agent.put(&url).header("Authorization", &auth).send_empty(),
                (Method::Post, Some(b)) => self.agent.post(&url).header("Authorization", &auth).send_json(b),
                (Method::Post, None) => self.agent.post(&url).header("Authorization", &auth).send_empty(),
            };
            let mut resp = sent.map_err(|e| ApiError::Other(format!("No se pudo contactar con Spotify: {e}")))?;
            let status = resp.status().as_u16();
            let text = resp.body_mut().read_to_string().unwrap_or_default();
            let json: Option<Value> = serde_json::from_str(&text).ok();
            if status == 401 && !retried {
                retried = true;
                continue;
            }
            if (200..300).contains(&status) {
                return Ok(json);
            }
            let message = json
                .as_ref()
                .and_then(|j| j["error"]["message"].as_str().or(j["error"].as_str()))
                .unwrap_or("")
                .to_string();
            let reason = json
                .as_ref()
                .and_then(|j| j["error"]["reason"].as_str())
                .unwrap_or("")
                .to_string();
            let lower = message.to_lowercase();
            return Err(if lower.contains("scope") {
                ApiError::NeedsReconnect
            } else if reason == "PREMIUM_REQUIRED" || lower.contains("premium") {
                ApiError::Premium
            } else if reason == "NO_ACTIVE_DEVICE" || lower.contains("no active device") {
                ApiError::NoDevice
            } else if status == 401 {
                ApiError::NotConnected
            } else if message.is_empty() {
                ApiError::Other(format!("Spotify respondió {status}"))
            } else {
                ApiError::Other(format!("Spotify: {message}"))
            });
        }
    }

    fn get(&self, path: &str) -> Result<Value, ApiError> {
        Ok(self.call(Method::Get, path, None)?.unwrap_or(Value::Null))
    }

    // --- Lo que suena -----------------------------------------------------

    /// La canción que suena (o `None` si no suena nada en la cuenta).
    pub fn current_track(&self) -> Result<Option<Track>, ApiError> {
        let json = self.get("/me/player/currently-playing")?;
        let item = &json["item"];
        if item.is_null() || item["type"].as_str() != Some("track") {
            return Ok(None);
        }
        Ok(Some(Track {
            id: item["id"].as_str().unwrap_or("").to_string(),
            uri: item["uri"].as_str().unwrap_or("").to_string(),
            url: item["external_urls"]["spotify"].as_str().unwrap_or("").to_string(),
            title: item["name"].as_str().unwrap_or("").to_string(),
            artist: artists(item),
            album: item["album"]["name"].as_str().unwrap_or("").to_string(),
            duration_ms: item["duration_ms"].as_u64().unwrap_or(0),
        }))
    }

    fn current_or_err(&self) -> Result<Track, ApiError> {
        self.current_track()?
            .filter(|t| !t.id.is_empty())
            .ok_or_else(|| ApiError::Other("No suena ninguna canción en tu cuenta".into()))
    }

    /// Me gusta (la guarda en "Tus me gusta"). Devuelve el título.
    pub fn like(&self) -> Result<String, ApiError> {
        let t = self.current_or_err()?;
        self.call(Method::Put, &library_path(&t.uri), None)?;
        Ok(t.title)
    }

    /// Ya no me gusta (la quita de "Tus me gusta"). Devuelve el título.
    pub fn unlike(&self) -> Result<String, ApiError> {
        let t = self.current_or_err()?;
        self.call(Method::Delete, &library_path(&t.uri), None)?;
        Ok(t.title)
    }

    /// Agrega `uri` a la playlist. Devuelve su versión nueva.
    pub fn add_to_playlist(&self, playlist: &str, uri: &str) -> Result<String, ApiError> {
        let body = json!({ "uris": [uri] });
        let json = self.call(Method::Post, &format!("/playlists/{playlist}/items"), Some(body))?;
        Ok(snapshot(json.as_ref()))
    }

    /// Quita `uri` de la playlist (todas las veces que esté). Devuelve su
    /// versión nueva.
    pub fn remove_from_playlist(&self, playlist: &str, uri: &str) -> Result<String, ApiError> {
        let body = json!({ "items": [{ "uri": uri }] });
        let json = self.call(Method::Delete, &format!("/playlists/{playlist}/items"), Some(body))?;
        Ok(snapshot(json.as_ref()))
    }

    /// Los `spotify:track:…` de una playlist, de a 100. Para antes si
    /// `stop` dice que sí (`Ok(None)`).
    pub fn playlist_uris(
        &self,
        playlist: &str,
        stop: impl Fn() -> bool,
    ) -> Result<Option<Vec<String>>, ApiError> {
        let mut uris = Vec::new();
        for page in 0.. {
            if stop() {
                return Ok(None);
            }
            let json = self.get(&format!(
                "/playlists/{playlist}/items?limit=100&offset={}&fields=items(item(uri)),next",
                page * 100
            ))?;
            let items = json["items"].as_array().cloned().unwrap_or_default();
            uris.extend(items.iter().filter_map(|i| i["item"]["uri"].as_str().map(str::to_string)));
            if json["next"].is_null() || items.is_empty() {
                break;
            }
        }
        Ok(Some(uris))
    }

    /// Pausa o sigue, esté donde esté sonando (solo Premium).
    pub fn toggle_playback(&self) -> Result<(), ApiError> {
        let playing = self.get("/me/player")?["is_playing"].as_bool() == Some(true);
        let path = if playing { "/me/player/pause" } else { "/me/player/play" };
        self.call(Method::Put, path, None).map(|_| ())
    }

    /// Salta a la siguiente (solo Premium).
    pub fn skip_next(&self) -> Result<(), ApiError> {
        self.call(Method::Post, "/me/player/next", None).map(|_| ())
    }

    /// Ir a una posición (solo Premium; se usa si Windows no pudo).
    pub fn seek(&self, ms: u64) -> Result<(), ApiError> {
        self.call(Method::Put, &format!("/me/player/seek?position_ms={ms}"), None)
            .map(|_| ())
    }

    // --- Listas -----------------------------------------------------------

    /// Buscar en Spotify. `only`: un solo tipo ("artist", "track", "album",
    /// "playlist", "show", "episode") con más resultados; `None`: un poco de
    /// cada uno, en el orden de Raycast (artistas, canciones, álbumes…).
    pub fn search(&self, text: &str, only: Option<&str>) -> Result<Vec<Entry>, ApiError> {
        // (tipo, clave en la respuesta, cuántos en "Todo").
        const KINDS: [(&str, &str, usize); 6] = [
            ("artist", "artists", 3),
            ("track", "tracks", 4),
            ("album", "albums", 4),
            ("playlist", "playlists", 4),
            ("show", "shows", 3),
            ("episode", "episodes", 3),
        ];
        let kinds: Vec<_> = KINDS
            .iter()
            .filter(|(kind, ..)| only.is_none_or(|o| o == *kind))
            .collect();
        let types: Vec<&str> = kinds.iter().map(|(kind, ..)| *kind).collect();
        let json = self.get(&format!(
            "/search?q={}&type={}&limit={}",
            web::url_encode(text),
            types.join(","),
            if only.is_some() { 10 } else { 5 }
        ))?;
        let mut out = Vec::new();
        for (kind, key, few) in kinds {
            if let Some(items) = json[*key]["items"].as_array() {
                out.extend(
                    items
                        .iter()
                        .filter(|i| !i.is_null())
                        .take(if only.is_some() { usize::MAX } else { *few })
                        .map(|i| entry(i, kind)),
                );
            }
        }
        Ok(out)
    }

    /// Tu biblioteca completa, como en Raycast y en este orden: Tus me gusta
    /// (como playlist), tus playlists, álbumes, artistas, las canciones que
    /// te gustan, podcasts y episodios guardados.
    pub fn library_full(&self) -> Result<Vec<Entry>, ApiError> {
        let playlists = self.get("/me/playlists?limit=50")?;
        let liked = self.get("/me/tracks?limit=50").ok();
        let mut out = vec![Entry {
            kind: "liked".into(),
            title: "Tus me gusta".into(),
            subtitle: String::new(),
            uri: String::new(),
            url: "https://open.spotify.com/collection/tracks".into(),
            image: None,
            flag: false,
            snapshot: String::new(),
            detail: liked
                .as_ref()
                .and_then(|l| l["total"].as_u64())
                .map(songs)
                .unwrap_or_default(),
        }];
        let list = |json: &Value, key: &str| -> Vec<Value> {
            json[key].as_array().cloned().unwrap_or_default()
        };
        out.extend(
            list(&playlists, "items")
                .iter()
                .filter(|i| !i.is_null())
                .map(|i| entry(i, "playlist")),
        );
        if let Ok(albums) = self.get("/me/albums?limit=50") {
            out.extend(list(&albums, "items").iter().map(|i| entry(&i["album"], "album")));
        }
        if let Ok(artists) = self.get("/me/following?type=artist&limit=50") {
            out.extend(list(&artists["artists"], "items").iter().map(|i| entry(i, "artist")));
        }
        if let Some(liked) = &liked {
            out.extend(
                list(liked, "items")
                    .iter()
                    .filter(|i| !i["track"].is_null())
                    .map(|i| entry(&i["track"], "track")),
            );
        }
        if let Ok(shows) = self.get("/me/shows?limit=50") {
            out.extend(list(&shows, "items").iter().map(|i| entry(&i["show"], "show")));
        }
        if let Ok(episodes) = self.get("/me/episodes?limit=50") {
            out.extend(
                list(&episodes, "items")
                    .iter()
                    .filter(|i| !i["episode"].is_null())
                    .map(|i| entry(&i["episode"], "episode")),
            );
        }
        Ok(out)
    }

    /// ¿Está en "Tus me gusta"?
    pub fn saved(&self, uri: &str) -> Result<bool, ApiError> {
        let path = format!("/me/library/contains?uris={}", web::url_encode(uri));
        Ok(self.get(&path)?[0].as_bool() == Some(true))
    }

    /// Guarda una canción en "Tus me gusta".
    pub fn save_track(&self, uri: &str) -> Result<(), ApiError> {
        self.call(Method::Put, &library_path(uri), None).map(|_| ())
    }

    /// Pone algo en la cola, para que suene después (solo Premium).
    pub fn queue_uri(&self, uri: &str) -> Result<(), ApiError> {
        self.call(
            Method::Post,
            &format!("/me/player/queue?uri={}", web::url_encode(uri)),
            None,
        )
        .map(|_| ())
    }

    /// Las playlists que puedes editar (las tuyas y las colaborativas).
    pub fn editable_playlists(&self) -> Result<Vec<Entry>, ApiError> {
        let me = self.get("/me")?;
        let my_id = me["id"].as_str().unwrap_or("").to_string();
        let playlists = self.get("/me/playlists?limit=50")?;
        Ok(playlists["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| {
                !i.is_null()
                    && (i["owner"]["id"].as_str() == Some(my_id.as_str())
                        || i["collaborative"].as_bool() == Some(true))
            })
            .map(|i| entry(i, "playlist"))
            .collect())
    }

    /// La cola: lo que suena y lo que viene.
    pub fn queue(&self) -> Result<Vec<Entry>, ApiError> {
        let json = self.get("/me/player/queue")?;
        let mut out = Vec::new();
        if !json["currently_playing"].is_null() {
            let item = &json["currently_playing"];
            let mut now = entry(item, item["type"].as_str().unwrap_or("track"));
            now.flag = true;
            out.push(now);
        }
        out.extend(
            json["queue"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|i| !i.is_null())
                .map(|i| entry(i, i["type"].as_str().unwrap_or("track"))),
        );
        Ok(out)
    }

    /// Los dispositivos donde está abierto Spotify con tu cuenta.
    pub fn devices(&self) -> Result<Vec<Entry>, ApiError> {
        let json = self.get("/me/player/devices")?;
        Ok(json["devices"]
            .as_array()
            .into_iter()
            .flatten()
            // Algunos parlantes salen en la lista pero no se dejan controlar.
            .filter(|d| d["id"].is_string() && d["is_restricted"].as_bool() != Some(true))
            .map(|d| Entry {
                kind: "device".into(),
                title: d["name"].as_str().unwrap_or("Dispositivo").to_string(),
                subtitle: device_type(d["type"].as_str().unwrap_or("")),
                uri: d["id"].as_str().unwrap_or("").to_string(),
                url: String::new(),
                image: None,
                flag: d["is_active"].as_bool().unwrap_or(false),
                detail: String::new(),
                snapshot: String::new(),
            })
            .collect())
    }

    // --- Reproducir -------------------------------------------------------

    /// Reproduce algo de una lista (solo Premium).
    pub fn play(&self, entry: &Entry) -> Result<(), ApiError> {
        self.play_on(entry, None)
    }

    /// Reproduce algo en un dispositivo en particular (su id), o en el activo.
    pub fn play_on(&self, entry: &Entry, device: Option<&str>) -> Result<(), ApiError> {
        let path = match device {
            Some(id) => format!("/me/player/play?device_id={}", web::url_encode(id)),
            None => "/me/player/play".to_string(),
        };
        let body = match entry.kind.as_str() {
            "track" | "episode" => json!({ "uris": [entry.uri] }),
            "liked" => {
                let me = self.get("/me")?;
                let id = me["id"].as_str().unwrap_or("");
                json!({ "context_uri": format!("spotify:user:{id}:collection") })
            }
            _ => json!({ "context_uri": entry.uri }),
        };
        self.call(Method::Put, &path, Some(body)).map(|_| ())
    }

    /// Pasa la música a otro dispositivo (solo Premium).
    pub fn transfer(&self, device_id: &str) -> Result<(), ApiError> {
        self.call(
            Method::Put,
            "/me/player",
            Some(json!({ "device_ids": [device_id], "play": true })),
        )
        .map(|_| ())
    }

    /// Renueva el token si hace falta y abre la conexión con la API (una
    /// llamada mínima), para que la búsqueda que viene responda antes.
    pub fn warm_up(&self) -> Result<(), ApiError> {
        self.get("/me").map(|_| ())
    }

    /// Descarga la imagen `url` a la caché de miniaturas y devuelve la ruta.
    pub fn thumbnail(&self, url: &str) -> Option<PathBuf> {
        thumbnail(&self.agent, &self.dir, url)
    }
}

fn library_path(uri: &str) -> String {
    format!("/me/library?uris={}", web::url_encode(uri))
}

fn snapshot(json: Option<&Value>) -> String {
    json.and_then(|j| j["snapshot_id"].as_str()).unwrap_or("").to_string()
}

/// "Artista 1, Artista 2".
fn artists(item: &Value) -> String {
    item["artists"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn smallest_image(item: &Value) -> Option<String> {
    let images = item["images"]
        .as_array()
        .or_else(|| item["album"]["images"].as_array())?;
    images
        .iter()
        .filter_map(|i| Some((i["width"].as_u64().unwrap_or(0), i["url"].as_str()?)))
        .min_by_key(|(w, _)| if *w == 0 { u64::MAX } else { *w })
        .map(|(_, u)| u.to_string())
}

fn entry(item: &Value, kind: &str) -> Entry {
    let subtitle = match kind {
        "track" => {
            let a = artists(item);
            let album = item["album"]["name"].as_str().unwrap_or("");
            [a.as_str(), album]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" · ")
        }
        "episode" => item["show"]["name"].as_str().unwrap_or("Episodio").to_string(),
        "album" => artists(item),
        "playlist" => item["owner"]["display_name"].as_str().unwrap_or("").to_string(),
        "show" => item["publisher"].as_str().unwrap_or("Podcast").to_string(),
        _ => String::new(),
    };
    Entry {
        kind: kind.to_string(),
        title: item["name"].as_str().unwrap_or("").to_string(),
        subtitle,
        uri: item["uri"].as_str().unwrap_or("").to_string(),
        url: item["external_urls"]["spotify"].as_str().unwrap_or("").to_string(),
        image: smallest_image(item),
        flag: false,
        snapshot: snapshot(Some(item)),
        detail: if kind == "playlist" {
            // Cuántas canciones tiene ("tracks" o, en la API nueva, "items").
            item["tracks"]["total"]
                .as_u64()
                .or_else(|| item["items"]["total"].as_u64())
                .map(songs)
                .unwrap_or_default()
        } else {
            item["duration_ms"]
            .as_u64()
            .map(|ms| {
                // "05:42", como en Raycast.
                let s = ms / 1000;
                if s >= 3600 {
                    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                } else {
                    format!("{:02}:{:02}", s / 60, s % 60)
                }
            })
            .unwrap_or_default()
        },
    }
}

/// "1 canción", "24 canciones".
fn songs(n: u64) -> String {
    if n == 1 { "1 canción".into() } else { format!("{n} canciones") }
}

fn device_type(kind: &str) -> String {
    match kind {
        "Computer" => "Computador",
        "Smartphone" => "Celular",
        "Speaker" => "Parlante",
        "TV" => "Televisor",
        "Tablet" => "Tableta",
        "CastVideo" | "CastAudio" => "Chromecast",
        "GameConsole" => "Consola",
        "Automobile" => "Carro",
        "" => "Dispositivo",
        other => other,
    }
    .to_string()
}

/// Miniatura en `<dir>\thumbs\<hash>.jpg` (se descarga una vez).
fn thumbnail(agent: &ureq::Agent, dir: &Path, url: &str) -> Option<PathBuf> {
    let folder = dir.join("thumbs");
    let name = format!("{:016x}.jpg", fnv(url));
    let path = folder.join(name);
    if path.is_file() {
        return Some(path);
    }
    let mut resp = agent.get(url).call().ok()?;
    if resp.status().as_u16() != 200 {
        return None;
    }
    let bytes = resp.body_mut().read_to_vec().ok()?;
    std::fs::create_dir_all(&folder).ok()?;
    // Primero a un temporal: la interfaz nunca lee una imagen a medio escribir.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}-{n}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).ok()?;
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    path.is_file().then_some(path)
}

fn fnv(text: &str) -> u64 {
    text.bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entrada_de_cancion() {
        let item = json!({
            "name": "Tití Me Preguntó",
            "uri": "spotify:track:1",
            "external_urls": { "spotify": "https://open.spotify.com/track/1" },
            "artists": [{ "name": "Bad Bunny" }],
            "album": { "name": "Un Verano Sin Ti", "images": [
                { "url": "grande", "width": 640 }, { "url": "chica", "width": 64 }
            ] }
        });
        let e = entry(&item, "track");
        assert_eq!(e.subtitle, "Bad Bunny · Un Verano Sin Ti");
        assert_eq!(e.image.as_deref(), Some("chica"));
        assert_eq!(e.url, "https://open.spotify.com/track/1");
    }

    #[test]
    fn nombres_de_dispositivos() {
        assert_eq!(device_type("Smartphone"), "Celular");
        assert_eq!(device_type("Otro"), "Otro");
    }
}
