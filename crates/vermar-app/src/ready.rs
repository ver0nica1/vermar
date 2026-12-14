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
//! instante y el PC ya no está saturado, durante un rato seguido. Mientras
//! tanto la tecla Windows sigue abriendo Inicio, como siempre.
//!
//! Si Vermar se abre a mano (o con "Recargar Vermar") el PC suele estar
//! tranquilo y esto pasa en un segundo.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetSystemTimes;

/// Cada cuánto se mide.
const SAMPLE: Duration = Duration::from_millis(250);
/// Mediciones tranquilas seguidas que hacen falta (1,5 s).
const CALM_SAMPLES: u32 = 6;
/// La interfaz tiene que contestar en menos que esto…
const MAX_UI_DELAY: Duration = Duration::from_millis(40);
/// …y el PC tiene que estar usando menos de esta parte de la CPU.
const MAX_CPU_BUSY: f64 = 0.70;
/// Si el PC nunca se calma (algo usa la CPU sin parar), se anuncia igual.
const GIVE_UP_AFTER: Duration = Duration::from_secs(60);

/// Espera (en otro hilo) a que la interfaz y el PC estén tranquilos y
/// entonces llama a `then` en el hilo de la interfaz.
pub fn when_calm(then: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("ready".into())
        .spawn(move || {
            let waited = wait_for_calm();
            crate::boottrace::mark(&format!(
                "PC tranquilo después de {:.1} s",
                waited.as_secs_f64()
            ));
            let _ = slint::invoke_from_event_loop(then);
        });
    if let Err(e) = spawned {
        // Sin hilo no se puede medir: se anuncia ya.
        crate::boottrace::mark(&format!("ready: {e}"));
    }
}

fn wait_for_calm() -> Duration {
    let start = Instant::now();
    let mut calm = 0;
    let mut cpu = CpuMeter::new();
    while calm < CALM_SAMPLES && start.elapsed() < GIVE_UP_AFTER {
        let ui = ui_delay();
        std::thread::sleep(SAMPLE.saturating_sub(ui));
        let busy = cpu.busy();
        if ui < MAX_UI_DELAY && busy < MAX_CPU_BUSY {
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
struct CpuMeter {
    last: Option<(u64, u64)>,
}

impl CpuMeter {
    fn new() -> Self {
        Self { last: times() }
    }

    fn busy(&mut self) -> f64 {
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

/// (tiempo ocioso, tiempo total) de la CPU desde que arrancó Windows.
fn times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: solo lee contadores del sistema en variables nuestras.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let value = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // El tiempo de núcleo ya incluye el ocioso.
    Some((value(idle), value(kernel) + value(user)))
}

/// Pide a Windows que no "frene" a Vermar para ahorrar energía. Windows
/// baja la velocidad de los procesos que no tienen una ventana a la vista, y
/// Vermar pasa casi todo el tiempo así; justo cuando lo abres tiene que
/// responder al instante. Mientras espera no usa la CPU, así que no gasta más.
pub fn no_power_throttling() {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: le pasa a Windows una estructura nuestra, con su tamaño.
    let _ = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
}
