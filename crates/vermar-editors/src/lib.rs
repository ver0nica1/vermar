//! Proyectos recientes de VS Code (como la extensión "Visual Studio Code" de
//! Raycast), y de los editores hechos sobre VS Code: Cursor, Antigravity,
//! Windsurf, VSCodium, Trae.
//!
//! - `code ` (o `proyectos `) lista los proyectos, del más reciente al más
//!   viejo. Escribe para filtrar por nombre o ruta.
//! - En la búsqueda normal también aparecen los proyectos cuyo nombre coincide
//!   (debajo de las apps).
//! - Enter abre el proyecto en el editor donde lo usaste por última vez;
//!   Ctrl+K: abrirlo en otro editor, en el Explorador o copiar la ruta.
//!
//! No hace falta leer la base de datos de VS Code: cada editor guarda una
//! carpeta por proyecto en `%APPDATA%\<Editor>\User\workspaceStorage`, con un
//! `workspace.json` que dice cuál es. La fecha de esa carpeta dice cuándo se
//! usó por última vez.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use vermar_core::{
    Action, ActionStyle, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, i18n, score,
    strip_prefix, t,
};

pub const PREFIX: &str = "code";
const LONG_PREFIX: &str = "proyectos";
const EN_PREFIX: &str = "projects";
/// La lista se vuelve a leer como mucho cada este tiempo.
const FRESH_FOR: Duration = Duration::from_secs(10);
/// En la búsqueda normal: cuántos proyectos como máximo y desde cuántas letras.
const MAX_IN_SEARCH: usize = 4;
const MIN_CHARS_IN_SEARCH: usize = 2;
/// Puntaje base en la búsqueda normal: debajo de apps y comandos
/// (`score::FUZZY_BASE`), arriba de los archivos.
const IN_SEARCH_BASE: u32 = 5_000;

const OPEN_MODE: u32 = 0;
const NOTHING: u32 = 1;
/// `OPEN_WITH + i` abre con el editor `i` de [`EDITORS`].
const OPEN_WITH: u32 = 100;

/// Un editor: nombre, carpeta en %APPDATA% y dónde suele estar el .exe
/// (dentro de %LOCALAPPDATA%\Programs, Archivos de programa o (x86)).
struct EditorDef {
    name: &'static str,
    data_dir: &'static str,
    exe: &'static str,
}

const EDITORS: &[EditorDef] = &[
    EditorDef {
        name: "VS Code",
        data_dir: "Code",
        exe: r"Microsoft VS Code\Code.exe",
    },
    EditorDef {
        name: "VS Code Insiders",
        data_dir: "Code - Insiders",
        exe: r"Microsoft VS Code Insiders\Code - Insiders.exe",
    },
    EditorDef {
        name: "Cursor",
        data_dir: "Cursor",
        exe: r"cursor\Cursor.exe",
    },
    EditorDef {
        name: "Antigravity",
        data_dir: "Antigravity",
        exe: r"Antigravity\Antigravity.exe",
    },
    EditorDef {
        name: "Windsurf",
        data_dir: "Windsurf",
        exe: r"Windsurf\Windsurf.exe",
    },
    EditorDef {
        name: "VSCodium",
        data_dir: "VSCodium",
        exe: r"VSCodium\VSCodium.exe",
    },
    EditorDef {
        name: "Trae",
        data_dir: "Trae",
        exe: r"Trae\Trae.exe",
    },
];

/// Un editor instalado (con su .exe encontrado).
#[derive(Debug, Clone)]
pub struct Editor {
    /// Posición en [`EDITORS`].
    pub id: usize,
    pub name: &'static str,
    pub exe: PathBuf,
    pub storage: PathBuf,
}

