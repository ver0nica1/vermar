//! Cerrar procesos (como "Kill Process" de Raycast).
//!
//! `k ` (o `kill `) muestra las apps abiertas con su memoria y CPU, de la que
//! más memoria usa a la que menos. Los procesos de una misma app (Brave abre
//! decenas) van juntos en una fila. Escribe para filtrar.
//!
//! - Enter: **Cerrar**, como la ✕ de la ventana (la app puede preguntar si
//!   guardar).
//! - Ctrl+Enter: **Forzar cierre** (pide repetirlo para confirmar: lo que no
//!   se guardó se pierde).
//! - Ctrl+K: además, mostrar el `.exe` en la carpeta y copiar la ruta o los PID.
//!
//! La lista se vuelve a medir cada vez que se pide y tiene más de un segundo
//! (el launcher la pide cada 1,5 s mientras está abierta), así el % de CPU es
//! el de ese último intervalo.

#[cfg_attr(not(windows), path = "nosample.rs")]
mod sample;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use vermar_core::{
    Action, ActionStyle, Icon, Outcome, Provider, Query, ResultItem, i18n, score, strip_prefix, t,
};

/// Un proceso, tal como lo vio la última muestra.
#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: u32,
    /// Nombre del `.exe` ("brave.exe").
    pub exe: String,
    /// Ruta completa, si Windows la deja leer.
    pub path: Option<String>,
    /// Memoria privada en bytes (la columna "Memoria" del Administrador de tareas).
    pub memory: Option<u64>,
    /// Tiempo de CPU acumulado (en unidades de 100 ns), para calcular el %.
    pub cpu_time: Option<u64>,
    /// Proceso que lo abrió (puede que ya no exista).
    pub parent: u32,
    /// Cuándo arrancó (FILETIME), para no confundir al padre con otro
    /// proceso que heredó su número después de que él se cerró.
    pub created: Option<u64>,
}

pub const PREFIX: &str = "k";
const LONG_PREFIX: &str = "kill";

const CLOSE: u32 = 0;
const FORCE: u32 = 1;
const REVEAL: u32 = 2;
const OPEN_MODE: u32 = 3;
const NOTHING: u32 = 4;

/// Una muestra sirve durante este tiempo (los que tecleas seguidos la reusan).
const FRESH_FOR: Duration = Duration::from_millis(1000);
/// Tiempo para confirmar "Forzar cierre" (o para que el segundo Enter fuerce
/// una app de la bandeja que no hizo caso al pedido de cerrarse).
const CONFIRM_WINDOW: Duration = Duration::from_secs(10);

/// Los procesos de una app, sumados.
#[derive(Debug, Clone)]
pub struct Group {
    /// Ruta del `.exe` en minúsculas (o su nombre si no se pudo leer la ruta).
    pub key: String,
    pub name: String,
    pub exe: String,
    pub path: Option<String>,
    pub pids: Vec<u32>,
    pub memory: u64,
    /// % de CPU del último intervalo (100 % = un núcleo… multiplicado por
    /// todos: como el Administrador de tareas, 100 % es la CPU entera).
    pub cpu: Option<f32>,
    /// Sin ninguna ventana visible: corre en segundo plano (p. ej. solo con
    /// su ícono en la bandeja, junto al reloj).
    pub background: bool,
}

/// Carpeta de un `.exe`, en minúsculas ("c:\program files (x86)\steam").
/// `None` si es demasiado general para decir que lo que hay dentro es de esa
/// app (p. ej. "c:\program files").
fn app_folder(path: &str) -> Option<String> {
    let dir = path.to_lowercase();
    let dir = dir.rsplit_once('\\')?.0.to_string();
    (dir.matches('\\').count() >= 2).then_some(dir)
}

/// ¿`child` es un ayudante de `parent` (y no una app aparte que este abrió)?
/// Sí cuando su `.exe` está dentro de la carpeta del padre (p. ej. el
/// "Steam Client WebHelper" de Steam) o cuando es WebView2, el navegador
/// interno que usan muchas apps (OneDrive, Raycast…).
fn is_helper(child: &Proc, parent: &Proc) -> bool {
    if child.exe.eq_ignore_ascii_case("msedgewebview2.exe") {
        return true;
    }
    let (Some(child_path), Some(parent_path)) = (&child.path, &parent.path) else {
        return false;
    };
    app_folder(parent_path)
        .is_some_and(|dir| child_path.to_lowercase().starts_with(&format!("{dir}\\")))
}

