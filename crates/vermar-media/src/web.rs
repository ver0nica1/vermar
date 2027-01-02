//! Conexión opcional a la Spotify Web API (OAuth 2.0 con PKCE).
//!
//! Solo se usa cuando el usuario conecta su cuenta en Ajustes > Spotify:
//! consulta qué playlist está sonando (`GET /v1/me/player/currently-playing`)
//! y descarga la foto de esa playlist en caché local.
//!
//! Sin cuenta conectada no hace ninguna petición de red ni crea cliente HTTP.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};


/// URI de redirección local exigida por Spotify (loopback IPv4 explícito).
pub const REDIRECT_URI: &str = "http://127.0.0.1:43821/callback";
/// Panel de Spotify Developer donde el usuario crea su Client ID gratuito.
pub const DASHBOARD_URL: &str = "https://developer.spotify.com/dashboard/create";

/// ¿Parece un Client ID de Spotify? Son 32 caracteres hexadecimales.
pub fn is_client_id(text: &str) -> bool {
    let text = text.trim();
    text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

const CALLBACK_PORT: u16 = 43821;
/// Lo que Vermar pide al conectar la cuenta: leer lo que suena y tus
/// playlists (la playlist activa), y además lo de los comandos de Spotify
/// (me gusta, agregar a una playlist, tu biblioteca, la cola, reproducir y
/// elegir el dispositivo). Al agregar permisos hay que volver a conectar.
const SCOPES: &str = "user-read-playback-state user-read-currently-playing playlist-read-private playlist-read-collaborative user-library-read user-library-modify playlist-modify-public playlist-modify-private user-modify-playback-state user-follow-read";
/// La sesión de la cuenta, cifrada con la protección de datos de Windows
/// (solo tu usuario puede leerla; ver `vermar-secret`).
pub(crate) const TOKENS_FILE: &str = "oauth.key";
/// Donde se guardaba antes, sin cifrar: se convierte y se borra.
const LEGACY_TOKENS_FILE: &str = "oauth.json";
const CHECK_INTERVAL: Duration = Duration::from_secs(6);
const PLAYLIST_TTL: Duration = Duration::from_secs(600);
const MAX_CACHED_PLAYLISTS: usize = 16;

static CONNECTING: AtomicBool = AtomicBool::new(false);

/// Estado de la conexión con la cuenta de Spotify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStatus {
    Disconnected,
    Connecting,
    Connected(String),
}

#[derive(Debug, Clone)]
pub(crate) struct Tokens {
    client_id: String,
    pub(crate) access_token: String,
    refresh_token: String,
    /// Segundos desde UNIX_EPOCH en los que vence `access_token`.
    expires_at: u64,
    account_name: String,
}

struct CachedPlaylist {
    name: String,
    art: Option<PathBuf>,
    fetched_at: Instant,
}

/// Cliente perezoso que vive dentro del hilo `spotify` de `vermar-media`.
#[derive(Default)]
pub struct WebClient {
    agent: Option<ureq::Agent>,
    last_check: Option<Instant>,
    last_track: (String, String),
    last_result: Option<(String, Option<PathBuf>)>,
    cache: HashMap<String, CachedPlaylist>,
}

impl WebClient {
    /// Limpia la caché de la canción actual (p. ej. al conectar/desconectar).
    pub fn reset(&mut self) {
        self.last_check = None;
        self.last_track = (String::new(), String::new());
        self.last_result = None;
    }

