//! En los sistemas donde Vermar todavía no sabe qué archivo está elegido.

use super::Progress;

pub(crate) fn desktop_in_front() -> bool {
    false
}

pub(super) fn run(_desktop: bool) -> Progress {
    Progress::NoSelection
}
