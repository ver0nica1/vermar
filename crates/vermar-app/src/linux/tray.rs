//! Lo mismo que `tray.rs`, para Linux: todavía no hay ícono ni avisos.

use std::sync::Mutex;

use crate::win::single::Message;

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

static SINK: Mutex<Option<Box<dyn Fn(TrayEvent) + Send>>> = Mutex::new(None);

pub fn spawn(_visible: bool, sink: impl Fn(TrayEvent) + Send + 'static) {
    *SINK.lock().unwrap() = Some(Box::new(sink));
    // Lo que se pidió cuando todavía no había quién lo atendiera.
    if let Some(event) = PENDING.lock().unwrap().take() {
        emit(event);
    }
}

static PENDING: Mutex<Option<TrayEvent>> = Mutex::new(None);

fn emit(event: TrayEvent) {
    match &*SINK.lock().unwrap() {
        Some(sink) => sink(event),
        None => *PENDING.lock().unwrap() = Some(event),
    }
}

/// Lo que pide otra copia de Vermar (ver `single.rs`).
pub fn on_message(message: Message) {
    match message {
        Message::Settings => emit(TrayEvent::Settings),
        _ => emit(TrayEvent::Open),
    }
}

pub fn notify(_title: &str, _body: &str) {}

pub fn request_settings() {
    crate::win::single::send(&Message::Settings);
}

pub fn set_visible(_visible: bool) {}
pub fn remove() {}
