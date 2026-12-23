//! Propagación en vivo del idioma activo a todas las ventanas de Slint.

/// Actualiza el global `I18n` de una ventana de Slint (cada ventana tiene su
/// propia instancia, igual que `Theme`).
macro_rules! apply {
    ($component:expr) => {{
        use slint::ComponentHandle as _;
        $component
            .global::<crate::I18n>()
            .set_en(vermar_core::i18n::is_en());
    }};
}
pub(crate) use apply;
