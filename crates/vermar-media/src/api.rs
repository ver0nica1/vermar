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
use vermar_core::{i18n, t};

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
            ApiError::NotConnected => t(
                "Conecta tu cuenta de Spotify en Ajustes > Spotify",
                "Connect your Spotify account in Settings > Spotify",
            )
            .into(),
            ApiError::NeedsReconnect => t(
                "Vuelve a conectar Spotify en Ajustes (hay permisos nuevos)",
                "Reconnect Spotify in Settings (new permissions required)",
            )
            .into(),
            ApiError::Premium => t(
                "Spotify solo lo permite con Premium",
                "Spotify requires Premium for this action",
            )
            .into(),
            ApiError::NoDevice => t(
                "Abre Spotify en algún dispositivo",
                "Open Spotify on a device first",
            )
            .into(),
            ApiError::Other(m) => m.clone(),
        }
    }
}

/// Algo de Spotify en una lista: canción, artista, álbum, playlist, podcast
/// o dispositivo.
#[derive(Debug, Clone, Default, PartialEq)]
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
    /// La misma en mediano, para las cuadrículas.
    pub cover: Option<String>,
    /// Dispositivo: ¿es el activo? Cola: ¿es lo que suena? Álbum: ¿es un
    /// sencillo o un EP?
    pub flag: bool,
    /// Lo que va a la derecha: la duración de una canción o un episodio,
    /// cuántas canciones tiene o, en un dispositivo, su volumen.
    pub detail: String,
    /// Playlist: su versión (cambia cuando cambian sus canciones).
    pub snapshot: String,
    /// Dispositivo: ¿es un computador? (evita comparar contra `subtitle` traducido).
    pub is_computer: bool,
    /// Canción: su álbum.
    pub album: Option<Box<Entry>>,
}

