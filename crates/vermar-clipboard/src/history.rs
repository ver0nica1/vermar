//! El historial: una lista con lo más reciente primero, guardada en
//! `%LOCALAPPDATA%\vermar\clipboard\` (JSON para los textos y un archivo
//! `.dib` por imagen).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Máximo de imágenes guardadas (ocupan mucho más que los textos).
const MAX_IMAGES: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Data {
    Text { text: String },
    Image { width: u32, height: u32, hash: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// Segundos desde 1970 (hora Unix) en que se copió.
    pub at: u64,
    pub data: Data,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    next_id: u64,
    entries: Vec<Entry>,
}

pub struct History {
    /// Lo más reciente primero.
    entries: Vec<Entry>,
    next_id: u64,
    /// Carpeta donde se guarda; `None` = solo en memoria (pruebas).
    dir: Option<PathBuf>,
    max_items: usize,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl History {
    pub fn empty(dir: Option<PathBuf>, max_items: usize) -> Self {
        Self {
            entries: Vec::new(),
            next_id: 0,
            dir,
            max_items: max_items.max(1),
        }
    }

    /// Combina el historial leído del disco con lo que se haya podido copiar
    /// durante los primeros milisegundos del arranque.
    pub fn merge_loaded(&mut self, loaded: History) {
        if self.entries.is_empty() {
            self.entries = loaded.entries;
            self.next_id = loaded.next_id;
            self.trim();
            return;
        }
        let offset = loaded.next_id;
        for entry in &mut self.entries {
            entry.id += offset;
        }
        self.next_id += offset;
        for entry in loaded.entries {
            if !self.entries.iter().any(|e| e.data == entry.data) {
                self.entries.push(entry);
            }
        }
        self.trim();
        self.save();
    }

    pub fn load(dir: Option<PathBuf>, max_items: usize) -> Self {
        let saved: Saved = dir
            .as_ref()
            .and_then(|d| std::fs::read_to_string(d.join("history.json")).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            entries: saved.entries,
            next_id: saved.next_id,
            dir,
            max_items: max_items.max(1),
        }
    }

    /// Cambia el máximo de entradas (borra las más viejas si sobran).
    pub fn set_max_items(&mut self, max_items: usize) {
        let max_items = max_items.max(1);
        if max_items != self.max_items {
            self.max_items = max_items;
            self.trim();
            self.save();
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn push_text(&mut self, text: String) {
        if text.trim().is_empty() {
            return;
        }
        self.push(Data::Text { text }, None);
    }

    pub fn push_image(&mut self, dib: Vec<u8>) {
        let Some((width, height)) = dib_size(&dib) else {
            return;
        };
        let mut hasher = DefaultHasher::new();
        dib.hash(&mut hasher);
        let data = Data::Image {
            width,
            height,
            hash: hasher.finish(),
        };
        self.push(data, Some(dib));
    }

    fn push(&mut self, data: Data, image: Option<Vec<u8>>) {
        // Si ya estaba (copiar lo mismo dos veces), solo sube al inicio.
        if let Some(pos) = self.entries.iter().position(|e| e.data == data) {
            let mut entry = self.entries.remove(pos);
            entry.at = now();
            self.entries.insert(0, entry);
            self.save();
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        if let (Some(bytes), Some(path)) = (&image, self.image_path(id)) {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::write(&path, bytes).is_err() {
                return;
            }
        }
        self.entries.insert(
            0,
            Entry {
                id,
                at: now(),
                data,
            },
        );
        self.trim();
        self.save();
    }

    /// Respeta los límites de entradas e imágenes, borrando lo más viejo.
    fn trim(&mut self) {
        let mut images = 0;
        let mut kept = Vec::with_capacity(self.entries.len());
        for entry in std::mem::take(&mut self.entries) {
            let is_image = matches!(entry.data, Data::Image { .. });
            if is_image {
                images += 1;
            }
            if kept.len() < self.max_items && (!is_image || images <= MAX_IMAGES) {
                kept.push(entry);
            } else {
                self.delete_file(&entry);
            }
        }
        self.entries = kept;
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
            let entry = self.entries.remove(pos);
            self.delete_file(&entry);
            self.save();
        }
    }

    pub fn clear(&mut self) {
        for entry in std::mem::take(&mut self.entries) {
            self.delete_file(&entry);
        }
        self.save();
    }

    /// Bytes DIB de una imagen guardada.
    pub fn image_bytes(&self, id: u64) -> Option<Vec<u8>> {
        std::fs::read(self.image_path(id)?).ok()
    }

    fn image_path(&self, id: u64) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{id}.dib")))
    }

    fn delete_file(&self, entry: &Entry) {
        if matches!(entry.data, Data::Image { .. })
            && let Some(path) = self.image_path(entry.id)
        {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Guarda en un archivo temporal y lo renombra, para no dejar un JSON a
    /// medias si se corta la luz justo al escribir.
    fn save(&self) {
        let Some(dir) = &self.dir else {
            return;
        };
        let saved = Saved {
            next_id: self.next_id,
            entries: self.entries.clone(),
        };
        let Ok(json) = serde_json::to_string(&saved) else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        let tmp = dir.join("history.json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("history.json"));
        }
    }
}

/// Ancho y alto de una imagen DIB, leídos de su cabecera BITMAPINFOHEADER.
fn dib_size(dib: &[u8]) -> Option<(u32, u32)> {
    let field = |at: usize| -> Option<i32> {
        Some(i32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?))
    };
    // La altura es negativa en imágenes guardadas "de arriba hacia abajo".
    Some((field(4)?.unsigned_abs(), field(8)?.unsigned_abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(h: &History) -> Vec<&str> {
        h.entries()
            .iter()
            .map(|e| match &e.data {
                Data::Text { text } => text.as_str(),
                Data::Image { .. } => "<img>",
            })
            .collect()
    }

    #[test]
    fn lo_repetido_sube_sin_duplicarse() {
        let mut h = History::load(None, 10);
        h.push_text("a".into());
        h.push_text("b".into());
        h.push_text("a".into());
        assert_eq!(texts(&h), ["a", "b"]);
    }

    #[test]
    fn respeta_el_maximo_y_ignora_vacios() {
        let mut h = History::load(None, 2);
        for t in ["1", "2", "  ", "3"] {
            h.push_text(t.into());
        }
        assert_eq!(texts(&h), ["3", "2"]);
    }
}