/// El proceso "dueño" de cada uno: sube por los padres mientras sean
/// ayudantes del de arriba. Las apps de Windows mismo (el Explorador, que
/// abre casi todo) nunca se quedan con nada, y un proceso con ventana propia
/// siempre es su propia app (p. ej. un navegador que abrió otra app).
fn owners(procs: &[Proc], shown: &HashSet<u32>) -> HashMap<u32, u32> {
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let parent_of = |p: &Proc| -> Option<&Proc> {
        let parent = *by_pid.get(&p.parent)?;
        // Si el padre arrancó después que el hijo, es otro proceso que
        // heredó el número del padre verdadero (que ya se cerró).
        let older = matches!((parent.created, p.created), (Some(a), Some(b)) if a <= b);
        (parent.pid != p.pid
            && older
            && !is_system(parent.path.as_deref())
            && !shown.contains(&p.pid)
            && is_helper(p, parent))
        .then_some(parent)
    };
    procs
        .iter()
        .map(|p| {
            let mut owner = p;
            // Con tope, por si los números forman un ciclo.
            for _ in 0..16 {
                match parent_of(owner) {
                    Some(parent) => owner = parent,
                    None => break,
                }
            }
            (p.pid, owner.pid)
        })
        .collect()
}

/// Junta los procesos por app (con sus ayudantes, ver [`owners`]) y calcula
/// el % de CPU contra la muestra anterior. `shown` son los procesos que
/// tienen una ventana visible.
pub fn group(
    procs: &[Proc],
    shown: &HashSet<u32>,
    previous: &HashMap<u32, u64>,
    elapsed: Option<Duration>,
    cores: usize,
    descriptions: &mut HashMap<String, Option<String>>,
) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let owners = owners(procs, shown);
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    // Tiempo de CPU disponible en el intervalo (en unidades de 100 ns).
    let budget = elapsed.map(|e| e.as_nanos() as f64 / 100.0 * cores.max(1) as f64);
    for p in procs {
        // La app es la del dueño (Steam, no su WebHelper).
        let o = owners
            .get(&p.pid)
            .and_then(|o| by_pid.get(o))
            .copied()
            .unwrap_or(p);
        let key = o.path.as_deref().unwrap_or(&o.exe).to_lowercase();
        let i = *index.entry(key.clone()).or_insert_with(|| {
            let name = o
                .path
                .as_deref()
                .and_then(|path| sample::description(path, descriptions))
                .unwrap_or_else(|| stem(&o.exe));
            groups.push(Group {
                key,
                name,
                exe: o.exe.clone(),
                path: o.path.clone(),
                pids: Vec::new(),
                memory: 0,
                cpu: None,
                background: !is_system(o.path.as_deref()),
            });
            groups.len() - 1
        });
        let g = &mut groups[i];
        if shown.contains(&p.pid) {
            g.background = false;
        }
        g.pids.push(p.pid);
        g.memory += p.memory.unwrap_or(0);
        if let (Some(budget), Some(now), Some(before)) = (budget, p.cpu_time, previous.get(&p.pid))
        {
            let used = now.saturating_sub(*before) as f64;
            *g.cpu.get_or_insert(0.0) += (used / budget * 100.0) as f32;
        }
    }
    // El dueño va primero: al forzar el cierre se termina antes que sus
    // ayudantes (si no, alcanza a abrirlos de nuevo).
    for g in &mut groups {
        g.pids.sort_by_key(|pid| owners.get(pid) != Some(pid));
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.memory));
    groups
}

/// "brave.exe" → "brave".
fn stem(exe: &str) -> String {
    exe.strip_suffix(".exe")
        .or_else(|| exe.strip_suffix(".EXE"))
        .unwrap_or(exe)
        .to_string()
}

/// 1 288 490 188 → "1,2 GB" (ES) / "1.2 GB" (EN); 52 428 800 → "50 MB".
pub fn format_memory(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{} GB", i18n::format_decimal(mb / 1024.0, 1))
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{} MB", i18n::format_decimal(mb, 1))
    }
}