    /// Devuelve `(nombre, foto)` si la canción actual suena desde una playlist.
    /// Si no está conectada la cuenta o suena desde un álbum/artista/búsqueda,
    /// devuelve `None`.
    pub fn active_playlist(
        &mut self,
        dir: &Path,
        title: &str,
        artist: &str,
        force: bool,
    ) -> Option<(String, Option<PathBuf>)> {
        migrate_legacy(dir);
        let token_path = dir.join(TOKENS_FILE);
        if !token_path.is_file() {
            self.last_result = None;
            self.last_check = None;
            return None;
        }
        let same_track = self.last_track.0 == title && self.last_track.1 == artist;
        if !force
            && same_track
            && self
                .last_check
                .is_some_and(|t| t.elapsed() < CHECK_INTERVAL)
        {
            return self.last_result.clone();
        }
        self.last_check = Some(Instant::now());
        self.last_track = (title.to_string(), artist.to_string());

        let mut tokens = load_tokens(&token_path)?;
        let agent = self.agent.get_or_insert_with(make_agent).clone();

        if !ensure_fresh_token(&agent, &token_path, &mut tokens, false) {
            self.last_result = None;
            return None;
        }

        let ctx = match fetch_context(&agent, &tokens.access_token, dir) {
            ContextReply::Ok(ctx) => ctx,
            ContextReply::Unauthorized => {
                if !ensure_fresh_token(&agent, &token_path, &mut tokens, true) {
                    self.last_result = None;
                    return None;
                }
                match fetch_context(&agent, &tokens.access_token, dir) {
                    ContextReply::Ok(ctx) => ctx,
                    _ => return if same_track { self.last_result.clone() } else { None },
                }
            }
            ContextReply::TransientError => {
                return if same_track { self.last_result.clone() } else { None };
            }
        };

        let Some(playlist_id) = ctx else {
            self.last_result = None;
            return None;
        };

        // Reutiliza la caché de esta playlist si sigue vigente.
        if let Some(cached) = self.cache.get(&playlist_id)
            && cached.fetched_at.elapsed() < PLAYLIST_TTL
            && cached.art.as_ref().is_none_or(|p| p.is_file())
        {
            let res = (cached.name.clone(), cached.art.clone());
            self.last_result = Some(res.clone());
            return Some(res);
        }

        let Some((name, img_url)) = fetch_playlist_meta(&agent, &tokens.access_token, &playlist_id)
        else {
            self.last_result = None;
            return None;
        };
        let art = img_url
            .as_deref()
            .and_then(|url| download_playlist_art(&agent, dir, &playlist_id, url));

        if self.cache.len() >= MAX_CACHED_PLAYLISTS {
            self.cache.clear();
        }
        self.cache.insert(
            playlist_id,
            CachedPlaylist {
                name: name.clone(),
                art: art.clone(),
                fetched_at: Instant::now(),
            },
        );
        let res = (name, art);
        self.last_result = Some(res.clone());
        Some(res)
    }
}

/// Estado actual de la conexión (rápido, sin red).
pub fn status(dir: Option<&Path>) -> AuthStatus {
    if CONNECTING.load(Ordering::Acquire) {
        return AuthStatus::Connecting;
    }
    let Some(dir) = dir else {
        return AuthStatus::Disconnected;
    };
    migrate_legacy(dir);
    match load_tokens(&dir.join(TOKENS_FILE)) {
        Some(t) => AuthStatus::Connected(if t.account_name.is_empty() {
            "Spotify".into()
        } else {
            t.account_name
        }),
        None => AuthStatus::Disconnected,
    }
}

/// Borra los tokens guardados y desconecta la cuenta.
pub fn disconnect(dir: Option<&Path>) {
    if let Some(dir) = dir {
        let _ = std::fs::remove_file(dir.join(TOKENS_FILE));
        let _ = std::fs::remove_file(dir.join(LEGACY_TOKENS_FILE));
        crate::api::forget_last(dir);
    }
}

