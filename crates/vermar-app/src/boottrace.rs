//! Registro del arranque: para saber qué traba a Vermar al encender el PC.
//!
//! Durante los primeros minutos de vida del proceso escribe en
//! `arranque.log` (carpeta de caché, se reescribe en cada inicio):
//!
//! - cuánto pasó desde que Windows arrancó y desde que arrancó Vermar en
//!   cada paso del inicio (`mark`);
//! - cada vez que el hilo de la interfaz deja de responder más de
//!   `STALL`, cuánto duró y qué estaba haciendo en ese momento (`doing`).
//!
//! Todas las líneas se encolan en memoria y las escribe un hilo propio de baja
//! prioridad: así el registro nunca bloquea ni al hilo de la interfaz ni al
//! gancho del teclado aunque el disco esté saturado al encender el PC.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Cuánto tiempo se vigila desde que arranca el proceso.
const WATCH_FOR: Duration = Duration::from_secs(5 * 60);
const TICK: Duration = Duration::from_millis(100);
/// A partir de cuánto se considera "bloqueada" la interfaz.
const STALL: Duration = Duration::from_millis(300);

static START: OnceLock<Instant> = OnceLock::new();
static TX: OnceLock<Sender<Entry>> = OnceLock::new();
/// Lo que está haciendo ahora el hilo de la interfaz.
static DOING: Mutex<&'static str> = Mutex::new("arranque");
/// Último ping respondido (ms desde START); `u64::MAX` = hay uno pendiente.
static PONG: AtomicU64 = AtomicU64::new(0);
static LOOP_STARTED: AtomicBool = AtomicBool::new(false);

struct Entry {
    uptime_ms: u64,
    since_ms: f64,
    line: String,
}

fn since_start() -> Duration {
    START.get().map(|s| s.elapsed()).unwrap_or_default()
}

fn active() -> bool {
    since_start() < WATCH_FOR
}

/// Milisegundos desde que arrancó el PC.
#[cfg(not(windows))]
fn uptime_ms() -> u64 {
    std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok())
        .map_or(0, |secs| (secs * 1000.0) as u64)
}

/// Milisegundos desde que arrancó Windows.
#[cfg(windows)]
fn uptime_ms() -> u64 {
    // SAFETY: solo lee un contador del sistema.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// CPU que ha usado Vermar (todos sus hilos). Si un paso tarda mucho y esto
/// casi no sube, Vermar no estaba trabajando: estaba esperando su turno de
/// CPU o al disco.
#[cfg(windows)]
fn own_cpu_ms() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut t = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut t;
    // SAFETY: solo lee contadores de este proceso en variables nuestras.
    if unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) }.is_err() {
        return 0.0;
    }
    let ticks = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    (ticks(kernel) + ticks(user)) as f64 / 10_000.0
}

#[cfg(not(windows))]
fn own_cpu_ms() -> f64 {
    // SAFETY: `t` es una estructura de números: en cero es válida, y solo se
    // escribe en ella.
    unsafe {
        let mut t: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t);
        t.tv_sec as f64 * 1000.0 + t.tv_nsec as f64 / 1_000_000.0
    }
}

fn write(line: &str) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Entry {
            uptime_ms: uptime_ms(),
            since_ms: since_start().as_secs_f64() * 1000.0,
            line: line.to_string(),
        });
    }
}

/// Abre el registro. Va lo primero en `main`.
pub fn init() {
    let _ = START.set(Instant::now());
    let (tx, rx) = mpsc::channel::<Entry>();
    if TX.set(tx).is_ok() {
        let dir = crate::config::cache_dir();
        let _ = std::thread::Builder::new()
            .name("boottrace-io".into())
            .spawn(move || {
                crate::ready::set_background_thread();
                let mut file = dir.and_then(|dir| {
                    let _ = std::fs::create_dir_all(&dir);
                    // El del inicio anterior se guarda, para poder comparar.
                    let log = dir.join("arranque.log");
                    let _ = std::fs::rename(&log, dir.join("arranque-anterior.log"));
                    std::fs::File::create(log).ok()
                });
                let mut cpu = crate::ready::CpuMeter::new();
                while let Ok(entry) = rx.recv() {
                    if let Some(f) = file.as_mut() {
                        let _ = writeln!(
                            f,
                            "[windows +{:>6.1} s | vermar +{:>7.0} ms | CPU propia {:>6.0} ms | PC {:>3.0} %] {}",
                            entry.uptime_ms as f64 / 1000.0,
                            entry.since_ms,
                            own_cpu_ms(),
                            cpu.busy() * 100.0,
                            entry.line
                        );
                    }
                }
            });
    }
    mark(&format!(
        "inicio (v{}, {})",
        env!("CARGO_PKG_VERSION"),
        std::env::args().skip(1).collect::<Vec<_>>().join(" ")
    ));
}

/// Anota un paso del arranque (o un evento: atajo, apertura…). Nunca bloquea.
pub fn mark(what: &str) {
    if active() {
        write(what);
    }
}

/// Marca lo que hace el hilo de la interfaz desde ahora (para saber qué la
/// bloqueaba si se traba). Devuelve lo anterior, para restaurarlo.
pub fn doing(what: &'static str) -> &'static str {
    std::mem::replace(&mut *DOING.lock().unwrap_or_else(|e| e.into_inner()), what)
}

fn current() -> &'static str {
    *DOING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Arranca el perro guardián. Se llama justo antes del bucle de eventos.
pub fn watch_event_loop() {
    mark("bucle de eventos: empieza");
    PONG.store(since_start().as_millis() as u64, Ordering::Relaxed);
    let _ = std::thread::Builder::new()
        .name("boottrace".into())
        .spawn(|| {
            // Para cada bloqueo: cuándo empezó y qué tareas se vieron mientras duró.
            let mut stall: Option<(Duration, Vec<&'static str>)> = None;
            let mut sent_at = Duration::ZERO;
            while active() {
                std::thread::sleep(TICK);
                let now = since_start();
                let pending = PONG.load(Ordering::Relaxed) == u64::MAX;
                if !pending {
                    if let Some((began, seen)) = stall.take() {
                        write(&format!(
                            "INTERFAZ BLOQUEADA {:.0} ms (desde +{:.0} ms) haciendo: {}",
                            (now - began).as_secs_f64() * 1000.0,
                            began.as_secs_f64() * 1000.0,
                            seen.join(" → ")
                        ));
                    }
                    if !LOOP_STARTED.swap(true, Ordering::Relaxed) {
                        write("bucle de eventos: responde");
                    }
                    PONG.store(u64::MAX, Ordering::Relaxed);
                    sent_at = now;
                    let posted = slint::invoke_from_event_loop(|| {
                        PONG.store(since_start().as_millis() as u64, Ordering::Relaxed);
                    });
                    if posted.is_err() {
                        return; // el bucle ya terminó
                    }
                    continue;
                }
                if now - sent_at < STALL {
                    continue;
                }
                let doing = current();
                let (_, seen) = stall.get_or_insert_with(|| (sent_at, Vec::new()));
                if seen.last() != Some(&doing) {
                    seen.push(doing);
                }
            }
            write("fin del registro de arranque");
        });
}
