//! Búsqueda de archivos y carpetas por nombre.
//!
//! Al arrancar, un hilo recorre tus carpetas personales (Escritorio,
//! Documentos, Descargas, Imágenes, Música, Videos, OneDrive y las que agregues
//! en la configuración) y arma un índice en memoria. En el launcher, `f nombre`
//! busca en ese índice. Si escribes `\` o `/`, busca en la ruta completa
//! (`f tesis/final` encuentra `...\tesis\final.docx`). Sin el prefijo, la
//! búsqueda normal también muestra los archivos cuyo nombre contiene lo que
//! escribiste (debajo de apps y comandos).
//!
//! El índice se rehace en segundo plano si tiene más de 10 minutos cuando
//! abres el launcher.

mod index;
mod known_folders;

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vermar_core::{
    Action, ActionStyle, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, i18n, score,
    strip_prefix, t,
};

use index::{Index, display_parent, split_name};

pub const PREFIX: &str = "f";
/// Cuántos resultados mostrar como máximo.
const MAX_RESULTS: usize = 30;
/// En la búsqueda normal (sin `f`): cuántos archivos como máximo y desde
/// cuántas letras.
const MAX_IN_SEARCH: usize = 6;
const MIN_CHARS_IN_SEARCH: usize = 3;
/// Puntaje base de los archivos en la búsqueda normal: debajo de apps y
/// comandos (`score::FUZZY_BASE`), arriba de "Buscar en Google".
const IN_SEARCH_BASE: u32 = 1_000;
const REFRESH_AFTER: Duration = Duration::from_secs(10 * 60);

const OPEN_MODE: u32 = 0;
const REVEAL: u32 = 1;
const NOTHING: u32 = 2;

/// Qué indexar (de config.toml).
#[derive(Debug, Clone, PartialEq)]
pub struct FilesSettings {
    pub enabled: bool,
    /// Carpetas además de las personales.
    pub extra: Vec<PathBuf>,
    /// Nombres de carpetas que no se recorren.
    pub ignore: Vec<String>,
    pub max_files: usize,
}

/// Estado compartido con el hilo que indexa.
struct State {
    /// `Arc` para que una búsqueda use el índice sin bloquear al hilo que
    /// prepara el siguiente: al terminar, este solo cambia el puntero.
    index: Arc<Index>,
    building: bool,
    /// Se pidió reconstruir mientras ya se estaba construyendo.
    again: bool,
    built_at: Option<Instant>,
    settings: FilesSettings,
}

/// Estado del índice para la ventana de ajustes.
pub struct FilesStatus {
    pub count: usize,
    pub building: bool,
    /// Hace cuánto se terminó de construir.
    pub age: Option<Duration>,
}

/// Para la ventana de ajustes: cambiar qué se indexa, reconstruir y ver el estado.
#[derive(Clone)]
pub struct FilesControl {
    state: Arc<Mutex<State>>,
}

impl FilesControl {
    /// Aplica la configuración; si cambió qué se indexa, reconstruye.
    pub fn set_settings(&self, settings: FilesSettings) {
        let rebuild = {
            let mut state = lock(&self.state);
            let changed = state.settings.extra != settings.extra
                || state.settings.ignore != settings.ignore
                || state.settings.max_files != settings.max_files
                || (!state.settings.enabled && settings.enabled);
            state.settings = settings;
            changed && state.settings.enabled
        };
        if rebuild {
            self.rebuild();
        }
    }

    /// El primer índice, cuando Vermar ya está listo (si está activado y no
    /// se hizo ya).
    pub fn start_indexing(&self) {
        let pending = {
            let state = lock(&self.state);
            state.settings.enabled && !state.building && state.built_at.is_none()
        };
        if pending {
            rebuild(&self.state);
        }
    }

    /// Rehace el índice en un hilo aparte.
    pub fn rebuild(&self) {
        rebuild(&self.state);
    }

    pub fn status(&self) -> FilesStatus {
        let state = lock(&self.state);
        FilesStatus {
            count: state.index.len(),
            building: state.building,
            age: state.built_at.map(|t| t.elapsed()),
        }
    }

    /// Carpetas personales que siempre se indexan (si existen).
    pub fn default_roots(&self) -> Vec<PathBuf> {
        default_roots()
    }
}