/// Inicia el flujo OAuth 2.0 con PKCE: abre el puerto local `127.0.0.1:43821`
/// en un hilo temporal y devuelve la URL de autorización para abrir en el
/// navegador. Al terminar, llama a `on_done` con el nombre de la cuenta o el
/// error.
pub fn begin_connect(
    dir: PathBuf,
    client_id: &str,
    on_done: impl FnOnce(Result<String, String>) + Send + 'static,
) -> Result<String, String> {
    let client_id = client_id.trim().to_string();
    if client_id.len() < 16 || !client_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(vermar_core::t(
            "Escribe un Client ID válido de Spotify Developer",
            "Enter a valid Spotify Developer Client ID",
        )
        .into());
    }
    if CONNECTING.swap(true, Ordering::AcqRel) {
        return Err(vermar_core::t(
            "Ya hay una conexión en curso — revisa tu navegador",
            "A connection is already in progress — check your browser",
        )
        .into());
    }

    let listener = match TcpListener::bind(("127.0.0.1", CALLBACK_PORT)) {
        Ok(l) => l,
        Err(e) => {
            CONNECTING.store(false, Ordering::Release);
            return Err(if vermar_core::i18n::is_en() {
                format!("Port {CALLBACK_PORT} is busy: {e}")
            } else {
                format!("Puerto {CALLBACK_PORT} ocupado: {e}")
            });
        }
    };
    let _ = listener.set_nonblocking(true);

    let verifier = random_b64url(64);
    let challenge = pkce_challenge(&verifier);
    let state = random_b64url(16);

    let auth_url = format!(
        "https://accounts.spotify.com/authorize?client_id={}&response_type=code&redirect_uri={}&code_challenge_method=S256&code_challenge={}&state={}&scope={}",
        url_encode(&client_id),
        url_encode(REDIRECT_URI),
        url_encode(&challenge),
        url_encode(&state),
        url_encode(SCOPES),
    );

    let spawned = std::thread::Builder::new()
        .name("spotify-oauth".into())
        .spawn(move || {
            let result = wait_and_exchange(listener, &dir, &client_id, &verifier, &state);
            CONNECTING.store(false, Ordering::Release);
            on_done(result);
        });
    if let Err(e) = spawned {
        CONNECTING.store(false, Ordering::Release);
        return Err(if vermar_core::i18n::is_en() {
            format!("Couldn't start authorization listener: {e}")
        } else {
            format!("No se pudo iniciar la espera de autorización: {e}")
        });
    }

    Ok(auth_url)
}

fn wait_and_exchange(
    listener: TcpListener,
    dir: &Path,
    client_id: &str,
    verifier: &str,
    expected_state: &str,
) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let Some(path) = read_request_path(&mut stream) else {
                    continue;
                };
                if !path.starts_with("/callback") {
                    send_html(
                        &mut stream,
                        404,
                        vermar_core::t("No encontrado", "Not Found"),
                        vermar_core::t("Vuelve a Vermar.", "Return to Vermar."),
                    );
                    continue;
                }
                let params = parse_query(path.split_once('?').map(|(_, q)| q).unwrap_or(""));
                if let Some(err) = params.get("error") {
                    send_html(
                        &mut stream,
                        200,
                        vermar_core::t("Autorización cancelada", "Authorization Canceled"),
                        vermar_core::t(
                            "No se conectó Spotify. Puedes cerrar esta pestaña.",
                            "Spotify wasn't connected. You can close this tab.",
                        ),
                    );
                    return Err(if vermar_core::i18n::is_en() {
                        format!("Spotify denied authorization ({err})")
                    } else {
                        format!("Spotify rechazó la autorización ({err})")
                    });
                }
                let Some(code) = params.get("code") else {
                    send_html(
                        &mut stream,
                        400,
                        vermar_core::t("Falta el código", "Missing Code"),
                        vermar_core::t(
                            "Respuesta incompleta de Spotify. Inténtalo de nuevo desde Vermar.",
                            "Incomplete response from Spotify. Please try again from Vermar.",
                        ),
                    );
                    return Err(vermar_core::t(
                        "Spotify no devolvió el código de autorización",
                        "Spotify didn't return an authorization code",
                    )
                    .into());
                };
                if params.get("state").map(String::as_str) != Some(expected_state) {
                    send_html(
                        &mut stream,
                        400,
                        vermar_core::t("Estado inválido", "Invalid State"),
                        vermar_core::t(
                            "La solicitud no coincide. Inténtalo de nuevo desde Vermar.",
                            "The request doesn't match. Please try again from Vermar.",
                        ),
                    );
                    return Err(vermar_core::t(
                        "La validación de seguridad (state) no coincidió",
                        "Security validation (state) did not match",
                    )
                    .into());
                }

                let agent = make_agent();
                match exchange_code(&agent, client_id, code, verifier) {
                    Ok(mut tokens) => {
                        tokens.account_name =
                            fetch_account_name(&agent, &tokens.access_token).unwrap_or_default();
                        save_tokens(&dir.join(TOKENS_FILE), &tokens)?;
                        send_html(
                            &mut stream,
                            200,
                            vermar_core::t(
                                "¡Spotify conectado con Vermar!",
                                "Spotify connected to Vermar!",
                            ),
                            vermar_core::t(
                                "Ya puedes cerrar esta pestaña y volver a Vermar.",
                                "You can close this tab and return to Vermar.",
                            ),
                        );
                        return Ok(if tokens.account_name.is_empty() {
                            "Spotify".into()
                        } else {
                            tokens.account_name
                        });
                    }
                    Err(e) => {
                        send_html(
                            &mut stream,
                            500,
                            vermar_core::t(
                                "No se pudo completar la conexión",
                                "Couldn't complete connection",
                            ),
                            vermar_core::t(
                                "Vuelve a Vermar para ver el detalle e intentarlo de nuevo.",
                                "Return to Vermar for details and try again.",
                            ),
                        );
                        return Err(e);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                return Err(if vermar_core::i18n::is_en() {
                    format!("Error listening for Spotify response: {e}")
                } else {
                    format!("Error escuchando la respuesta de Spotify: {e}")
                });
            }
        }
    }
    Err(vermar_core::t(
        "Se agotó el tiempo esperando la autorización en el navegador",
        "Timed out waiting for browser authorization",
    )
    .into())
}

