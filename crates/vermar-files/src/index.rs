//! Índice de rutas en memoria, pensado para ocupar poco.
//!
//! En vez de un `Vec<String>` (cada texto con su propia reserva de memoria y
//! 24 bytes de cabecera), todas las rutas van pegadas en un solo `String` y
//! guardamos dónde empieza cada una. Con 100.000 archivos son ~8 MB en vez de ~12.

use std::path::{Path, PathBuf};

/// ¿Está marcado como oculto o del sistema? (en Linux lo oculto empieza con
/// punto, y eso se mira aparte).
#[cfg(windows)]
fn is_hidden(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

#[cfg(not(windows))]
fn is_hidden(_meta: &std::fs::Metadata) -> bool {
    false
}

const MAX_DEPTH: usize = 16;

#[derive(Default)]
pub struct Index {
    /// Todas las rutas seguidas. Las carpetas terminan en `\`.
    buf: String,
    /// Dónde empieza cada ruta en `buf`.
    starts: Vec<u32>,
}

impl Index {
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    pub fn push(&mut self, path: &str, is_dir: bool) {
        self.starts.push(self.buf.len() as u32);
        self.buf.push_str(path);
        if is_dir {
            self.buf.push('\\');
        }
    }

    /// Ruta `i` (las carpetas terminan en `\`).
    pub fn get(&self, i: usize) -> &str {
        let start = self.starts[i] as usize;
        let end = self
            .starts
            .get(i + 1)
            .map_or(self.buf.len(), |&e| e as usize);
        &self.buf[start..end]
    }

    /// Busca una ruta exacta en el índice (sin importar mayúsculas ni `\` final).
    pub fn find_path(&self, path: &str) -> Option<&str> {
        let clean = path.trim_end_matches('\\');
        for i in 0..self.len() {
            let entry = self.get(i);
            if entry.trim_end_matches('\\').eq_ignore_ascii_case(clean) {
                return Some(entry);
            }
        }
        None
    }

    /// Recorre `roots` y arma el índice, con un máximo de `max` entradas.
    /// Las carpetas cuyo nombre está en `ignore` (p. ej. `node_modules`) no se
    /// recorren.
    pub fn build(roots: &[PathBuf], ignore: &[String], max: usize) -> Self {
        let mut index = Index::default();
        let mut stack: Vec<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
        // Recorrido con pila (no recursivo): no hay riesgo de desbordar la pila
        // con carpetas muy profundas.
        while let Some((dir, depth)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                // En Windows, `DirEntry::metadata` reutiliza lo que ya trajo el
                // listado de la carpeta: no cuesta una lectura extra del disco.
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if is_hidden(&meta) {
                    continue;
                }
                let name = entry.file_name();
                let name = name.to_string_lossy();
                // ".git", ".vscode"... y los temporales de Office ("~$informe.docx").
                if name.starts_with('.') || name.starts_with("~$") {
                    continue;
                }
                // `is_dir` es falso para los accesos directos de carpeta
                // (junctions y symlinks): esos no se recorren, para no entrar en
                // ciclos ni indexar lo mismo dos veces. Las carpetas de OneDrive
                // también son "reparse points" (de tipo nube), pero son carpetas
                // de verdad y sí se recorren.
                let is_dir = meta.is_dir();
                if is_dir && ignore.iter().any(|s| name.eq_ignore_ascii_case(s.trim())) {
                    continue;
                }
                let path = entry.path();
                index.push(&path.to_string_lossy(), is_dir);
                if index.len() >= max {
                    return index;
                }
                if is_dir && depth < MAX_DEPTH {
                    stack.push((path, depth + 1));
                }
            }
        }
        index
    }
}

/// Nombre (lo que va después del último `\`) y si es carpeta.
pub fn split_name(path: &str) -> (&str, bool) {
    let is_dir = path.ends_with('\\');
    let path = path.trim_end_matches('\\');
    let name = path.rsplit('\\').next().unwrap_or(path);
    (name, is_dir)
}

/// Carpeta que contiene `path`, con la carpeta de usuario abreviada como `~`.
pub fn display_parent(path: &str, home: Option<&Path>) -> String {
    let path = path.trim_end_matches('\\');
    let parent = path.rsplit_once('\\').map_or("", |(p, _)| p);
    if let Some(home) = home.map(|h| h.to_string_lossy())
        && let Some(rest) = parent.strip_prefix(home.as_ref())
        && (rest.is_empty() || rest.starts_with('\\'))
    {
        return format!("~{rest}");
    }
    parent.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_y_recupera_rutas() {
        let mut idx = Index::default();
        idx.push(r"C:\u\Docs", true);
        idx.push(r"C:\u\Docs\tesis.docx", false);
        assert_eq!(idx.len(), 2);
        assert_eq!(idx.get(0), r"C:\u\Docs\");
        assert_eq!(split_name(idx.get(0)), ("Docs", true));
        assert_eq!(split_name(idx.get(1)), ("tesis.docx", false));
    }

    #[test]
    fn abrevia_la_carpeta_de_usuario() {
        let home = Path::new(r"C:\Users\ana");
        assert_eq!(
            display_parent(r"C:\Users\ana\Docs\a.txt", Some(home)),
            r"~\Docs"
        );
        assert_eq!(display_parent(r"C:\Users\ana\a.txt", Some(home)), "~");
        assert_eq!(
            display_parent(r"C:\Users\anabel\a.txt", Some(home)),
            r"C:\Users\anabel"
        );
    }
}
