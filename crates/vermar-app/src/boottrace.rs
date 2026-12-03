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
//! Un hilo "perro guardián" le manda un ping al bucle de eventos cada
//! `TICK`; si el ping tarda en atenderse, la interfaz está bloqueada y se
//! anota la tarea que había marcado el hilo de la interfaz con `doing`.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Cuánto tiempo se vigila desde que arranca el proceso.
const WATCH_FOR: Duration = Duration::from_secs(5 * 60);
const TICK: Duration = Duration::from_millis(100);
/// A partir de cuánto se considera "bloqueada" la interfaz.
const STALL: Duration = Duration::from_millis(300);

static START: OnceLock<Instant> = OnceLock::new();
static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
/// Lo que está haciendo ahora el hilo de la interfaz.
static DOING: Mutex<&'static str> = Mutex::new("arranque");
/// Último ping respondido (ms desde START); `u64::MAX` = hay uno pendiente.
static PONG: AtomicU64 = AtomicU64::new(0);
static LOOP_STARTED: AtomicBool = AtomicBool::new(false);

fn since_start() -> Duration {
    START.get().map(|s| s.elapsed()).unwrap_or_default()
}

fn active() -> bool {
    since_start() < WATCH_FOR
}

/// Milisegundos desde que arrancó Windows.
fn uptime_ms() -> u64 {
    // SAFETY: solo lee un contador del sistema.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

fn write(line: &str) {
    let mut f = FILE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = f.as_mut() {
        let _ = writeln!(
            f,
            "[windows +{:>6.1} s | vermar +{:>7.0} ms] {line}",
            uptime_ms() as f64 / 1000.0,
            since_start().as_secs_f64() * 1000.0
        );
    }
}

/// Abre el registro. Va lo primero en `main`.
pub fn init() {
    let _ = START.set(Instant::now());
    if let Some(dir) = crate::config::cache_dir() {
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(f) = std::fs::File::create(dir.join("arranque.log")) {
            *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
        }
    }
    mark(&format!(
        "inicio (v{}, {})",
        env!("CARGO_PKG_VERSION"),
        std::env::args().skip(1).collect::<Vec<_>>().join(" ")
    ));
}

/// Anota un paso del arranque (o un evento: atajo, apertura…).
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