fn read_request_path(stream: &mut TcpStream) -> Option<String> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).ok()?;
    let req = std::str::from_utf8(&buf[..n]).ok()?;
    let first_line = req.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let _method = parts.next()?;
    let path = parts.next()?;
    Some(path.to_string())
}

fn send_html(stream: &mut TcpStream, status: u16, heading: &str, body: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Error",
    };
    let lang = vermar_core::t("es", "en");
    let html = format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><title>{heading}</title>\
        <style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#14151a;color:#eef0f6;\
        font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;}}\
        .card{{max-width:420px;padding:32px 36px;border-radius:18px;background:#1d1f27;\
        border:1px solid rgba(255,255,255,.08);text-align:center;box-shadow:0 20px 50px rgba(0,0,0,.45);}}\
        h1{{font-size:20px;margin:0 0 10px;font-weight:600;}}\
        p{{font-size:14px;margin:0;color:#9ea3b5;line-height:1.5;}}</style></head>\
        <body><div class=\"card\"><h1>{heading}</h1><p>{body}</p></div></body></html>"
    );
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

/// Un cliente compartido por todas las llamadas a la API: guarda las
/// conexiones abiertas, así cada búsqueda no vuelve a negociar TLS con
/// Spotify (eso solo ya eran unos cientos de milisegundos por búsqueda).
pub(crate) fn shared_agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(make_agent).clone()
}

pub(crate) fn make_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(4)))
        .http_status_as_error(false)
        .build()
        .new_agent()
}

fn exchange_code(
    agent: &ureq::Agent,
    client_id: &str,
    code: &str,
    verifier: &str,
) -> Result<Tokens, String> {
    let form = format!(
        "client_id={}&grant_type=authorization_code&code={}&redirect_uri={}&code_verifier={}",
        url_encode(client_id),
        url_encode(code),
        url_encode(REDIRECT_URI),
        url_encode(verifier),
    );
    let mut resp = agent
        .post("https://accounts.spotify.com/api/token")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form.as_bytes())
        .map_err(|e| {
            if vermar_core::i18n::is_en() {
                format!("Couldn't reach Spotify: {e}")
            } else {
                format!("No se pudo contactar con Spotify: {e}")
            }
        })?;
    let status = resp.status().as_u16();
    let json: serde_json::Value = resp.body_mut().read_json().map_err(|e| {
        if vermar_core::i18n::is_en() {
            format!("Invalid Spotify response ({status}): {e}")
        } else {
            format!("Respuesta inválida de Spotify ({status}): {e}")
        }
    })?;
    if status != 200 {
        let msg = json
            .get("error_description")
            .or_else(|| json.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or(vermar_core::t(
                "error de autenticación",
                "authentication error",
            ));
        return Err(if vermar_core::i18n::is_en() {
            format!("Spotify rejected token exchange ({status}): {msg}")
        } else {
            format!("Spotify rechazó el intercambio ({status}): {msg}")
        });
    }
    let access_token = json["access_token"]
        .as_str()
        .ok_or(vermar_core::t("Falta access_token", "Missing access_token"))?
        .to_string();
    let refresh_token = json["refresh_token"].as_str().unwrap_or("").to_string();
    let expires_in = json["expires_in"].as_u64().unwrap_or(3600);
    Ok(Tokens {
        client_id: client_id.to_string(),
        access_token,
        refresh_token,
        expires_at: unix_now() + expires_in,
        account_name: String::new(),
    })
}

