//! Catálogo de extensiones de Raycast compatibles con Windows, tomado del
//! fork `ver0nica1/raycast-extensions`.
//!
//! Se genera con `node scripts/sync-raycast-catalog.js` y va incrustado en el
//! binario para que la Tienda abra y filtre al instante sin depender de la red;
//! el código, los íconos, los avatares de GitHub y las capturas se bajan al vuelo.

use std::sync::OnceLock;

use serde::Deserialize;

/// Fork de GitHub de donde se descargan las extensiones, íconos y capturas.
pub const REPO: &str = "ver0nica1/raycast-extensions";
pub const BRANCH: &str = "main";

/// Un comando de una extensión del catálogo.
#[derive(Debug, Clone, Deserialize)]
pub struct CatalogCommand {
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "t")]
    pub title: String,
    #[serde(rename = "d", default)]
    pub description: String,
    /// `0` = con vista, `1` = sin vista (`no-view`).
    #[serde(rename = "m", default)]
    pub no_view: u8,
}

/// Una extensión de Raycast disponible en la Tienda.
#[derive(Debug, Clone, Deserialize)]
pub struct CatalogEntry {
    /// Nombre de la carpeta en `extensions/<slug>`.
    #[serde(rename = "s")]
    pub slug: String,
    #[serde(rename = "t")]
    pub title: String,
    #[serde(rename = "d", default)]
    pub description: String,
    #[serde(rename = "a", default)]
    pub author: String,
    /// Otros colaboradores (usuarios de GitHub).
    #[serde(rename = "k", default)]
    pub contributors: Vec<String>,
    /// Índices de las categorías de la Tienda de Vermar (`0..6`).
    #[serde(rename = "c", default)]
    pub categories: Vec<usize>,
    /// Archivo del ícono dentro de `assets/` (p. ej. `icon.png`).
    #[serde(rename = "i", default)]
    pub icon: String,
    #[serde(rename = "m", default)]
    pub commands: Vec<CatalogCommand>,
    /// Pide preferencias obligatorias sin valor por defecto.
    #[serde(rename = "p", default)]
    pub needs_prefs: bool,
    /// Pide iniciar sesión con las cuentas de Raycast (OAuth): no funciona.
    #[serde(rename = "o", default)]
    pub needs_oauth: bool,
    /// Tiene una parte en Rust (se baja compilada o se compila al instalar).
    #[serde(rename = "r", default)]
    pub has_rust: bool,
    /// Descargas en Raycast al generar el catálogo (ver `downloads`).
    #[serde(rename = "w", default)]
    pub downloads: u64,
}

impl CatalogEntry {
    /// Categoría principal (para el ícono y la etiqueta de la página de detalle).
    pub fn primary_category(&self) -> usize {
        self.categories.first().copied().unwrap_or(0)
    }

    /// ¿Pertenece a la categoría `cat` de la Tienda?
    pub fn in_category(&self, cat: usize) -> bool {
        if self.categories.is_empty() {
            cat == 0
        } else {
            self.categories.contains(&cat)
        }
    }

    /// URL del ícono PNG en `raw.githubusercontent.com`.
    pub fn icon_url(&self) -> Option<String> {
        if self.icon.is_empty() {
            return None;
        }
        Some(raw_url(&self.slug, &format!("assets/{}", self.icon)))
    }

    /// URL del avatar de GitHub del creador.
    pub fn author_avatar_url(&self) -> Option<String> {
        github_avatar_url(&self.author)
    }

    /// URL de la carpeta de esta extensión en el fork de GitHub.
    pub fn github_url(&self) -> String {
        format!(
            "https://github.com/{REPO}/tree/{BRANCH}/extensions/{}",
            encode_path(&self.slug)
        )
    }

    /// URL del README de esta extensión en el fork de GitHub.
    pub fn readme_url(&self) -> String {
        format!(
            "https://github.com/{REPO}/blob/{BRANCH}/extensions/{}/README.md",
            encode_path(&self.slug)
        )
    }
}

/// URL del avatar de un usuario/organización de GitHub (64 px, sin límite de API).
pub fn github_avatar_url(username: &str) -> Option<String> {
    let user = username.trim();
    if user.is_empty() || user.contains('/') || user.contains(' ') {
        return None;
    }
    Some(format!("https://github.com/{}.png?size=64", encode_path(user)))
}

/// URL del perfil de GitHub de un usuario.
pub fn github_profile_url(username: &str) -> String {
    format!("https://github.com/{}", encode_path(username.trim()))
}

/// URL directa de un archivo dentro de `extensions/<slug>/` en el fork.
pub fn raw_url(slug: &str, rel_path: &str) -> String {
    format!(
        "https://raw.githubusercontent.com/{REPO}/{BRANCH}/extensions/{}/{}",
        encode_path(slug),
        encode_path(rel_path)
    )
}

/// Codifica cada segmento de una ruta para usarla en una URL (conserva `/`).
pub fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(byte as char);
            }
            b => {
                use std::fmt::Write;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// Todas las extensiones de Raycast compatibles con Windows del catálogo.
pub fn entries() -> &'static [CatalogEntry] {
    static CATALOG: OnceLock<Vec<CatalogEntry>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../data/catalog.json")).unwrap_or_default()
    })
}

/// Busca una extensión del catálogo por su `slug` (nombre de carpeta).
pub fn find(slug: &str) -> Option<&'static CatalogEntry> {
    entries().iter().find(|e| e.slug == slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carga_el_catalogo_del_fork() {
        let all = entries();
        assert!(all.len() > 1000, "se esperaban >1000 extensiones, hay {}", all.len());
        let http = find("http-status-codes").expect("http-status-codes en el catálogo");
        assert_eq!(http.title, "HTTP Status Codes");
        assert!(http.icon_url().unwrap().contains("ver0nica1/raycast-extensions"));
        assert!(http.author_avatar_url().unwrap().contains("github.com/"));
        // De la más a la menos descargada.
        assert!(all.is_sorted_by(|a, b| a.downloads >= b.downloads));
        assert!(all[0].downloads > 100_000);
        let hn = find("hacker-news").expect("hacker-news en el catálogo");
        assert_eq!(hn.title, "Hacker News");
    }

    #[test]
    fn codifica_rutas_con_espacios_y_subcarpetas() {
        assert_eq!(encode_path("logo/gitea.png"), "logo/gitea.png");
        assert_eq!(encode_path("assets/my icon.png"), "assets/my%20icon.png");
    }
}
