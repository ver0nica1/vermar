//! Extensiones hechas para Raycast, dentro de Vermar.
//!
//! Cada extensión instalada (`%LOCALAPPDATA%\vermar\extensions\<nombre>`)
//! pone sus comandos en la búsqueda. Al abrir uno, el puente de Node
//! (`bridge/host.js`) lo corre tal como viene y manda lo que muestra (una
//! lista con sus secciones, íconos y acciones); aquí eso se vuelve filas de
//! Vermar, y lo que hace el usuario (elegir una acción, escribir, elegir en
//! el selector de arriba) vuelve a la extensión.

pub mod catalog;
pub mod downloads;
pub mod images;
pub mod installer;
pub mod login;
pub mod manifest;
pub mod metadata;
pub mod page;
pub mod preferences;
mod session;
pub mod tree;

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use vermar_core::{
    Action, ActionStyle, Fuzzy, Icon, Outcome, Provider, Query, ResultItem, i18n, score, t,
};

pub use manifest::{Command, Extension, Mode};
pub use session::bridge_dir;
use session::Session;
use tree::Node;

/// Prefijo escondido de la vista de una extensión: la app busca
/// `"extview <texto>"` y aquí salen las filas de la vista abierta.
pub const VIEW_PREFIX: &str = "extview";

/// Lo que la app hace por la extensión ([`Outcome::App`]).
pub mod app {
    /// Se abrió un comando con vista: entrar a ella.
    pub const OPEN: &str = "ext:open";
    /// Se abrió un comando sin vista: la ventana se va y el comando sigue.
    pub const RUN: &str = "ext:run";
    /// Al comando le faltan opciones obligatorias: abrir su página de Ajustes
    /// (ver [`ExtensionsControl::take_setup`](super::ExtensionsControl::take_setup)).
    pub const SETUP: &str = "ext:setup";
    /// Una acción que ya se le avisó a la extensión: no hay nada que hacer.
    pub const IDLE: &str = "ext:idle";
}

const OPEN_COMMAND: u32 = u32::MAX;