/// Los editores instalados en este equipo.
fn installed() -> Vec<Editor> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let bases: Vec<PathBuf> = [
        env("LOCALAPPDATA").map(|p| p.join("Programs")),
        env("ProgramFiles"),
        env("ProgramFiles(x86)"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let Some(appdata) = env("APPDATA") else {
        return Vec::new();
    };
    EDITORS
        .iter()
        .enumerate()
        .filter_map(|(id, def)| {
            let exe = bases
                .iter()
                .map(|b| b.join(def.exe))
                .find(|p| p.is_file())?;
            Some(Editor {
                id,
                name: def.name,
                exe,
                storage: appdata
                    .join(def.data_dir)
                    .join("User")
                    .join("workspaceStorage"),
            })
        })
        .collect()
}

/// Un proyecto (carpeta o archivo `.code-workspace`).
#[derive(Debug, Clone)]
pub struct Project {
    pub path: String,
    pub name: String,
    /// Editores que lo abrieron, del uso más reciente al más viejo.
    pub editors: Vec<(usize, SystemTime)>,
}

impl Project {
    fn last_used(&self) -> SystemTime {
        self.editors.first().map_or(SystemTime::UNIX_EPOCH, |e| e.1)
    }
}

/// `file:///d%3A/Projects/vermar` → `D:\Projects\vermar`. Otras direcciones
/// (remotas, WSL…) no se pueden abrir desde aquí: `None`.
pub fn file_uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file:///")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // "%3A" → ":"
        let escaped = (bytes[i] == b'%' && i + 2 < bytes.len())
            .then(|| std::str::from_utf8(&bytes[i + 1..i + 3]).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    let mut path = String::from_utf8(out).ok()?.replace('/', "\\");
    // "d:\…" → "D:\…"
    if path.as_bytes().get(1) == Some(&b':') {
        path.replace_range(..1, &path[..1].to_uppercase());
    }
    Some(path.trim_end_matches('\\').to_string())
}

/// Lo que dice un `workspace.json`: la carpeta o el archivo de espacio de trabajo.
pub fn parse_workspace_json(text: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let uri = json
        .get("folder")
        .or_else(|| json.get("workspace"))?
        .as_str()?;
    file_uri_to_path(uri)
}

/// Nombre que se muestra: la carpeta, o el archivo sin `.code-workspace`.
fn display_name(path: &str) -> String {
    let last = path.rsplit('\\').next().unwrap_or(path);
    last.strip_suffix(".code-workspace")
        .unwrap_or(last)
        .to_string()
}

/// Lee los proyectos de todos los editores instalados y los junta (el mismo
/// proyecto abierto en VS Code y en Antigravity es una sola fila).
fn scan(editors: &[Editor]) -> Vec<Project> {
    let mut by_path: HashMap<String, Project> = HashMap::new();
    for editor in editors {
        let Ok(entries) = std::fs::read_dir(&editor.storage) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            let Some(path) = std::fs::read_to_string(dir.join("workspace.json"))
                .ok()
                .and_then(|t| parse_workspace_json(&t))
            else {
                continue;
            };
            if !Path::new(&path).exists() {
                continue; // carpeta borrada o movida
            }
            // La base de datos del proyecto se toca cada vez que se usa.
            let used = std::fs::metadata(dir.join("state.vscdb"))
                .or_else(|_| std::fs::metadata(&dir))
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let project = by_path
                .entry(path.to_lowercase())
                .or_insert_with(|| Project {
                    name: display_name(&path),
                    path: path.clone(),
                    editors: Vec::new(),
                });
            match project.editors.iter_mut().find(|(id, _)| *id == editor.id) {
                Some(e) => e.1 = e.1.max(used),
                None => project.editors.push((editor.id, used)),
            }
        }
    }
    let mut projects: Vec<Project> = by_path.into_values().collect();
    for p in &mut projects {
        p.editors.sort_by_key(|e| std::cmp::Reverse(e.1));
    }
    projects.sort_by_key(|p| std::cmp::Reverse(p.last_used()));
    projects
}

