//! Lo mismo que `ready/power.rs`, para Linux. Los hilos y el programa se
//! quedan con la prioridad normal.

/// (tiempo ocioso, tiempo total) de la CPU desde que arrancó el PC.
pub fn times() -> Option<(u64, u64)> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let values: Vec<u64> = stat
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .filter_map(|n| n.parse().ok())
        .collect();
    // El cuarto es el ocioso, y el quinto, el que espera al disco. Los dos
    // últimos ya están contados en los primeros.
    let idle = values.get(3)? + values.get(4)?;
    Some((idle, values.iter().take(8).sum()))
}

pub fn boost(_on: bool) {}
pub fn prefetch_exe() {}
pub fn set_background_thread() {}
pub fn no_power_throttling() {}