/// Un aviso o pedido de la extensión para la app.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    Toast { style: ToastStyle, text: String },
    HideToast,
    /// El aviso flotante abajo de la pantalla; la ventana se va.
    Hud(String),
    Copy(String),
    Paste(String),
    Open(String),
    /// Cerrar la ventana.
    Close,
    ClearSearch,
    /// El comando sin vista terminó.
    Done,
    /// Falló: el mensaje, para mostrarlo.
    Error(String),
    /// La extensión espera una respuesta: contestar con [`ExtensionsControl::reply`].
    Request { id: u64, what: String },
    OpenPreferences,
    /// Terminó de iniciar sesión en el navegador: volver a mostrar su vista.
    SignedIn,
    /// Esta extensión inició o cerró su sesión.
    LoginChanged(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastStyle {
    Success,
    Failure,
    Working,
}

/// Lo que la app necesita para dibujar la vista abierta.
#[derive(Debug, Clone, Default)]
pub struct ViewInfo {
    /// El título (arriba, al lado de la flecha).
    pub title: String,
    pub placeholder: String,
    pub loading: bool,
    /// Las opciones del selector de arriba a la derecha (vacío: no hay).
    pub dropdown: Vec<String>,
    /// La elegida.
    pub dropdown_index: usize,
    /// Cuántas vistas hay encima de la primera (Esc vuelve a la anterior).
    pub depth: usize,
    /// El ícono de la extensión.
    pub icon: Option<String>,
}

type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Inner {
    /// Cambia con cada comando abierto: lo que llegue de uno anterior se ignora.
    generation: u64,
    session: Option<Session>,
    /// La extensión y el comando abiertos.
    current: Option<(Extension, Command)>,
    tree: Option<Node>,
    depth: usize,
    notices: Vec<Notice>,
    changed: bool,
    /// Lo último que se le mandó como texto de búsqueda.
    search_sent: Option<String>,
    /// El texto que la extensión tiene puesto (`searchText`), los que se le
    /// mandaron y todavía no devolvió, y el que puso por su cuenta.
    search_seen: Option<String>,
    search_echoes: Vec<String>,
    search_set: Option<String>,
    waker: Option<Waker>,
    /// La extensión a la que le faltan opciones y cuál es la primera.
    setup: Option<(String, String)>,
}

impl Inner {
    /// Se cerró o se abrió un comando: nada de la búsqueda anterior sirve.
    fn reset_search(&mut self) {
        self.search_sent = None;
        self.search_seen = None;
        self.search_echoes.clear();
        self.search_set = None;
    }

    /// Llegó una vista: ¿su texto de búsqueda es uno de los que se le
    /// mandaron, o lo puso ella?
    fn sync_search(&mut self, other_view: bool) {
        let text = self.tree.as_ref().and_then(|root| root.str("searchText")).map(str::to_string);
        if other_view {
            self.reset_search();
            self.search_sent = text.clone();
            self.search_set = text.clone();
        } else if text != self.search_seen
            && let Some(text) = &text
        {
            match self.search_echoes.iter().position(|sent| sent == text) {
                Some(i) => drop(self.search_echoes.drain(..=i)),
                None => self.search_set = Some(text.clone()),
            }
        }
        self.search_seen = text;
    }
}

/// El lado de la app: abrir comandos, saber qué mostrar y contestarle a la
/// extensión. Se comparte con el proveedor.
#[derive(Clone, Default)]
pub struct ExtensionsControl {
    inner: Arc<Mutex<Inner>>,
    installed: Arc<Mutex<Vec<Extension>>>,
}

impl ExtensionsControl {
    /// Lo que se llama (desde otro hilo) cuando la extensión manda algo.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        let waker: Waker = Arc::new(waker);
        let ready = waker.clone();
        let inner = self.inner.clone();
        images::on_ready(Arc::new(move |_| {
            inner.lock().unwrap().changed = true;
            ready();
        }));
        self.inner.lock().unwrap().waker = Some(waker);
    }

    /// Vuelve a leer las extensiones instaladas.
    pub fn reload(&self) {
        *self.installed.lock().unwrap() = manifest::installed();
    }

    /// El Client ID que Vermar ya conoce para `slug` (ver [`login`]).
    pub fn set_known_client(&self, slug: &str, id: &str) {
        if login::set_known(slug, id) {
            self.reload();
        }
    }

    pub fn installed(&self) -> Vec<Extension> {
        self.installed.lock().unwrap().clone()
    }

    fn command(&self, ext: &str, cmd: &str) -> Option<(Extension, Command)> {
        let list = self.installed.lock().unwrap();
        let ext = list.iter().find(|e| e.name == ext)?;
        let cmd = ext.commands.iter().find(|c| c.name == cmd)?;
        Some((ext.clone(), cmd.clone()))
    }

    /// ¿Le faltan opciones obligatorias a este comando? Si es así, queda
    /// anotado para [`take_setup`](Self::take_setup).
    pub fn needs_setup(&self, ext_name: &str, cmd_name: &str) -> bool {
        let Some((ext, cmd)) = self.command(ext_name, cmd_name) else {
            return false;
        };
        let first = preferences::missing(&ext, &cmd.name)
            .first()
            .map(|p| p.title.clone());
        let missing = first.is_some();
        self.inner.lock().unwrap().setup = first.map(|title| (ext.name, title));
        missing
    }

    /// La extensión que hay que configurar y el nombre de lo primero que falta.
    pub fn take_setup(&self) -> Option<(String, String)> {
        self.inner.lock().unwrap().setup.take()
    }

    /// La extensión del comando abierto.
    pub fn current_extension(&self) -> Option<String> {
        let inner = self.inner.lock().unwrap();
        inner.current.as_ref().map(|(ext, _)| ext.name.clone())
    }

    /// Abre un comando (y cierra el que estaba).
    pub fn open(&self, ext_name: &str, cmd_name: &str) -> Result<Mode, String> {
        let (ext, cmd) = self.command(ext_name, cmd_name).ok_or_else(|| {
            t(
                "Esa extensión ya no está instalada.",
                "That extension is no longer installed.",
            )
            .to_string()
        })?;
        let generation = {
            let mut inner = self.inner.lock().unwrap();
            inner.session = None;
            inner.generation += 1;
            inner.tree = None;
            inner.depth = 0;
            inner.notices.clear();
            inner.reset_search();
            inner.current = Some((ext.clone(), cmd.clone()));
            inner.generation
        };
        let on_line = {
            let inner = self.inner.clone();
            move |message: Value| receive(&inner, generation, message)
        };
        let on_exit = {
            let inner = self.inner.clone();
            move |log: String| exited(&inner, generation, log)
        };
        let session = Session::start(&ext, &cmd.name, on_line, on_exit)?;
        self.inner.lock().unwrap().session = Some(session);
        Ok(cmd.mode)
    }

    /// Cierra el comando abierto.
    pub fn close(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.generation += 1;
        inner.session = None;
        inner.current = None;
        inner.tree = None;
        inner.depth = 0;
        inner.reset_search();
    }

    pub fn is_open(&self) -> bool {
        self.inner.lock().unwrap().current.is_some()
    }

    /// ¿Está abierto un comando de la extensión `slug`?
    pub fn is_open_extension(&self, slug: &str) -> bool {
        self.inner
            .lock()
            .unwrap()
            .current
            .as_ref()
            .is_some_and(|(ext, _)| ext.name == slug)
    }

    /// ¿Cambió la vista desde la última vez?
    pub fn take_changed(&self) -> bool {
        std::mem::take(&mut self.inner.lock().unwrap().changed)
    }

    pub fn take_notices(&self) -> Vec<Notice> {
        std::mem::take(&mut self.inner.lock().unwrap().notices)
    }

    fn send(&self, message: Value) {
        if let Some(session) = self.inner.lock().unwrap().session.as_mut() {
            session.send(&message);
        }
    }

    fn event(&self, node: u64, name: &str, args: Value) {
        self.send(json!({ "t": "event", "node": node, "name": name, "args": args }));
    }

    /// La respuesta a un [`Notice::Request`].
    pub fn reply(&self, id: u64, value: Result<Value, String>) {
        self.send(match value {
            Ok(value) => json!({ "t": "reply", "id": id, "value": value }),
            Err(error) => json!({ "t": "reply", "id": id, "error": error }),
        });
    }

    /// Esc: vuelve a la vista anterior. `false` si ya está en la primera.
    pub fn pop(&self) -> bool {
        if self.inner.lock().unwrap().depth <= 1 {
            return false;
        }
        self.send(json!({ "t": "pop" }));
        true
    }

    /// Se escribió en la búsqueda: si la extensión busca por su cuenta, se le avisa.
    pub fn search(&self, text: &str) {
        let target = {
            let mut inner = self.inner.lock().unwrap();
            let Some(root) = inner.tree.as_ref() else {
                return;
            };
            if !root.listens("onSearchTextChange") || inner.search_sent.as_deref() == Some(text) {
                return;
            }
            let id = root.id;
            let controlled = root.str("searchText").is_some();
            inner.search_sent = Some(text.to_string());
            if controlled {
                inner.search_echoes.push(text.to_string());
            }
            id
        };
        self.event(target, "onSearchTextChange", json!([text]));
    }

    /// El texto que la extensión puso en la búsqueda, si no es el que se
    /// escribió: devolverlo tarde borraría letras.
    pub fn take_search_text(&self) -> Option<String> {
        self.inner.lock().unwrap().search_set.take()
    }

    /// Se eligió la opción `index` del selector de arriba.
    pub fn pick(&self, index: usize) {
        let found = {
            let inner = self.inner.lock().unwrap();
            inner
                .tree
                .as_ref()
                .and_then(|root| root.slot("searchBarAccessory"))
                .and_then(|d| tree::dropdown_items(d).into_iter().nth(index).map(|(_, v)| (d.id, v)))
        };
        if let Some((id, value)) = found {
            self.event(id, "onChange", json!([value]));
        }
    }

    /// Lo que la app necesita para dibujar la vista.
    pub fn view(&self) -> Option<ViewInfo> {
        let inner = self.inner.lock().unwrap();
        let (ext, cmd) = inner.current.as_ref()?;
        let mut info = ViewInfo {
            title: cmd.title.clone(),
            placeholder: t("Buscar…", "Search…").into(),
            loading: inner.tree.is_none(),
            depth: inner.depth,
            icon: cmd
                .icon
                .as_ref()
                .or(ext.icon.as_ref())
                .map(|p| p.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let Some(root) = inner.tree.as_ref() else {
            return Some(info);
        };
        if let Some(title) = root.str("navigationTitle") {
            info.title = title.to_string();
        }
        if let Some(p) = root.str("searchBarPlaceholder") {
            info.placeholder = p.to_string();
        }
        if root.ty == "Detail" {
            // No tiene búsqueda.
            info.placeholder.clear();
        }
        info.loading = root.flag("isLoading");
        if let Some(dropdown) = root.slot("searchBarAccessory") {
            let items = tree::dropdown_items(dropdown);
            let value = dropdown.props.get("value");
            info.dropdown_index = items
                .iter()
                .position(|(_, v)| Some(v) == value)
                .unwrap_or(0);
            info.dropdown = items.into_iter().map(|(t, _)| t).collect();
        }
        Some(info)
    }

    /// Lo que muestra la pantalla de detalle, si la vista es una.
    pub fn page(&self) -> Option<page::Page> {
        let inner = self.inner.lock().unwrap();
        let root = inner.tree.as_ref().filter(|root| root.ty == "Detail")?;
        let (ext, _) = inner.current.as_ref()?;
        Some(page::page(root, &ext.dir.join("assets")))
    }

    /// Las filas de la vista, filtradas por `text` si la extensión no busca
    /// por su cuenta.
    fn rows(&self, text: &str, out: &mut Vec<ResultItem>) {
        let inner = self.inner.lock().unwrap();
        let (Some(root), Some((ext, _))) = (inner.tree.as_ref(), inner.current.as_ref()) else {
            return;
        };
        let assets = ext.dir.join("assets");
        let mut rows = Vec::new();
        match root.ty.as_str() {
            "List" | "Grid" => {
                let filter = !root.listens("onSearchTextChange") || root.flag("filtering");
                let mut fuzzy = Fuzzy::new();
                fuzzy.set_query(text);
                let mut empty = None;
                for child in &root.children {
                    match child.ty.as_str() {
                        "List.Section" | "Grid.Section" => {
                            let section = child.str("title").unwrap_or_default().to_string();
                            for item in &child.children {
                                rows.push((item, section.clone()));
                            }
                        }
                        "List.Item" | "Grid.Item" => rows.push((child, String::new())),
                        "List.EmptyView" | "Grid.EmptyView" => empty = Some(child),
                        _ => {}
                    }
                }
                let typed = text.trim();
                rows.retain(|(item, _)| {
                    if !filter || typed.is_empty() {
                        return true;
                    }
                    let mut hay = vec![item.text("title").unwrap_or_default()];
                    hay.extend(item.text("subtitle"));
                    if let Some(words) = item.props.get("keywords").and_then(Value::as_array) {
                        hay.extend(words.iter().filter_map(tree::text_of));
                    }
                    hay.iter().any(|h| fuzzy.score(h).is_some())
                });
                for (i, (item, section)) in rows.iter().enumerate() {
                    out.push(row(item, section, i, &assets));
                }
                if rows.is_empty()
                    && !root.flag("isLoading")
                    && let Some(empty) = empty
                {
                    let mut r = row(empty, "", 0, &assets);
                    r.subtitle = empty.text("description").unwrap_or_default();
                    out.push(r);
                }
            }
            "Detail" => {
                // Se dibuja aparte ([`ExtensionsControl::page`]): la fila, que
                // no se ve, tiene sus acciones.
                if root.text("markdown").is_none_or(|m| m.is_empty()) && root.flag("isLoading") {
                    return;
                }
                let mut item = ResultItem::new(format!("extrow:{}", root.id), "", Action::Custom(0))
                    .score(score::TOP + 100_000)
                    .no_usage()
                    .icon(Icon::None);
                add_actions(&mut item, root.slot("actions"));
                out.push(item);
            }
            "Form" => out.push(
                ResultItem::new(
                    "extrow:form",
                    t(
                        "Esta extensión usa un formulario",
                        "This extension uses a form",
                    ),
                    Action::Custom(u32::MAX - 1),
                )
                .subtitle(t(
                    "Vermar todavía no puede mostrar formularios de extensiones.",
                    "Vermar doesn't support extension forms yet.",
                ))
                .icon(Icon::Builtin("info"))
                .no_usage()
                .primary_label(""),
            ),
            _ => {}
        }
    }

    /// Se eligió la acción `index` de una fila.
    fn activate(&self, key: &str, index: u32) -> Result<Outcome, String> {
        let Some(id) = key
            .strip_prefix("extrow:")
            .and_then(|rest| rest.split(':').next())
            .and_then(|id| id.parse::<u64>().ok())
        else {
            return Ok(Outcome::App(app::IDLE));
        };
        let target = {
            let inner = self.inner.lock().unwrap();
            let Some(root) = inner.tree.as_ref() else {
                return Ok(Outcome::App(app::IDLE));
            };
            let node = root.find(id).unwrap_or(root);
            let list = tree::actions(node.slot("actions"));
            list.get(index as usize).map(|a| (a.node.id, a.node.ty.clone(), a.node.listens("onAction")))
        };
        match target {
            Some((node, _, true)) => {
                self.event(node, "onAction", json!([]));
                Ok(Outcome::App(app::IDLE))
            }
            Some((_, ty, false)) => Ok(Outcome::Warn(if i18n::is_en() {
                format!("Vermar doesn't support this action yet ({ty}).")
            } else {
                format!("Vermar todavía no sabe hacer esta acción ({ty}).")
            })),
            None => Ok(Outcome::App(app::IDLE)),
        }
    }
}

/// Una fila de la vista.
fn row(item: &Node, section: &str, index: usize, assets: &std::path::Path) -> ResultItem {
    let title = item.text("title").unwrap_or_default();
    let icon_value = item.props.get("icon").or_else(|| item.props.get("content"));
    let (icon, round) = tree::icon(icon_value, assets);
    let (accessory, tag) = tree::accessories(item.props.get("accessories"));
    let mut r = ResultItem::new(format!("extrow:{}", item.id), title, Action::Custom(0))
        .subtitle(item.text("subtitle").unwrap_or_default())
        .score(score::TOP + 100_000 - index as u32)
        .no_usage()
        .icon(icon)
        .round_icon(round)
        .section(section.to_string())
        .accessory(accessory);
    r.tag = tag;
    add_actions(&mut r, item.slot("actions"));
    r
}

/// Las acciones del `ActionPanel`: la primera es Enter y las demás van al
/// panel de Ctrl+K, con sus atajos y submenús.
fn add_actions(item: &mut ResultItem, panel: Option<&Node>) {
    let list = tree::actions(panel);
    let mut actions = list.iter().enumerate().map(|(i, a)| {
        let (label, action) = tree::action_of(a.node, i);
        let style = tree::action_style(a.node, i == 0);
        (
            label,
            action,
            style,
            tree::shortcut(a.node.props.get("shortcut")),
            a.submenu.clone(),
        )
    });
    match actions.next() {
        Some((label, action, style, _, _)) => {
            item.action = action;
            item.primary_label = Some(tree::intern(&label));
            item.primary_style = style;
        }
        None => item.primary_label = Some(""),
    }
    for (label, action, style, shortcut, submenu) in actions {
        item.extra_actions.push(vermar_core::NamedAction {
            label,
            action,
            shortcut,
            submenu: submenu.map(|title| vermar_core::Submenu {
                title,
                shortcut: "",
                style: ActionStyle::new("run", 1),
            }),
            style,
        });
    }
}

/// Un mensaje del puente.
fn receive(inner: &Arc<Mutex<Inner>>, generation: u64, message: Value) {
    let mut guard = inner.lock().unwrap();
    if guard.generation != generation {
        return;
    }
    let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let notice = match message.get("t").and_then(Value::as_str).unwrap_or_default() {
        "render" => {
            guard.tree = message
                .get("root")
                .and_then(|r| serde_json::from_value::<Node>(r.clone()).ok());
            let depth = message.get("depth").and_then(Value::as_u64).unwrap_or(1) as usize;
            let other_view = std::mem::replace(&mut guard.depth, depth) != depth;
            guard.sync_search(other_view);
            guard.changed = true;
            None
        }
        "toast" if message.get("hide").is_some() => Some(Notice::HideToast),
        "toast" => {
            let style = match text("style").as_str() {
                "FAILURE" => ToastStyle::Failure,
                "ANIMATED" => ToastStyle::Working,
                _ => ToastStyle::Success,
            };
            let mut line = text("title");
            let detail = text("message");
            if !detail.is_empty() {
                line = format!("{line}: {detail}");
            }
            Some(Notice::Toast { style, text: line })
        }
        "hud" => Some(Notice::Hud(text("text"))),
        "copy" => Some(Notice::Copy(text("text"))),
        "paste" => Some(Notice::Paste(text("text"))),
        "open" => Some(Notice::Open(text("target"))),
        "close" => Some(Notice::Close),
        "clearSearch" | "popToRoot" => Some(Notice::ClearSearch),
        "done" => Some(Notice::Done),
        "error" => Some(Notice::Error(text("message"))),
        "openPreferences" => Some(Notice::OpenPreferences),
        "signedIn" => Some(Notice::SignedIn),
        "tokens" => {
            let slug = guard.current.as_ref().map(|(ext, _)| ext.name.clone()).unwrap_or_default();
            let before = login::is_signed_in(&slug);
            match login::save_session(&slug, message.get("tokens").unwrap_or(&Value::Null)) {
                Err(e) => Some(Notice::Error(e)),
                // También se renuevan solas: eso no cambia nada a la vista.
                Ok(()) if login::is_signed_in(&slug) == before => None,
                Ok(()) => Some(Notice::LoginChanged(slug)),
            }
        }
        "request" => Some(Notice::Request {
            id: message.get("id").and_then(Value::as_u64).unwrap_or(0),
            what: text("what"),
        }),
        _ => None,
    };
    if let Some(n) = notice {
        guard.notices.push(n);
    }
    let waker = guard.waker.clone();
    drop(guard);
    if let Some(wake) = waker {
        wake();
    }
}

/// El proceso terminó. Si fue antes de mostrar nada y no avisó por qué, se
/// avisa con lo último que escribió.
fn exited(inner: &Arc<Mutex<Inner>>, generation: u64, log: String) {
    let mut guard = inner.lock().unwrap();
    if guard.generation != generation {
        return;
    }
    let reported = guard.notices.iter().any(|n| matches!(n, Notice::Error(_) | Notice::Done));
    let is_view = guard.current.as_ref().is_some_and(|(_, c)| c.mode == Mode::View);
    if !reported && (is_view || !log.is_empty()) {
        let last = log
            .lines()
            .last()
            .unwrap_or_else(|| t("La extensión se cerró.", "The extension exited."))
            .to_string();
        guard.notices.push(Notice::Error(last));
    }
    guard.session = None;
    let waker = guard.waker.clone();
    drop(guard);
    if let Some(wake) = waker {
        wake();
    }
}

/// El proveedor: los comandos de las extensiones en la búsqueda y las filas
/// de la vista abierta.
pub struct ExtensionsProvider {
    control: ExtensionsControl,
}

impl Default for ExtensionsProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtensionsProvider {
    pub fn new() -> Self {
        let control = ExtensionsControl::default();
        control.reload();
        Self { control }
    }

    pub fn control(&self) -> ExtensionsControl {
        self.control.clone()
    }

    fn command_items(&self) -> Vec<ResultItem> {
        let mut out = Vec::new();
        for ext in self.control.installed() {
            for cmd in ext.commands.iter().filter(|c| c.mode != Mode::MenuBar) {
                let icon = cmd
                    .icon
                    .as_ref()
                    .map(|p| Icon::Image(p.to_string_lossy().into_owned()))
                    .unwrap_or(Icon::Builtin("store"));
                let subtitle = if cmd.subtitle.is_empty() { &ext.title } else { &cmd.subtitle };
                out.push(
                    ResultItem::new(
                        format!("ext:{}/{}", ext.name, cmd.name),
                        cmd.title.clone(),
                        Action::Custom(OPEN_COMMAND),
                    )
                    .subtitle(subtitle.clone())
                    // También sale al buscar el nombre de la extensión.
                    .alt_title(ext.title.clone())
                    .command()
                    .icon(icon)
                    .primary_label(t("Abrir comando", "Open Command"))
                    .primary_icon(if cmd.mode == Mode::NoView {
                        "run"
                    } else {
                        "app"
                    }),
                );
            }
        }
        out
    }
}

impl Provider for ExtensionsProvider {
    fn name(&self) -> &'static str {
        "extensions"
    }

    fn claims(&self, raw: &str) -> bool {
        vermar_core::strip_prefix(raw.trim_start(), VIEW_PREFIX).is_some()
    }

    fn query(&mut self, query: &mut Query, out: &mut Vec<ResultItem>) {
        if let Some(rest) = vermar_core::strip_prefix(query.raw.trim_start(), VIEW_PREFIX) {
            return self.control.rows(rest, out);
        }
        for mut item in self.command_items() {
            let ext = item.alt_title.as_deref().unwrap_or_default();
            let hay = format!("{} {} {ext}", item.title, item.subtitle);
            if let Some(s) = query.fuzzy.score(&item.title).or_else(|| query.fuzzy.score(&hay)) {
                item.score = score::FUZZY_BASE + s;
                out.push(item);
            }
        }
    }

    fn commands(&mut self, out: &mut Vec<ResultItem>) {
        out.extend(self.command_items());
    }

    fn resolve(&mut self, key: &str) -> Option<ResultItem> {
        if !key.starts_with("ext:") {
            return None;
        }
        self.command_items().into_iter().find(|i| i.key == key)
    }

    fn run_custom(&mut self, item: &ResultItem, id: u32) -> Result<Outcome, String> {
        if id == OPEN_COMMAND
            && let Some((ext, cmd)) = item.key.strip_prefix("ext:").and_then(|k| k.split_once('/'))
        {
            if self.control.needs_setup(ext, cmd) {
                return Ok(Outcome::App(app::SETUP));
            }
            return match self.control.open(ext, cmd)? {
                Mode::View => Ok(Outcome::App(app::OPEN)),
                _ => Ok(Outcome::App(app::RUN)),
            };
        }
        self.control.activate(&item.key, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control_with(tree: Value) -> ExtensionsControl {
        let control = ExtensionsControl::default();
        {
            let mut inner = control.inner.lock().unwrap();
            inner.current = Some((
                Extension {
                    name: "demo".into(),
                    title: "Demo".into(),
                    description: String::new(),
                    dir: "no-existe".into(),
                    icon: None,
                    commands: Vec::new(),
                    preferences: Vec::new(),
                },
                Command {
                    name: "index".into(),
                    title: "Buscar códigos".into(),
                    subtitle: String::new(),
                    description: String::new(),
                    mode: Mode::View,
                    icon: None,
                },
            ));
            inner.tree = serde_json::from_value(tree).ok();
            inner.depth = 1;
        }
        control
    }

    #[test]
    fn filas_de_una_lista() {
        let control = control_with(json!({
            "id": 1, "type": "List", "props": {"searchBarPlaceholder": "Filtrar"},
            "children": [
                {"id": 2, "type": "List.Section", "props": {"title": "2xx"}, "children": [
                    {"id": 3, "type": "List.Item", "props": {"title": "200", "subtitle": "OK", "keywords": ["OK"]},
                     "slots": {"actions": {"id": 4, "type": "ActionPanel", "children": [
                        {"id": 5, "type": "Action.CopyToClipboard", "props": {"title": "Copy Code", "content": "200"}},
                        {"id": 6, "type": "Action", "props": {"title": "Más", "shortcut": {"modifiers": ["cmd"], "key": "m"}}, "on": ["onAction"]}
                     ]}}},
                    {"id": 7, "type": "List.Item", "props": {"title": "404", "subtitle": "Not Found"}}
                ]}
            ]
        }));
        let mut out = Vec::new();
        control.rows("", &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].section, "2xx");
        assert_eq!(out[0].action, Action::Copy("200".into()));
        assert_eq!(out[0].primary_label, Some("Copy Code"));
        assert_eq!(out[0].extra_actions[0].shortcut, "Ctrl+M");
        assert!(out[0].score > out[1].score);
        // Sin `onSearchTextChange`, Vermar filtra.
        let mut out = Vec::new();
        control.rows("not found", &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "404");
        let view = control.view().unwrap();
        assert_eq!(view.title, "Buscar códigos");
        assert_eq!(view.placeholder, "Filtrar");
    }

    #[test]
    fn selector_de_arriba() {
        let control = control_with(json!({
            "id": 1, "type": "List", "props": {},
            "slots": {"searchBarAccessory": {"id": 9, "type": "List.Dropdown", "props": {"value": "best"}, "on": ["onChange"],
                "children": [
                    {"id": 10, "type": "List.Dropdown.Item", "props": {"title": "Front Page", "value": "frontpage"}},
                    {"id": 11, "type": "List.Dropdown.Section", "children": [
                        {"id": 12, "type": "List.Dropdown.Item", "props": {"title": "Best", "value": "best"}}
                    ]}
                ]}}
        }));
        let view = control.view().unwrap();
        assert_eq!(view.dropdown, vec!["Front Page", "Best"]);
        assert_eq!(view.dropdown_index, 1);
    }

    #[test]
    fn el_texto_devuelto_tarde_no_pisa_lo_escrito() {
        let control = control_with(json!({"id": 1, "type": "List"}));
        let generation = control.inner.lock().unwrap().generation;
        let render = |text: &str, depth: u64| {
            let root = json!({"id": 1, "type": "List", "props": {"searchText": text}, "on": ["onSearchTextChange"]});
            receive(&control.inner, generation, json!({"t": "render", "depth": depth, "root": root}));
        };
        render("", 1);
        assert_eq!(control.take_search_text(), Some(String::new()));
        for text in ["f", "fe", "fei"] {
            control.search(text);
        }
        render("f", 1);
        render("fei", 1);
        assert_eq!(control.take_search_text(), None);
        // Lo que pone la extensión sí se muestra, y una sola vez.
        render("feid", 1);
        render("feid", 1);
        assert_eq!(control.take_search_text(), Some("feid".into()));
        assert_eq!(control.take_search_text(), None);
        // Al volver de otra vista, sigue lo que se había buscado.
        render("", 2);
        render("feid", 1);
        assert_eq!(control.take_search_text(), Some("feid".into()));
    }

    #[test]
    fn mensajes_del_puente() {
        let control = control_with(json!({"id": 1, "type": "List"}));
        let generation = control.inner.lock().unwrap().generation;
        receive(&control.inner, generation, json!({"t": "toast", "style": "FAILURE", "title": "Falló", "message": "sin red"}));
        receive(&control.inner, generation, json!({"t": "hud", "text": "Copiado"}));
        receive(&control.inner, generation + 1, json!({"t": "hud", "text": "viejo"}));
        assert_eq!(
            control.take_notices(),
            vec![
                Notice::Toast { style: ToastStyle::Failure, text: "Falló: sin red".into() },
                Notice::Hud("Copiado".into()),
            ]
        );
    }

    #[test]
    fn localizacion_y_estilos_de_extensiones() {
        let provider_with = || {
            let control = ExtensionsControl::default();
            *control.installed.lock().unwrap() = vec![Extension {
                name: "demo".into(),
                title: "Demo".into(),
                description: String::new(),
                dir: "no-existe".into(),
                icon: None,
                commands: vec![
                    Command {
                        name: "list".into(),
                        title: "Browse Items".into(),
                        subtitle: String::new(),
                        description: String::new(),
                        mode: Mode::View,
                        icon: None,
                    },
                    Command {
                        name: "copy".into(),
                        title: "Quick Copy".into(),
                        subtitle: String::new(),
                        description: String::new(),
                        mode: Mode::NoView,
                        icon: None,
                    },
                ],
                preferences: Vec::new(),
            }];
            ExtensionsProvider { control }
        };

        i18n::with_lang(vermar_core::Lang::Es, || {
            let p = provider_with();
            let cmds = p.command_items();
            assert_eq!(cmds.len(), 2);
            assert!(cmds[0].is_command);
            assert_eq!(cmds[0].kind, "Comando");
            assert_eq!(cmds[0].primary_label, Some("Abrir comando"));
            assert_eq!(cmds[0].primary_style, ActionStyle::icon("app"));
            assert_eq!(cmds[1].primary_style, ActionStyle::icon("run"));

            assert_eq!(
                p.control.open("missing", "cmd").unwrap_err(),
                "Esa extensión ya no está instalada."
            );

            let form = control_with(json!({"id": 1, "type": "Form"}));
            assert_eq!(form.view().unwrap().placeholder, "Buscar…");
            let mut rows = Vec::new();
            form.rows("", &mut rows);
            assert_eq!(rows[0].title, "Esta extensión usa un formulario");
        });

        i18n::with_lang(vermar_core::Lang::En, || {
            let p = provider_with();
            let cmds = p.command_items();
            assert_eq!(cmds[0].kind, "Command");
            assert_eq!(cmds[0].primary_label, Some("Open Command"));
            assert_eq!(cmds[0].title, "Browse Items");
            assert_eq!(
                p.control.open("missing", "cmd").unwrap_err(),
                "That extension is no longer installed."
            );

            let form = control_with(json!({"id": 1, "type": "Form"}));
            assert_eq!(form.view().unwrap().placeholder, "Search…");
            let mut rows = Vec::new();
            form.rows("", &mut rows);
            assert_eq!(rows[0].title, "This extension uses a form");

            let list = control_with(json!({
                "id": 1, "type": "List",
                "children": [
                    {"id": 2, "type": "List.Item", "props": {"title": "Item"},
                     "slots": {"actions": {"id": 3, "type": "ActionPanel", "children": [
                        {"id": 4, "type": "Action.CopyToClipboard", "props": {"content": "x"}},
                        {"id": 5, "type": "Action.OpenInBrowser", "props": {"url": "https://a.b"}},
                        {"id": 6, "type": "Action.Push", "props": {"title": "Details"}}
                     ]}}}
                ]
            }));
            let mut rows = Vec::new();
            list.rows("", &mut rows);
            assert_eq!(rows[0].primary_label, Some("Copy to Clipboard"));
            assert_eq!(rows[0].primary_style, ActionStyle::new("clipboard", 0));
            assert_eq!(rows[0].extra_actions[0].label, "Open in Browser");
            assert_eq!(rows[0].extra_actions[0].style, ActionStyle::new("web", 2));
            assert_eq!(rows[0].extra_actions[1].style, ActionStyle::new("run", 1));
            assert_eq!(
                list.activate("extrow:2", 2).unwrap(),
                Outcome::Warn("Vermar doesn't support this action yet (Action.Push).".into())
            );

            let generation = list.inner.lock().unwrap().generation;
            exited(&list.inner, generation, String::new());
            assert_eq!(
                list.take_notices(),
                vec![Notice::Error("The extension exited.".into())]
            );
        });
    }
}
