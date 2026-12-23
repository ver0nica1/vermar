//! Lanzador de apps.
//!
//! En vez de recorrer carpetas de accesos directos, le pedimos a Windows la
//! carpeta virtual `shell:AppsFolder`: es exactamente la lista "Todas las
//! apps" del menú Inicio, e incluye apps clásicas (.exe) y de la Store.
//! Cualquiera se abre con `shell:AppsFolder\<id>`.
//!
//! También se agregan las cosas del sistema que no están en esa lista, como
//! hace Raycast: todos los elementos del Panel de control ("Administrador de
//! dispositivos", "Sistema", "Programas y características"…) y las
//! Herramientas de Windows ("Administración de equipos", "Servicios", "Visor
//! de eventos", "Editor del Registro"…).
//!
//! Además se buscan apps portables (`.exe`) en las carpetas que configures.
//! La lista vive en un estado compartido: la ventana de ajustes la lee y pide
//! reescanear con [`AppsControl`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vermar_core::{
    Action, ActionStyle, Icon, Outcome, Provider, Query, ResultItem, i18n, score, t,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

/// Cada cuánto volver a leer la lista (para ver apps recién instaladas).
const RELOAD_EVERY: Duration = Duration::from_secs(10 * 60);

const RUN_AS_ADMIN: u32 = 1;

/// De dónde sale cada elemento de la lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// "Todas las apps" del menú Inicio.
    Start,
    /// Un `.exe` de las carpetas de apps portables.
    Portable,
    /// Un elemento del Panel de control.
    ControlPanel,
    /// Una de las Herramientas de Windows (Administración de equipos…).
    Tool,
}

/// Una app de la lista.
#[derive(Debug, Clone)]
pub struct App {
    pub name: String,
    /// Id para `shell:AppsFolder\…` (AUMID o ruta); si es portable o una
    /// herramienta de Windows, la ruta del archivo; si es del Panel de
    /// control, su nombre de shell (`::{…}\::{…}`).
    pub id: String,
    pub kind: Kind,
}

impl App {
    /// Clave de la app (la del ranking y de `[items]` en config.toml).
    pub fn key(&self) -> String {
        format!("apps:{}", self.id)
    }

    pub fn is_portable(&self) -> bool {
        self.kind == Kind::Portable
    }

    /// Qué es, en pocas palabras ("" si es una app normal).
    pub fn detail(&self) -> &'static str {
        match self.kind {
            Kind::Start => "",
            Kind::Portable => "Portable",
            Kind::ControlPanel => t("Panel de control", "Control Panel"),
            Kind::Tool => t("Herramienta de Windows", "Windows Tool"),
        }
    }

    /// Ruta o destino que se abre.
    fn target(&self) -> String {
        match self.kind {
            Kind::Start => format!("shell:AppsFolder\\{}", self.id),
            Kind::Portable | Kind::Tool => self.id.clone(),
            Kind::ControlPanel => format!("shell:{}", self.id),
        }
    }

    pub fn icon(&self) -> Icon {
        if self.is_portable() {
            Icon::File {
                path: self.id.clone(),
                folder: false,
            }
        } else {
            Icon::Shell(self.target())
        }
    }
}

/// Estado compartido entre el proveedor, el hilo que carga y los ajustes.
struct State {
    apps: Vec<App>,
    folders: Vec<PathBuf>,
    loaded_at: Option<Instant>,
    /// Dónde se guarda la lista para el próximo inicio.
    cache: Option<PathBuf>,
}

/// Para la ventana de ajustes: ver la lista, cambiar carpetas y reescanear.
#[derive(Clone)]
pub struct AppsControl {
    state: Arc<Mutex<State>>,
    loading: Arc<AtomicBool>,
}

impl AppsControl {
    /// Copia de la lista actual (ordenada por nombre).
    pub fn apps(&self) -> Vec<App> {
        lock(&self.state).apps.clone()
    }

