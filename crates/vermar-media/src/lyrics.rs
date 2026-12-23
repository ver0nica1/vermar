//! La letra de una canción, de LRCLIB (lrclib.net, gratis y sin cuenta). Casi
//! todas traen el momento de cada renglón: así se puede seguir la canción.

use std::time::Duration;

use serde_json::Value;

use crate::web;

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Cuándo se canta (`None` si la letra no trae los tiempos).
    pub at: Option<Duration>,
    /// Vacío: una parte sin letra.
    pub text: String,
}

/// El título sin lo que sobra para buscar: "Luna (Remix) - En vivo" → "Luna".
fn clean_title(title: &str) -> &str {
    let lower = title.trim().to_lowercase();
    if ["(", "[", "feat.", "ft.", "featuring"].iter().any(|s| lower.starts_with(s)) {
        return title;
    }
    let cuts = ["(", "[", " - ", " feat.", " Feat.", " ft.", " Ft.", " featuring "];
    let end = cuts.iter().filter_map(|c| title.find(c)).min();
    end.map_or(title, |end| title[..end].trim())
}

/// La letra, renglón por renglón. `Ok(vec![])` si no se encontró. Si con el
/// título completo no sale, se prueba sin "(feat. …)", "- Remastered"…
pub fn fetch(title: &str, artist: &str, album: &str, seconds: u64) -> Result<Vec<Line>, String> {
    let lines = fetch_exact(title, artist, album, seconds)?;
    let clean = clean_title(title);
    if lines.is_empty() && clean != title {
        return fetch_exact(clean, artist, album, seconds);
    }
    Ok(lines)
}

fn fetch_exact(title: &str, artist: &str, album: &str, seconds: u64) -> Result<Vec<Line>, String> {
    let agent = web::make_agent();
    // El artista que da Windows puede traer varios: "A, B" → se busca por "A".
    let main_artist = artist.split([',', '&']).next().unwrap_or(artist).trim();
    let mut url = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}",
        web::url_encode(title),
        web::url_encode(main_artist)
    );
    if !album.is_empty() {
        url.push_str(&format!("&album_name={}", web::url_encode(album)));
    }
    if seconds > 0 {
        url.push_str(&format!("&duration={seconds}"));
    }
    let get = |url: &str| -> Result<Option<Value>, String> {
        let mut resp = agent
            .get(url)
            .header("User-Agent", "Vermar (launcher para Windows)")
            .call()
            .map_err(|e| {
                if vermar_core::i18n::is_en() {
                    format!("Couldn't fetch lyrics: {e}")
                } else {
                    format!("No se pudo buscar la letra: {e}")
                }
            })?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        Ok(serde_json::from_str(&text).ok())
    };
    let mut found = get(&url)?;
    if found.is_none() {
        // Sin coincidencia exacta (álbum o duración distintos), se busca.
        let search = format!(
            "https://lrclib.net/api/search?track_name={}&artist_name={}",
            web::url_encode(title),
            web::url_encode(main_artist)
        );
        found = get(&search)?.and_then(|v| best(v.as_array()?, seconds).cloned());
    }
    Ok(found.map(|song| lines_of(&song)).unwrap_or_default())
}

/// De varias, la de duración más parecida y, si se puede, con los tiempos
/// (solo sirven si es la misma grabación: hasta 3 s de diferencia).
fn best(songs: &[Value], seconds: u64) -> Option<&Value> {
    let off = |s: &Value| (s["duration"].as_f64().unwrap_or(0.0) - seconds as f64).abs();
    songs
        .iter()
        .filter(|s| s["syncedLyrics"].is_string() && off(s) <= 3.0)
        .min_by(|a, b| off(a).total_cmp(&off(b)))
        .or_else(|| songs.iter().find(|s| s["plainLyrics"].is_string()))
        .or_else(|| songs.first())
}

fn lines_of(song: &Value) -> Vec<Line> {
    let untimed = |text: &str| Line {
        at: None,
        text: text.trim().to_string(),
    };
    if song["instrumental"].as_bool() == Some(true) {
        return vec![untimed("(Instrumental)")];
    }
    let timed = song["syncedLyrics"].as_str().map(parse).unwrap_or_default();
    if !timed.is_empty() {
        return timed;
    }
    let plain = song["plainLyrics"].as_str().unwrap_or_default();
    plain.lines().map(untimed).filter(|l| !l.text.is_empty()).collect()
}

/// Lee `[01:15.30] texto` (con varios tiempos si el renglón se repite).
fn parse(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some(at) = stamp_of(stamp) else {
                break; // "[Coro]", "[ar: Feid]"…
            };
            times.push(at);
            rest = after.trim_start();
        }
        lines.extend(times.into_iter().map(|at| Line {
            at: Some(at),
            text: rest.trim().to_string(),
        }));
    }
    lines.sort_by_key(|l| l.at);
    lines
}

/// "01:15.30" → 75,3 s.
fn stamp_of(text: &str) -> Option<Duration> {
    let (minutes, seconds) = text.split_once(':')?;
    let seconds: f64 = seconds.parse().ok()?;
    let total = minutes.parse::<u32>().ok()? as f64 * 60.0 + seconds;
    Duration::try_from_secs_f64(total).ok()
}

/// El renglón que se canta en `position` (`None`: todavía no empieza, o la
/// letra no trae los tiempos).
pub fn active(lines: &[Line], position: Duration) -> Option<usize> {
    lines.iter().rposition(|l| l.at.is_some_and(|at| at <= position))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn lee_los_tiempos() {
        let lines = parse("[ar: Feid]\n[00:10.00] Hola\n[00:05.50][01:00.00] Coro\n[00:20.00]\nsuelto");
        let seen: Vec<(u64, &str)> = lines
            .iter()
            .map(|l| (l.at.unwrap().as_millis() as u64, l.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            [(5_500, "Coro"), (10_000, "Hola"), (20_000, ""), (60_000, "Coro")]
        );
    }

    #[test]
    fn renglon_que_suena() {
        let lines = parse("[00:05.00] uno\n[00:10.00] dos");
        assert_eq!(active(&lines, S(2)), None);
        assert_eq!(active(&lines, S(5)), Some(0));
        assert_eq!(active(&lines, S(99)), Some(1));
        let plain = lines_of(&json!({ "plainLyrics": "uno\n\ndos" }));
        assert_eq!(plain.len(), 2);
        assert_eq!(active(&plain, S(99)), None);
    }

    #[test]
    fn titulos_limpios() {
        assert_eq!(clean_title("Luna (feat. Feid)"), "Luna");
        assert_eq!(clean_title("Real Love - Remastered 2015"), "Real Love");
        assert_eq!(clean_title("Canción ft. Alguien"), "Canción");
        assert_eq!(clean_title("(I Can't Get No) Satisfaction"), "(I Can't Get No) Satisfaction");
        assert_eq!(clean_title("Luna"), "Luna");
    }

    #[test]
    fn elige_la_misma_grabacion() {
        let songs = json!([
            { "duration": 200.0, "plainLyrics": "a" },
            { "duration": 240.0, "syncedLyrics": "[00:01.00] en vivo" },
            { "duration": 201.0, "syncedLyrics": "[00:01.00] b" },
        ]);
        let songs = songs.as_array().unwrap();
        assert_eq!(best(songs, 200), songs.get(2));
        assert_eq!(best(songs, 100), songs.first());
        assert_eq!(best(&[], 100), None);
    }
}