#[derive(Default)]
struct Sample {
    groups: Vec<Group>,
    taken: Option<Instant>,
    /// Tiempo de CPU de cada proceso en la muestra anterior.
    cpu_times: HashMap<u32, u64>,
}

pub struct ProcessesProvider {
    sample: Sample,
    descriptions: HashMap<String, Option<String>>,
    cores: usize,
    /// "Forzar cierre" que espera confirmación: (app, desde cuándo).
    pending: Option<(String, Instant)>,
    fuzzy: vermar_core::Fuzzy,
}

impl Default for ProcessesProvider {
    fn default() -> Self {
        Self {
            sample: Sample::default(),
            descriptions: HashMap::new(),
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            pending: None,
            fuzzy: vermar_core::Fuzzy::new(),
        }
    }
}

impl ProcessesProvider {
    /// Vuelve a medir si la muestra tiene más de un segundo.
    fn refresh(&mut self) {
        if self.sample.taken.is_some_and(|t| t.elapsed() < FRESH_FOR) {
            return;
        }
        let procs = sample::list();
        let now = Instant::now();
        let elapsed = self.sample.taken.map(|t| now - t);
        let shown = sample::pids_with_windows();
        let groups = group(
            &procs,
            &shown,
            &self.sample.cpu_times,
            elapsed,
            self.cores,
            &mut self.descriptions,
        );
        self.sample = Sample {
            groups,
            taken: Some(now),
            cpu_times: procs
                .iter()
                .filter_map(|p| p.cpu_time.map(|t| (p.pid, t)))
                .collect(),
        };
    }

    fn item(g: &Group) -> ResultItem {
        let mut detail = Vec::new();
        if g.background {
            detail.push(t("En segundo plano", "Background").to_string());
        }
        if g.pids.len() > 1 {
            if i18n::is_en() {
                detail.push(format!("{} processes", g.pids.len()));
            } else {
                detail.push(format!("{} procesos", g.pids.len()));
            }
        }
        let mem = format_memory(g.memory);
        let mut high = mem.ends_with("GB");
        let mut metrics = vec![mem];
        if let Some(cpu) = g.cpu {
            if cpu >= 20.0 {
                high = true;
            }
            let formatted = format_cpu(cpu);
            if formatted != "0" {
                metrics.push(if i18n::is_en() {
                    format!("{formatted}%")
                } else {
                    format!("{formatted} %")
                });
            }
        }
        let pids = g
            .pids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let mut item = ResultItem::new(
            format!("proc:{}", g.key),
            g.name.clone(),
            Action::Custom(CLOSE),
        )
        .subtitle(detail.join(" · "))
        .badge(metrics.join(" · "), if high { "warn" } else { "" })
        .kind(t("Proceso", "Process"))
        .primary_label(t("Cerrar", "Close"))
        .primary_style(ActionStyle::danger("close", 0))
        .no_usage()
        .icon(match &g.path {
            Some(path) => Icon::File {
                path: path.clone(),
                folder: false,
            },
            None => Icon::Builtin("app"),
        })
        .extra_styled(
            t("Forzar cierre", "Force Quit"),
            Action::Custom(FORCE),
            ActionStyle::danger("trash", 3),
        );
        if let Some(path) = &g.path {
            item = item
                .extra_styled(
                    t("Mostrar en la carpeta", "Show in Folder"),
                    Action::Custom(REVEAL),
                    ActionStyle::new("folder", 2),
                )
                .extra_styled(
                    t("Copiar ruta", "Copy Path"),
                    Action::Copy(path.clone()),
                    ActionStyle::new("clipboard", 1),
                );
        }
        item.extra_styled(
            t("Copiar PID", "Copy PID"),
            Action::Copy(pids),
            ActionStyle::new("clipboard", 1),
        )
    }

    /// ¿Ya se pidió cerrar esta app hace poco (y falta confirmar o forzar)?
    fn is_pending(&self, key: &str) -> bool {
        matches!(&self.pending, Some((k, t)) if k == key && t.elapsed() < CONFIRM_WINDOW)
    }