/// Escritorio, Documentos, Descargas, Imágenes, Música, Videos y OneDrive.
fn default_roots() -> Vec<PathBuf> {
    // Donde Windows dice que están de verdad: con OneDrive, el Escritorio y
    // Documentos suelen vivir en `OneDrive\Escritorio`, no en `~\Desktop`.
    let mut roots = known_folders::personal();
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    if let Some(home) = &home {
        for name in [
            "Desktop",
            "Documents",
            "Downloads",
            "Pictures",
            "Music",
            "Videos",
        ] {
            roots.push(home.join(name));
        }
    }
    // Todas las cuentas de OneDrive (personal y de trabajo o universidad).
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(path) = std::env::var_os(var) {
            roots.push(PathBuf::from(path));
        }
    }
    if let Some(Ok(entries)) = home.as_ref().map(std::fs::read_dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with("OneDrive") {
                roots.push(entry.path());
            }
        }
    }
    roots.into_iter().filter(|p| p.is_dir()).collect()
}

/// Rehace el índice en un hilo aparte. Si ya se está haciendo, lo repite al
/// terminar (para que tome la configuración nueva).
fn rebuild(state: &Arc<Mutex<State>>) {
    let (extra, ignore, max) = {
        let mut s = lock(state);
        if s.building {
            s.again = true;
            return;
        }
        s.building = true;
        (
            s.settings.extra.clone(),
            s.settings.ignore.clone(),
            s.settings.max_files,
        )
    };
    let shared = state.clone();
    let _ = std::thread::Builder::new()
        .name("files-index".into())
        .spawn(move || {
            // En "modo segundo plano": Windows le da poca CPU y poco disco,
            // así no compite con lo demás (sobre todo al encender el PC).
            // SAFETY: solo cambia la prioridad de este mismo hilo.
            unsafe {
                use windows::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
                };
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
            }
            let mut roots = default_roots();
            roots.extend(extra.into_iter().filter(|p| p.is_dir()));
            let index = Index::build(&dedupe_roots(roots), &ignore, max);
            let again = {
                let mut s = lock(&shared);
                s.index = Arc::new(index);
                s.building = false;
                s.built_at = Some(Instant::now());
                std::mem::take(&mut s.again)
            };
            if again {
                rebuild(&shared);
            }
        });
}

pub struct FilesProvider {
    state: Arc<Mutex<State>>,
    home: Option<PathBuf>,
    fuzzy: Fuzzy,
}

impl FilesProvider {
    /// Todavía no indexa nada: eso empieza con [`FilesControl::start_indexing`].
    pub fn start(settings: FilesSettings) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                index: Arc::new(Index::default()),
                building: false,
                again: false,
                built_at: None,
                settings,
            })),
            home: std::env::var_os("USERPROFILE").map(PathBuf::from),
            fuzzy: Fuzzy::new(),
        }
    }

    /// Control para la ventana de ajustes.
    pub fn control(&self) -> FilesControl {
        FilesControl {
            state: self.state.clone(),
        }
    }

    fn enabled(&self) -> bool {
        lock(&self.state).settings.enabled
    }

    /// Resultado para una ruta del índice (las carpetas terminan en `\\`).
    fn file_item(&self, path: &str) -> ResultItem {
        let (name, is_dir) = split_name(path);
        let clean = path.trim_end_matches('\\').to_string();
        ResultItem::new(format!("file:{clean}"), name, Action::Open(clean.clone()))
            .subtitle(display_parent(path, self.home.as_deref()))
            .icon(Icon::File {
                path: clean.clone(),
                folder: is_dir,
            })
            .kind(if is_dir {
                t("Carpeta", "Folder")
            } else {
                t("Archivo", "File")
            })
            .primary_icon("app")
            .extra_styled(
                t("Mostrar en la carpeta", "Show in Folder"),
                Action::Custom(REVEAL),
                ActionStyle::new("folder", 2),
            )
            .extra_styled(
                t("Copiar ruta", "Copy Path"),
                Action::Copy(clean),
                ActionStyle::new("clipboard", 1),
            )
    }

    fn info(title: String, subtitle: &str) -> ResultItem {
        ResultItem::new("files:info", title, Action::Custom(NOTHING))
            .subtitle(subtitle)
            .icon(Icon::Builtin("info"))
            .kind(t("Archivos", "Files"))
            .no_usage()
            .score(score::TOP)
    }
}

