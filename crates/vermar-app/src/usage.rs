//! Ranking por uso frecuente ("frecency" = frecuencia + qué tan reciente).
//! Se guarda en `%APPDATA%\vermar\usage.toml`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct Entry {
    count: u32,
    /// Segundos desde 1970 del último uso.
    last: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    items: HashMap<String, Entry>,
    /// Cuánto se usa cada herramienta (para el menú junto al reloj).
    #[serde(default)]
    tools: HashMap<String, Tally>,
}

/// Un puntaje que se va gastando: la mitad cada dos semanas. Así manda lo que
/// usas ahora y no lo que usabas hace meses.
#[derive(Default, Serialize, Deserialize)]
struct Tally {
    score: f64,
    last: u64,
}

impl Tally {
    fn score_at(&self, time: u64) -> f64 {
        const HALF: f64 = 14.0 * 86_400.0;
        self.score * 0.5_f64.powf(time.saturating_sub(self.last) as f64 / HALF)
    }

    fn add(&mut self, points: f64, time: u64) {
        self.score = self.score_at(time) + points;
        self.last = time;
    }
}

pub struct Usage {
    path: Option<PathBuf>,
    data: File,
}

impl Usage {
    pub fn load(path: Option<PathBuf>) -> Self {
        let mut data: File = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default();
        // La primera vez, las herramientas salen de lo que ya estaba contado.
        if data.tools.is_empty() {
            let time = now();
            for (key, e) in &data.items {
                if let Some(tool) = crate::tools::quick_of(key) {
                    let old = Tally {
                        score: e.count.into(),
                        last: e.last,
                    };
                    let tally = data.tools.entry(tool.into()).or_default();
                    tally.add(old.score_at(time), time);
                }
            }
        }
        Self { path, data }
    }

    /// Puntos extra para un resultado según cuánto y qué tan recién se usó.
    pub fn boost(&self, key: &str) -> u32 {
        let Some(e) = self.data.items.get(key) else {
            return 0;
        };
        let age_days = now().saturating_sub(e.last) / 86_400;
        let recency = match age_days {
            0 => 1.0,
            1..=6 => 0.7,
            7..=29 => 0.5,
            _ => 0.25,
        };
        // Se satura en 30 usos para que algo viejo y muy usado no tape todo.
        (e.count.min(30) as f32 * 15.0 * recency) as u32
    }

    /// Las `n` claves con más puntaje (frecuencia × recencia); con empate, la
    /// usada más recientemente.
    pub fn top(&self, n: usize) -> Vec<String> {
        self.top_filtered(|_| true, n)
    }

    /// Igual que [`Self::top`], pero solo claves con el prefijo dado.
    pub fn top_prefixed(&self, prefix: &str, n: usize) -> Vec<String> {
        self.top_filtered(|k| k.starts_with(prefix), n)
    }

    fn top_filtered(&self, pred: impl Fn(&str) -> bool, n: usize) -> Vec<String> {
        let mut keys: Vec<(&String, u32, u64)> = self
            .data
            .items
            .iter()
            .filter(|(k, _)| pred(k))
            .map(|(k, e)| (k, self.boost(k), e.last))
            .collect();
        keys.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)));
        keys.into_iter()
            .take(n)
            .map(|(k, _, _)| k.clone())
            .collect()
    }

    /// Se usó algo de una herramienta (`key` es la clave del resultado).
    pub fn record_tool(&mut self, key: &str) {
        if let Some(tool) = crate::tools::quick_of(key) {
            let tally = self.data.tools.entry(tool.into()).or_default();
            tally.add(1.0, now());
            self.save();
        }
    }

    /// Las herramientas usadas, de la que más a la que menos.
    pub fn top_tools(&self) -> Vec<&str> {
        let time = now();
        let mut list: Vec<(&str, f64)> = self
            .data
            .tools
            .iter()
            .map(|(id, t)| (id.as_str(), t.score_at(time)))
            .collect();
        list.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        list.into_iter().map(|(id, _)| id).collect()
    }

    pub fn record(&mut self, key: &str) {
        let e = self.data.items.entry(key.to_string()).or_default();
        e.count += 1;
        e.last = now();
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Ok(text) = toml::to_string(&self.data) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, text);
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordena_por_frecuencia_y_recencia() {
        let mut usage = Usage::load(None);
        for _ in 0..3 {
            usage.record("apps:chrome");
        }
        usage.record("system:0");
        // Uno muy usado pero de hace meses queda detrás de uno reciente.
        usage.data.items.insert(
            "apps:viejo".into(),
            Entry {
                count: 4,
                last: now() - 200 * 86_400,
            },
        );
        assert_eq!(usage.top(2), ["apps:chrome", "system:0"]);
        assert_eq!(usage.top(10).len(), 3);
    }

    #[test]
    fn herramientas_mas_usadas() {
        let mut usage = Usage::load(None);
        for key in ["spotify:next", "emoji:🙂", "spotify:row:0", "apps:Chrome"] {
            usage.record_tool(key);
        }
        assert_eq!(usage.top_tools(), ["spotify", "emoji"]);
        // Muy usada hace tres meses: cuenta menos que algo de hoy.
        let last = now() - 90 * 86_400;
        let old = Tally { score: 50.0, last };
        usage.data.tools.insert("notes".into(), old);
        assert_eq!(usage.top_tools(), ["spotify", "emoji", "notes"]);
    }
}
