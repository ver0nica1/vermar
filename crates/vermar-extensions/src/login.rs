//! Iniciar sesión en los servicios que usan las extensiones (OAuth).
//!
//! El puente abre el navegador y recibe la respuesta (`bridge/src/oauth.js`);
//! aquí se guarda la sesión, cifrada con la protección de Windows, y lo que
//! cada quien pone de su propia app (Client ID y Client Secret). La tabla de
//! servicios es la misma para los dos: `bridge/src/logins.json`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

use serde::Deserialize;
use serde_json::{Value, json};
use vermar_core::{i18n, t};

use crate::manifest::{Command, Extension, Mode, Preference, PreferenceKind, data_dir};
use crate::preferences::Saved;

/// Dónde se guardan las opciones de la app propia. Los dos puntos no se usan
/// en los nombres de las opciones de las extensiones.
pub const CLIENT_ID: &str = "vermar:client-id";
const CLIENT_SECRET: &str = "vermar:client-secret";

/// Cómo inicia sesión una extensión.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Login {
    /// El servicio donde cada quien crea su app; si falta, no hay que crear nada.
    pub app: Option<String>,
    /// Dónde se crea.
    pub site: Option<String>,
    /// El Client ID que trae la extensión y se cambia por el propio.
    id: Option<String>,
    /// La opción de la extensión donde ya va el Client ID propio.
    pref: Option<String>,
    /// La dirección que además pide el Client Secret.
    secret_for: Option<String>,
    host: Option<String>,
    /// El comando que inicia sesión, si no es el primero (vacío: ninguno).
    command: Option<String>,
}

impl Login {
    /// La dirección que hay que poner en la app.
    pub fn redirect_uri(&self) -> String {
        let host = self.host.as_deref().unwrap_or("127.0.0.1");
        format!("http://{host}:43821/callback")
    }

    /// ¿La opción `key` es de la app propia?
    pub fn is_field(&self, key: &str) -> bool {
        key == CLIENT_ID || key == CLIENT_SECRET || self.pref.as_deref() == Some(key)
    }
}

/// El comando de `ext` que hay que abrir para iniciar sesión.
pub fn command(ext: &Extension) -> Option<&Command> {
    let named = find(&ext.name)?.command.as_deref();
    let mut commands = ext.commands.iter();
    match named {
        Some(name) => commands.find(|c| c.name == name),
        None => commands.find(|c| c.mode == Mode::View),
    }
}

/// ¿`ext` está usando el Client ID que Vermar ya conocía?
pub fn uses_known_client(ext: &Extension) -> bool {
    let Some(pref) = ext.preferences.iter().find(|p| p.key == CLIENT_ID) else {
        return false;
    };
    pref.default.as_str().is_some_and(|id| !id.is_empty())
        && Saved::read(&ext.name).value(pref) == &pref.default
}

/// Cómo inicia sesión la extensión `slug`, si Vermar sabe hacerlo.
pub fn find(slug: &str) -> Option<&'static Login> {
    static LOGINS: OnceLock<HashMap<String, Login>> = OnceLock::new();
    LOGINS
        .get_or_init(|| {
            serde_json::from_str(include_str!("../../../bridge/src/logins.json")).unwrap_or_default()
        })
        .get(slug)
}

/// Client ID que Vermar ya conoce (el de Spotify), por extensión.
static KNOWN: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

/// Usa `id` como Client ID de `slug` mientras no se escriba otro. `true` si cambió.
pub(crate) fn set_known(slug: &str, id: &str) -> bool {
    let mut known = KNOWN.write().unwrap();
    let known = known.get_or_insert_default();
    if known.get(slug).map_or("", String::as_str) == id {
        return false;
    }
    known.insert(slug.into(), id.into());
    true
}

/// Agrega a las opciones de `slug` las de la app propia, al principio.
pub(crate) fn add_preferences(slug: &str, preferences: &mut Vec<Preference>) {
    let Some(login) = find(slug) else {
        return;
    };
    if let Some(own) = &login.pref {
        // Algunas la traen como opcional, pero sin ella no hay sesión.
        for pref in preferences.iter_mut().filter(|p| p.key == *own) {
            pref.required = true;
        }
    }
    let field = |key: &str, title: &str, kind| Preference {
        key: key.into(),
        command: None,
        title: title.into(),
        description: match login.app.as_deref() {
            Some(app) if i18n::is_en() => format!("From your {app} app."),
            Some(app) => format!("El de tu app de {app}."),
            None => String::new(),
        },
        placeholder: String::new(),
        kind,
        required: true,
        default: Value::Null,
    };
    let mut own = Vec::new();
    if login.id.is_some() {
        let mut id = field(CLIENT_ID, "Client ID", PreferenceKind::Text);
        let known = KNOWN.read().unwrap();
        if let Some(known) = known.as_ref().and_then(|k| k.get(slug)).filter(|k| !k.is_empty()) {
            id.default = known.as_str().into();
        }
        own.push(id);
    }
    if login.secret_for.is_some() {
        own.push(field(CLIENT_SECRET, "Client Secret", PreferenceKind::Password));
    }
    preferences.splice(0..0, own);
}