/// "C:\Users\ana\Docs\x" → "~\Docs".
fn display_parent(path: &str, home: Option<&str>) -> String {
    let parent = path.rsplit_once('\\').map_or("", |(p, _)| p);
    if let Some(home) = home
        && let Some(rest) = parent.strip_prefix(home)
        && (rest.is_empty() || rest.starts_with('\\'))
    {
        return format!("~{rest}");
    }
    parent.to_string()
}

pub struct EditorsProvider {
    editors: Vec<Editor>,
    /// ¿Ya buscamos qué editores hay instalados?
    editors_ready: bool,
    projects: Vec<Project>,
    /// Cuándo llegó la lista que tenemos (`None`: todavía ninguna).
    scanned: Option<Instant>,
    /// Hay que releerla aunque sea reciente (se abrió el launcher o un proyecto).
    stale: bool,
    /// Lectura en curso en otro hilo: `(editores, proyectos)`.
    pending: Option<Receiver<(Vec<Editor>, Vec<Project>)>>,
    home: Option<String>,
    fuzzy: Fuzzy,
}

fn home() -> Option<String> {
    vermar_core::os::home().map(|h| h.to_string_lossy().into_owned())
}

fn lower_bg_priority() {
    // SAFETY: solo baja la prioridad de CPU y disco de este mismo hilo.
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

impl Default for EditorsProvider {
    fn default() -> Self {
        let mut provider = Self {
            editors: installed(),
            editors_ready: true,
            projects: Vec::new(),
            scanned: None,
            stale: false,
            pending: None,
            home: home(),
            fuzzy: Fuzzy::new(),
        };
        // Se lee desde ya, en otro hilo de baja prioridad.
        if !provider.editors.is_empty() {
            provider.start_scan();
        }
        provider
    }
}

impl EditorsProvider {
    /// Arranca sin tocar el disco en el hilo principal: detecta los editores
    /// instalados y lee sus proyectos en un hilo de baja prioridad.
    pub fn new_async() -> Self {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("projects-init".into())
            .spawn(move || {
                lower_bg_priority();
                let editors = installed();
                let projects = if editors.is_empty() {
                    Vec::new()
                } else {
                    scan(&editors)
                };
                let _ = tx.send((editors, projects));
            });
        match spawned {
            Ok(_) => Self {
                editors: Vec::new(),
                editors_ready: false,
                projects: Vec::new(),
                scanned: None,
                stale: false,
                pending: Some(rx),
                home: home(),
                fuzzy: Fuzzy::new(),
            },
            Err(_) => Self::default(),
        }
    }

    /// Deja la lista al día sin trabar la interfaz: leer cientos de carpetas
    /// de `workspaceStorage` puede tardar (al encender el PC, casi medio
    /// segundo), así que se relee en otro hilo y mientras tanto se usa la que
    /// había (o ninguna). Nunca se espera: antes, si la primera lista no había
    /// llegado, la interfaz se quedaba pegada al escribir la segunda letra.
    fn refresh(&mut self) {
        self.receive();
        if !self.editors_ready {
            return;
        }
        let old = self.stale || self.scanned.is_none_or(|t| t.elapsed() >= FRESH_FOR);
        if old && self.pending.is_none() && !self.editors.is_empty() {
            self.start_scan();
        }
    }

    fn start_scan(&mut self) {
        self.stale = false;
        let editors = self.editors.clone();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("projects".into())
            .spawn(move || {
                lower_bg_priority();
                let projects = scan(&editors);
                let _ = tx.send((editors, projects));
            });
        match spawned {
            Ok(_) => self.pending = Some(rx),
            // Sin hilo (rarísimo): se lee aquí mismo, como antes.
            Err(_) => {
                self.projects = scan(&self.editors);
                self.scanned = Some(Instant::now());
            }
        }
    }

    /// Toma la lista leída en otro hilo, si ya llegó.
    fn receive(&mut self) {
        let Some(rx) = &self.pending else {
            return;
        };
        let received = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            result => result.ok(),
        };
        self.pending = None;
        if let Some((editors, projects)) = received {
            if !self.editors_ready {
                self.editors = editors;
                self.editors_ready = true;
            }
            self.projects = projects;
            self.scanned = Some(Instant::now());
        }
    }

    fn editor(&self, id: usize) -> Option<&Editor> {
        self.editors.iter().find(|e| e.id == id)
    }

    fn item(&self, p: &Project) -> ResultItem {
        let main = p.editors.first().and_then(|(id, _)| self.editor(*id));
        let mut item = ResultItem::new(
            format!("project:{}", p.path.to_lowercase()),
            p.name.clone(),
            Action::Custom(OPEN_WITH + main.map_or(0, |e| e.id as u32)),
        )
        .subtitle(display_parent(&p.path, self.home.as_deref()))
        .kind(main.map_or_else(|| t("Proyecto", "Project"), |e| e.name))
        .primary_label(t("Abrir", "Open"))
        .primary_icon("code")
        .icon(match main {
            Some(e) => Icon::File {
                path: e.exe.to_string_lossy().into_owned(),
                folder: false,
            },
            None => Icon::Builtin("folder"),
        });
        // Abrir en los otros editores instalados (primero los que ya lo usaron).
        let mut others: Vec<&Editor> = p
            .editors
            .iter()
            .skip(1)
            .filter_map(|(id, _)| self.editor(*id))
            .collect();
        for e in &self.editors {
            if main.is_none_or(|m| m.id != e.id) && !others.iter().any(|o| o.id == e.id) {
                others.push(e);
            }
        }
        for e in others {
            let label = if i18n::is_en() {
                format!("Open in {}", e.name)
            } else {
                format!("Abrir en {}", e.name)
            };
            item = item.extra_styled(
                label,
                Action::Custom(OPEN_WITH + e.id as u32),
                ActionStyle::new("app", 1),
            );
        }
        item.extra_styled(
            t("Abrir en el Explorador", "Show in Explorer"),
            Action::Open(p.path.clone()),
            ActionStyle::new("folder", 2),
        )
        .extra_styled(
            t("Copiar ruta", "Copy Path"),
            Action::Copy(p.path.clone()),
            ActionStyle::new("clipboard", 1),
        )
    }

    fn find(&mut self, key: &str) -> Option<Project> {
        let path = key.strip_prefix("project:")?;
        self.refresh();
        self.projects
            .iter()
            .find(|p| p.path.to_lowercase() == path)
            .cloned()
    }

    fn info(title: &str, subtitle: &str) -> ResultItem {
        ResultItem::new("projects:info", title, Action::Custom(NOTHING))
            .subtitle(subtitle)
            .icon(Icon::Builtin("info"))
            .kind(t("Proyectos", "Projects"))
            .no_usage()
            .score(score::TOP)
    }
}

