//! Logos de las apps de la Tienda de Microsoft (UWP/MSIX).
//!
//! El ícono que da el shell para estas apps suele venir sobre una "placa" de
//! color (pensada para el menú Inicio). En cambio, el paquete trae el logo en
//! varios tamaños y variantes sin placa (`altform-unplated`), que es lo que
//! usa la barra de tareas. Lo buscamos así:
//!
//! 1. `Microsoft.WindowsCalculator_8wekyb3d8bbwe!App` → familia y app.
//! 2. Carpeta del paquete instalado (`GetPackagesByPackageFamily`).
//! 3. `AppxManifest.xml` → atributo `Square44x44Logo` de esa app.
//! 4. De los archivos `Square44x44Logo.*.png`, el sin placa de tamaño más
//!    cercano (y mayor o igual) al pedido.
//!
//! Si algo falla, se usa el ícono del shell.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};
use windows::core::{HSTRING, PWSTR};

use super::pixels::{Rgba, decode_png};

/// Logo sin placa de la app `aumid` (o `None` si no es de la Tienda o no hay).
/// `dark` indica si el tema activo de Vermar es oscuro (para elegir
/// `altform-unplated` frente a `altform-lightunplated`).
pub fn store_logo(source: &str, want: u32, dark: bool) -> Option<Rgba> {
    let aumid = source.strip_prefix("shell:AppsFolder\\")?;
    let (family, app_id) = aumid.split_once('!')?;
    if family.contains(['\\', ':']) {
        return None;
    }
    let root = package_path(family)?;
    let manifest = std::fs::read_to_string(root.join("AppxManifest.xml")).ok()?;
    let logo = logo_attribute(&manifest, app_id)?;
    let file = best_variant(&root.join(logo.replace('/', "\\")), want, !dark)?;
    let (w, h, px) = decode_png(&std::fs::read(file).ok()?)?;
    Some(Rgba {
        width: w,
        height: h,
        px,
    })
}

/// Carpeta de instalación del paquete más reciente de la familia.
fn package_path(family: &str) -> Option<PathBuf> {
    let family = HSTRING::from(family);
    // SAFETY: patrón de dos llamadas de la API: primero pide los tamaños,
    // después llena búferes de ese tamaño que viven durante la llamada.
    unsafe {
        let (mut count, mut len) = (0u32, 0u32);
        let first = GetPackagesByPackageFamily(&family, &mut count, None, &mut len, None);
        if first != ERROR_INSUFFICIENT_BUFFER || count == 0 {
            return None;
        }
        let mut names = vec![PWSTR::null(); count as usize];
        let mut buffer = vec![0u16; len as usize];
        let second = GetPackagesByPackageFamily(
            &family,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut len,
            Some(PWSTR(buffer.as_mut_ptr())),
        );
        if second != ERROR_SUCCESS {
            return None;
        }
        // Con varias versiones instaladas, la última suele ser la vigente.
        let full_name = names.last()?;
        let mut path_len = 0u32;
        let _ = GetPackagePathByFullName(*full_name, &mut path_len, None);
        if path_len == 0 {
            return None;
        }
        let mut path = vec![0u16; path_len as usize];
        if GetPackagePathByFullName(*full_name, &mut path_len, Some(PWSTR(path.as_mut_ptr())))
            != ERROR_SUCCESS
        {
            return None;
        }
        let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
        Some(PathBuf::from(String::from_utf16_lossy(&path[..end])))
    }
}

/// Valor de `Square44x44Logo` (el logo pequeño) de la app `app_id` del manifiesto.
fn logo_attribute(manifest: &str, app_id: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(manifest).ok()?;
    let app = doc
        .descendants()
        .find(|n| n.has_tag_name("Application") && n.attribute("Id") == Some(app_id))?;
    let visual = app
        .descendants()
        .find(|n| n.tag_name().name() == "VisualElements")?;
    visual.attribute("Square44x44Logo").map(str::to_string)
}

/// Entre `Logo.targetsize-48_altform-unplated.png`, `Logo.scale-200.png`…
/// elige el sin placa de tamaño más cercano (≥ `want` si existe).
fn best_variant(base: &Path, want: u32, light: bool) -> Option<PathBuf> {
    let dir = base.parent()?;
    let stem = base.file_stem()?.to_string_lossy().to_lowercase();
    let ext = base
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| "png".into());
    let mut best: Option<(i64, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let Some(rest) = name.strip_prefix(&format!("{stem}.")) else {
            continue;
        };
        let Some(qualifiers) = rest.strip_suffix(&format!(".{ext}")) else {
            continue;
        };
        if let Some(score) = variant_score(qualifiers, want, light)
            && best.as_ref().is_none_or(|(b, _)| score > *b)
        {
            best = Some((score, entry.path()));
        }
    }
    best.map(|(_, path)| path)
}

/// Puntaje de una variante según sus calificadores (más alto = mejor), o
/// `None` si no sirve (con placa, alto contraste o sin tamaño).
fn variant_score(qualifiers: &str, want: u32, light: bool) -> Option<i64> {
    let mut size = None;
    let mut unplated = false;
    let mut light_variant = false;
    for q in qualifiers.split('_') {
        if let Some(n) = q.strip_prefix("targetsize-") {
            size = n.parse::<u32>().ok();
        } else if q == "altform-unplated" {
            unplated = true;
        } else if q == "altform-lightunplated" {
            unplated = true;
            light_variant = true;
        } else if q.starts_with("contrast-") {
            return None;
        }
    }
    let size = size? as i64;
    if !unplated {
        return None;
    }
    // Primero: que sea del tema correcto. Después: el tamaño (los que
    // alcanzan, el más chico; si ninguno alcanza, el más grande).
    let theme = if light_variant == light { 1_000_000 } else { 0 };
    let fit = if size >= want as i64 {
        100_000 - size
    } else {
        size
    };
    Some(theme + fit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elige_la_variante_sin_placa_del_tamano_justo() {
        let score = |q| variant_score(q, 80, true);
        assert_eq!(score("scale-200"), None); // con placa
        assert_eq!(score("targetsize-48"), None); // con placa
        assert_eq!(score("targetsize-256_contrast-black"), None);
        // Del tema claro, la más chica que alcanza.
        assert!(
            score("targetsize-96_altform-lightunplated")
                > score("targetsize-256_altform-lightunplated")
        );
        assert!(
            score("targetsize-96_altform-lightunplated") > score("targetsize-96_altform-unplated")
        );
        // Si ninguna alcanza, la más grande.
        assert!(score("targetsize-64_altform-unplated") > score("targetsize-48_altform-unplated"));
    }

    #[test]
    fn lee_el_logo_del_manifiesto() {
        let manifest = r#"<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
              xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10">
            <Applications>
              <Application Id="Otra"><uap:VisualElements Square44x44Logo="Assets\Otra.png"/></Application>
              <Application Id="App"><uap:VisualElements Square44x44Logo="Assets\Small.png"/></Application>
            </Applications></Package>"#;
        assert_eq!(
            logo_attribute(manifest, "App").as_deref(),
            Some("Assets\\Small.png")
        );
        assert_eq!(logo_attribute(manifest, "Nada"), None);
    }
}
