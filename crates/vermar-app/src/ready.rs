//! ¿Cuándo está Vermar "listo" después de arrancar?
//!
//! Al encender el PC, Windows y las demás apps que arrancan con él tienen la
//! CPU y el disco ocupados durante un buen rato: en ese tiempo todo lo que
//! hace Vermar tarda muchísimo más (abrir, dibujar, buscar…). Si Vermar se
//! anuncia apenas arranca (el ícono de la bandeja, la tecla Windows), se
//! abre, pero se traba y lo que escribes llega tarde.
//!
//! Por eso, como Raycast, Vermar se prepara sin que se note y recién se
//! anuncia cuando de verdad puede responder: cuando la interfaz contesta al
//! instante durante un rato seguido. Mientras tanto la tecla Windows sigue
//! abriendo Inicio, como siempre.
//!
//! No se espera a que el PC entero se calme: con la prioridad alta del
//! arranque (ver [`boost`]) Vermar responde aunque lo demás siga cargando, y
//! esperar a los otros programas lo hacía aparecer mucho más tarde.
//!
//! Si Vermar se abre a mano (o con "Recargar Vermar") el PC suele estar
//! tranquilo y esto pasa en un segundo.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[cfg_attr(not(windows), path = "linux/power.rs")]
mod power;

use power::times;
pub use power::{boost, no_power_throttling, prefetch_exe, set_background_thread};

/// Cada cuánto se mide.
const SAMPLE: Duration = Duration::from_millis(200);
/// Mediciones tranquilas seguidas que hacen falta (0,4 s).
const CALM_SAMPLES: u32 = 2;
/// La interfaz tiene que contestar en menos que esto.
const MAX_UI_DELAY: Duration = Duration::from_millis(40);
/// Cuánto se espera como máximo al paquete de íconos antes de anunciar igual.
const MAX_PREPARED_WAIT: Duration = Duration::from_secs(3);
/// Si nunca contesta así de rápido, se anuncia igual.
const GIVE_UP_AFTER: Duration = Duration::from_secs(10);

/// Espera (en otro hilo) a que la interfaz responda al instante y a que
/// `prepared` sea `true` (lo que hay que tener en memoria, como los íconos), y
/// entonces llama a `then` en el hilo de la interfaz.
pub fn when_calm(prepared: Arc<AtomicBool>, then: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("ready".into())
        .spawn(move || {
            let waited = wait_for_calm(&prepared);
            crate::boottrace::mark(&format!(
                "la interfaz responde bien después de {:.1} s",
                waited.as_secs_f64()
            ));
            let _ = slint::invoke_from_event_loop(then);
        });
    if let Err(e) = spawned {
        // Sin hilo no se puede medir: se anuncia ya.
        crate::boottrace::mark(&format!("ready: {e}"));
    }
}

fn wait_for_calm(prepared: &AtomicBool) -> Duration {
    let start = Instant::now();
    let mut calm = 0;
    while calm < CALM_SAMPLES && start.elapsed() < GIVE_UP_AFTER {
        let ui = ui_delay();
        std::thread::sleep(SAMPLE.saturating_sub(ui));
        let ready = prepared.load(Ordering::Acquire) || start.elapsed() >= MAX_PREPARED_WAIT;
        if ui < MAX_UI_DELAY && ready {
            calm += 1;
        } else {
            calm = 0;
        }
    }
    start.elapsed()
}

/// Cuánto tarda el bucle de eventos en atender un pedido (o `SAMPLE` si no
/// alcanza a atenderlo en ese tiempo).
fn ui_delay() -> Duration {
    let (tx, rx) = mpsc::channel();
    let sent = Instant::now();
    if slint::invoke_from_event_loop(move || {
        let _ = tx.send(());
    })
    .is_err()
    {
        return Duration::ZERO;
    }
    match rx.recv_timeout(SAMPLE) {
        Ok(()) => sent.elapsed(),
        Err(_) => SAMPLE,
    }
}

/// Qué parte de la CPU (de todos los núcleos) se usó entre una medición y
/// la siguiente.
pub struct CpuMeter {
    last: Option<(u64, u64)>,
}

impl CpuMeter {
    pub fn new() -> Self {
        Self { last: times() }
    }

    pub fn busy(&mut self) -> f64 {
        let now = times();
        let result = match (self.last, now) {
            (Some((idle0, total0)), Some((idle1, total1))) if total1 > total0 => {
                let idle = idle1.saturating_sub(idle0) as f64;
                let total = (total1 - total0) as f64;
                (1.0 - idle / total).clamp(0.0, 1.0)
            }
            // Sin datos: no se frena por esto.
            _ => 0.0,
        };
        self.last = now;
        result
    }
}