fn open_item() -> ResultItem {
    ResultItem::new(
        "projects:open",
        t("Proyectos recientes", "Recent Projects"),
        Action::Custom(OPEN_MODE),
    )
    .alt_title(t("Recent Projects", "Proyectos recientes"))
    .icon(Icon::Builtin("code"))
    .command()
    .primary_label(t("Abrir", "Open"))
    .primary_icon("code")
}

fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX)
        .or_else(|| strip_prefix(raw, EN_PREFIX))
        .or_else(|| strip_prefix(raw, PREFIX))
}

impl Provider for EditorsProvider {
    fn name(&self) -> &'static str {
        "projects"
    }

    fn claims(&self, raw: &str) -> bool {
        (!self.editors_ready || !self.editors.is_empty()) && filter_of(raw).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        self.receive();
        if self.editors_ready && self.editors.is_empty() {
            return;
        }
        let Some(filter) = filter_of(query.raw) else {
            // Búsqueda normal: el comando y los proyectos cuyo nombre coincide.
            if query.text.is_empty() {
                return;
            }
            if let Some(s) = query.fuzzy.best_score([
                "Proyectos recientes",
                "Recent Projects",
                "recent projects vscode visual studio code editor cursor antigravity",
            ]) {
                out.push(
                    open_item()
                        .subtitle(t(
                            "Abre tus proyectos recientes",
                            "Open your recent projects",
                        ))
                        .score(score::FUZZY_BASE + s),
                );
            }
            if query.text.chars().count() < MIN_CHARS_IN_SEARCH {
                return;
            }
            self.refresh();
            let mut found: Vec<(u32, &Project)> = self
                .projects
                .iter()
                .filter_map(|p| query.fuzzy.score(&p.name).map(|s| (s, p)))
                .collect();
            found.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
            for (s, p) in found.into_iter().take(MAX_IN_SEARCH) {
                out.push(self.item(p).score(IN_SEARCH_BASE + s.min(4_000)));
            }
            return;
        };
        self.refresh();
        if self.scanned.is_none() {
            out.push(Self::info(
                t("Leyendo tus proyectos…", "Loading your projects…"),
                t(
                    "Vuelve a escribir en unos segundos",
                    "Try typing again in a few seconds",
                ),
            ));
            return;
        }
        if self.projects.is_empty() {
            out.push(Self::info(
                t("No hay proyectos recientes", "No recent projects"),
                t(
                    "Abre una carpeta en VS Code (o Antigravity, Cursor…) y aparecerá aquí",
                    "Open a folder in VS Code (or Antigravity, Cursor…) and it will appear here",
                ),
            ));
            return;
        }
        self.fuzzy.set_query(filter);
        let total = self.projects.len() as u32;
        for (rank, p) in self.projects.iter().enumerate() {
            // Sin filtro: del más reciente al más viejo. Con filtro: lo que
            // mejor coincide, y con empate, el más reciente.
            let recency = total - rank as u32;
            let s = if filter.is_empty() {
                score::TOP + recency
            } else {
                let Some(s) = self.fuzzy.best_score([p.name.as_str(), p.path.as_str()]) else {
                    continue;
                };
                score::TOP + s * 1000 + recency.min(999)
            };
            out.push(self.item(p).no_usage().score(s));
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        self.receive();
        if !self.editors_ready || !self.editors.is_empty() {
            out.push(open_item().subtitle(t("Editores", "Editors")));
        }
    }

    /// Un proyecto abierto antes (para "Sugerencias"), si sigue existiendo.
    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        self.receive();
        if key == "projects:open" {
            return (!self.editors_ready || !self.editors.is_empty())
                .then(|| open_item().subtitle(t("Editores", "Editors")));
        }
        let project = self.find(key)?;
        Some(self.item(&project))
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            OPEN_MODE => return Ok(Outcome::SetQuery(format!("{PREFIX} "))),
            NOTHING => return Ok(Outcome::Message(String::new())),
            _ => {}
        }
        let editor_id = id
            .checked_sub(OPEN_WITH)
            .ok_or_else(|| t("acción desconocida", "unknown action").to_string())?
            as usize;
        let project = self.find(&item.key).ok_or_else(|| {
            if i18n::is_en() {
                format!("\"{}\" no longer exists", item.title)
            } else {
                format!("«{}» ya no existe", item.title)
            }
        })?;
        let editor = self.editor(editor_id).ok_or_else(|| {
            t(
                "ese editor ya no está instalado",
                "that editor is no longer installed",
            )
            .to_string()
        })?;
        std::process::Command::new(&editor.exe)
            .arg(&project.path)
            .spawn()
            .map_err(|e| {
                if i18n::is_en() {
                    format!("could not open {}: {e}", editor.name)
                } else {
                    format!("no se pudo abrir {}: {e}", editor.name)
                }
            })?;
        // La próxima vez, este editor es el más reciente para el proyecto.
        self.stale = true;
        Ok(Outcome::Hide)
    }

    fn on_show(&mut self) {
        self.receive();
        // Al abrir el launcher, que se relea (pudiste abrir proyectos nuevos).
        // Empieza ya, en otro hilo: para cuando escribas, suele estar lista.
        if self
            .scanned
            .is_some_and(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.stale = true;
        }
        if self.editors_ready && self.stale && self.pending.is_none() && !self.editors.is_empty() {
            self.start_scan();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Si la espera volviera, esta prueba se quedaría pegada para siempre:
    /// `_tx` sigue viva y nunca manda la lista.
    #[test]
    fn escribir_no_espera_a_la_primera_lectura() {
        let (_tx, rx) = mpsc::channel();
        let mut provider = EditorsProvider {
            editors: vec![Editor {
                id: 0,
                name: "VS Code",
                exe: PathBuf::new(),
                storage: PathBuf::new(),
            }],
            editors_ready: true,
            projects: Vec::new(),
            scanned: None,
            stale: false,
            pending: Some(rx),
            home: None,
            fuzzy: Fuzzy::new(),
        };
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query("ch");
        let mut out = Vec::new();
        provider.query(
            &mut Query {
                text: "ch",
                raw: "ch",
                fuzzy: &mut fuzzy,
            },
            &mut out,
        );
        assert!(provider.pending.is_some());
    }

    #[test]
    fn convierte_la_direccion_en_ruta() {
        assert_eq!(
            file_uri_to_path("file:///d%3A/Projects/vermar").as_deref(),
            Some(r"D:\Projects\vermar")
        );
        assert_eq!(
            file_uri_to_path("file:///c%3A/Users/ana/Mis%20Cosas/caf%C3%A9/").as_deref(),
            Some(r"C:\Users\ana\Mis Cosas\café")
        );
        assert_eq!(
            file_uri_to_path("vscode-remote://wsl+Ubuntu/home/ana"),
            None
        );
    }

    #[test]
    fn lee_carpetas_y_espacios_de_trabajo() {
        assert_eq!(
            parse_workspace_json(r#"{"folder": "file:///d%3A/Projects/aprendePHP"}"#).as_deref(),
            Some(r"D:\Projects\aprendePHP")
        );
        assert_eq!(
            parse_workspace_json(r#"{"workspace": "file:///d%3A/w/todo.code-workspace"}"#)
                .as_deref(),
            Some(r"D:\w\todo.code-workspace")
        );
        assert_eq!(parse_workspace_json("no es json"), None);
        assert_eq!(display_name(r"D:\w\todo.code-workspace"), "todo");
        assert_eq!(display_name(r"D:\Projects\vermar"), "vermar");
    }

    #[cfg(windows)]
    #[test]
    fn junta_el_mismo_proyecto_de_varios_editores() {
        let tmp = std::env::temp_dir().join(format!("vermar-editors-{}", std::process::id()));
        let project = tmp.join("mi proyecto");
        std::fs::create_dir_all(&project).unwrap();
        let uri = format!(
            "file:///{}",
            project
                .to_string_lossy()
                .replace('\\', "/")
                .replace(' ', "%20")
        );
        let mut editors = Vec::new();
        for (id, name) in [(0, "a"), (3, "b")] {
            let storage = tmp.join(name);
            let dir = storage.join("abc");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("workspace.json"),
                format!(r#"{{"folder": "{uri}"}}"#),
            )
            .unwrap();
            editors.push(Editor {
                id,
                name: EDITORS[id].name,
                exe: PathBuf::from("x.exe"),
                storage,
            });
        }
        let projects = scan(&editors);
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "mi proyecto");
        assert_eq!(projects[0].editors.len(), 2);
    }

    #[test]
    fn el_prefijo_es_code_o_proyectos() {
        let p = EditorsProvider {
            editors: vec![Editor {
                id: 0,
                name: "VS Code",
                exe: PathBuf::from("x"),
                storage: PathBuf::from("y"),
            }],
            ..EditorsProvider::default()
        };
        assert!(p.claims("code vermar"));
        assert!(p.claims("proyectos "));
        assert!(p.claims("projects "));
        assert!(p.claims("projects vermar"));
        assert!(!p.claims("code"));
        assert!(!p.claims("codex"));
    }

    #[test]
    fn localizacion_y_estilos_de_proyectos() {
        let make_provider = || EditorsProvider {
            editors: vec![
                Editor {
                    id: 0,
                    name: "VS Code",
                    exe: PathBuf::from("code.exe"),
                    storage: PathBuf::new(),
                },
                Editor {
                    id: 2,
                    name: "Cursor",
                    exe: PathBuf::from("cursor.exe"),
                    storage: PathBuf::new(),
                },
            ],
            editors_ready: true,
            projects: vec![Project {
                path: r"D:\Projects\vermar".into(),
                name: "vermar".into(),
                editors: vec![(0, SystemTime::UNIX_EPOCH)],
            }],
            scanned: Some(Instant::now()),
            stale: false,
            pending: None,
            home: None,
            fuzzy: Fuzzy::new(),
        };

        i18n::with_lang(vermar_core::Lang::Es, || {
            let mut p = make_provider();
            let mut cmds = Vec::new();
            p.commands(&mut cmds);
            assert_eq!(cmds[0].title, "Proyectos recientes");
            assert_eq!(cmds[0].alt_title.as_deref(), Some("Recent Projects"));
            assert_eq!(cmds[0].kind, "Comando");
            assert!(cmds[0].is_command);
            assert_eq!(cmds[0].subtitle, "Editores");
            assert_eq!(cmds[0].primary_style, ActionStyle::icon("code"));

            let item = p.item(&p.projects[0]);
            assert_eq!(item.primary_label, Some("Abrir"));
            assert_eq!(item.primary_style, ActionStyle::icon("code"));
            assert_eq!(item.extra_actions[0].label, "Abrir en Cursor");
            assert_eq!(item.extra_actions[0].style, ActionStyle::new("app", 1));
            assert_eq!(item.extra_actions[1].label, "Abrir en el Explorador");
            assert_eq!(item.extra_actions[1].style, ActionStyle::new("folder", 2));
            assert_eq!(item.extra_actions[2].label, "Copiar ruta");
            assert_eq!(item.extra_actions[2].style, ActionStyle::new("clipboard", 1));
        });

        i18n::with_lang(vermar_core::Lang::En, || {
            let mut p = make_provider();
            let mut fuzzy = Fuzzy::new();
            fuzzy.set_query("recent projects");
            let mut out = Vec::new();
            p.query(
                &mut Query {
                    text: "recent projects",
                    raw: "recent projects",
                    fuzzy: &mut fuzzy,
                },
                &mut out,
            );
            assert_eq!(out[0].title, "Recent Projects");
            assert_eq!(out[0].alt_title.as_deref(), Some("Proyectos recientes"));
            assert_eq!(out[0].kind, "Command");
            assert!(out[0].is_command);
            assert_eq!(out[0].primary_label, Some("Open"));

            let item = p.item(&p.projects[0]);
            assert_eq!(item.primary_label, Some("Open"));
            assert_eq!(item.extra_actions[0].label, "Open in Cursor");
            assert_eq!(item.extra_actions[1].label, "Show in Explorer");
            assert_eq!(item.extra_actions[2].label, "Copy Path");

            p.projects.clear();
            let mut empty = Vec::new();
            fuzzy.set_query("projects ");
            p.query(
                &mut Query {
                    text: "projects",
                    raw: "projects ",
                    fuzzy: &mut fuzzy,
                },
                &mut empty,
            );
            assert_eq!(empty[0].title, "No recent projects");
            assert_eq!(empty[0].kind, "Projects");

            let err = p.run_custom(&item, OPEN_WITH + 99).unwrap_err();
            assert_eq!(err, "\"vermar\" no longer exists");
        });
    }
}
