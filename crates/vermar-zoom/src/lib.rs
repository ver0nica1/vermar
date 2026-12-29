//! Zoom: entrar a una reunión con el enlace o el número, sin iniciar sesión
//! en Vermar, y guardar con un nombre las que se repiten.
//!
//! - **Entrar a una reunión** pide el enlace, la invitación o el número.
//! - Un enlace de Zoom pegado en la búsqueda normal también ofrece entrar.
//! - `zoom ` lista las guardadas y los comandos; en la búsqueda normal las
//!   guardadas salen por su nombre.
//! - Empezar, programar y ver las próximas abren la página de Zoom, que ya
//!   tiene la sesión del navegador.
//!
//! Con la app de Zoom instalada se entra directo en ella; sin ella, con la
//! página de Zoom en el navegador.

use std::path::PathBuf;

use vermar_core::{
    Action, ActionStyle, Confirm, INPUT_BREAK, Icon, Input, Outcome, Provider, Query, ResultItem,
    i18n, score, strip_prefix, t,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

mod meeting;

pub use meeting::Meeting;

pub const PREFIX: &str = "zoom";
/// Las páginas de Zoom: si no hay sesión en el navegador, él la pide.
const START_URL: &str = "https://zoom.us/start/videomeeting";
const SCHEDULE_URL: &str = "https://zoom.us/meeting/schedule";
const UPCOMING_URL: &str = "https://zoom.us/meeting";

const JOIN: u32 = 0;
const SAVE: u32 = 1;
const OPEN_MODE: u32 = 2;
const DELETE: u32 = 3;
const NOTHING: u32 = 4;

/// Cómo empieza la clave de una reunión (guardada o recién escrita).
const MEETING_KEY: &str = "zoom:meeting:";

/// Una reunión guardada con un nombre.
#[derive(Debug, Clone, PartialEq)]
struct Saved {
    name: String,
    meeting: Meeting,
}

pub struct ZoomProvider {
    /// Dónde se guardan (cifradas: los enlaces llevan el código).
    file: Option<PathBuf>,
    /// `None` mientras no se hayan leído.
    saved: Option<Vec<Saved>>,
    /// ¿Está instalada la app de Zoom?
    has_app: bool,
}

/// ¿Hay un programa que abra los enlaces `zoommtg://`?
fn app_installed() -> bool {
    let mut key = HKEY::default();
    // SAFETY: solo se abre para saber si existe, y se cierra enseguida.
    unsafe {
        let found = RegOpenKeyExW(
            HKEY_CLASSES_ROOT,
            w!(r"zoommtg\shell\open\command"),
            None,
            KEY_READ,
            &mut key,
        ) == ERROR_SUCCESS;
        if found {
            let _ = RegCloseKey(key);
        }
        found
    }
}

fn open(url: &str) -> Result<(), String> {
    // SAFETY: ShellExecuteW copia los textos que recibe.
    let result = unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL)
    };
    // Por compatibilidad histórica, un valor <= 32 significa error.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(t("no se pudo abrir Zoom", "couldn't open Zoom").to_string())
    }
}

fn not_a_meeting() -> String {
    t(
        "Eso no es una reunión de Zoom: pega el enlace o el número (9 a 11 cifras)",
        "That's not a Zoom meeting: paste the link or the number (9 to 11 digits)",
    )
    .to_string()
}

/// Un comando: su clave, sus nombres (es, en) y otras palabras para encontrarlo.
struct Command {
    key: &'static str,
    es: &'static str,
    en: &'static str,
    words: &'static str,
}