impl FilesProvider {
    /// Búsqueda normal (sin `f`): los archivos cuyo nombre contiene todas las
    /// palabras escritas, sin importar tildes ni mayúsculas. Es más estricta
    /// que la difusa para no llenar la lista con coincidencias sueltas.
    fn search_names(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if query.text.chars().count() < MIN_CHARS_IN_SEARCH {
            return;
        }
        let index = lock(&self.state).index.clone();
        let words: Vec<Vec<char>> = query
            .text
            .split_whitespace()
            .map(|w| w.chars().map(i18n::fold_char).collect())
            .collect();
        let mut name_buf = Vec::new();
        let mut best: Vec<(u32, usize)> = Vec::new();
        for i in 0..index.len() {
            let name = split_name(index.get(i)).0;
            if !contains_all(name, &words, &mut name_buf) {
                continue;
            }
            let s = query.fuzzy.score(name).unwrap_or(0);
            best.push((s, i));
            if best.len() >= MAX_RESULTS * 8 {
                keep_best(&mut best, &index);
            }
        }
        keep_best(&mut best, &index);
        for (s, i) in best.into_iter().take(MAX_IN_SEARCH) {
            out.push(
                self.file_item(index.get(i))
                    .score(IN_SEARCH_BASE + s.min(8_000)),
            );
        }
    }
}

/// ¿`name` contiene cada una de las `words` (ya pasadas por [`i18n::fold_char`])?
/// `buf` se reutiliza entre llamadas para no pedir memoria por cada archivo.
fn contains_all(name: &str, words: &[Vec<char>], buf: &mut Vec<char>) -> bool {
    buf.clear();
    buf.extend(name.chars().map(i18n::fold_char));
    !words.is_empty()
        && words
            .iter()
            .all(|w| !w.is_empty() && buf.windows(w.len()).any(|win| win == w.as_slice()))
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Quita las carpetas que ya están dentro de otra de la lista.
fn dedupe_roots(mut roots: Vec<PathBuf>) -> Vec<PathBuf> {
    roots.sort();
    roots.dedup();
    let mut kept: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !kept.iter().any(|k| root.starts_with(k)) {
            kept.push(root);
        }
    }
    kept
}

impl Provider for FilesProvider {
    fn name(&self) -> &'static str {
        "files"
    }

    fn claims(&self, raw: &str) -> bool {
        self.enabled() && strip_prefix(raw, PREFIX).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if !self.enabled() {
            return;
        }
        let Some(filter) = strip_prefix(query.raw, PREFIX) else {
            if !query.text.is_empty()
                && let Some(s) = query.fuzzy.best_score([
                    "Buscar archivos",
                    "Search Files",
                    "search files folders documents carpetas documentos file search",
                ])
            {
                out.push(
                    open_item()
                        .subtitle(t("Busca archivos y carpetas", "Search files and folders"))
                        .score(score::FUZZY_BASE + s),
                );
            }
            self.search_names(query, out);
            return;
        };

        let (index, building, should_start) = {
            let state = lock(&self.state);
            let pending = state.settings.enabled && !state.building && state.built_at.is_none();
            (
                state.index.clone(),
                state.building || state.built_at.is_none(),
                pending,
            )
        };
        if should_start {
            rebuild(&self.state);
        }
        if index.is_empty() {
            let title = if building {
                t("Indexando archivos…", "Indexing files…").to_string()
            } else {
                t("No hay archivos indexados", "No indexed files").to_string()
            };
            out.push(Self::info(
                title,
                t(
                    "Vuelve a escribir en unos segundos",
                    "Try typing again in a few seconds",
                ),
            ));
            return;
        }
        if filter.is_empty() {
            let count = i18n::format_int(index.len() as u64);
            let subtitle = if i18n::is_en() {
                format!("{count} indexed items")
            } else {
                format!("{count} elementos indexados")
            };
            out.push(Self::info(
                t(
                    "Escribe el nombre de un archivo o carpeta",
                    "Type a file or folder name",
                )
                .to_string(),
                &subtitle,
            ));
            return;
        }

        // Con `\` o `/` se busca en la ruta completa; si no, solo en el nombre.
        let whole_path = filter.contains(['\\', '/']);
        let pattern = filter.replace('/', "\\");
        self.fuzzy.set_query(&pattern);
        let mut best: Vec<(u32, usize)> = Vec::new();
        for i in 0..index.len() {
            let path = index.get(i);
            let haystack = if whole_path { path } else { split_name(path).0 };
            if let Some(s) = self.fuzzy.score(haystack) {
                best.push((s, i));
                // Recortamos de vez en cuando para no guardar miles de candidatos.
                if best.len() >= MAX_RESULTS * 8 {
                    keep_best(&mut best, &index);
                }
            }
        }
        keep_best(&mut best, &index);

        for (s, i) in best {
            out.push(self.file_item(index.get(i)).score(score::TOP + s));
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        if self.enabled() {
            out.push(open_item().subtitle(t("Archivos", "Files")));
        }
    }

    /// Un archivo o carpeta abierto antes (para "Sugerencias"), sin tocar el
    /// disco desde el hilo de la interfaz.
    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if key == "files:open" {
            return Some(open_item().subtitle(t("Archivos", "Files")));
        }
        let path = key.strip_prefix("file:")?;
        let (index, built) = {
            let state = lock(&self.state);
            (state.index.clone(), state.built_at.is_some())
        };
        if let Some(found) = index.find_path(path) {
            return Some(self.file_item(found));
        }
        if built {
            return None;
        }
        // Mientras el índice se construye en segundo plano, devolvemos la ruta
        // guardada sin bloquear la apertura con `std::fs::metadata`.
        Some(self.file_item(path))
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            OPEN_MODE => Ok(Outcome::SetQuery(format!("{PREFIX} "))),
            REVEAL => {
                let path = item.key.strip_prefix("file:").unwrap_or_default();
                // Explorer necesita las comillas exactamente así: /select,"ruta".
                std::process::Command::new("explorer.exe")
                    .raw_arg(format!("/select,\"{path}\""))
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::Hide)
            }
            _ => Ok(Outcome::Message(String::new())),
        }
    }

    fn on_show(&mut self) {
        let stale = {
            let state = lock(&self.state);
            state.settings.enabled && state.built_at.is_some_and(|t| t.elapsed() > REFRESH_AFTER)
        };
        if stale {
            rebuild(&self.state);
        }
    }
}