    /// Termina todos los procesos de la app (primero el principal).
    fn force(&mut self, g: &Group) -> Result<Outcome, String> {
        self.pending = None;
        let (done, denied) = sample::terminate(&g.pids);
        self.sample.taken = None;
        match (done, denied) {
            (_, 0) => Ok(Outcome::Refresh(if i18n::is_en() {
                format!("\"{}\" closed", g.name)
            } else {
                format!("«{}» se cerró", g.name)
            })),
            (0, _) => Err(if i18n::is_en() {
                format!(
                    "couldn't close \"{}\": requires administrator privileges",
                    g.name
                )
            } else {
                format!(
                    "no se pudo cerrar «{}»: necesita permisos de administrador",
                    g.name
                )
            }),
            (d, n) => Err(if i18n::is_en() {
                format!(
                    "closed {d} {} of \"{}\", but {n} {} administrator privileges",
                    if d == 1 { "process" } else { "processes" },
                    g.name,
                    if n == 1 { "requires" } else { "require" },
                )
            } else {
                format!(
                    "se cerraron {d} procesos de «{}», pero {n} necesitan permisos de administrador",
                    g.name
                )
            }),
        }
    }

    fn find(&self, item: &ResultItem) -> Option<&Group> {
        let key = item.key.strip_prefix("proc:")?;
        self.sample.groups.iter().find(|g| g.key == key)
    }

    fn info(title: &str, subtitle: &str) -> ResultItem {
        ResultItem::new("processes:info", title, Action::Custom(NOTHING))
            .subtitle(subtitle)
            .icon(Icon::Builtin("info"))
            .kind(t("Procesos", "Processes"))
            .no_usage()
            .score(score::TOP)
    }
}

/// Programas de Windows mismo (en la carpeta de Windows): nunca se marcan
/// "en segundo plano" ni se les pide cerrar por sus ventanas ocultas.
fn is_system(path: Option<&str>) -> bool {
    let Some(path) = path else {
        // Sin ruta suele ser un proceso protegido del sistema.
        return true;
    };
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let (path, windir) = (path.to_lowercase(), windir.to_lowercase());
    path.strip_prefix(windir.trim_end_matches('\\'))
        .is_some_and(|rest| rest.starts_with('\\'))
}

/// 0,04 → "0"; 3,26 → "3,3" (ES) / "3.3" (EN); 12,6 → "13".
fn format_cpu(cpu: f32) -> String {
    if cpu < 0.05 {
        "0".into()
    } else if cpu < 10.0 {
        i18n::format_decimal(cpu as f64, 1)
    } else {
        format!("{cpu:.0}")
    }
}

/// El comando "Cerrar procesos" (escribe `k ` en la barra).
fn open_item() -> ResultItem {
    ResultItem::new(
        "processes:open",
        t("Cerrar procesos", "Kill Process"),
        Action::Custom(OPEN_MODE),
    )
    .alt_title(t("Kill Process", "Cerrar procesos"))
    .icon(Icon::Builtin("process"))
    .command()
    .primary_label(t("Abrir", "Open"))
    .primary_icon("app")
}

fn filter_of(raw: &str) -> Option<&str> {
    strip_prefix(raw, LONG_PREFIX).or_else(|| strip_prefix(raw, PREFIX))
}