    /// Cuántas apps hay cargadas (sin clonar la lista).
    pub fn count(&self) -> usize {
        lock(&self.state).apps.len()
    }

    /// ¿Se está leyendo la lista ahora?
    pub fn is_loading(&self) -> bool {
        self.loading.load(Ordering::Relaxed)
    }

    /// Hace cuánto se leyó la lista por última vez.
    pub fn age(&self) -> Option<Duration> {
        lock(&self.state).loaded_at.map(|t| t.elapsed())
    }

    /// Cambia las carpetas de apps portables (y vuelve a leer si cambiaron).
    pub fn set_folders(&self, folders: Vec<PathBuf>) {
        let changed = {
            let mut state = lock(&self.state);
            let changed = state.folders != folders;
            state.folders = folders;
            changed
        };
        if changed {
            self.rescan();
        }
    }

    /// Vuelve a leer la lista en segundo plano (si no se está leyendo ya).
    pub fn rescan(&self) {
        if self.loading.swap(true, Ordering::Relaxed) {
            return;
        }
        let state = self.state.clone();
        let loading = self.loading.clone();
        let folders = lock(&state).folders.clone();
        let _ = std::thread::Builder::new()
            .name("apps-rescan".into())
            .spawn(move || {
                // Prioridad baja de CPU y disco para no competir con la interfaz
                // ni con el gancho del teclado al arrancar el PC.
                // SAFETY: solo cambia la prioridad de este mismo hilo.
                unsafe {
                    use windows::Win32::System::Threading::{
                        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
                    };
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
                }
                let mut apps = enumerate_apps().unwrap_or_default();
            apps.extend(portable_apps(&folders));
            apps.sort_by_key(|a| a.name.to_lowercase());
            apps.dedup_by(|a, b| a.name == b.name && a.id == b.id);
            let saved = {
                let mut state = lock(&state);
                if !apps.is_empty() {
                    state.apps = apps;
                }
                state.loaded_at = Some(Instant::now());
                state
                    .cache
                    .clone()
                    .map(|file| (file, to_cache(&state.apps)))
            };
            if let Some((file, text)) = saved
                && std::fs::read_to_string(&file).ok().as_ref() != Some(&text)
            {
                let _ = std::fs::write(file, text);
            }
            loading.store(false, Ordering::Relaxed);
        });
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// La lista como texto: una app por línea, `tipo⇥id⇥nombre`.
fn to_cache(apps: &[App]) -> String {
    let mut out = String::new();
    for app in apps {
        let kind = match app.kind {
            Kind::Start => 's',
            Kind::Portable => 'p',
            Kind::ControlPanel => 'c',
            Kind::Tool => 't',
        };
        // Un nombre con saltos de línea o tabuladores rompería el formato.
        if !app.name.contains(['\t', '\n', '\r']) && !app.id.contains(['\t', '\n', '\r']) {
            out.push_str(&format!("{kind}\t{}\t{}\n", app.id, app.name));
        }
    }
    out
}

fn from_cache(text: &str) -> Vec<App> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let kind = match parts.next()? {
                "s" => Kind::Start,
                "p" => Kind::Portable,
                "c" => Kind::ControlPanel,
                "t" => Kind::Tool,
                _ => return None,
            };
            let id = parts.next()?.to_string();
            let name = parts.next()?.to_string();
            Some(App { name, id, kind })
        })
        .collect()
}

pub struct AppsProvider {
    control: AppsControl,
}

impl AppsProvider {
    /// Lista del menú Inicio + `folders` de apps portables. Si en `cache` está
    /// la de la última vez, se usa esa y quien la crea pide releerla después
    /// ([`AppsControl::rescan`]): al encender el PC, leerla de Windows tarda.
    /// Si no, se lee ya.
    pub fn new(folders: Vec<PathBuf>, cache: Option<PathBuf>) -> Self {
        let apps = cache
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|t| from_cache(&t))
            .unwrap_or_default();
        let first_time = apps.is_empty();
        let control = AppsControl {
            state: Arc::new(Mutex::new(State {
                apps,
                folders,
                loaded_at: None,
                cache,
            })),
            loading: Arc::new(AtomicBool::new(false)),
        };
        if first_time {
            control.rescan();
        }
        Self { control }
    }

    /// Control para la ventana de ajustes.
    pub fn control(&self) -> AppsControl {
        self.control.clone()
    }
}

