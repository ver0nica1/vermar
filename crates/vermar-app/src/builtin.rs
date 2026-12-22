//! Comandos de Vermar mismo: configuración, notas, iniciar con Windows y salir.

use vermar_core::{Action, Icon, Outcome, Provider, Query, ResultItem, score};

use crate::autostart;

const QUIT: u32 = 0;
const SETTINGS: u32 = 1;
const AUTOSTART: u32 = 2;
const NOTES: u32 = 3;
const NOTES_NEW: u32 = 4;
const NOTES_SEARCH: u32 = 5;

pub struct BuiltinProvider;

impl BuiltinProvider {
    /// Los comandos con sus palabras clave para buscar.
    fn items(&self) -> [(ResultItem, &'static str); 6] {
        let autostart_title = if autostart::cached_enabled() {
            "Desactivar inicio con Windows"
        } else {
            "Iniciar Vermar con Windows"
        };
        [
            (
                ResultItem::new("vermar:notes", "Notas", Action::Custom(NOTES))
                    .subtitle("Notas flotantes en Markdown")
                    .primary_label("Abrir")
                    .icon(Icon::Builtin("note")),
                "notas notes apuntes nota markdown",
            ),
            (
                ResultItem::new("vermar:notes-new", "Nueva nota", Action::Custom(NOTES_NEW))
                    .subtitle("Empieza una nota en blanco")
                    .primary_label("Crear")
                    .icon(Icon::Builtin("note")),
                "nueva nota crear new note apunte",
            ),
            (
                ResultItem::new(
                    "vermar:notes-search",
                    "Buscar notas",
                    Action::Custom(NOTES_SEARCH),
                )
                .subtitle("Abre tus notas")
                .primary_label("Abrir")
                .icon(Icon::Builtin("note")),
                "buscar notas search notes browse lista",
            ),
            (
                ResultItem::new(
                    "vermar:config",
                    "Ajustes de Vermar",
                    Action::Custom(SETTINGS),
                )
                .subtitle("Configura Vermar")
                .primary_label("Abrir")
                .icon(Icon::Builtin("sliders")),
                "vermar configuracion settings preferencias opciones",
            ),
            (
                ResultItem::new(
                    "vermar:autostart",
                    autostart_title,
                    Action::Custom(AUTOSTART),
                )
                .subtitle("Abrir al iniciar Windows")
                .primary_label("Cambiar")
                .icon(Icon::Builtin("vermar")),
                "vermar startup arranque inicio automatico",
            ),
            (
                ResultItem::new("vermar:quit", "Salir de Vermar", Action::Custom(QUIT))
                    .subtitle("Cierra Vermar")
                    .icon(Icon::Builtin("close")),
                "vermar quit exit cerrar",
            ),
        ]
    }
}

impl Provider for BuiltinProvider {
    fn name(&self) -> &'static str {
        "vermar"
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if query.text.is_empty() {
            return;
        }
        for (item, keywords) in self.items() {
            if let Some(s) = query.fuzzy.best_score([item.title.as_str(), keywords]) {
                out.push(item.kind("Comando").score(score::FUZZY_BASE + s));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(
            self.items()
                .into_iter()
                .map(|(item, _)| item.subtitle("Vermar").kind("Comando")),
        );
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if !key.starts_with("vermar:") {
            return None;
        }
        self.items()
            .into_iter()
            .map(|(item, _)| item.subtitle("Vermar").kind("Comando"))
            .find(|i| i.key == key)
    }

    fn run_custom(&mut self, _item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            QUIT => {
                let _ = slint::quit_event_loop();
                Ok(Outcome::Hide)
            }
            SETTINGS => {
                // Después de soltar el motor (que está ejecutando este comando).
                slint::Timer::single_shot(std::time::Duration::ZERO, crate::settings::open);
                Ok(Outcome::Hide)
            }
            // Como los ajustes: se abren después de soltar el motor.
            NOTES => {
                slint::Timer::single_shot(std::time::Duration::ZERO, crate::notes::toggle);
                Ok(Outcome::Hide)
            }
            NOTES_NEW => {
                slint::Timer::single_shot(std::time::Duration::ZERO, || {
                    crate::notes::open(crate::notes::Mode::New)
                });
                Ok(Outcome::Hide)
            }
            NOTES_SEARCH => {
                slint::Timer::single_shot(std::time::Duration::ZERO, || {
                    crate::notes::open(crate::notes::Mode::Browse)
                });
                Ok(Outcome::Hide)
            }
            AUTOSTART => {
                let on = !autostart::cached_enabled();
                crate::live::save(|doc| crate::config::set(doc, None, "start_at_login", on))?;
                Ok(Outcome::Message(
                    if on {
                        "Listo: Vermar arrancará al iniciar sesión"
                    } else {
                        "Listo: Vermar ya no arrancará al iniciar sesión"
                    }
                    .into(),
                ))
            }
            _ => Ok(Outcome::Hide),
        }
    }
}