pub(crate) fn ensure_fresh_token(
    agent: &ureq::Agent,
    token_path: &Path,
    tokens: &mut Tokens,
    force: bool,
) -> bool {
    if !force && unix_now() + 60 < tokens.expires_at && !tokens.access_token.is_empty() {
        return true;
    }
    if tokens.refresh_token.is_empty() || tokens.client_id.is_empty() {
        return false;
    }
    let form = format!(
        "client_id={}&grant_type=refresh_token&refresh_token={}",
        url_encode(&tokens.client_id),
        url_encode(&tokens.refresh_token),
    );
    let Ok(mut resp) = agent
        .post("https://accounts.spotify.com/api/token")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form.as_bytes())
    else {
        return false;
    };
    let status = resp.status().as_u16();
    let Ok(json) = resp.body_mut().read_json::<serde_json::Value>() else {
        return false;
    };
    if status == 200 {
        if let Some(access) = json["access_token"].as_str() {
            tokens.access_token = access.to_string();
        }
        if let Some(refresh) = json["refresh_token"].as_str()
            && !refresh.is_empty()
        {
            tokens.refresh_token = refresh.to_string();
        }
        let expires_in = json["expires_in"].as_u64().unwrap_or(3600);
        tokens.expires_at = unix_now() + expires_in;
        let _ = save_tokens(token_path, tokens);
        return true;
    }
    // Token revocado por el usuario: limpiamos para no reintentar en vano.
    if status == 400 && json["error"].as_str() == Some("invalid_grant") {
        let _ = std::fs::remove_file(token_path);
    }
    false
}