impl Provider for ProcessesProvider {
    fn name(&self) -> &'static str {
        "processes"
    }

    fn claims(&self, raw: &str) -> bool {
        filter_of(raw).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        let Some(filter) = filter_of(query.raw) else {
            if !query.text.is_empty()
                && let Some(s) = query.fuzzy.best_score([
                    "Cerrar procesos",
                    "Kill Process",
                    "kill process close processes task manager force quit matar tarea administrador de tareas forzar cierre",
                ])
            {
                out.push(
                    open_item()
                        .subtitle(t("Cierra apps abiertas", "Close running apps"))
                        .score(score::FUZZY_BASE + s),
                );
            }
            return;
        };
        self.refresh();
        if self.sample.groups.is_empty() {
            out.push(Self::info(
                t(
                    "No se pudo leer la lista de procesos",
                    "Couldn't read process list",
                ),
                "",
            ));
            return;
        }
        self.fuzzy.set_query(filter);
        for g in &self.sample.groups {
            // Sin filtro: de la que más memoria usa a la que menos. Con filtro:
            // primero lo que mejor coincide.
            let mb = (g.memory / 1_048_576).min(900_000) as u32;
            let s = if filter.is_empty() {
                score::TOP + mb
            } else {
                let Some(s) = self.fuzzy.best_score([g.name.as_str(), g.exe.as_str()]) else {
                    continue;
                };
                score::TOP + s * 1000 + mb.min(999)
            };
            out.push(Self::item(g).score(s));
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.push(open_item().subtitle(t("Sistema", "System")));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        (key == "processes:open").then(|| open_item().subtitle(t("Sistema", "System")))
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            OPEN_MODE => return Ok(Outcome::SetQuery(format!("{PREFIX} "))),
            NOTHING => return Ok(Outcome::Message(String::new())),
            _ => {}
        }
        let Some(g) = self.find(item).cloned() else {
            return Ok(Outcome::Warn(if i18n::is_en() {
                format!("\"{}\" is no longer running", item.title)
            } else {
                format!("«{}» ya no está abierto", item.title)
            }));
        };
        match id {
            CLOSE => {
                // Segundo Enter: la app no hizo caso al pedido (p. ej. Steam
                // cierra su ventana pero se queda en la bandeja). Se fuerza.
                if self.is_pending(&g.key) {
                    return self.force(&g);
                }
                // Primero se le pide que se cierre, sin forzarla: a sus
                // ventanas, o, si vive en la bandeja, a sus ventanas ocultas.
                // Vermar queda abierto: si la app muestra "¿Guardar
                // cambios?", toma el foco y Vermar se oculta solo.
                let asked = sample::close_windows(&g.pids) > 0
                    || (g.background && sample::close_hidden_windows(&g.pids) > 0);
                if !asked {
                    return Ok(Outcome::Warn(
                        t(
                            "Sin ventanas: Ctrl+Enter dos veces para forzar el cierre",
                            "No windows: press Ctrl+Enter twice to force quit",
                        )
                        .into(),
                    ));
                }
                self.sample.taken = None;
                self.pending = Some((g.key.clone(), Instant::now()));
                Ok(Outcome::WarnRefresh(
                    t(
                        "Enter otra vez para forzar el cierre",
                        "Press Enter again to force quit",
                    )
                    .into(),
                ))
            }
            FORCE => {
                if !self.is_pending(&g.key) {
                    self.pending = Some((g.key.clone(), Instant::now()));
                    return Ok(Outcome::Warn(
                        t("Otra vez para forzar el cierre", "Again to force quit").into(),
                    ));
                }
                self.force(&g)
            }
            REVEAL => {
                if let Some(path) = &g.path {
                    vermar_core::os::reveal(path)?;
                }
                Ok(Outcome::Hide)
            }
            _ => Ok(Outcome::Message(String::new())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_de_windows_no_cuenta_como_segundo_plano() {
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        assert!(is_system(None));
        assert!(is_system(Some(&format!(r"{windir}\System32\svchost.exe"))));
        assert!(is_system(Some(&format!(
            r"{}\explorer.exe",
            windir.to_uppercase()
        ))));
        assert!(!is_system(Some(&format!(r"{windir}Apps\x.exe"))));
        assert!(!is_system(Some(r"C:\Program Files\NVIDIA\app.exe")));
    }

    fn proc(pid: u32, exe: &str, path: &str, memory: u64, cpu: u64) -> Proc {
        Proc {
            pid,
            exe: exe.into(),
            path: Some(path.into()),
            memory: Some(memory),
            cpu_time: Some(cpu),
            parent: 0,
            created: Some(pid as u64),
        }
    }

    fn child(pid: u32, parent: u32, exe: &str, path: &str) -> Proc {
        Proc {
            parent,
            ..proc(pid, exe, path, 10 << 20, 0)
        }
    }

    #[test]
    fn los_ayudantes_van_con_su_app() {
        let helper = r"C:\Program Files (x86)\Steam\bin\cef\steamwebhelper.exe";
        let webview =
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\msedgewebview2.exe";
        let procs = [
            proc(
                100,
                "steam.exe",
                r"C:\Program Files (x86)\Steam\steam.exe",
                0,
                0,
            ),
            child(110, 100, "steamwebhelper.exe", helper),
            child(111, 110, "steamwebhelper.exe", helper),
            proc(
                200,
                "OneDrive.exe",
                r"C:\Users\x\AppData\Local\Microsoft\OneDrive\OneDrive.exe",
                0,
                0,
            ),
            child(210, 200, "msedgewebview2.exe", webview),
            child(211, 210, "msedgewebview2.exe", webview),
            // Abierto desde Steam pero en otra carpeta: es otra app.
            child(120, 100, "node.exe", r"C:\Tools\node\node.exe"),
            // Con ventana propia: siempre es su propia app.
            child(
                130,
                100,
                "game.exe",
                r"C:\Program Files (x86)\Steam\steamapps\game.exe",
            ),
            // El padre "arrancó después" que el hijo: es otro proceso con el
            // número reciclado, así que no se junta.
            Proc {
                created: Some(1),
                ..child(300, 100, "steamwebhelper.exe", helper)
            },
        ];
        let shown = HashSet::from([130]);
        let groups = group(
            &procs,
            &shown,
            &HashMap::new(),
            None,
            1,
            &mut HashMap::new(),
        );
        let of = |pid: u32| groups.iter().find(|g| g.pids.contains(&pid)).unwrap();
        assert_eq!(of(110).pids, [100, 110, 111], "el principal primero");
        assert_eq!(of(110).exe, "steam.exe");
        assert_eq!(of(211).pids, [200, 210, 211]);
        assert!(of(100).background && of(200).background);
        assert_eq!(of(120).pids, [120]);
        assert_eq!(of(130).pids, [130]);
        assert!(!of(130).background);
        assert_eq!(of(300).pids, [300]);
    }

    #[test]
    fn carpetas_demasiado_generales_no_cuentan() {
        assert_eq!(app_folder(r"C:\Program Files\x.exe"), None);
        assert_eq!(
            app_folder(r"C:\Program Files (x86)\Steam\steam.exe").as_deref(),
            Some(r"c:\program files (x86)\steam")
        );
    }

    #[test]
    fn junta_los_procesos_de_una_app_y_calcula_la_cpu() {
        let procs = [
            proc(10, "brave.exe", r"C:\B\brave.exe", 300 << 20, 1_000),
            proc(11, "brave.exe", r"C:\B\Brave.exe", 200 << 20, 6_000),
            proc(20, "code.exe", r"C:\C\code.exe", 800 << 20, 0),
        ];
        // Antes: 10 y 11 ya existían; en 1 s con 2 núcleos hay 2e7 unidades.
        let previous = HashMap::from([(10, 0), (11, 1_000)]);
        let mut names = HashMap::new();
        let groups = group(
            &procs,
            &HashSet::new(),
            &previous,
            Some(Duration::from_secs(1)),
            2,
            &mut names,
        );
        assert_eq!(groups.len(), 2);
        // Ordenadas por memoria: code (800 MB) primero.
        assert_eq!(groups[0].exe, "code.exe");
        assert_eq!(groups[1].pids, [10, 11]);
        assert_eq!(groups[1].memory, 500 << 20);
        // (1000 + 5000) / 2e7 = 0,03 %.
        let cpu = groups[1].cpu.unwrap();
        assert!((cpu - 0.03).abs() < 0.001, "{cpu}");
        // code no estaba en la muestra anterior: sin CPU todavía.
        assert_eq!(groups[0].cpu, None);
    }

    #[test]
    fn formatea_memoria_y_cpu() {
        use vermar_core::Lang;

        i18n::with_lang(Lang::Es, || {
            assert_eq!(format_memory(1_288_490_188), "1,2 GB");
            assert_eq!(format_memory(52_428_800), "50 MB");
            assert_eq!(format_memory(5_242_880), "5,0 MB");
            assert_eq!(format_cpu(0.01), "0");
            assert_eq!(format_cpu(3.26), "3,3");
            assert_eq!(format_cpu(12.6), "13");
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(format_memory(1_288_490_188), "1.2 GB");
            assert_eq!(format_memory(52_428_800), "50 MB");
            assert_eq!(format_memory(5_242_880), "5.0 MB");
            assert_eq!(format_cpu(0.01), "0");
            assert_eq!(format_cpu(3.26), "3.3");
            assert_eq!(format_cpu(12.6), "13");
        });
    }

    #[test]
    fn items_y_badge_en_ambos_idiomas() {
        use vermar_core::Lang;

        let heavy = Group {
            key: r"c:\b\brave.exe".into(),
            name: "Brave".into(),
            exe: "brave.exe".into(),
            path: Some(r"C:\B\brave.exe".into()),
            pids: vec![10, 11],
            memory: 1_288_490_188,
            cpu: Some(3.26),
            background: true,
        };
        let light = Group {
            key: "notepad.exe".into(),
            name: "Notepad".into(),
            exe: "notepad.exe".into(),
            path: None,
            pids: vec![42],
            memory: 52_428_800,
            cpu: Some(0.01),
            background: false,
        };
        let hot_cpu = Group {
            cpu: Some(25.0),
            ..light.clone()
        };

        i18n::with_lang(Lang::Es, || {
            let cmd = open_item();
            assert_eq!(cmd.title, "Cerrar procesos");
            assert_eq!(cmd.alt_title.as_deref(), Some("Kill Process"));
            assert!(cmd.is_command);
            assert_eq!(cmd.kind, "Comando");
            assert_eq!(cmd.primary_style, ActionStyle::icon("app"));

            let item = ProcessesProvider::item(&heavy);
            assert_eq!(item.subtitle, "En segundo plano · 2 procesos");
            assert_eq!(item.badge.as_deref(), Some("1,2 GB · 3,3 %"));
            assert_eq!(item.badge_tone, "warn");
            assert_eq!(item.kind, "Proceso");
            assert_eq!(item.primary_label, Some("Cerrar"));
            assert_eq!(item.primary_style, ActionStyle::danger("close", 0));
            assert_eq!(item.extra_actions.len(), 4);
            assert_eq!(item.extra_actions[0].label, "Forzar cierre");
            assert_eq!(item.extra_actions[0].style, ActionStyle::danger("trash", 3));
            assert_eq!(item.extra_actions[1].label, "Mostrar en la carpeta");
            assert_eq!(item.extra_actions[1].style, ActionStyle::new("folder", 2));
            assert_eq!(item.extra_actions[2].label, "Copiar ruta");
            assert_eq!(
                item.extra_actions[2].style,
                ActionStyle::new("clipboard", 1)
            );
            assert_eq!(item.extra_actions[3].label, "Copiar PID");
            assert_eq!(
                item.extra_actions[3].style,
                ActionStyle::new("clipboard", 1)
            );

            let quiet = ProcessesProvider::item(&light);
            assert_eq!(quiet.subtitle, "");
            assert_eq!(quiet.badge.as_deref(), Some("50 MB"));
            assert_eq!(quiet.badge_tone, "");

            let hot = ProcessesProvider::item(&hot_cpu);
            assert_eq!(hot.badge.as_deref(), Some("50 MB · 25 %"));
            assert_eq!(hot.badge_tone, "warn");
        });

        i18n::with_lang(Lang::En, || {
            let cmd = open_item();
            assert_eq!(cmd.title, "Kill Process");
            assert_eq!(cmd.alt_title.as_deref(), Some("Cerrar procesos"));
            assert!(cmd.is_command);
            assert_eq!(cmd.kind, "Command");
            assert_eq!(cmd.primary_label, Some("Open"));
            assert_eq!(cmd.primary_style, ActionStyle::icon("app"));

            let item = ProcessesProvider::item(&heavy);
            assert_eq!(item.subtitle, "Background · 2 processes");
            assert_eq!(item.badge.as_deref(), Some("1.2 GB · 3.3%"));
            assert_eq!(item.badge_tone, "warn");
            assert_eq!(item.kind, "Process");
            assert_eq!(item.primary_label, Some("Close"));
            assert_eq!(item.primary_style, ActionStyle::danger("close", 0));
            assert_eq!(item.extra_actions[0].label, "Force Quit");
            assert_eq!(item.extra_actions[1].label, "Show in Folder");
            assert_eq!(item.extra_actions[2].label, "Copy Path");
            assert_eq!(item.extra_actions[3].label, "Copy PID");

            let hot = ProcessesProvider::item(&hot_cpu);
            assert_eq!(hot.badge.as_deref(), Some("50 MB · 25%"));
            assert_eq!(hot.badge_tone, "warn");
        });
    }

    #[test]
    fn el_prefijo_es_k_o_kill() {
        let p = ProcessesProvider::default();
        assert!(p.claims("k "));
        assert!(p.claims("kill brave"));
        assert!(!p.claims("k"));
        assert!(!p.claims("kilo"));
    }
}
