//! Lo que el usuario eligió en las opciones de cada extensión.
//!
//! Va en la carpeta de datos de la extensión: `preferences.json` y, aparte y
//! cifradas con la protección de Windows, las contraseñas (`secrets.bin`).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use vermar_core::t;

use crate::manifest::{Extension, Preference, PreferenceKind, data_dir};

/// Los valores guardados de una extensión.
#[derive(Debug, Clone, Default)]
pub struct Saved {
    plain: Map<String, Value>,
    secret: Map<String, Value>,
}

fn object(text: Option<String>) -> Map<String, Value> {
    text.and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub(crate) fn plain_file(dir: &Path) -> PathBuf {
    dir.join("preferences.json")
}

fn secret_file(dir: &Path) -> PathBuf {
    dir.join("secrets.bin")
}

impl Saved {
    fn read_from(dir: &Path) -> Saved {
        Saved {
            plain: object(std::fs::read_to_string(plain_file(dir)).ok()),
            secret: object(vermar_secret::read(&secret_file(dir))),
        }
    }

    /// Lo guardado de la extensión `name`.
    pub fn read(name: &str) -> Saved {
        data_dir(name).map(|d| Saved::read_from(&d)).unwrap_or_default()
    }

    /// El valor en uso: el guardado o el de fábrica.
    pub fn value<'a>(&'a self, pref: &'a Preference) -> &'a Value {
        let saved = if pref.kind == PreferenceKind::Password {
            &self.secret
        } else {
            &self.plain
        };
        saved.get(&pref.key).unwrap_or(&pref.default)
    }

    /// ¿Es obligatoria y no tiene valor? (Las casillas y las listas siempre tienen.)
    pub fn is_missing(&self, pref: &Preference) -> bool {
        pref.required
            && !matches!(pref.kind, PreferenceKind::Checkbox | PreferenceKind::Dropdown(_))
            && self.value(pref).as_str().is_none_or(|v| v.trim().is_empty())
    }

    /// Las contraseñas, para dárselas al puente.
    pub(crate) fn secrets(&self) -> Option<String> {
        (!self.secret.is_empty()).then(|| Value::Object(self.secret.clone()).to_string())
    }
}

/// Lo que falta llenar para abrir `command`: las obligatorias de la extensión
/// y las de ese comando.
pub fn missing<'a>(ext: &'a Extension, command: &str) -> Vec<&'a Preference> {
    let saved = Saved::read(&ext.name);
    ext.preferences
        .iter()
        .filter(|p| p.command.as_deref().is_none_or(|c| c == command))
        .filter(|p| saved.is_missing(p))
        .collect()
}

/// Guarda `value` en la opción `pref` de la extensión `name`. Un texto vacío
/// la borra: vuelve a la de fábrica.
pub fn save(name: &str, pref: &Preference, value: Value) -> Result<(), String> {
    let dir = data_dir(name).ok_or_else(|| {
        t("No encuentro la carpeta de datos.", "Data folder not found.").to_string()
    })?;
    save_in(&dir, pref, value)
}

fn save_in(dir: &Path, pref: &Preference, value: Value) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut saved = Saved::read_from(dir);
    let secret = pref.kind == PreferenceKind::Password;
    let map = if secret { &mut saved.secret } else { &mut saved.plain };
    if value.as_str().is_some_and(str::is_empty) {
        map.remove(&pref.key);
    } else {
        map.insert(pref.key.clone(), value);
    }
    let text = Value::Object(std::mem::take(map)).to_string();
    if secret {
        return vermar_secret::write(&secret_file(dir), &text);
    }
    // Con un archivo temporal: nunca queda a medias.
    let file = plain_file(dir);
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, &file))
        .map_err(|e| e.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn pref(key: &str, kind: PreferenceKind) -> Preference {
        Preference {
            key: key.into(),
            command: None,
            title: key.into(),
            description: String::new(),
            placeholder: String::new(),
            kind,
            required: true,
            default: Value::Null,
        }
    }

    #[test]
    fn guarda_y_cifra_las_contrasenas() {
        let dir = std::env::temp_dir().join(format!("vermar-prefs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let token = pref("token", PreferenceKind::Password);
        let user = pref("user", PreferenceKind::Text);
        let check = pref("check", PreferenceKind::Checkbox);
        let empty = Saved::read_from(&dir);
        assert!(empty.is_missing(&token) && empty.is_missing(&user) && !empty.is_missing(&check));

        save_in(&dir, &token, "clave-secreta".into()).unwrap();
        save_in(&dir, &user, "vero".into()).unwrap();
        save_in(&dir, &check, true.into()).unwrap();
        let saved = Saved::read_from(&dir);
        assert_eq!(saved.value(&token), "clave-secreta");
        assert_eq!(saved.value(&user), "vero");
        assert_eq!(saved.value(&check), &Value::Bool(true));
        assert!(!saved.is_missing(&token));
        let plain = std::fs::read_to_string(plain_file(&dir)).unwrap();
        assert!(!plain.contains("token"));
        let secret = std::fs::read(secret_file(&dir)).unwrap();
        assert!(!String::from_utf8_lossy(&secret).contains("clave-secreta"));

        save_in(&dir, &user, "".into()).unwrap();
        assert!(Saved::read_from(&dir).is_missing(&user));
        let _ = std::fs::remove_dir_all(dir);
    }
}