const COMMANDS: &[Command] = &[
    Command {
        key: "zoom:join",
        es: "Entrar a una reunión",
        en: "Join Meeting",
        words: "zoom unirse reunion videollamada join meeting call",
    },
    Command {
        key: "zoom:start",
        es: "Empezar una reunión",
        en: "Start Meeting",
        words: "zoom nueva iniciar crear reunion videollamada start new meeting call",
    },
    Command {
        key: "zoom:schedule",
        es: "Programar una reunión",
        en: "Schedule Meeting",
        words: "zoom agendar reunion schedule meeting",
    },
    Command {
        key: "zoom:upcoming",
        es: "Próximas reuniones",
        en: "Upcoming Meetings",
        words: "zoom mis reuniones agenda upcoming meetings",
    },
    Command {
        key: "zoom:open",
        es: "Reuniones guardadas",
        en: "Saved Meetings",
        words: "zoom mis reuniones guardadas saved meetings",
    },
    Command {
        key: "zoom:save",
        es: "Guardar una reunión",
        en: "Save Meeting",
        words: "zoom agregar reunion save add meeting",
    },
];

fn input(hint: &str) -> Input {
    Input {
        hint: hint.into(),
        required: true,
        ..Default::default()
    }
}

fn link_hint() -> &'static str {
    t("Enlace o número", "Link or number")
}

impl Command {
    fn item(&self) -> ResultItem {
        let (action, label, icon) = match self.key {
            "zoom:join" => (Action::Custom(JOIN), t("Entrar", "Join"), "app"),
            "zoom:save" => (Action::Custom(SAVE), t("Guardar", "Save"), "plus"),
            "zoom:open" => (Action::Custom(OPEN_MODE), t("Abrir", "Open"), "library"),
            "zoom:start" => (Action::Open(START_URL.into()), t("Empezar", "Start"), "external"),
            "zoom:schedule" => (
                Action::Open(SCHEDULE_URL.into()),
                t("Programar", "Schedule"),
                "external",
            ),
            _ => (Action::Open(UPCOMING_URL.into()), t("Abrir", "Open"), "external"),
        };
        let mut item = ResultItem::new(self.key, t(self.es, self.en), action)
            .alt_title(t(self.en, self.es))
            .subtitle("Zoom")
            .icon(Icon::Builtin("zoom"))
            .command()
            .primary_label(label)
            .primary_icon(icon);
        item.inputs = match self.key {
            "zoom:join" => vec![input(link_hint())],
            "zoom:save" => vec![input(t("Nombre", "Name")), input(link_hint())],
            _ => Vec::new(),
        };
        item
    }
}

impl ZoomProvider {
    /// `file`: dónde se guardan las reuniones (se lee al usarlo por primera vez).
    pub fn new(file: Option<PathBuf>) -> Self {
        Self {
            file,
            saved: None,
            has_app: app_installed(),
        }
    }

    fn saved(&mut self) -> &mut Vec<Saved> {
        let file = &self.file;
        self.saved.get_or_insert_with(|| {
            let text = file.as_deref().and_then(vermar_secret::read);
            text.unwrap_or_default()
                .lines()
                .filter_map(|line| {
                    let (name, link) = line.split_once('\t')?;
                    Some(Saved {
                        name: name.to_string(),
                        meeting: meeting::find_link(link)?,
                    })
                })
                .collect()
        })
    }

    /// Deja `list` como las guardadas. Si no se pudo escribir, no cambia nada.
    fn store(&mut self, list: Vec<Saved>) -> Result<(), String> {
        if let Some(file) = &self.file {
            let text: String = list
                .iter()
                .map(|s| format!("{}\t{}\n", s.name, s.meeting.link()))
                .collect();
            vermar_secret::write(file, &text)?;
        }
        self.saved = Some(list);
        Ok(())
    }

