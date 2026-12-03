//! Notas flotantes, como Raycast Notes.
//!
//! - Cada nota es un archivo Markdown en `%APPDATA%\vermar\notes\` (se puede
//!   abrir y editar con cualquier editor). Las imágenes pegadas van en
//!   `notes\assets\`.
//! - `notes.toml` guarda lo que no es contenido: cuáles están fijadas, cuándo
//!   se abrió cada una y cuál era la nota actual.
//! - Borrar una nota la mueve a `notes\papelera\` (no se pierde).
//!
//! La ventana y el editor viven en `vermar-app`; esta crate es el guardado,
//! el formato por bloques ([`blocks`]) y las imágenes ([`images`]).

pub mod blocks;
pub mod highlight;
pub mod images;
pub mod marks;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub use blocks::{Block, Kind};

/// Segundos desde 1970.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Lo que se guarda de cada nota en `notes.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NoteMeta {
    pub pinned: bool,
    /// Última vez que se abrió (segundos desde 1970).
    pub opened: u64,
    pub created: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Meta {
    /// La nota que se abre con «Notas».
    current: Option<String>,
    notes: BTreeMap<String, NoteMeta>,
}

/// Una nota en la lista de Ctrl+P.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteInfo {
    pub id: String,
    pub title: String,
    pub chars: usize,
    pub pinned: bool,
    pub opened: u64,
    /// Texto sin formato (para buscar dentro de la nota).
    pub text: String,
}

/// La carpeta de notas.
pub struct Store {
    dir: PathBuf,
    meta: Meta,
}

impl Store {
    /// Abre (o crea) la carpeta de notas.
    pub fn open(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        let meta = std::fs::read_to_string(dir.join("notes.toml"))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        Self { dir, meta }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Donde van las imágenes pegadas.
    pub fn assets_dir(&self) -> PathBuf {
        self.dir.join("assets")
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.md"))
    }

    fn save_meta(&self) {
        if let Ok(text) = toml::to_string(&self.meta) {
            let _ = write_atomic(&self.dir.join("notes.toml"), text.as_bytes());
        }
    }

    /// Las notas que hay en la carpeta: fijadas primero, luego las abiertas
    /// más recientemente.
    pub fn list(&self) -> Vec<NoteInfo> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<NoteInfo> = entries
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                if path.extension()?.to_str()? != "md" {
                    return None;
                }
                let id = path.file_stem()?.to_str()?.to_string();
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let blocks = blocks::parse(&text);
                let meta = self.meta.notes.get(&id).cloned().unwrap_or_else(|| {
                    // Una nota creada a mano: cuenta su fecha de modificación.
                    let modified = e
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    NoteMeta {
                        opened: modified,
                        ..Default::default()
                    }
                });
                Some(NoteInfo {
                    title: blocks::title(&blocks),
                    chars: blocks::char_count(&blocks),
                    text: blocks::plain_text(&blocks),
                    pinned: meta.pinned,
                    opened: meta.opened,
                    id,
                })
            })
            .collect();
        out.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.opened.cmp(&a.opened))
                .then(b.id.cmp(&a.id))
        });
        out
    }

    pub fn exists(&self, id: &str) -> bool {
        self.path(id).is_file()
    }

    /// El Markdown de una nota ("" si no existe).
    pub fn load(&self, id: &str) -> String {
        std::fs::read_to_string(self.path(id)).unwrap_or_default()
    }

    /// Guarda el Markdown de una nota.
    pub fn save(&self, id: &str, markdown: &str) -> Result<(), String> {
        let mut text = markdown.to_string();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        write_atomic(&self.path(id), text.as_bytes())
            .map_err(|e| format!("no se pudo guardar la nota: {e}"))
    }

    /// Crea una nota vacía y devuelve su id (la fecha y hora, en UTC).
    pub fn create(&mut self) -> String {
        let now = now();
        let base = id_for(now);
        let mut id = base.clone();
        let mut n = 2;
        while self.exists(&id) || self.meta.notes.contains_key(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        self.meta.notes.insert(
            id.clone(),
            NoteMeta {
                pinned: false,
                opened: now,
                created: now,
            },
        );
        self.save_meta();
        id
    }

    /// La nota que se abre al pedir «Notas» (si sigue existiendo).
    pub fn current(&self) -> Option<String> {
        self.meta.current.clone().filter(|id| self.exists(id))
    }

    /// Marca la nota como actual y como abierta ahora.
    pub fn set_current(&mut self, id: &str) {
        self.meta.current = Some(id.to_string());
        let meta = self.meta.notes.entry(id.to_string()).or_default();
        meta.opened = now();
        if meta.created == 0 {
            meta.created = meta.opened;
        }
        self.save_meta();
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.meta.notes.get(id).is_some_and(|m| m.pinned)
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) {
        self.meta.notes.entry(id.to_string()).or_default().pinned = pinned;
        self.save_meta();
    }

    /// Mueve la nota a la papelera (`notes\papelera\`).
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let from = self.path(id);
        if from.is_file() {
            let trash = self.dir.join("papelera");
            std::fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
            let mut to = trash.join(format!("{id}.md"));
            let mut n = 2;
            while to.exists() {
                to = trash.join(format!("{id}-{n}.md"));
                n += 1;
            }
            std::fs::rename(&from, &to).map_err(|e| format!("no se pudo borrar: {e}"))?;
        }
        self.meta.notes.remove(id);
        if self.meta.current.as_deref() == Some(id) {
            self.meta.current = None;
        }
        self.save_meta();
        Ok(())
    }

    /// Quita una nota vacía sin pasar por la papelera (no hay nada que perder).
    pub fn discard_empty(&mut self, id: &str) {
        let path = self.path(id);
        let empty = std::fs::read_to_string(&path).map_or(true, |t| t.trim().is_empty());
        if !empty {
            return;
        }
        let _ = std::fs::remove_file(path);
        self.meta.notes.remove(id);
        if self.meta.current.as_deref() == Some(id) {
            self.meta.current = None;
        }
        self.save_meta();
    }

    /// Copia una nota en una nueva y devuelve su id.
    pub fn duplicate(&mut self, id: &str) -> Result<String, String> {
        let text = self.load(id);
        let new = self.create();
        self.save(&new, &text)?;
        Ok(new)
    }
}