fn session_file(slug: &str) -> Option<PathBuf> {
    data_dir(slug).map(|d| d.join("session.bin"))
}

/// ¿Tiene una sesión guardada?
pub fn is_signed_in(slug: &str) -> bool {
    session_file(slug).is_some_and(|f| f.is_file())
}

/// Cierra la sesión: la próxima vez se vuelve a iniciar.
pub fn sign_out(slug: &str) -> Result<(), String> {
    match session_file(slug) {
        Some(file) if file.is_file() => std::fs::remove_file(file).map_err(|e| e.to_string()),
        _ => Ok(()),
    }
}

/// Guarda, cifradas, las sesiones que mandó la extensión.
pub(crate) fn save_session(slug: &str, tokens: &Value) -> Result<(), String> {
    if tokens.as_object().is_none_or(|t| t.is_empty()) {
        return sign_out(slug);
    }
    let file = session_file(slug).ok_or_else(|| {
        t("No encuentro la carpeta de datos.", "Data folder not found.").to_string()
    })?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    vermar_secret::write(&file, &tokens.to_string())
}

/// Lo que el puente necesita para iniciar sesión (va por una variable de entorno).
pub(crate) fn for_bridge(slug: &str, preferences: &[Preference]) -> String {
    let saved = Saved::read(slug);
    let value = |key: &str| {
        let pref = preferences.iter().find(|p| p.key == key)?;
        saved.value(pref).as_str().map(|v| v.trim().to_string())
    };
    let tokens: Value = session_file(slug)
        .and_then(|f| vermar_secret::read(&f))
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    json!({
        "clientId": value(CLIENT_ID),
        "clientSecret": value(CLIENT_SECRET),
        "tokens": tokens,
        "en": i18n::is_en(),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_tabla_de_servicios_es_valida() {
        let spotify = find("spotify-player").expect("spotify-player");
        // La misma dirección que ya tiene registrada quien usa el de Vermar.
        assert_eq!(spotify.redirect_uri(), "http://127.0.0.1:43821/callback");
        assert!(find("zoom").is_none());
        for entry in crate::catalog::entries().iter().filter_map(|e| find(&e.slug)) {
            assert_eq!(entry.app.is_some(), entry.site.is_some());
            assert_eq!(entry.app.is_some(), entry.id.is_some() || entry.pref.is_some());
        }
    }

    #[cfg(windows)]
    #[test]
    fn guarda_la_sesion_cifrada_y_la_cierra() {
        let slug = format!("vermar-login-test-{}", std::process::id());
        let tokens = json!({ "google": { "accessToken": "token-de-prueba" } });
        save_session(&slug, &tokens).unwrap();
        assert!(is_signed_in(&slug));
        let file = std::fs::read(session_file(&slug).unwrap()).unwrap();
        assert!(!String::from_utf8_lossy(&file).contains("token-de-prueba"));
        let given: Value = serde_json::from_str(&for_bridge(&slug, &[])).unwrap();
        assert_eq!(given["tokens"], tokens);
        // Cuando la extensión borra su sesión, no queda nada.
        save_session(&slug, &json!({})).unwrap();
        assert!(!is_signed_in(&slug));
        let _ = std::fs::remove_dir(data_dir(&slug).unwrap());
    }

    #[test]
    fn pide_los_datos_de_la_app_propia() {
        let mut prefs = Vec::new();
        add_preferences("google-calendar", &mut prefs);
        let keys: Vec<_> = prefs.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, [CLIENT_ID, CLIENT_SECRET]);
        assert!(prefs.iter().all(|p| p.required));
        assert_eq!(prefs[1].kind, PreferenceKind::Password);
        // Las que crean su propia app no piden nada.
        prefs.clear();
        add_preferences("mastodon", &mut prefs);
        assert!(prefs.is_empty());
    }
}
