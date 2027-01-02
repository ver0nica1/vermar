//! Lo mismo que `tray.rs`, para Linux: todavía no hay ícono ni avisos.

/// Lo que el usuario eligió en el ícono o su menú.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub enum TrayEvent {
    /// Clic derecho en este punto de la pantalla: mostrar el menú.
    Menu(i32, i32),
    Open,
    Settings,
    ScriptsFolder,
    Quit,
    /// Abrir una herramienta con este comando.
    Tool(&'static str),
    /// Submenú "Colores": la lupa, copiar uno guardado o ver los favoritos.
    PickColor,
    CopyColor(u32),
    FavoriteColors,
    /// Una opción del submenú "Spotify".
    Spotify(u32),
}

pub fn spawn(_visible: bool, _sink: impl Fn(TrayEvent) + Send + 'static) {}
pub fn notify(_title: &str, _body: &str) {}
pub fn request_settings() {}
pub fn set_visible(_visible: bool) {}
pub fn remove() {}