/// Escribe en un archivo temporal y lo renombra: si algo falla a la mitad, la
/// nota anterior queda entera.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// `2026-11-18_153012` para el instante `secs` (UTC).
fn id_for(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}_{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Fecha (año, mes, día) de un número de días desde 1970 (algoritmo de
/// Howard Hinnant).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// «hace un momento», «hace 5 min», «ayer»...
pub fn ago(secs: u64, now: u64) -> String {
    let d = now.saturating_sub(secs);
    match d {
        0..60 => "hace un momento".into(),
        60..3600 => format!("hace {} min", d / 60),
        3600..86_400 => {
            let h = d / 3600;
            if h == 1 {
                "hace 1 hora".into()
            } else {
                format!("hace {h} horas")
            }
        }
        86_400..172_800 => "ayer".into(),
        _ if d < 30 * 86_400 => format!("hace {} días", d / 86_400),
        _ if d < 365 * 86_400 => {
            let m = d / (30 * 86_400);
            if m == 1 {
                "hace 1 mes".into()
            } else {
                format!("hace {m} meses")
            }
        }
        _ => {
            let y = d / (365 * 86_400);
            if y == 1 {
                "hace 1 año".into()
            } else {
                format!("hace {y} años")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fechas() {
        assert_eq!(id_for(0), "1970-01-01_000000");
        assert_eq!(id_for(1_795_000_000), "2026-11-18_110640");
    }

    #[test]
    fn hace() {
        assert_eq!(ago(100, 130), "hace un momento");
        assert_eq!(ago(0, 5 * 60), "hace 5 min");
        assert_eq!(ago(0, 3 * 86_400), "hace 3 días");
    }

    #[test]
    fn guardar_y_listar() {
        let dir = std::env::temp_dir().join(format!("vermar-notes-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = Store::open(dir.clone());
        let a = store.create();
        store.save(&a, "# Compras\n\n- pan").unwrap();
        let b = store.create();
        store.save(&b, "otra").unwrap();
        store.set_pinned(&a, true);
        let list = store.list();
        assert_eq!(list[0].title, "Compras");
        assert!(list[0].pinned);
        assert_eq!(list.len(), 2);
        store.delete(&b).unwrap();
        assert_eq!(store.list().len(), 1);
        assert!(dir.join("papelera").join(format!("{b}.md")).is_file());
        let c = store.create();
        store.discard_empty(&c);
        assert_eq!(Store::open(dir.clone()).list().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