    /// Guarda (o cambia, si ya había una con ese nombre) y deja la lista en
    /// orden alfabético.
    fn save(&mut self, name: &str, meeting: Meeting) -> Result<String, String> {
        // Un solo renglón, sin tabuladores: así va en el archivo.
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(t("Falta el nombre", "The name is missing").to_string());
        }
        let mut list = self.saved().clone();
        list.retain(|s| s.name.to_lowercase() != name.to_lowercase());
        list.push(Saved {
            name: name.clone(),
            meeting,
        });
        list.sort_by_key(|s| s.name.to_lowercase());
        self.store(list)?;
        Ok(name)
    }

    fn join_url(&self, meeting: &Meeting) -> String {
        self.has_app
            .then(|| meeting.app_link())
            .flatten()
            .unwrap_or_else(|| meeting.link())
    }

    fn meeting_item(&self, key: String, title: String, meeting: &Meeting) -> ResultItem {
        let mut item = ResultItem::new(key, title, Action::Open(self.join_url(meeting)))
            .icon(Icon::Builtin("zoom"))
            .kind(t("Reunión", "Meeting"))
            .primary_label(t("Entrar", "Join"))
            .primary_icon("app");
        if let Some(link) = meeting.browser_link() {
            item = item.extra_styled(
                t("Entrar desde el navegador", "Join from Browser"),
                Action::Open(link),
                ActionStyle::new("web", 0),
            );
        }
        item.extra_styled(
            t("Copiar enlace", "Copy Link"),
            Action::Copy(meeting.link()),
            ActionStyle::new("clipboard", 1),
        )
    }

    /// La que se acaba de escribir o pegar.
    fn typed_item(&self, meeting: &Meeting) -> ResultItem {
        self.meeting_item(
            format!("{MEETING_KEY}typed"),
            t("Entrar a la reunión", "Join meeting").to_string(),
            meeting,
        )
        .subtitle(meeting.label())
        .no_usage()
        .score(score::TOP)
    }

    fn saved_item(&self, saved: &Saved) -> ResultItem {
        self.meeting_item(
            format!("{MEETING_KEY}{}", saved.name.to_lowercase()),
            saved.name.clone(),
            &saved.meeting,
        )
        .subtitle(saved.meeting.label())
        .extra_styled(
            t("Borrar", "Delete"),
            Action::Custom(DELETE),
            ActionStyle::danger("trash", 2),
        )
    }
}

impl Provider for ZoomProvider {
    fn name(&self) -> &'static str {
        "zoom"
    }

    fn claims(&self, raw: &str) -> bool {
        strip_prefix(raw, PREFIX).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if let Some(filter) = strip_prefix(query.raw, PREFIX) {
            return self.query_mode(filter, out);
        }
        if query.text.is_empty() {
            return;
        }
        if let Some(meeting) = meeting::parse_in_search(query.text) {
            out.push(self.typed_item(&meeting));
        }
        for command in COMMANDS {
            if let Some(s) = query.fuzzy.best_score([command.es, command.en, command.words]) {
                out.push(command.item().score(score::FUZZY_BASE + s));
            }
        }
        for saved in self.saved().clone() {
            if let Some(s) = query.fuzzy.score(&saved.name) {
                out.push(self.saved_item(&saved).score(score::FUZZY_BASE + s));
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(COMMANDS.iter().map(Command::item));
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if let Some(name) = key.strip_prefix(MEETING_KEY) {
            let saved = self
                .saved()
                .iter()
                .find(|s| s.name.to_lowercase() == name)?
                .clone();
            return Some(self.saved_item(&saved));
        }
        COMMANDS.iter().find(|c| c.key == key).map(Command::item)
    }

    /// Sin su casilla (con un atajo de teclado, por ejemplo): la lista, donde
    /// se puede pegar el enlace.
    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        match id {
            NOTHING => Ok(Outcome::Message(String::new())),
            DELETE => Ok(Outcome::Confirm(Confirm {
                title: t("Borrar reunión", "Delete Meeting").into(),
                message: if i18n::is_en() {
                    format!("Delete “{}” from your saved meetings?", item.title)
                } else {
                    format!("¿Borrar «{}» de tus reuniones guardadas?", item.title)
                },
                button: t("Borrar", "Delete").into(),
                icon: "zoom",
            })),
            _ => Ok(Outcome::SetQuery(format!("{PREFIX} "))),
        }
    }

    fn run_argument(&mut self, _item: &ResultItem, id: u32, text: &str) -> Result<Outcome, String> {
        if id == SAVE {
            let (name, link) = text.split_once(INPUT_BREAK).unwrap_or((text, ""));
            let meeting = meeting::parse(link).ok_or_else(not_a_meeting)?;
            let name = self.save(name, meeting)?;
            return Ok(Outcome::Refresh(if i18n::is_en() {
                format!("Saved “{name}”")
            } else {
                format!("Guardada: «{name}»")
            }));
        }
        let meeting = meeting::parse(text).ok_or_else(not_a_meeting)?;
        open(&self.join_url(&meeting))?;
        Ok(Outcome::Hide)
    }

    fn run_confirmed(&mut self, item: &ResultItem, _id: u32) -> Result<Outcome, String> {
        let mut list = self.saved().clone();
        list.retain(|s| s.name != item.title);
        self.store(list)?;
        Ok(Outcome::Refresh(
            t("Reunión borrada", "Meeting deleted").into(),
        ))
    }

    fn on_show(&mut self) {
        // Por si se instaló o se quitó la app.
        self.has_app = app_installed();
    }
}