/// La última canción que se vio en la cuenta, como la manda Spotify.
const LAST_FILE: &str = "ultima.json";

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
            let mut resp = sent.map_err(|e| {
                ApiError::Other(if i18n::is_en() {
                    format!("Couldn't reach Spotify: {e}")
                } else {
                    format!("No se pudo contactar con Spotify: {e}")
                })
            })?;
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
            } else if reason == "VOLUME_CONTROL_DISALLOW" || lower.contains("control device volume") {
                ApiError::Other(
                    t(
                        "Ese dispositivo no deja cambiarle el volumen desde aquí",
                        "That device doesn't allow changing volume remotely",
                    )
                    .into(),
                )
            } else if status == 401 {
                ApiError::NotConnected
            } else if message.is_empty() {
                ApiError::Other(if i18n::is_en() {
                    format!("Spotify returned {status}")
                } else {
                    format!("Spotify respondió {status}")
                })
            } else {
                ApiError::Other(format!("Spotify: {message}"))
            });
        }
    }

    fn get(&self, path: &str) -> Result<Value, ApiError> {
        Ok(self.call(Method::Get, path, None)?.unwrap_or(Value::Null))
    }

    // --- Lo que suena -----------------------------------------------------

    /// Lo que suena en la cuenta, sea canción o episodio.
    pub fn current(&self) -> Result<Option<Entry>, ApiError> {
        let json = self.get("/me/player/currently-playing?additional_types=track,episode")?;
        let item = &json["item"];
        remember(&self.dir, item);
        Ok(item["uri"].as_str().map(|_| entry(item, item["type"].as_str().unwrap_or("track"))))
    }

    /// La canción que muestra Windows, en la cuenta. Con un rato en pausa,
    /// Spotify responde que no suena nada: entonces es la última que se vio, o
    /// se busca. Solo vale si también es del mismo álbum: la misma canción
    /// puede estar como sencillo, y te puede gustar una y la otra no.
    pub fn find(&self, title: &str, artist: &str, album: &str) -> Result<Option<Entry>, ApiError> {
        if let Some(now) = self.current()?.filter(|e| e.title == title) {
            return Ok(Some(now));
        }
        if let Some(last) = last_song(&self.dir).filter(|i| is_song(i, title, artist, album)) {
            return Ok(Some(entry(&last, "track")));
        }
        if album.is_empty() {
            return Ok(None);
        }
        let clean = |s: &str| s.replace('"', " ");
        let first = artist.split(", ").next().unwrap_or("");
        for query in [
            format!("track:\"{}\" artist:\"{}\"", clean(title), clean(first)),
            format!("{title} {first} {album}"),
        ] {
            let json = self.get(&format!("/search?q={}&type=track&limit=10", web::url_encode(&query)))?;
            let items = json["tracks"]["items"].as_array();
            if let Some(item) = items.into_iter().flatten().find(|i| is_song(i, title, artist, album)) {
                remember(&self.dir, item);
                return Ok(Some(entry(item, "track")));
            }
        }
        Ok(None)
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

    /// El volumen de Spotify (0 a 100) en el dispositivo donde suena.
    pub fn volume(&self) -> Result<u32, ApiError> {
        self.get("/me/player")?["device"]["volume_percent"]
            .as_u64()
            .map(|v| v.min(100) as u32)
            .ok_or_else(no_volume)
    }

    /// Mueve el volumen de Spotify, el mismo de la barra de la app (solo
    /// Premium).
    pub fn set_volume(&self, level: u32) -> Result<(), ApiError> {
        let path = format!("/me/player/volume?volume_percent={}", level.min(100));
        match self.call(Method::Put, &path, None) {
            Err(ApiError::NoDevice) => Err(no_volume()),
            result => result.map(|_| ()),
        }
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
            title: t("Tus me gusta", "Liked Songs").into(),
            url: "https://open.spotify.com/collection/tracks".into(),
            detail: liked
                .as_ref()
                .and_then(|l| l["total"].as_u64())
                .map(songs)
                .unwrap_or_default(),
            ..Entry::default()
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

    /// ¿Cuáles están en tu biblioteca? En el mismo orden que `uris`.
    pub fn saved_all(&self, uris: &[String]) -> Result<Vec<bool>, ApiError> {
        let mut out = Vec::with_capacity(uris.len());
        for some in uris.chunks(40) {
            let json = self.get(&format!("/me/library/contains?uris={}", web::url_encode(&some.join(","))))?;
            out.extend((0..some.len()).map(|i| json[i].as_bool() == Some(true)));
        }
        Ok(out)
    }

    /// Guarda algo en tu biblioteca (`on`) o lo quita.
    pub fn set_saved(&self, uri: &str, on: bool) -> Result<(), ApiError> {
        let method = if on { Method::Put } else { Method::Delete };
        self.call(method, &library_path(uri), None).map(|_| ())
    }

    /// Las canciones más conocidas de un artista. Spotify ya no da esa lista:
    /// son las primeras suyas que salen al buscarlo.
    pub fn popular(&self, artist: &str, name: &str) -> Result<Vec<Entry>, ApiError> {
        let query = web::url_encode(&format!("artist:\"{name}\""));
        let mut out: Vec<Entry> = Vec::new();
        for page in 0..2 {
            let json = self.get(&format!("/search?q={query}&type=track&limit=10&offset={}", page * 10))?;
            let items = json["tracks"]["items"].as_array().cloned().unwrap_or_default();
            let by_artist = |i: &&Value| {
                i["artists"].as_array().is_some_and(|a| a.iter().any(|a| a["id"].as_str() == Some(artist)))
            };
            for song in items.iter().filter(by_artist).map(|i| entry(i, "track")) {
                // La misma canción sale como sencillo y en el álbum.
                if !out.iter().any(|e| e.title == song.title && e.subtitle.split(" · ").next() == song.subtitle.split(" · ").next()) {
                    out.push(song);
                }
            }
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
            .map(|d| {
                let raw_type = d["type"].as_str().unwrap_or("");
                Entry {
                    kind: "device".into(),
                    title: d["name"]
                        .as_str()
                        .unwrap_or(t("Dispositivo", "Device"))
                        .to_string(),
                    subtitle: device_type(raw_type),
                    uri: d["id"].as_str().unwrap_or("").to_string(),
                    flag: d["is_active"].as_bool().unwrap_or(false),
                    is_computer: raw_type == "Computer",
                    detail: d["volume_percent"]
                        .as_u64()
                        .map(|v| {
                            if i18n::is_en() {
                                format!("{v}%")
                            } else {
                                format!("{v} %")
                            }
                        })
                        .unwrap_or_default(),
                    ..Entry::default()
                }
            })
            .collect())
    }

    /// Una página de lo que hay dentro de algo: las canciones de un álbum, una
    /// playlist o "Tus me gusta", los álbumes de un artista o los episodios de
    /// un podcast. Dice también si quedan más.
    pub fn inside(&self, kind: &str, id: &str, page: usize) -> Result<(Vec<Entry>, bool), ApiError> {
        let path = inside_path(kind, id, page).ok_or_else(|| {
            ApiError::Other(t("Esto no se puede abrir", "This item can't be opened").into())
        })?;
        let json = self.get(&path)?;
        let entries = json["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                let item = match kind {
                    "playlist" => &i["item"],
                    "liked" => &i["track"],
                    _ => i,
                };
                // Una canción que Spotify ya no tiene llega vacía.
                item["uri"].as_str()?;
                Some(match kind {
                    "artist" => entry(item, "album"),
                    "show" => Entry {
                        // El nombre y la foto son los del podcast.
                        subtitle: String::new(),
                        image: None,
                        cover: None,
                        ..entry(item, "episode")
                    },
                    _ => entry(item, item["type"].as_str().unwrap_or("track")),
                })
            })
            .collect();
        Ok((entries, !json["next"].is_null()))
    }

    // --- Reproducir -------------------------------------------------------

    /// Reproduce algo de una lista (solo Premium).
    pub fn play(&self, start: &Start) -> Result<(), ApiError> {
        self.play_on(start, None)
    }

    /// Reproduce algo en un dispositivo en particular (su id), o en el activo.
    pub fn play_on(&self, start: &Start, device: Option<&str>) -> Result<(), ApiError> {
        let path = match device {
            Some(id) => format!("/me/player/play?device_id={}", web::url_encode(id)),
            None => "/me/player/play".to_string(),
        };
        let body = if start.entry.kind == "liked" {
            let me = self.get("/me")?;
            let id = me["id"].as_str().unwrap_or("");
            json!({ "context_uri": format!("spotify:user:{id}:collection") })
        } else {
            start.body()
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

/// Lo que se va a reproducir.
#[derive(Debug, Clone)]
pub struct Start {
    pub entry: Entry,
    /// El álbum o la playlist donde está la canción: al terminar, sigue con
    /// las demás.
    pub context: Option<String>,
    /// Lo que va después, si no hay `context` ("Tus me gusta").
    pub next: Vec<String>,
}

impl Start {
    fn body(&self) -> Value {
        let uri = &self.entry.uri;
        match (self.entry.kind.as_str(), &self.context) {
            ("track" | "episode", Some(context)) => {
                json!({ "context_uri": context, "offset": { "uri": uri } })
            }
            ("track" | "episode", None) => {
                let uris: Vec<&String> = std::iter::once(uri).chain(&self.next).collect();
                json!({ "uris": uris })
            }
            _ => json!({ "context_uri": uri }),
        }
    }
}

impl From<Entry> for Start {
    fn from(entry: Entry) -> Self {
        Self { entry, context: None, next: Vec::new() }
    }
}

/// Dónde está lo que hay dentro de algo (ver [`Api::inside`]).
fn inside_path(kind: &str, id: &str, page: usize) -> Option<String> {
    Some(match kind {
        "album" => format!("/albums/{id}/tracks?limit=50&offset={}", page * 50),
        "playlist" => format!(
            "/playlists/{id}/items?limit=50&offset={}&fields=next,items(item(type,name,uri,duration_ms,\
             external_urls(spotify),artists(name),images,show(name),\
             album(type,name,uri,images,album_type,release_date,total_tracks,artists(name),external_urls(spotify))))",
            page * 50
        ),
        "liked" => format!("/me/tracks?limit=50&offset={}", page * 50),
        "show" => format!("/shows/{id}/episodes?limit=50&offset={}", page * 50),
        // Spotify los da de a 10: primero los álbumes y luego los sencillos.
        "artist" => format!(
            "/artists/{id}/albums?include_groups=album,single&limit=10&offset={}",
            page * 10
        ),
        _ => return None,
    })
}

fn no_volume() -> ApiError {
    ApiError::Other(
        t(
            "Pon algo a sonar en Spotify para cambiar el volumen",
            "Play something in Spotify to change volume",
        )
        .into(),
    )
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

/// La más chica que se vea bien en una ficha grande (o la mayor que haya).
fn cover_image(item: &Value) -> Option<String> {
    let images = item["images"]
        .as_array()
        .or_else(|| item["album"]["images"].as_array())?;
    let sizes = || images.iter().filter_map(|i| Some((i["width"].as_u64().unwrap_or(0), i["url"].as_str()?)));
    sizes()
        .filter(|(w, _)| *w >= 200)
        .min_by_key(|(w, _)| *w)
        .or_else(|| sizes().max_by_key(|(w, _)| *w))
        .map(|(_, u)| u.to_string())
}

fn last_song(dir: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join(LAST_FILE)).ok()?).ok()
}

/// Guarda la canción que suena, para reconocerla cuando lleve un rato en pausa.
pub(crate) fn remember(dir: &Path, item: &Value) {
    let uri = item["uri"].as_str().unwrap_or("");
    if !uri.starts_with("spotify:track:") || last_song(dir).is_some_and(|l| l["uri"].as_str() == Some(uri)) {
        return;
    }
    let mut item = item.clone();
    // Los países donde está: cientos de letras que no se usan.
    if let Some(song) = item.as_object_mut() {
        song.remove("available_markets");
    }
    if let Some(album) = item["album"].as_object_mut() {
        album.remove("available_markets");
    }
    let _ = std::fs::write(dir.join(LAST_FILE), item.to_string());
}

/// Al cerrar la sesión.
pub(crate) fn forget_last(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(LAST_FILE));
}

