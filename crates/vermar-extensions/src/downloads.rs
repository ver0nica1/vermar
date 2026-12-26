//! Cuántas descargas tiene en Raycast cada extensión de la Tienda.
//!
//! Una tarea del fork (`vermar-descargas.yml`) publica los números una vez al
//! día. Al abrir la Tienda, si los guardados tienen más de un día se bajan los
//! nuevos en segundo plano, y se usan la próxima vez que se abra: así la lista
//! no cambia de orden mientras se mira. Sin ellos valen los del catálogo.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::catalog::{self, CatalogEntry, REPO};

const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Si no se pudieron bajar, cuánto esperar para volver a intentarlo.
const RETRY: Duration = Duration::from_secs(60 * 60);

/// Las extensiones del catálogo, de la más a la menos descargada.
pub struct Ranking {
    pub entries: Vec<&'static CatalogEntry>,
    counts: HashMap<String, u64>,
}

impl Ranking {
    fn new(counts: HashMap<String, u64>) -> Ranking {
        let mut ranking = Ranking { entries: catalog::entries().iter().collect(), counts };
        let mut entries = std::mem::take(&mut ranking.entries);
        // Estable: con las mismas descargas queda el orden del catálogo.
        entries.sort_by_key(|e| std::cmp::Reverse(ranking.of(e)));
        ranking.entries = entries;
        ranking
    }

    pub fn of(&self, entry: &CatalogEntry) -> u64 {
        self.counts.get(&entry.slug).copied().unwrap_or(entry.downloads)
    }
}

struct State {
    ranking: Arc<Ranking>,
    /// Cuándo se intentó bajar por última vez.
    tried: Option<Instant>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State { ranking: Arc::new(Ranking::new(read())), tried: None }))
}

pub fn ranking() -> Arc<Ranking> {
    state().lock().unwrap().ranking.clone()
}

/// Al abrir la Tienda: usa los últimos números guardados y, si ya tienen más
/// de un día, baja otros.
pub fn refresh() {
    let mut s = state().lock().unwrap();
    let counts = read();
    if counts != s.ranking.counts {
        s.ranking = Arc::new(Ranking::new(counts));
    }
    if is_fresh() || s.tried.is_some_and(|t| t.elapsed() < RETRY) {
        return;
    }
    s.tried = Some(Instant::now());
    let _ = std::thread::Builder::new().name("ext-downloads".into()).spawn(fetch);
}

fn file() -> Option<PathBuf> {
    // Con guion bajo, como `_store`: no choca con ninguna extensión.
    crate::manifest::data_dir("_downloads.json")
}

fn read() -> HashMap<String, u64> {
    file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn is_fresh() -> bool {
    file()
        .and_then(|f| f.metadata().ok()?.modified().ok())
        // Con el reloj atrasado (`Err`), se bajan otra vez.
        .is_some_and(|t| t.elapsed().is_ok_and(|age| age < MAX_AGE))
}

/// Baja los números de `url`, solo si de verdad lo son.
fn download(url: &str) -> Option<String> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build();
    let mut response = ureq::Agent::new_with_config(config)
        .get(url)
        .header("User-Agent", "vermar")
        .call()
        .ok()?;
    let text = response.body_mut().with_config().limit(2 << 20).read_to_string().ok()?;
    let counts: HashMap<String, u64> = serde_json::from_str(&text).ok()?;
    (!counts.is_empty()).then_some(text)
}

fn fetch() {
    let url = format!("https://github.com/{REPO}/releases/download/descargas/downloads.json");
    if let (Some(text), Some(file)) = (download(&url), file()) {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = file.with_extension("tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un servidor que contesta una sola vez.
    fn serve(status: &'static str, body: &'static str) -> String {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            let _ = client.read(&mut [0; 2048]);
            let size = body.len();
            let _ = write!(
                client,
                "HTTP/1.1 {status}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{body}"
            );
        });
        url
    }

    #[test]
    fn solo_acepta_los_numeros() {
        let good = r#"{"slack":384050}"#;
        assert_eq!(download(&serve("200 OK", good)).as_deref(), Some(good));
        // Un error, una página o una lista vacía no reemplazan lo guardado.
        assert_eq!(download(&serve("404 Not Found", good)), None);
        assert_eq!(download(&serve("200 OK", "<html>")), None);
        assert_eq!(download(&serve("200 OK", "{}")), None);
    }

    #[test]
    fn ordena_por_descargas_y_completa_con_el_catalogo() {
        let plain = Ranking::new(HashMap::new());
        assert_eq!(plain.entries.len(), catalog::entries().len());
        let same = |(a, b): (&&CatalogEntry, &CatalogEntry)| a.slug == b.slug;
        assert!(plain.entries.iter().zip(catalog::entries()).all(same));

        let ruler = catalog::find("ruler").unwrap();
        let ranking = Ranking::new(HashMap::from([("ruler".to_string(), 9_999_999)]));
        assert_eq!(ranking.entries[0].slug, "ruler");
        assert_eq!(ranking.of(ruler), 9_999_999);
        // Las que no llegaron conservan el número del catálogo.
        let slack = catalog::find("slack").unwrap();
        assert_eq!(ranking.of(slack), slack.downloads);
    }
}