impl ZoomProvider {
    /// La vista `zoom `: lo pegado, las guardadas y los comandos.
    fn query_mode(&mut self, filter: &str, out: &mut Vec<ResultItem>) {
        if let Some(meeting) = meeting::parse(filter) {
            out.push(self.typed_item(&meeting));
            return;
        }
        let mut fuzzy = vermar_core::Fuzzy::new();
        fuzzy.set_query(filter);
        let mut rank = |texts: [&str; 3]| {
            if filter.is_empty() {
                Some(0)
            } else {
                fuzzy.best_score(texts)
            }
        };
        let start = out.len();
        let saved = self.saved().clone();
        let count = saved.len() as u32;
        // Sin filtro, en el orden en que están; con filtro, lo que mejor coincide.
        for (i, s) in saved.iter().enumerate() {
            if let Some(points) = rank([&s.name, "", ""]) {
                out.push(
                    self.saved_item(s)
                        .section(t("Guardadas", "Saved"))
                        .score(score::TOP + 500_000 + points * 100 + count - i as u32),
                );
            }
        }
        for (i, command) in COMMANDS.iter().enumerate() {
            // Este ya es la lista de guardadas.
            if command.key == "zoom:open" {
                continue;
            }
            if let Some(points) = rank([command.es, command.en, command.words]) {
                out.push(
                    command
                        .item()
                        .section(t("Comandos", "Commands"))
                        .score(score::TOP + points * 100 + (COMMANDS.len() - i) as u32),
                );
            }
        }
        if out.len() == start {
            out.push(
                ResultItem::new(
                    "zoom:info",
                    t("No hay reuniones con ese nombre", "No meetings with that name"),
                    Action::Custom(NOTHING),
                )
                .subtitle(t(
                    "Pega el enlace o el número para entrar",
                    "Paste the link or number to join",
                ))
                .icon(Icon::Builtin("info"))
                .no_usage()
                .score(score::TOP),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vermar_core::{Fuzzy, Lang};

    const LINK: &str = "https://us02web.zoom.us/j/12345678901?pwd=abc.1";

    fn provider() -> ZoomProvider {
        ZoomProvider {
            file: None,
            saved: Some(Vec::new()),
            has_app: false,
        }
    }

    fn run(p: &mut ZoomProvider, raw: &str) -> Vec<ResultItem> {
        let mut fuzzy = Fuzzy::new();
        fuzzy.set_query(raw.trim());
        let mut out = Vec::new();
        p.query(
            &mut Query {
                text: raw.trim(),
                raw,
                fuzzy: &mut fuzzy,
            },
            &mut out,
        );
        out.sort_by_key(|r| std::cmp::Reverse(r.score));
        out
    }

    fn save(p: &mut ZoomProvider, name: &str, link: &str) -> Result<Outcome, String> {
        let item = COMMANDS.iter().find(|c| c.key == "zoom:save").unwrap().item();
        p.run_argument(&item, SAVE, &format!("{name}{INPUT_BREAK}{link}"))
    }

    #[test]
    fn pegar_el_enlace() {
        let mut p = provider();
        for raw in [LINK.to_string(), format!("zoom {LINK}")] {
            let first = &run(&mut p, &raw)[0];
            assert_eq!(first.action, Action::Open(LINK.into()));
            assert_eq!(first.subtitle, "123 4567 8901");
            assert!(!first.track_usage);
        }
        // Con la app instalada, directo en ella.
        p.has_app = true;
        assert_eq!(
            run(&mut p, LINK)[0].action,
            Action::Open(
                "zoommtg://us02web.zoom.us/join?action=join&confno=12345678901&pwd=abc.1".into()
            )
        );
        // Un número suelto solo cuenta después de `zoom `.
        assert!(run(&mut p, "12345678901").is_empty());
        assert_eq!(run(&mut p, "zoom 12345678901").len(), 1);
    }

    #[test]
    fn guardar_buscar_y_borrar() {
        i18n::with_lang(Lang::Es, || {
            let mut p = provider();
            assert_eq!(
                save(&mut p, " Clase  de inglés ", LINK),
                Ok(Outcome::Refresh("Guardada: «Clase de inglés»".into()))
            );
            save(&mut p, "Amigos", "123 456 7890").unwrap();
            assert!(save(&mut p, "Mala", "hola").is_err());
            assert!(save(&mut p, "  ", LINK).is_err());

            // `zoom `: primero las guardadas, en orden, y luego los comandos.
            let titles: Vec<String> = run(&mut p, "zoom ").into_iter().map(|r| r.title).collect();
            assert_eq!(
                titles[..3],
                ["Amigos", "Clase de inglés", "Entrar a una reunión"]
            );
            // Por su nombre en la búsqueda normal, sin tilde.
            let found = run(&mut p, "clase de ingles");
            assert_eq!(found[0].title, "Clase de inglés");
            // La clave no lleva el código de la reunión.
            assert_eq!(found[0].key, "zoom:meeting:clase de inglés");
            assert_eq!(p.resolve(&found[0].key).unwrap().title, "Clase de inglés");

            // El mismo nombre la cambia, no la repite.
            save(&mut p, "AMIGOS", LINK).unwrap();
            assert_eq!(p.saved().len(), 2);

            // Borrar pregunta antes.
            let item = p.resolve("zoom:meeting:amigos").unwrap();
            assert!(matches!(p.run_custom(&item, DELETE), Ok(Outcome::Confirm(_))));
            assert_eq!(p.saved().len(), 2);
            p.run_confirmed(&item, DELETE).unwrap();
            assert_eq!(p.saved().len(), 1);
        });
    }

    #[test]
    fn quedan_cifradas_en_el_disco() {
        let dir = std::env::temp_dir().join(format!("vermar-zoom-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("zoom");
        let mut p = ZoomProvider::new(Some(file.clone()));
        save(&mut p, "Clase", LINK).unwrap();
        let raw = std::fs::read(&file).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("zoom.us"));
        let mut again = ZoomProvider::new(Some(file));
        assert_eq!(again.saved(), p.saved());
        assert_eq!(again.saved().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn comandos_en_los_dos_idiomas() {
        let mut p = provider();
        i18n::with_lang(Lang::Es, || {
            assert_eq!(run(&mut p, "entrar a una reunion")[0].key, "zoom:join");
            let item = p.resolve("zoom:join").unwrap();
            assert_eq!(item.inputs[0].hint, "Enlace o número");
            // Con un atajo de teclado no hay casilla: se abre la lista.
            assert_eq!(
                p.run_custom(&item, JOIN),
                Ok(Outcome::SetQuery("zoom ".into()))
            );
            assert!(p.run_argument(&item, JOIN, "hola").is_err());
        });
        i18n::with_lang(Lang::En, || {
            assert_eq!(run(&mut p, "join meeting")[0].title, "Join Meeting");
            assert_eq!(run(&mut p, "zoom xyzw")[0].key, "zoom:info");
        });
    }
}