fn fetch_account_name(agent: &ureq::Agent, access_token: &str) -> Option<String> {
    let mut resp = agent
        .get("https://api.spotify.com/v1/me")
        .header("Authorization", &format!("Bearer {access_token}"))
        .call()
        .ok()?;
    if resp.status().as_u16() != 200 {
        return None;
    }
    let json: serde_json::Value = resp.body_mut().read_json().ok()?;
    json["display_name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| json["id"].as_str())
        .map(str::to_string)
}

enum ContextReply {
    Ok(Option<String>),
    Unauthorized,
    TransientError,
}

fn fetch_context(agent: &ureq::Agent, access_token: &str, dir: &Path) -> ContextReply {
    let Ok(mut resp) = agent
        .get("https://api.spotify.com/v1/me/player/currently-playing")
        .header("Authorization", &format!("Bearer {access_token}"))
        .call()
    else {
        return ContextReply::TransientError;
    };
    match resp.status().as_u16() {
        204 => ContextReply::Ok(None),
        401 => ContextReply::Unauthorized,
        200 => {
            let Ok(json) = resp.body_mut().read_json::<serde_json::Value>() else {
                return ContextReply::TransientError;
            };
            crate::api::remember(dir, &json["item"]);
            ContextReply::Ok(extract_playlist_id(&json))
        }
        _ => ContextReply::TransientError,
    }
}

/// Extrae el ID de la playlist solo si `context.type == "playlist"`.
fn extract_playlist_id(playback_json: &serde_json::Value) -> Option<String> {
    let ctx = playback_json.get("context")?;
    if ctx.get("type")?.as_str()? != "playlist" {
        return None;
    }
    let uri = ctx.get("uri")?.as_str()?;
    parse_playlist_uri(uri)
}

/// `"spotify:playlist:37i9dQZF1DX..."` o `"spotify:user:x:playlist:37i9d..."` → `"37i9d..."`.
fn parse_playlist_uri(uri: &str) -> Option<String> {
    let mut parts = uri.split(':');
    while let Some(part) = parts.next() {
        if part == "playlist" {
            let id = parts.next()?;
            if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// Obtiene nombre y URL de portada de la playlist.
/// Usa la Web API oficial y, si Spotify devuelve error (p. ej. listas editoriales
/// en modo desarrollo), intenta `open.spotify.com/oembed` como respaldo.
fn fetch_playlist_meta(
    agent: &ureq::Agent,
    access_token: &str,
    playlist_id: &str,
) -> Option<(String, Option<String>)> {
    let url = format!("https://api.spotify.com/v1/playlists/{playlist_id}?fields=name,images");
    if let Ok(mut resp) = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {access_token}"))
        .call()
        && resp.status().as_u16() == 200
        && let Ok(json) = resp.body_mut().read_json::<serde_json::Value>()
        && let Some(name) = json["name"].as_str().filter(|s| !s.trim().is_empty())
    {
        let image = pick_playlist_image(&json["images"]);
        return Some((name.to_string(), image));
    }

    // Respaldo público para listas curadas/algorítmicas de Spotify.
    let oembed = format!(
        "https://open.spotify.com/oembed?url={}",
        url_encode(&format!("https://open.spotify.com/playlist/{playlist_id}"))
    );
    let mut resp = agent.get(&oembed).call().ok()?;
    if resp.status().as_u16() != 200 {
        return None;
    }
    let json: serde_json::Value = resp.body_mut().read_json().ok()?;
    let name = json["title"]
        .as_str()
        .filter(|s| !s.trim().is_empty())?
        .to_string();
    let image = json["thumbnail_url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Some((name, image))
}

/// Elige la miniatura más pequeña que tenga al menos 48 px (ahorra descarga y RAM).
fn pick_playlist_image(images: &serde_json::Value) -> Option<String> {
    let arr = images.as_array()?;
    let mut best: Option<(u64, &str)> = None;
    for img in arr {
        let Some(url) = img["url"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let w = img["width"].as_u64().unwrap_or(640);
        match best {
            None => best = Some((w, url)),
            Some((bw, _)) if w >= 48 && (bw < 48 || w < bw) => best = Some((w, url)),
            _ => {}
        }
    }
    best.map(|(_, u)| u.to_string())
}

fn download_playlist_art(
    agent: &ureq::Agent,
    dir: &Path,
    playlist_id: &str,
    url: &str,
) -> Option<PathBuf> {
    let path = dir.join(format!("pl-{playlist_id}.jpg"));
    if path.is_file() {
        return Some(path);
    }
    let mut resp = agent.get(url).call().ok()?;
    if resp.status().as_u16() != 200 {
        return None;
    }
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .ok()?;
    if bytes.is_empty() {
        return None;
    }
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&path, &bytes).ok()?;
    prune_playlist_arts(dir, MAX_CACHED_PLAYLISTS);
    Some(path)
}

fn prune_playlist_arts(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("pl-"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, path) in files.into_iter().skip(keep) {
        let _ = std::fs::remove_file(path);
    }
}

/// Una sesión guardada sin cifrar (versiones anteriores) pasa al archivo
/// cifrado y el viejo se borra.
pub(crate) fn migrate_legacy(dir: &Path) {
    let legacy = dir.join(LEGACY_TOKENS_FILE);
    let Ok(text) = std::fs::read_to_string(&legacy) else {
        return;
    };
    let new = dir.join(TOKENS_FILE);
    if new.is_file() || vermar_secret::write(&new, &text).is_ok() {
        let _ = std::fs::remove_file(legacy);
    }
}

pub(crate) fn load_tokens(path: &Path) -> Option<Tokens> {
    let text = vermar_secret::read(path)?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let client_id = json["client_id"].as_str()?.to_string();
    let refresh_token = json["refresh_token"].as_str().unwrap_or("").to_string();
    let access_token = json["access_token"].as_str().unwrap_or("").to_string();
    if client_id.is_empty() || (refresh_token.is_empty() && access_token.is_empty()) {
        return None;
    }
    Some(Tokens {
        client_id,
        access_token,
        refresh_token,
        expires_at: json["expires_at"].as_u64().unwrap_or(0),
        account_name: json["account_name"].as_str().unwrap_or("").to_string(),
    })
}

fn save_tokens(path: &Path, tokens: &Tokens) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| {
            if vermar_core::i18n::is_en() {
                format!("Couldn't create folder: {e}")
            } else {
                format!("No se pudo crear carpeta: {e}")
            }
        })?;
    }
    let json = serde_json::json!({
        "client_id": tokens.client_id,
        "access_token": tokens.access_token,
        "refresh_token": tokens.refresh_token,
        "expires_at": tokens.expires_at,
        "account_name": tokens.account_name,
    });
    vermar_secret::write(path, &json.to_string()).map_err(|e| {
        if vermar_core::i18n::is_en() {
            format!("Couldn't save Spotify session: {e}")
        } else {
            format!("No se pudo guardar la sesión de Spotify: {e}")
        }
    })
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(url_decode(k), url_decode(v));
        }
    }
    map
}

