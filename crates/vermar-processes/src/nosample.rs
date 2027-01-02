//! En los sistemas donde Vermar todavía no sabe leer los procesos: las mismas
//! funciones que `sample.rs`, que no encuentran ninguno.

use std::collections::{HashMap, HashSet};

use crate::Proc;

pub fn list() -> Vec<Proc> {
    Vec::new()
}

pub fn description(_path: &str, _cache: &mut HashMap<String, Option<String>>) -> Option<String> {
    None
}

pub fn close_windows(_pids: &[u32]) -> usize {
    0
}

pub fn pids_with_windows() -> HashSet<u32> {
    HashSet::new()
}

pub fn close_hidden_windows(_pids: &[u32]) -> usize {
    0
}

pub fn terminate(_pids: &[u32]) -> (usize, usize) {
    (0, 0)
}