/// El comando "Buscar archivos" (escribe `f ` en la barra).
fn open_item() -> ResultItem {
    ResultItem::new(
        "files:open",
        t("Buscar archivos", "Search Files"),
        Action::Custom(OPEN_MODE),
    )
    .alt_title(t("Search Files", "Buscar archivos"))
    .icon(Icon::Builtin("search"))
    .command()
    .primary_label(t("Abrir", "Open"))
    .primary_icon("app")
}

/// Deja los `MAX_RESULTS` mejores: más puntaje primero y, con empate, la ruta
/// más corta (suele ser la que buscas).
fn keep_best(best: &mut Vec<(u32, usize)>, index: &Index) {
    best.sort_by_key(|&(s, i)| (std::cmp::Reverse(s), index.get(i).len()));
    best.truncate(MAX_RESULTS);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quita_carpetas_repetidas() {
        let roots = dedupe_roots(vec![
            PathBuf::from(r"C:\u\Docs\Sub"),
            PathBuf::from(r"C:\u\Docs"),
            PathBuf::from(r"D:\P"),
        ]);
        assert_eq!(roots, [PathBuf::from(r"C:\u\Docs"), PathBuf::from(r"D:\P")]);
    }

    #[test]
    fn busca_por_palabras_sin_tildes_ni_mayusculas() {
        let words = |q: &str| -> Vec<Vec<char>> {
            q.split_whitespace()
                .map(|w| w.chars().map(i18n::fold_char).collect())
                .collect()
        };
        let mut buf = Vec::new();
        let name = "01 - Introducción a los Sistemas Distribuidos.pptx";
        assert!(contains_all(name, &words("introduccion"), &mut buf));
        assert!(contains_all(
            name,
            &words("sistemas DISTRIBUIDOS"),
            &mut buf
        ));
        assert!(contains_all(name, &words("distribuidos pptx"), &mut buf));
        assert!(!contains_all(name, &words("sistemas operativos"), &mut buf));
        assert!(contains_all(
            "informe_final.docx",
            &words("informe final"),
            &mut buf
        ));
        assert!(contains_all("Año 2024.xlsx", &words("ano"), &mut buf));
    }

    #[test]
    fn incluye_las_carpetas_reales_del_usuario() {
        // Sea donde sea que Windows tenga Documentos (local u OneDrive), se indexa.
        let roots = default_roots();
        for folder in known_folders::personal() {
            assert!(roots.contains(&folder), "falta {}", folder.display());
        }
    }

    /// Recorre las carpetas reales y muestra cuántos elementos tiene cada una
    /// y cuánto tarda una búsqueda. `cargo test -p vermar-files -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn medir_indice_real() {
        let roots = dedupe_roots(default_roots());
        let ignore: Vec<String> = [
            "node_modules",
            "__pycache__",
            "target",
            "venv",
            "site-packages",
            "$recycle.bin",
        ]
        .map(String::from)
        .to_vec();
        for root in &roots {
            let t = Instant::now();
            let idx = Index::build(std::slice::from_ref(root), &ignore, 300_000);
            println!(
                "{:>7} en {:>5} ms  {}",
                idx.len(),
                t.elapsed().as_millis(),
                root.display()
            );
        }
        let t = Instant::now();
        let idx = Index::build(&roots, &ignore, 300_000);
        println!("total {} en {} ms", idx.len(), t.elapsed().as_millis());
        let mut provider = FilesProvider::start(FilesSettings {
            enabled: false,
            extra: Vec::new(),
            ignore,
            max_files: 300_000,
        });
        lock(&provider.state).index = Arc::new(idx);
        for q in [
            "sistemas distribuidos",
            "introduccion",
            "arquitectura",
            "pptx",
        ] {
            let mut fuzzy = Fuzzy::new();
            fuzzy.set_query(q);
            let mut query = Query {
                text: q,
                raw: q,
                fuzzy: &mut fuzzy,
            };
            let mut out = Vec::new();
            let t = Instant::now();
            provider.search_names(&mut query, &mut out);
            println!(
                "«{q}»: {} resultados en {:.1} ms",
                out.len(),
                t.elapsed().as_secs_f64() * 1000.0
            );
            for item in out.iter().take(3) {
                println!("    {}", item.title);
            }
        }
    }

    #[test]
    fn miles() {
        use vermar_core::Lang;

        i18n::with_lang(Lang::Es, || {
            assert_eq!(i18n::format_int(5), "5");
            assert_eq!(i18n::format_int(123_456), "123.456");
            assert_eq!(i18n::format_int(1_000_000), "1.000.000");
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(i18n::format_int(5), "5");
            assert_eq!(i18n::format_int(123_456), "123,456");
            assert_eq!(i18n::format_int(1_000_000), "1,000,000");
        });
    }

    #[test]
    fn etiquetas_y_estilos_en_ambos_idiomas() {
        use vermar_core::Lang;

        let provider = FilesProvider::start(FilesSettings {
            enabled: true,
            extra: Vec::new(),
            ignore: Vec::new(),
            max_files: 100,
        });

        i18n::with_lang(Lang::Es, || {
            let cmd = open_item();
            assert_eq!(cmd.title, "Buscar archivos");
            assert_eq!(cmd.alt_title.as_deref(), Some("Search Files"));
            assert!(cmd.is_command);
            assert_eq!(cmd.kind, "Comando");
            assert_eq!(cmd.primary_style, ActionStyle::icon("app"));

            let file = provider.file_item(r"C:\Docs\notas.txt");
            assert_eq!(file.kind, "Archivo");
            assert_eq!(file.primary_style, ActionStyle::icon("app"));
            assert_eq!(file.extra_actions[0].label, "Mostrar en la carpeta");
            assert_eq!(file.extra_actions[0].style, ActionStyle::new("folder", 2));
            assert_eq!(file.extra_actions[1].label, "Copiar ruta");
            assert_eq!(
                file.extra_actions[1].style,
                ActionStyle::new("clipboard", 1)
            );
            assert_eq!(provider.file_item(r"C:\Docs\").kind, "Carpeta");
        });

        i18n::with_lang(Lang::En, || {
            let cmd = open_item();
            assert_eq!(cmd.title, "Search Files");
            assert_eq!(cmd.alt_title.as_deref(), Some("Buscar archivos"));
            assert!(cmd.is_command);
            assert_eq!(cmd.kind, "Command");
            assert_eq!(cmd.primary_label, Some("Open"));
            assert_eq!(cmd.primary_style, ActionStyle::icon("app"));

            let file = provider.file_item(r"C:\Docs\notes.txt");
            assert_eq!(file.kind, "File");
            assert_eq!(file.primary_style, ActionStyle::icon("app"));
            assert_eq!(file.extra_actions[0].label, "Show in Folder");
            assert_eq!(file.extra_actions[0].style, ActionStyle::new("folder", 2));
            assert_eq!(file.extra_actions[1].label, "Copy Path");
            assert_eq!(
                file.extra_actions[1].style,
                ActionStyle::new("clipboard", 1)
            );
            assert_eq!(provider.file_item(r"C:\Docs\").kind, "Folder");
        });
    }

    #[test]
    fn prefiere_la_ruta_corta() {
        let mut idx = Index::default();
        idx.push(r"C:\a\b\c\informe.pdf", false);
        idx.push(r"C:\a\informe.pdf", false);
        let mut best = vec![(10, 0), (10, 1)];
        keep_best(&mut best, &idx);
        assert_eq!(best[0].1, 1);
    }
}