/// Llena `buf` con azar del sistema.
#[cfg(windows)]
fn fill_random(buf: &mut [u8]) -> bool {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    // SAFETY: `buf` es un búfer válido y `BCRYPT_USE_SYSTEM_PREFERRED_RNG` no
    // requiere ningún handle abierto.
    unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG).is_ok() }
}

#[cfg(not(windows))]
fn fill_random(buf: &mut [u8]) -> bool {
    use std::io::Read;
    std::fs::File::open("/dev/urandom").is_ok_and(|mut f| f.read_exact(buf).is_ok())
}

fn random_b64url(len: usize) -> String {
    let mut buf = vec![0u8; len];
    if !fill_random(&mut buf) {
        // Respaldo si CNG no estuviera disponible (no debería ocurrir en Windows).
        let mut seed = unix_now() ^ 0x9e37_79b9_7f4a_7c15;
        for b in &mut buf {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (seed >> 33) as u8;
        }
    }
    b64url(&buf)
}

fn pkce_challenge(verifier: &str) -> String {
    b64url(&sha256(verifier.as_bytes()))
}

fn b64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        }
    }
    out
}

/// SHA-256 estándar (FIPS 180-4) sin dependencias externas, usado para PKCE.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconoce_un_client_id() {
        assert!(is_client_id("0123456789abcdef0123456789ABCDEF"));
        assert!(is_client_id("  0123456789abcdef0123456789abcdef
"));
        assert!(!is_client_id(REDIRECT_URI));
        assert!(!is_client_id("0123456789abcdef"));
        assert!(!is_client_id("0123456789abcdef0123456789abcdeg"));
    }

    #[test]
    fn pkce_rfc7636_vector() {
        // Vector oficial del apéndice B de RFC 7636.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn extrae_playlist_solo_cuando_es_playlist() {
        let from_playlist = serde_json::json!({
            "context": {
                "type": "playlist",
                "uri": "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"
            }
        });
        assert_eq!(
            extract_playlist_id(&from_playlist).as_deref(),
            Some("37i9dQZF1DXcBWIGoYBM5M")
        );

        let from_user_playlist = serde_json::json!({
            "context": {
                "type": "playlist",
                "uri": "spotify:user:veronica:playlist:1AbCdEf234"
            }
        });
        assert_eq!(
            extract_playlist_id(&from_user_playlist).as_deref(),
            Some("1AbCdEf234")
        );

        let from_album = serde_json::json!({
            "context": {
                "type": "album",
                "uri": "spotify:album:5xyz"
            }
        });
        assert_eq!(extract_playlist_id(&from_album), None);

        let no_context = serde_json::json!({ "context": null });
        assert_eq!(extract_playlist_id(&no_context), None);
    }

    #[test]
    fn elige_imagen_compacta_de_playlist() {
        let images = serde_json::json!([
            { "url": "https://img/640.jpg", "width": 640 },
            { "url": "https://img/300.jpg", "width": 300 },
            { "url": "https://img/60.jpg", "width": 60 }
        ]);
        assert_eq!(
            pick_playlist_image(&images).as_deref(),
            Some("https://img/60.jpg")
        );
    }
}