impl Provider for AppsProvider {
    fn name(&self) -> &'static str {
        "apps"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let state = lock(&self.control.state);
        for app in &state.apps {
            let Some(s) = query.fuzzy.score(&app.name) else {
                continue;
            };
            out.push(app_item(app).score(score::FUZZY_BASE + s));
        }
    }

    /// Todas las apps, de la A a la Z (sin importar mayúsculas ni tildes),
    /// para recorrerlas con la rueda del mouse en la pantalla inicial.
    fn listing(&mut self, out: &mut Vec<ResultItem>) {
        let state = lock(&self.control.state);
        let mut apps: Vec<&App> = state.apps.iter().collect();
        apps.sort_by_cached_key(|a| i18n::fold(&a.name));
        out.extend(apps.into_iter().map(app_item));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        let id = key.strip_prefix("apps:")?;
        lock(&self.control.state)
            .apps
            .iter()
            .find(|a| a.id == id)
            .map(app_item)
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        if id == RUN_AS_ADMIN
            && let Action::Open(target) = &item.action
        {
            // SAFETY: ShellExecuteW copia los textos. "runas" muestra el aviso UAC.
            let r = unsafe {
                ShellExecuteW(
                    None,
                    w!("runas"),
                    &HSTRING::from(target.as_str()),
                    None,
                    None,
                    SW_SHOWNORMAL,
                )
            };
            if r.0 as isize <= 32 {
                return Err(t(
                    "no se pudo ejecutar como administrador",
                    "couldn't run as administrator",
                )
                .into());
            }
        }
        Ok(Outcome::Hide)
    }

    fn on_show(&mut self) {
        if self.control.age().is_some_and(|age| age > RELOAD_EVERY) {
            self.control.rescan();
        }
    }
}

fn app_item(app: &App) -> ResultItem {
    let item = ResultItem::new(app.key(), app.name.clone(), Action::Open(app.target()))
        .icon(app.icon())
        .primary_icon("app");
    let admin_label = t("Ejecutar como administrador", "Run as Administrator");
    let admin_style = ActionStyle::new("shield", 1);
    match app.kind {
        Kind::ControlPanel => item.kind(t("Panel de control", "Control Panel")),
        Kind::Tool => item
            .kind(t("Herramienta de Windows", "Windows Tool"))
            .extra_styled(admin_label, Action::Custom(RUN_AS_ADMIN), admin_style),
        Kind::Start | Kind::Portable => item
            .subtitle(app.detail())
            .kind(t("Aplicación", "Application"))
            .extra_styled(admin_label, Action::Custom(RUN_AS_ADMIN), admin_style),
    }
}

/// `.exe` en las carpetas (y un nivel de subcarpetas: `Carpeta\App\app.exe`).
fn portable_apps(folders: &[PathBuf]) -> Vec<App> {
    let mut apps = Vec::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Ok(inner) = std::fs::read_dir(&path) {
                    apps.extend(inner.flatten().filter_map(|e| portable_app(&e.path())));
                }
            } else if let Some(app) = portable_app(&path) {
                apps.push(app);
            }
        }
    }
    apps
}

fn portable_app(path: &Path) -> Option<App> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    if ext != "exe" {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let lower = stem.to_lowercase();
    // Desinstaladores, actualizadores y ayudantes que acompañan a las apps.
    let junk = [
        "unins",
        "uninstall",
        "update",
        "crashpad",
        "helper",
        "setup",
    ];
    if junk.iter().any(|j| lower.contains(j)) {
        return None;
    }
    let name = stem.replace(['-', '_'], " ");
    is_useful(&name, &path.to_string_lossy()).then(|| App {
        name,
        id: path.to_string_lossy().into_owned(),
        kind: Kind::Portable,
    })
}

