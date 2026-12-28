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
pub mod form;
pub mod images;
pub mod installer;
pub mod login;
pub mod manifest;
pub mod metadata;
pub mod page;
pub mod preferences;
mod session;
pub mod tree;
pub mod view;

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use vermar_core::{
    Action, Icon, Outcome, Provider, Query, ResultItem, i18n, score, t,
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
    /// `action`: el botón que trae, si trae uno ([`ExtensionsControl::toast_action`]).
    Toast { style: ToastStyle, text: String, action: String },
    HideToast,
    /// El aviso flotante abajo de la pantalla; la ventana se va.
    Hud(String),
    Copy(String),
    Paste(String),
    /// Copiar un archivo (para pegarlo en una carpeta o un chat), y pegarlo
    /// de una vez.
    CopyFile { path: String, paste: bool },
    Open(String),
    /// Abrir con otro programa (su nombre o su archivo); vacío, que elija la
    /// persona.
    OpenWith { target: String, app: String },
    /// Mostrar un archivo en el Explorador.
    Reveal(String),
    /// Mandar archivos a la papelera.
    Trash(Vec<String>),
    /// Poner el cursor en un campo del formulario.
    FocusField(u64),
    /// Cerrar la ventana.
    Close,
    ClearSearch,
    /// El comando sin vista terminó.
    Done,
    /// Falló: el mensaje, para mostrarlo.
    Error(String),
    /// La extensión espera una respuesta: contestar con [`ExtensionsControl::reply`].
    Request { id: u64, what: String, data: Value },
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
    pub dropdown: Vec<tree::Choice>,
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
    /// La extensión ya dijo por qué falló.
    failed: bool,
    /// Comandos sin vista que otro dejó corriendo.
    behind: Vec<Session>,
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
    /// La fila elegida que se le avisó, la que ella pidió, y con cuántas filas
    /// se le pidieron más.
    selected_sent: Option<String>,
    selected_seen: Option<String>,
    more_sent: usize,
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
        self.selected_sent = None;
        self.selected_seen = None;
        self.more_sent = 0;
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
        self.launch(ext_name, cmd_name, &json!({}))
    }

    /// Los datos que se escribieron al lado de la búsqueda, como los recibe
    /// el comando: `{ nombre: valor }`.
    fn arguments(&self, ext: &str, cmd: &str, text: &str) -> Value {
        let Some((_, cmd)) = self.command(ext, cmd) else {
            return Value::Null;
        };
        let mut texts = text.split(vermar_core::INPUT_BREAK);
        let named = cmd.arguments.iter().map(|arg| {
            let text = texts.next().unwrap_or_default();
            let chosen = arg.options.iter().find(|(title, _)| title == text).map(|(_, value)| value.as_str());
            (arg.name.clone(), Value::from(chosen.unwrap_or(text)))
        });
        Value::Object(named.collect())
    }

    /// Corre un comando sin vista por detrás, sin cerrar el que está abierto.
    pub fn launch_behind(&self, ext_name: &str, cmd_name: &str, launch: &Value) -> Result<(), String> {
        let Some((ext, cmd)) = self.command(ext_name, cmd_name).filter(|(_, c)| c.mode == Mode::NoView) else {
            return Ok(());
        };
        let on_line = {
            let inner = self.inner.clone();
            move |message: Value| {
                // Sus avisos de «listo» y de carga no son para la ventana.
                if matches!(message.get("t").and_then(Value::as_str), Some("copy" | "open" | "hud" | "tokens")) {
                    let generation = inner.lock().unwrap().generation;
                    receive(&inner, generation, message);
                }
            }
        };
        let session = Session::start(&ext, &cmd.name, launch, on_line, |_| {})?;
        let mut inner = self.inner.lock().unwrap();
        inner.behind.retain_mut(|s| s.is_running());
        inner.behind.push(session);
        Ok(())
    }

    /// Abre un comando con lo que recibe: `{ arguments, context, type }`.
    pub fn launch(&self, ext_name: &str, cmd_name: &str, launch: &Value) -> Result<Mode, String> {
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
            inner.failed = false;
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
        let session = Session::start(&ext, &cmd.name, launch, on_line, on_exit)?;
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

    /// Se tocó el botón de su aviso.
    pub fn toast_action(&self) {
        self.send(json!({ "t": "toastAction" }));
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
                .and_then(|d| {
                    let choice = tree::choices(d, std::path::Path::new("")).into_iter().nth(index)?;
                    Some((d.id, choice.value))
                })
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
            loading: inner.tree.is_none() && inner.session.is_some(),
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
        if matches!(root.ty.as_str(), "Detail" | "Form") {
            // No tienen búsqueda.
            info.placeholder.clear();
        }
        info.loading = root.flag("isLoading") && inner.session.is_some();
        if let Some(dropdown) = root.slot("searchBarAccessory").filter(|d| d.ty.ends_with("Dropdown")) {
            let value = dropdown.props.get("value");
            info.dropdown = tree::choices(dropdown, &ext.dir.join("assets"));
            info.dropdown_index = info
                .dropdown
                .iter()
                .position(|c| Some(&c.value) == value)
                .unwrap_or(0);
        }
        Some(info)
    }

    /// Qué se dibuja: la lista, la cuadrícula, el detalle, el formulario…
    pub fn screen(&self, text: &str) -> view::Screen {
        let inner = self.inner.lock().unwrap();
        match (inner.tree.as_ref(), inner.current.as_ref()) {
            (Some(root), Some((ext, _))) => view::screen(root, text, &ext.dir.join("assets")),
            _ => view::Screen::List,
        }
    }

    /// Los campos del formulario, si la vista es uno.
    pub fn form(&self) -> Option<form::Form> {
        let inner = self.inner.lock().unwrap();
        let root = inner.tree.as_ref().filter(|root| root.ty == "Form")?;
        let (ext, _) = inner.current.as_ref()?;
        Some(form::form(root, &ext.dir.join("assets")))
    }

    /// Cambió lo que tiene un campo del formulario.
    pub fn set_field(&self, node: u64, value: Value) {
        self.event(node, "onChange", json!([value]));
    }

    /// Se entró a un campo del formulario, o se salió de él.
    pub fn focus_field(&self, node: u64, inside: bool) {
        self.event(node, if inside { "onFocus" } else { "onBlur" }, json!([]));
    }

    /// El panel al lado de la lista, de la fila `key`.
    pub fn side(&self, key: &str) -> Option<page::Page> {
        let inner = self.inner.lock().unwrap();
        let root = inner.tree.as_ref()?;
        let (ext, _) = inner.current.as_ref()?;
        let detail = root.find(row_id(key)?)?.slot("detail")?;
        Some(page::page(detail, &ext.dir.join("assets")))
    }

    /// Quedó elegida la fila `key`, la número `index` de `count`: se le avisa
    /// a la extensión y, cerca del final, se piden más.
    pub fn row_selected(&self, key: &str, index: usize, count: usize) {
        let mut events = Vec::new();
        {
            let mut inner = self.inner.lock().unwrap();
            let Some(root) = inner.tree.as_ref() else {
                return;
            };
            let id = row_id(key).and_then(|id| root.find(id)).and_then(|item| item.str("id")).map(str::to_string);
            let node = root.id;
            let watched = root.listens("onSelectionChange");
            let more = root.listens("onLoadMore") && !root.flag("isLoading") && index + 8 >= count;
            if watched && id.is_some() && inner.selected_sent != id {
                inner.selected_sent = id.clone();
                events.push((node, "onSelectionChange", json!([id])));
            }
            if more && inner.more_sent != count {
                inner.more_sent = count;
                events.push((node, "onLoadMore", json!([])));
            }
        }
        for (node, name, args) in events {
            self.event(node, name, args);
        }
    }

    /// La fila que la extensión quiere elegida (`selectedItemId`), una vez
    /// por cambio.
    pub fn take_selected(&self) -> Option<String> {
        let mut inner = self.inner.lock().unwrap();
        let root = inner.tree.as_ref()?;
        let wanted = root.str("selectedItemId").map(str::to_string);
        let key = wanted.as_ref().and_then(|id| {
            view::items(root).find(|(item, _)| item.str("id") == Some(id)).map(|(item, _)| format!("extrow:{}", item.id))
        });
        if wanted.is_none() || key.is_none() || inner.selected_seen == wanted {
            return None;
        }
        inner.selected_seen = wanted.clone();
        inner.selected_sent = wanted;
        key
    }

    /// Un ícono que mandó la extensión abierta, y si va redondo.
    pub fn icon(&self, value: &Value) -> (vermar_core::Icon, bool) {
        let inner = self.inner.lock().unwrap();
        let assets = inner.current.as_ref().map(|(ext, _)| ext.dir.join("assets")).unwrap_or_default();
        tree::icon(Some(value), &assets)
    }

    pub fn has_command(&self, ext: &str, cmd: &str) -> bool {
        self.command(ext, cmd).is_some()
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
        match root.ty.as_str() {
            "List" | "Grid" => {
                let shown = view::shown(root, text);
                for (i, (item, section)) in shown.iter().enumerate() {
                    out.push(row(item, *section, i, &assets));
                }
                // La fila de la pantalla vacía no se ve: tiene sus acciones.
                if shown.is_empty()
                    && !root.flag("isLoading")
                    && let Some(empty) = view::empty_node(root)
                {
                    out.push(row(empty, None, 0, &assets));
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
                add_actions(&mut item, root.slot("actions"), &assets);
                out.push(item);
            }
            // Igual: sus acciones, en una fila que no se ve.
            "Form" => {
                let mut item = ResultItem::new(format!("extrow:{}", root.id), "", Action::Custom(0))
                    .score(score::TOP + 100_000)
                    .no_usage()
                    .icon(Icon::None);
                add_actions(&mut item, root.slot("actions"), &assets);
                out.push(item);
            }
            _ => {}
        }
    }

    /// Se eligió la acción `index` de una fila.
    fn activate(&self, key: &str, index: u32) -> Result<Outcome, String> {
        let Some(id) = row_id(key) else {
            return Ok(Outcome::App(app::IDLE));
        };
        let target = {
            let inner = self.inner.lock().unwrap();
            let Some(root) = inner.tree.as_ref() else {
                return Ok(Outcome::App(app::IDLE));
            };
            let node = root.find(id).unwrap_or(root);
            let list = tree::actions(node.slot("actions"));
            list.get(index as usize).map(|a| a.node.clone())
        };
        let Some(node) = target else {
            return Ok(Outcome::App(app::IDLE));
        };
        let text = |key: &str| node.text(key).unwrap_or_default();
        // Las que hace Vermar y además le avisan a la extensión.
        let done = |event: &str, arg: String| {
            if node.listens(event) {
                self.event(node.id, event, json!([arg]));
            }
        };
        let file = node.props.get("content").and_then(|c| c.get("file")).and_then(tree::text_of);
        let handled = match node.ty.as_str() {
            "Action.CopyToClipboard" if file.is_some() => {
                let path = file.unwrap_or_default();
                done("onCopy", path.clone());
                Some(vec![Notice::CopyFile { path, paste: false }, Notice::Close])
            }
            "Action.Paste" if file.is_some() => {
                let path = file.unwrap_or_default();
                done("onPaste", path.clone());
                Some(vec![Notice::CopyFile { path, paste: true }])
            }
            "Action.OpenWith" => {
                done("onOpen", text("path"));
                Some(vec![Notice::OpenWith { target: text("path"), app: String::new() }, Notice::Close])
            }
            "Action.CopyToClipboard" => {
                done("onCopy", text("content"));
                Some(vec![Notice::Copy(text("content")), Notice::Close])
            }
            "Action.Paste" => {
                done("onPaste", text("content"));
                Some(vec![Notice::Paste(text("content"))])
            }
            "Action.OpenInBrowser" => {
                done("onOpen", text("url"));
                Some(vec![Notice::Open(text("url")), Notice::Close])
            }
            "Action.Open" => {
                done("onOpen", text("target"));
                Some(vec![open_notice(text("target"), node.props.get("application")), Notice::Close])
            }
            "Action.ShowInFinder" => {
                done("onShow", text("path"));
                Some(vec![Notice::Reveal(text("path")), Notice::Close])
            }
            "Action.ToggleQuickLook" => {
                // La vista previa de Windows no existe: se abre el archivo.
                let path = {
                    let inner = self.inner.lock().unwrap();
                    let item = inner.tree.as_ref().and_then(|root| root.find(id));
                    item.and_then(|i| i.props.get("quickLook")?.get("path")?.as_str().map(str::to_string))
                };
                Some(path.map(Notice::Open).into_iter().collect())
            }
            "Action.Trash" => {
                let paths: Vec<Value> = match node.props.get("paths") {
                    Some(Value::Array(list)) => list.clone(),
                    Some(one) => vec![one.clone()],
                    None => Vec::new(),
                };
                if node.listens("onTrash") {
                    self.event(node.id, "onTrash", json!([paths]));
                }
                Some(vec![Notice::Trash(paths.iter().filter_map(tree::text_of).collect())])
            }
            _ => None,
        };
        if let Some(notices) = handled {
            let waker = {
                let mut inner = self.inner.lock().unwrap();
                inner.notices.extend(notices);
                inner.waker.clone()
            };
            if let Some(wake) = waker {
                wake();
            }
            return Ok(Outcome::App(app::IDLE));
        }
        if node.listens("onAction") {
            self.event(node.id, "onAction", json!([]));
            return Ok(Outcome::App(app::IDLE));
        }
        let ty = &node.ty;
        Ok(Outcome::Warn(if i18n::is_en() {
            format!("Vermar doesn't support this action yet ({ty}).")
        } else {
            format!("Vermar todavía no sabe hacer esta acción ({ty}).")
        }))
    }
}

/// El nodo de una fila (`extrow:12`).
fn row_id(key: &str) -> Option<u64> {
    key.strip_prefix("extrow:")?.parse().ok()
}

/// Una fila de la vista.
fn row(item: &Node, section: Option<&Node>, index: usize, assets: &std::path::Path) -> ResultItem {
    let title = item.text("title").unwrap_or_default();
    let (icon, round) = tree::icon(item.props.get("icon"), assets);
    let mut r = ResultItem::new(format!("extrow:{}", item.id), title, Action::Custom(0))
        .subtitle(item.text("subtitle").unwrap_or_default())
        .score(score::TOP + 100_000 - index as u32)
        .no_usage()
        .icon(icon)
        .round_icon(round)
        .section(section.and_then(|s| s.text("title")).unwrap_or_default());
    r.section_note = section.and_then(|s| s.text("subtitle")).unwrap_or_default();
    r.accessories = tree::accessories(item.props.get("accessories"), assets);
    add_actions(&mut r, item.slot("actions"), assets);
    r
}

/// Las acciones del `ActionPanel`: la primera es Enter y las demás van al
/// panel de Ctrl+K, con sus íconos, secciones, atajos y submenús.
fn add_actions(item: &mut ResultItem, panel: Option<&Node>, assets: &std::path::Path) {
    let list = tree::actions(panel);
    if list.is_empty() {
        item.primary_label = Some("");
    }
    for (i, a) in list.iter().enumerate() {
        let (label, action) = tree::action_of(a.node, i);
        let style = tree::action_style(a.node, a.group, a.section, assets);
        if i == 0 {
            item.action = action;
            item.primary_label = Some(tree::intern(&label));
            item.primary_style = style;
            continue;
        }
        item.extra_actions.push(vermar_core::NamedAction {
            label,
            action,
            shortcut: tree::shortcut(a.node.props.get("shortcut")),
            submenu: a.submenu.map(|menu| vermar_core::Submenu {
                title: tree::submenu_title(menu),
                shortcut: tree::shortcut(menu.props.get("shortcut")),
                style: tree::action_style(menu, a.group, a.section, assets),
            }),
            style,
        });
    }
}

/// Un mensaje del puente.
/// Abrir algo, con su programa o con el que pide la extensión (su nombre, su
/// archivo, o `{ name, path }`).
fn open_notice(target: String, app: Option<&Value>) -> Notice {
    let app = app.and_then(|a| a.get("path").or(Some(a))).and_then(Value::as_str).unwrap_or_default();
    match app {
        "" => Notice::Open(target),
        app => Notice::OpenWith { target, app: app.to_string() },
    }
}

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
            Some(Notice::Toast { style, text: line, action: text("action") })
        }
        "hud" => Some(Notice::Hud(text("text"))),
        "copy" | "paste" if !text("file").is_empty() => {
            Some(Notice::CopyFile { path: text("file"), paste: text("t") == "paste" })
        }
        "copy" => Some(Notice::Copy(text("text"))),
        "paste" => Some(Notice::Paste(text("text"))),
        "open" if message.get("select").is_some() => Some(Notice::Reveal(text("select"))),
        "open" => Some(open_notice(text("target"), message.get("application"))),
        "close" => Some(Notice::Close),
        "trash" => {
            let paths = message.get("paths").and_then(Value::as_array);
            Some(Notice::Trash(paths.into_iter().flatten().filter_map(tree::text_of).collect()))
        }
        "focusField" => message.get("node").and_then(Value::as_u64).map(Notice::FocusField),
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
            data: message.clone(),
        }),
        _ => None,
    };
    if let Some(n) = notice {
        guard.failed |= matches!(n, Notice::Error(_));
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
    let reported = guard.failed || guard.notices.iter().any(|n| matches!(n, Notice::Done));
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
    // Lo que se ve deja de decir que está cargando.
    guard.changed = true;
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
                let inputs = cmd
                    .arguments
                    .iter()
                    .map(|a| vermar_core::Input {
                        hint: a.placeholder.clone(),
                        required: a.required,
                        secret: a.secret,
                        options: a.options.iter().map(|(title, _)| title.clone()).collect(),
                    })
                    .collect();
                let subtitle = if cmd.subtitle.is_empty() { &ext.title } else { &cmd.subtitle };
                let mut item =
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
                    });
                item.inputs = inputs;
                out.push(item);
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
        self.run_argument(item, id, "")
    }

    fn run_argument(&mut self, item: &ResultItem, id: u32, text: &str) -> Result<Outcome, String> {
        if id == OPEN_COMMAND
            && let Some((ext, cmd)) = item.key.strip_prefix("ext:").and_then(|k| k.split_once('/'))
        {
            if self.control.needs_setup(ext, cmd) {
                return Ok(Outcome::App(app::SETUP));
            }
            let launch = json!({ "arguments": self.control.arguments(ext, cmd, text) });
            return match self.control.launch(ext, cmd, &launch)? {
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
    use vermar_core::ActionStyle;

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
                    arguments: Vec::new(),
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
        let titles: Vec<_> = view.dropdown.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Front Page", "Best"]);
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
                Notice::Toast { style: ToastStyle::Failure, text: "Falló: sin red".into(), action: String::new() },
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
                        arguments: Vec::new(),
                    },
                    Command {
                        name: "copy".into(),
                        title: "Quick Copy".into(),
                        subtitle: String::new(),
                        description: String::new(),
                        mode: Mode::NoView,
                        icon: None,
                        arguments: vec![manifest::Argument {
                            name: "as".into(),
                            placeholder: "Cómo".into(),
                            options: vec![("Mayúsculas".into(), "up".into())],
                            ..Default::default()
                        }],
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
            assert_eq!(form.view().unwrap().placeholder, "");
            assert!(matches!(form.screen(""), view::Screen::Form));
            assert_eq!(cmds[1].inputs[0].options, ["Mayúsculas"]);
            assert_eq!(p.control.arguments("demo", "copy", "Mayúsculas"), json!({"as": "up"}));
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
            assert_eq!(rows[0].extra_actions[0].style, ActionStyle::new("web", 0));
            assert_eq!(rows[0].extra_actions[1].style, ActionStyle::new("run", 0));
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