/// ¿`item` es esa canción de ese álbum? Sin contar mayúsculas ni signos.
/// Windows puede dar solo el primer artista o todos.
fn is_song(item: &Value, title: &str, artist: &str, album: &str) -> bool {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let same = |a: Option<&str>, b: &str| a.is_some_and(|a| a == b || (!plain(a).is_empty() && plain(a) == plain(b)));
    let by = same(Some(&artists(item)), artist)
        || item["artists"].as_array().is_some_and(|a| a.iter().any(|a| same(a["name"].as_str(), artist)));
    by && same(item["name"].as_str(), title) && same(item["album"]["name"].as_str(), album)
}

/// El código para poner el reproductor de Spotify en una página web.
pub fn embed_code(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://open.spotify.com/")?;
    Some(format!(
        "<iframe style=\"border-radius:12px\" src=\"https://open.spotify.com/embed/{rest}?utm_source=generator\" \
         width=\"100%\" height=\"352\" frameBorder=\"0\" allowfullscreen=\"\" \
         allow=\"autoplay; clipboard-write; encrypted-media; fullscreen; picture-in-picture\" loading=\"lazy\"></iframe>"
    ))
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
        "episode" => item["show"]["name"]
            .as_str()
            .unwrap_or(t("Episodio", "Episode"))
            .to_string(),
        // "Feid · 2026", como en Raycast.
        "album" => [
            artists(item).as_str(),
            item["release_date"].as_str().and_then(|d| d.get(..4)).unwrap_or(""),
        ]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · "),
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
        cover: cover_image(item),
        album: (kind == "track" && item["album"]["uri"].is_string())
            .then(|| Box::new(entry(&item["album"], "album"))),
        flag: kind == "album" && item["album_type"].as_str() == Some("single"),
        is_computer: false,
        snapshot: snapshot(Some(item)),
        detail: if kind == "album" {
            item["total_tracks"].as_u64().map(songs).unwrap_or_default()
        } else if kind == "show" {
            match item["total_episodes"].as_u64() {
                Some(1) => t("1 episodio", "1 episode").into(),
                Some(n) => {
                    if i18n::is_en() {
                        format!("{n} episodes")
                    } else {
                        format!("{n} episodios")
                    }
                }
                None => String::new(),
            }
        } else if kind == "playlist" {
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

/// "1 canción", "24 canciones" / "1 song", "24 songs".
fn songs(n: u64) -> String {
    if i18n::is_en() {
        if n == 1 {
            "1 song".into()
        } else {
            format!("{n} songs")
        }
    } else if n == 1 {
        "1 canción".into()
    } else {
        format!("{n} canciones")
    }
}

fn device_type(kind: &str) -> String {
    match kind {
        "Computer" => t("Computador", "Computer"),
        "Smartphone" => t("Celular", "Phone"),
        "Speaker" => t("Parlante", "Speaker"),
        "TV" => t("Televisor", "TV"),
        "Tablet" => t("Tableta", "Tablet"),
        "CastVideo" | "CastAudio" => "Chromecast",
        "GameConsole" => t("Consola", "Console"),
        "Automobile" => t("Carro", "Car"),
        "" => t("Dispositivo", "Device"),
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
    fn reconoce_la_cancion_en_pausa() {
        let item = json!({
            "name": "Nunca Se Quita", "uri": "spotify:track:1",
            "artists": [{ "name": "Gotay \"El Autentiko\"" }, { "name": "Otro" }],
            "album": { "name": "El Mixtape", "available_markets": ["CO"] }, "available_markets": ["CO"],
        });
        assert!(is_song(&item, "Nunca se quita", "Gotay “El Autentiko”", "El Mixtape"));
        assert!(is_song(&item, "Nunca Se Quita", "Gotay \"El Autentiko\", Otro", "El Mixtape"));
        // La misma, pero como sencillo: no es esa.
        assert!(!is_song(&item, "Nunca Se Quita", "Otro", "Nunca Se Quita"));
        assert!(!is_song(&item, "Nunca Se Quita", "Alguien", "El Mixtape"));

        let dir = std::env::temp_dir().join(format!("vermar-ultima-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        remember(&dir, &item);
        remember(&dir, &json!({ "uri": "spotify:episode:2" }));
        let last = last_song(&dir).unwrap();
        assert_eq!(last["uri"], "spotify:track:1");
        assert!(last["available_markets"].is_null() && last["album"]["available_markets"].is_null());
        forget_last(&dir);
        assert!(last_song(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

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
        assert_eq!(e.cover.as_deref(), Some("grande"));
        // Sin la dirección del álbum no se puede ir a él.
        assert!(e.album.is_none());
        assert_eq!(e.url, "https://open.spotify.com/track/1");
    }

    /// Una canción de un álbum o una playlist sigue con las demás.
    #[test]
    fn que_se_reproduce() {
        let item = json!({ "name": "Luna", "uri": "spotify:track:1" });
        let song = Start::from(entry(&item, "track"));
        assert_eq!(song.body(), json!({ "uris": ["spotify:track:1"] }));
        let liked = Start { next: vec!["spotify:track:2".into()], ..song.clone() };
        assert_eq!(liked.body(), json!({ "uris": ["spotify:track:1", "spotify:track:2"] }));
        let inside = Start { context: Some("spotify:album:9".into()), ..song };
        assert_eq!(
            inside.body(),
            json!({ "context_uri": "spotify:album:9", "offset": { "uri": "spotify:track:1" } })
        );
        let album = json!({
            "name": "Ferxxo", "uri": "spotify:album:9", "album_type": "single",
            "release_date": "2026-09-18", "total_tracks": 8, "artists": [{ "name": "Feid" }]
        });
        i18n::with_lang(vermar_core::Lang::Es, || {
            let album = entry(&album, "album");
            assert_eq!((album.subtitle.as_str(), album.detail.as_str()), ("Feid · 2026", "8 canciones"));
            assert!(album.flag);
            assert_eq!(Start::from(album).body(), json!({ "context_uri": "spotify:album:9" }));
        });
        i18n::with_lang(vermar_core::Lang::En, || {
            let album = entry(&album, "album");
            assert_eq!((album.subtitle.as_str(), album.detail.as_str()), ("Feid · 2026", "8 songs"));
        });
    }

    #[test]
    fn paginas_de_lo_que_se_abre() {
        assert_eq!(
            inside_path("album", "9", 1).as_deref(),
            Some("/albums/9/tracks?limit=50&offset=50")
        );
        assert!(inside_path("artist", "9", 2).unwrap().ends_with("&limit=10&offset=20"));
        assert!(!inside_path("playlist", "9", 0).unwrap().contains(' '));
        assert_eq!(inside_path("track", "9", 0), None);
    }

    #[test]
    fn codigo_para_insertar() {
        let code = embed_code("https://open.spotify.com/track/1").unwrap();
        assert!(code.contains("src=\"https://open.spotify.com/embed/track/1?utm_source=generator\""));
        assert!(code.contains("height=\"352\" frameBorder=\"0\"") && !code.contains("  "));
        assert_eq!(embed_code(""), None);
    }

    #[test]
    fn nombres_de_dispositivos() {
        i18n::with_lang(vermar_core::Lang::Es, || {
            assert_eq!(device_type("Smartphone"), "Celular");
            assert_eq!(device_type("Computer"), "Computador");
            assert_eq!(device_type("Otro"), "Otro");
        });
        i18n::with_lang(vermar_core::Lang::En, || {
            assert_eq!(device_type("Smartphone"), "Phone");
            assert_eq!(device_type("Computer"), "Computer");
            assert_eq!(device_type("Otro"), "Otro");
        });
    }
}