/// Recorre `shell:AppsFolder`. Corre en su propio hilo (COM se inicializa por hilo).
fn enumerate_apps() -> windows::core::Result<Vec<App>> {
    // SAFETY: protocolo COM estándar: inicializar, usar las interfaces y
    // liberar. Las interfaces de `windows` se liberan solas al salir de ámbito.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| {
            let folder: IShellItem =
                SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let mut apps = Vec::new();
            loop {
                let mut batch = [None];
                let mut fetched = 0;
                if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                    break;
                }
                let Some(item) = batch[0].take() else { break };
                let (Some(name), Some(id)) = (
                    display_name(&item, SIGDN_NORMALDISPLAY),
                    display_name(&item, SIGDN_PARENTRELATIVEPARSING),
                ) else {
                    continue;
                };
                if is_useful(&name, &id) {
                    apps.push(App {
                        name,
                        id,
                        kind: Kind::Start,
                    });
                }
            }
            // Lo del sistema que no está en "Todas las apps" (si algo ya
            // está, como el Panel de control mismo, queda el de arriba).
            let mut system = system_items(
                "shell:::{21EC2020-3AEA-1069-A2DD-08002B30309D}",
                Kind::ControlPanel,
            );
            system.extend(system_items(
                "shell:Common Administrative Tools",
                Kind::Tool,
            ));
            system.extend(system_items("shell:Administrative Tools", Kind::Tool));
            for item in system {
                if !apps.iter().any(|a| a.name.eq_ignore_ascii_case(&item.name)) {
                    apps.push(item);
                }
            }
            Ok(apps)
        })();
        CoUninitialize();
        result
    }
}

/// Los elementos de una carpeta del shell (`source`, p. ej. `shell:…`), con
/// su nombre en el idioma de Windows y su ruta de shell completa para abrirlos.
/// Necesita COM iniciado en el hilo.
fn system_items(source: &str, kind: Kind) -> Vec<App> {
    let mut out = Vec::new();
    // SAFETY: COM ya está iniciado por quien llama; las interfaces se liberan
    // solas al salir de ámbito.
    unsafe {
        let Ok(folder) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(source), None)
        else {
            return out;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        loop {
            let mut batch = [None];
            let mut fetched = 0;
            if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = batch[0].take() else { break };
            let (Some(name), Some(id)) = (
                display_name(&item, SIGDN_NORMALDISPLAY),
                display_name(&item, SIGDN_DESKTOPABSOLUTEPARSING),
            ) else {
                continue;
            };
            // Alguno viene sin nombre (solo su código `::{…}`).
            if name.starts_with("::") || name.trim().is_empty() || !is_useful(&name, &id) {
                continue;
            }
            out.push(App { name, id, kind });
        }
    }
    out
}

