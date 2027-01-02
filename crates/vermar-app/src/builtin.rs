//! Comandos de Vermar mismo: configuración, notas, iniciar con Windows y salir.

use vermar_core::{Action, ActionStyle, Icon, Outcome, Provider, Query, ResultItem, score, t};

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
        let autostart_on = autostart::cached_enabled();
        let (autostart_es, autostart_en) = if autostart_on {
            if cfg!(windows) {
                ("Quitar inicio con Windows", "Disable Launch at Login")
            } else {
                ("Quitar inicio con el sistema", "Disable Launch at Login")
            }
        } else if cfg!(windows) {
            ("Iniciar Vermar con Windows", "Launch Vermar at Login")
        } else {
            ("Iniciar Vermar con el sistema", "Launch Vermar at Login")
        };
        [
            (
                ResultItem::new("vermar:notes", t("Notas", "Notes"), Action::Custom(NOTES))
                    .alt_title(t("Notes", "Notas"))
                    .subtitle(t("Notas flotantes en Markdown", "Floating Markdown notes"))
                    .primary_label(t("Abrir", "Open"))
                    .primary_icon("app")
                    .icon(Icon::Builtin("note")),
                "notas notes apuntes nota markdown",
            ),
            (
                ResultItem::new(
                    "vermar:notes-new",
                    t("Nueva nota", "New Note"),
                    Action::Custom(NOTES_NEW),
                )
                .alt_title(t("New Note", "Nueva nota"))
                .subtitle(t("Empieza una nota en blanco", "Start a blank note"))
                .primary_label(t("Crear", "Create"))
                .primary_icon("plus")
                .icon(Icon::Builtin("note")),
                "nueva nota crear new note apunte",
            ),
            (
                ResultItem::new(
                    "vermar:notes-search",
                    t("Buscar notas", "Search Notes"),
                    Action::Custom(NOTES_SEARCH),
                )
                .alt_title(t("Search Notes", "Buscar notas"))
                .subtitle(t("Abre tus notas", "Browse your notes"))
                .primary_label(t("Abrir", "Open"))
                .primary_icon("app")
                .icon(Icon::Builtin("note")),
                "buscar notas search notes browse lista",
            ),
            (
                ResultItem::new(
                    "vermar:config",
                    t("Ajustes de Vermar", "Vermar Settings"),
                    Action::Custom(SETTINGS),
                )
                .alt_title(t("Vermar Settings", "Ajustes de Vermar"))
                .subtitle(t("Configura Vermar", "Configure Vermar"))
                .primary_label(t("Abrir", "Open"))
                .primary_icon("sliders")
                .icon(Icon::Builtin("sliders")),
                "vermar configuracion settings preferencias opciones",
            ),
            (
                ResultItem::new(
                    "vermar:autostart",
                    t(autostart_es, autostart_en),
                    Action::Custom(AUTOSTART),
                )
                .alt_title(t(autostart_en, autostart_es))
                .subtitle(if cfg!(windows) {
                    t("Abrir al iniciar Windows", "Open when Windows starts")
                } else {
                    t("Abrir al iniciar sesión", "Open when you log in")
                })
                .primary_label(t("Cambiar", "Toggle"))
                .primary_icon("switch")
                .icon(Icon::Builtin("vermar")),
                "vermar startup arranque inicio automatico autostart login",
            ),
            (
                ResultItem::new(
                    "vermar:quit",
                    t("Salir de Vermar", "Quit Vermar"),
                    Action::Custom(QUIT),
                )
                .alt_title(t("Quit Vermar", "Salir de Vermar"))
                .subtitle(t("Cierra Vermar", "Close Vermar"))
                .primary_style(ActionStyle::danger("close", 3))
                .icon(Icon::Builtin("close")),
                "vermar quit exit cerrar salir",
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
            let alt = item.alt_title.as_deref().unwrap_or("");
            if let Some(s) = query.fuzzy.best_score([item.title.as_str(), alt, keywords]) {
                out.push(item.command().score(score::FUZZY_BASE + s));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(
            self.items()
                .into_iter()
                .map(|(item, _)| item.subtitle("Vermar").command()),
        );
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if !key.starts_with("vermar:") {
            return None;
        }
        self.items()
            .into_iter()
            .map(|(item, _)| item.subtitle("Vermar").command())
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
                        t(
                            "Listo: Vermar arrancará al iniciar sesión",
                            "Done: Vermar will launch at login",
                        )
                    } else {
                        t(
                            "Listo: Vermar ya no arrancará al iniciar sesión",
                            "Done: Vermar will no longer launch at login",
                        )
                    }
                    .into(),
                ))
            }
            _ => Ok(Outcome::Hide),
        }
    }
}