unsafe fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: GetDisplayName reserva el texto con CoTaskMemAlloc; lo copiamos
    // a un String y liberamos el original.
    unsafe {
        let p = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Descarta desinstaladores, manuales y enlaces web que también viven ahí.
fn is_useful(name: &str, id: &str) -> bool {
    let name = name.to_lowercase();
    let id = id.to_lowercase();
    let junk_name = [
        "uninstall",
        "desinstalar",
        "readme",
        "léame",
        "release notes",
    ];
    let junk_ext = [".url", ".chm", ".txt", ".html", ".htm", ".pdf", ".ini"];
    !junk_name.iter().any(|j| name.contains(j))
        && !junk_ext.iter().any(|e| id.ends_with(e))
        && !id.starts_with("http")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_lista_guardada_se_lee_igual() {
        let app = |name: &str, id: &str, kind| App {
            name: name.into(),
            id: id.into(),
            kind,
        };
        let apps = [
            app("Configuración", "windows.immersive!App", Kind::Start),
            app("Mi app", r"D:\Apps\mi app.exe", Kind::Portable),
            app("Sistema", "::{26EE}\\::{BB06}", Kind::ControlPanel),
            app("Servicios", r"C:\x\services.lnk", Kind::Tool),
        ];
        let read = from_cache(&to_cache(&apps));
        let parts = |a: &App| (a.name.clone(), a.id.clone(), a.kind);
        assert_eq!(
            read.iter().map(parts).collect::<Vec<_>>(),
            apps.iter().map(parts).collect::<Vec<_>>()
        );
        assert!(from_cache("basura\nx\ty\tz\ns\tsolo-id\n").is_empty());
    }

    #[test]
    fn encuentra_exe_portables_y_descarta_ayudantes() {
        let dir = std::env::temp_dir().join(format!("vermar-apps-{}", std::process::id()));
        let sub = dir.join("MiApp");
        std::fs::create_dir_all(&sub).unwrap();
        for f in ["mi-app.exe", "unins000.exe", "notas.txt"] {
            std::fs::write(sub.join(f), b"").unwrap();
        }
        std::fs::write(dir.join("Herramienta.exe"), b"").unwrap();
        let mut names: Vec<String> = portable_apps(std::slice::from_ref(&dir))
            .into_iter()
            .map(|a| a.name)
            .collect();
        names.sort();
        assert_eq!(names, ["Herramienta", "mi app"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn etiquetas_en_ambos_idiomas() {
        use vermar_core::Lang;

        let start = App {
            name: "Bloc".into(),
            id: "notepad".into(),
            kind: Kind::Start,
        };
        let portable = App {
            name: "Mi app".into(),
            id: r"D:\Apps\mi.exe".into(),
            kind: Kind::Portable,
        };
        let panel = App {
            name: "Sistema".into(),
            id: "::{26EE}".into(),
            kind: Kind::ControlPanel,
        };
        let tool = App {
            name: "Servicios".into(),
            id: r"C:\x\services.lnk".into(),
            kind: Kind::Tool,
        };

        i18n::with_lang(Lang::Es, || {
            assert_eq!(start.detail(), "");
            assert_eq!(portable.detail(), "Portable");
            assert_eq!(panel.detail(), "Panel de control");
            assert_eq!(tool.detail(), "Herramienta de Windows");

            let item = app_item(&start);
            assert_eq!(item.kind, "Aplicación");
            assert_eq!(item.primary_style, ActionStyle::icon("app"));
            assert_eq!(item.extra_actions.len(), 1);
            assert_eq!(item.extra_actions[0].label, "Ejecutar como administrador");
            assert_eq!(item.extra_actions[0].style, ActionStyle::new("shield", 1));

            assert_eq!(app_item(&panel).kind, "Panel de control");
            assert!(app_item(&panel).extra_actions.is_empty());
            assert_eq!(app_item(&tool).kind, "Herramienta de Windows");
        });

        i18n::with_lang(Lang::En, || {
            assert_eq!(start.detail(), "");
            assert_eq!(portable.detail(), "Portable");
            assert_eq!(panel.detail(), "Control Panel");
            assert_eq!(tool.detail(), "Windows Tool");

            let item = app_item(&portable);
            assert_eq!(item.subtitle, "Portable");
            assert_eq!(item.kind, "Application");
            assert_eq!(item.primary_style, ActionStyle::icon("app"));
            assert_eq!(item.extra_actions[0].label, "Run as Administrator");
            assert_eq!(item.extra_actions[0].style, ActionStyle::new("shield", 1));

            assert_eq!(app_item(&panel).kind, "Control Panel");
            assert!(app_item(&panel).extra_actions.is_empty());
            let tool_item = app_item(&tool);
            assert_eq!(tool_item.kind, "Windows Tool");
            assert_eq!(tool_item.extra_actions[0].label, "Run as Administrator");
            assert_eq!(
                tool_item.extra_actions[0].style,
                ActionStyle::new("shield", 1)
            );
        });
    }
}
