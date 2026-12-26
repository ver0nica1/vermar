// El `@raycast/api` que ven las extensiones dentro de Vermar. Los componentes
// solo describen qué mostrar (el renderer los convierte en datos para
// Vermar); las funciones le piden a Vermar que haga cosas (copiar, avisar…).

const React = require("react");
const fs = require("fs");
const path = require("path");
const { send, request } = require("./channel");
const { Icon, Color } = require("./names");
const { OAuth } = require("./oauth");

const h = React.createElement;

// ---------------------------------------------------------------------------
// Datos de la extensión (los pone el host antes de cargarla)
// ---------------------------------------------------------------------------

const environment = {
  appearance: "dark",
  assetsPath: "",
  commandMode: "view",
  commandName: "",
  extensionName: "",
  isDevelopment: false,
  launchType: "userInitiated",
  raycastVersion: "1.104.0",
  ownerOrAuthorName: "",
  supportPath: "",
  textSize: "medium",
  theme: "dark",
  canAccess: () => false,
};
let preferences = {};

function __setup(data) {
  Object.assign(environment, data.environment);
  preferences = data.preferences || {};
  fs.mkdirSync(environment.supportPath, { recursive: true });
}

function getPreferenceValues() {
  return { ...preferences };
}

// ---------------------------------------------------------------------------
// Componentes
// ---------------------------------------------------------------------------

/** Un componente que Vermar dibuja. Las props que son elementos (las acciones,
 * el detalle…) se mueven a hijos `Slot` para que React también los dibuje. */
function host(type, slots = []) {
  const C = (props) => {
    const rest = { ...props };
    const children = [props.children];
    for (const name of slots) {
      if (rest[name] != null) {
        children.push(h("Slot", { key: "slot:" + name, name }, rest[name]));
      }
      delete rest[name];
    }
    delete rest.children;
    return h(type, rest, ...children);
  };
  C.displayName = type;
  return C;
}

const Metadata = host("Metadata");
Metadata.Label = host("Metadata.Label");
Metadata.Link = host("Metadata.Link");
Metadata.TagList = host("Metadata.TagList");
Metadata.TagList.Item = host("Metadata.TagList.Item");
Metadata.Separator = host("Metadata.Separator");

const ActionPanel = host("ActionPanel");
ActionPanel.Section = host("ActionPanel.Section");
ActionPanel.Submenu = host("ActionPanel.Submenu");

const Action = host("Action");
Action.Style = { Regular: "regular", Destructive: "destructive" };
Action.CopyToClipboard = host("Action.CopyToClipboard");
Action.Paste = host("Action.Paste");
Action.OpenInBrowser = host("Action.OpenInBrowser");
Action.Open = host("Action.Open");
Action.OpenWith = host("Action.OpenWith");
Action.ShowInFinder = host("Action.ShowInFinder");
Action.Trash = host("Action.Trash");
Action.CreateQuicklink = host("Action.CreateQuicklink");
Action.CreateSnippet = host("Action.CreateSnippet");
Action.ToggleQuickLook = host("Action.ToggleQuickLook");
Action.PickDate = host("Action.PickDate");
Action.PickDate.Type = { DateTime: "date_time", Date: "date" };
/** "Push": abre otra vista encima (como entrar a una carpeta). */
Action.Push = function Push({ target, onPush, ...props }) {
  const { push } = useNavigation();
  return h("Action", {
    ...props,
    title: props.title,
    onAction: () => {
      push(target);
      if (onPush) onPush();
    },
  });
};
/** "Enviar" de un formulario: le pasa a `onSubmit` lo que tiene cada campo. */
Action.SubmitForm = function SubmitForm({ onSubmit, ...props }) {
  const form = React.useContext(FormContext);
  return h("Action", {
    ...props,
    title: props.title || "Submit Form",
    onAction: () => onSubmit && onSubmit(form.values()),
  });
};

/** El primer `value` de los ítems de un selector (entrando a sus secciones). */
function firstValue(children) {
  for (const child of React.Children.toArray(children)) {
    if (!React.isValidElement(child)) continue;
    if (child.props.value !== undefined) return child.props.value;
    const inner = firstValue(child.props.children);
    if (inner !== undefined) return inner;
  }
  return undefined;
}

/** El selector de arriba a la derecha. Como en Raycast, al aparecer avisa con
 * `onChange` cuál está elegido (el guardado, el de fábrica o el primero), y
 * con `storeValue` recuerda la elección para la próxima vez. */
function dropdown(type) {
  const Base = host(type);
  const D = (props) => {
    const key = `${environment.commandName}:${props.id || props.tooltip || type}`;
    const store = React.useMemo(() => new Cache({ namespace: "vermar-dropdowns" }), []);
    const [chosen, setChosen] = React.useState(() => {
      if (props.value !== undefined) return props.value;
      if (props.storeValue && store.has(key)) return store.get(key);
      return props.defaultValue !== undefined ? props.defaultValue : firstValue(props.children);
    });
    const change = React.useCallback(
      (value) => {
        setChosen(value);
        if (props.storeValue) store.set(key, value);
        if (props.onChange) props.onChange(value);
      },
      [props.onChange, props.storeValue],
    );
    React.useEffect(() => {
      if (props.value === undefined && chosen !== undefined && props.onChange) props.onChange(chosen);
    }, []);
    return h(Base, { ...props, value: props.value !== undefined ? props.value : chosen, onChange: change });
  };
  D.displayName = type;
  return D;
}

const List = host("List", ["searchBarAccessory", "actions"]);
List.Section = host("List.Section");
List.Item = host("List.Item", ["actions", "detail"]);
List.Item.Detail = host("List.Item.Detail", ["metadata"]);
List.Item.Detail.Metadata = Metadata;
List.EmptyView = host("List.EmptyView", ["actions"]);
List.Dropdown = dropdown("List.Dropdown");
List.Dropdown.Item = host("List.Dropdown.Item");
List.Dropdown.Section = host("List.Dropdown.Section");

const Grid = host("Grid", ["searchBarAccessory", "actions"]);
Grid.Section = host("Grid.Section");
Grid.Item = host("Grid.Item", ["actions"]);
Grid.EmptyView = host("Grid.EmptyView", ["actions"]);
Grid.Dropdown = dropdown("Grid.Dropdown");
Grid.Dropdown.Item = host("Grid.Dropdown.Item");
Grid.Dropdown.Section = host("Grid.Dropdown.Section");
Grid.Inset = { Small: "small", Medium: "medium", Large: "large", Zero: "zero" };
Grid.ItemSize = { Small: "small", Medium: "medium", Large: "large" };
Grid.Fit = { Contain: "contain", Fill: "fill" };

const Detail = host("Detail", ["actions", "metadata"]);
Detail.Metadata = Metadata;

// Los formularios guardan lo que tiene cada campo, para `Action.SubmitForm`.
const FormContext = React.createContext({ values: () => ({}) });
const Form = function Form(props) {
  const values = React.useRef({});
  const ctx = React.useMemo(() => ({ values: () => ({ ...values.current }), store: values.current }), []);
  return h(FormContext.Provider, { value: ctx }, h(host("Form", ["actions", "searchBarAccessory"]), props));
};
function field(type) {
  const Base = host(type);
  const F = (props) => {
    const ctx = React.useContext(FormContext);
    if (ctx.store && props.id) {
      const v = props.value !== undefined ? props.value : props.defaultValue;
      if (!(props.id in ctx.store) || props.value !== undefined) ctx.store[props.id] = v;
    }
    const onChange = (value) => {
      if (ctx.store && props.id) ctx.store[props.id] = value;
      if (props.onChange) props.onChange(value);
    };
    return h(Base, { ...props, onChange });
  };
  F.displayName = type;
  return F;
}
Form.TextField = field("Form.TextField");
Form.PasswordField = field("Form.PasswordField");
Form.TextArea = field("Form.TextArea");
Form.Checkbox = field("Form.Checkbox");
Form.DatePicker = field("Form.DatePicker");
Form.DatePicker.Type = { DateTime: "date_time", Date: "date" };
Form.Dropdown = field("Form.Dropdown");
Form.Dropdown.Item = host("Form.Dropdown.Item");
Form.Dropdown.Section = host("Form.Dropdown.Section");
Form.TagPicker = field("Form.TagPicker");
Form.TagPicker.Item = host("Form.TagPicker.Item");
Form.FilePicker = field("Form.FilePicker");
Form.Separator = host("Form.Separator");
Form.Description = host("Form.Description");
Form.LinkAccessory = host("Form.LinkAccessory");

function MenuBarExtra() {
  throw new Error("Los comandos de la barra de menú no existen en Windows.");
}

// ---------------------------------------------------------------------------
// Navegación: una pila de vistas; Esc vuelve a la anterior
// ---------------------------------------------------------------------------

const NavigationContext = React.createContext(null);
let navigation = null;

/** La raíz: todas las vistas de la pila quedan montadas (así, al volver, la
 * anterior sigue como estaba), pero solo la de arriba se manda a Vermar. */
function NavigationRoot({ root }) {
  const [stack, setStack] = React.useState([root]);
  const api = React.useMemo(
    () => ({
      push: (el) => setStack((s) => [...s, el]),
      pop: () => setStack((s) => (s.length > 1 ? s.slice(0, -1) : s)),
      popToRoot: () => setStack((s) => s.slice(0, 1)),
    }),
    [],
  );
  navigation = api;
  navigation.depth = stack.length;
  return h(
    NavigationContext.Provider,
    { value: api },
    stack.map((el, i) => h("View", { key: i, depth: i }, el)),
  );
}

function useNavigation() {
  const nav = React.useContext(NavigationContext);
  return nav || { push: () => {}, pop: () => {} };
}

async function popToRoot() {
  if (navigation) navigation.popToRoot();
  send({ t: "popToRoot" });
}

// ---------------------------------------------------------------------------
// Avisos
// ---------------------------------------------------------------------------

class Toast {
  constructor(options) {
    this._options = { style: Toast.Style.Success, ...options };
    this._id = Toast._next++;
  }
  get style() { return this._options.style; }
  set style(v) { this._options.style = v; this._update(); }
  get title() { return this._options.title; }
  set title(v) { this._options.title = v; this._update(); }
  get message() { return this._options.message; }
  set message(v) { this._options.message = v; this._update(); }
  get primaryAction() { return this._options.primaryAction; }
  set primaryAction(v) { this._options.primaryAction = v; }
  get secondaryAction() { return this._options.secondaryAction; }
  set secondaryAction(v) { this._options.secondaryAction = v; }
  async show() { this._shown = true; this._update(); }
  async hide() { this._shown = false; send({ t: "toast", id: this._id, hide: true }); }
  _update() {
    if (!this._shown) return;
    const { style, title } = this._options;
    let { message } = this._options;
    // Si falló su parte en Rust y la extensión no dice por qué, se agrega.
    if (style === Toast.Style.Failure && !message && globalThis.__vermarNativeError) {
      message = globalThis.__vermarNativeError;
      globalThis.__vermarNativeError = undefined;
    }
    send({ t: "toast", id: this._id, style, title: String(title ?? ""), message: message == null ? undefined : String(message) });
  }
}
Toast._next = 1;
Toast.Style = { Success: "SUCCESS", Failure: "FAILURE", Animated: "ANIMATED" };

async function showToast(options, title, message) {
  if (typeof options === "string") options = { style: options, title, message };
  const toast = new Toast(options);
  await toast.show();
  return toast;
}

async function showHUD(title, options) {
  send({ t: "hud", text: String(title), clearRootSearch: options?.clearRootSearch, popToRoot: options?.popToRootType });
}

const Alert = { ActionStyle: { Default: "DEFAULT", Cancel: "CANCEL", Destructive: "DESTRUCTIVE" } };
async function confirmAlert(options) {
  const ok = await request("confirm", {
    title: options.title,
    message: options.message,
    primary: options.primaryAction?.title,
    dismiss: options.dismissAction?.title,
  });
  if (ok) options.primaryAction?.onAction?.();
  else options.dismissAction?.onAction?.();
  return !!ok;
}

// ---------------------------------------------------------------------------
// Portapapeles, abrir, ventana
// ---------------------------------------------------------------------------

function clipText(content) {
  if (content == null) return "";
  if (typeof content === "object") return String(content.text ?? content.html ?? content.file ?? "");
  return String(content);
}

const Clipboard = {
  async copy(content, options) { send({ t: "copy", text: clipText(content), concealed: !!options?.concealed }); },
  async paste(content) { send({ t: "paste", text: clipText(content) }); },
  async clear() { send({ t: "copy", text: "" }); },
  async readText() { return (await request("clipboardText")) ?? undefined; },
  async read() { const text = await request("clipboardText"); return { text: text ?? undefined }; },
};

async function open(target, application) {
  send({ t: "open", target: String(target), application: typeof application === "object" ? application?.path : application });
}
async function showInFinder(p) { send({ t: "open", target: path.dirname(String(p)), select: String(p) }); }
async function trash(p) { await request("trash", { paths: [].concat(p).map(String) }); }
async function closeMainWindow(options) { send({ t: "close", clearRootSearch: options?.clearRootSearch, popToRoot: options?.popToRootType }); }
async function clearSearchBar() { send({ t: "clearSearch" }); }
async function getSelectedText() {
  const text = await request("selectedText");
  if (!text) throw new Error("Unable to get selected text");
  return text;
}
async function getSelectedFinderItems() { return []; }
async function getFrontmostApplication() { return (await request("frontmostApp")) || { name: "", path: "" }; }
async function getApplications() { return []; }
async function getDefaultApplication() { throw new Error("No disponible en Vermar"); }
async function launchCommand(options) { await request("launchCommand", { name: options.name, extensionName: options.extensionName, arguments: options.arguments, context: options.context }); }
async function openExtensionPreferences() { send({ t: "openPreferences" }); }
async function openCommandPreferences() { send({ t: "openPreferences" }); }
async function updateCommandMetadata(meta) { send({ t: "metadata", subtitle: meta?.subtitle }); }
function captureException(e) { console.error(e); }

const LaunchType = { UserInitiated: "userInitiated", Background: "background" };
const PopToRootType = { Default: "default", Immediate: "immediate", Suspended: "suspended" };
const Image = { Mask: { Circle: "circle", RoundedRectangle: "roundedRectangle" } };
const DeeplinkType = { Extension: "extension", ScriptCommand: "scriptCommand" };

// ---------------------------------------------------------------------------
// Atajos de teclado (los de Raycast, con su versión de Windows)
// ---------------------------------------------------------------------------

function both(mac, win, key) {
  return { macOS: { modifiers: mac, key }, Windows: { modifiers: win, key } };
}
const Keyboard = {
  Shortcut: {
    Common: {
      Copy: both(["cmd", "shift"], ["ctrl", "shift"], "c"),
      CopyDeeplink: both(["cmd", "shift"], ["ctrl", "shift"], "c"),
      CopyName: both(["cmd", "shift"], ["ctrl", "alt"], "c"),
      CopyPath: both(["cmd", "shift"], ["ctrl", "alt"], "c"),
      Duplicate: both(["cmd"], ["ctrl", "shift"], "d"),
      Edit: both(["cmd"], ["ctrl"], "e"),
      MoveDown: both(["cmd", "shift"], ["ctrl", "shift"], "arrowDown"),
      MoveUp: both(["cmd", "shift"], ["ctrl", "shift"], "arrowUp"),
      New: both(["cmd"], ["ctrl"], "n"),
      Open: both(["cmd"], ["ctrl"], "o"),
      OpenWith: both(["cmd", "shift"], ["ctrl", "shift"], "o"),
      Pin: both(["cmd", "shift"], ["ctrl", "shift"], "p"),
      Refresh: both(["cmd"], ["ctrl"], "r"),
      Remove: both(["ctrl"], ["ctrl"], "x"),
      RemoveAll: both(["ctrl", "shift"], ["ctrl", "shift"], "x"),
      ToggleQuickLook: both(["cmd"], ["ctrl"], "y"),
    },
  },
};

// ---------------------------------------------------------------------------
// Guardar datos: LocalStorage (asíncrono) y Cache (al momento)
// ---------------------------------------------------------------------------

function jsonFile(file) {
  return {
    read() {
      try { return JSON.parse(fs.readFileSync(file, "utf8")); } catch { return {}; }
    },
    write(data) {
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, JSON.stringify(data));
    },
  };
}
const storageFile = () => jsonFile(path.join(environment.supportPath, "local-storage.json"));
const LocalStorage = {
  async getItem(key) { return storageFile().read()[key]; },
  async setItem(key, value) { const f = storageFile(); const d = f.read(); d[key] = value; f.write(d); },
  async removeItem(key) { const f = storageFile(); const d = f.read(); delete d[key]; f.write(d); },
  async allItems() { return storageFile().read(); },
  async clear() { storageFile().write({}); },
};

class Cache {
  constructor(options = {}) {
    const name = (options.namespace || "default").replace(/[^\w.-]/g, "_");
    this._file = jsonFile(path.join(environment.supportPath, "cache", name + ".json"));
    this._data = this._file.read();
    this._subscribers = [];
  }
  get storageDirectory() { return path.join(environment.supportPath, "cache"); }
  get(key) { return this._data[key]; }
  has(key) { return key in this._data; }
  get isEmpty() { return Object.keys(this._data).length === 0; }
  set(key, value) { this._data[key] = value; this._save(); this._notify(key, value); }
  remove(key) { const had = key in this._data; delete this._data[key]; this._save(); this._notify(key, undefined); return had; }
  clear(options) { this._data = {}; this._save(); if (options?.notifySubscribers !== false) this._notify(undefined, undefined); }
  // Con flecha: `useCachedState` la pasa suelta, sin su `this`.
  subscribe = (fn) => {
    this._subscribers.push(fn);
    return () => { this._subscribers = this._subscribers.filter((s) => s !== fn); };
  };
  _save() { this._file.write(this._data); }
  _notify(key, value) { for (const s of this._subscribers) s(key, value); }
}

// ---------------------------------------------------------------------------
// Lo que Vermar todavía no tiene
// ---------------------------------------------------------------------------

function unavailable(name) {
  return new Proxy(function () {}, {
    get() { throw new Error(`${name} no está disponible en Vermar.`); },
    apply() { throw new Error(`${name} no está disponible en Vermar.`); },
  });
}
const AI = Object.assign(unavailable("Raycast AI"), {});
const BrowserExtension = { getContent: unavailable("BrowserExtension"), getTabs: async () => [] };
const WindowManagement = unavailable("WindowManagement");
const Tool = {};

module.exports = {
  __setup,
  __navigation: () => navigation,
  NavigationRoot,
  // Componentes
  Action, ActionPanel, Detail, Form, Grid, List, MenuBarExtra,
  // Valores
  Alert, Color, DeeplinkType, Icon, Image, Keyboard, LaunchType, PopToRootType, Toast,
  environment,
  // Funciones
  captureException, clearSearchBar, closeMainWindow, confirmAlert, getApplications,
  getDefaultApplication, getFrontmostApplication, getPreferenceValues, getSelectedFinderItems,
  getSelectedText, launchCommand, open, openCommandPreferences, openExtensionPreferences, popToRoot,
  showHUD, showInFinder, showToast, trash, updateCommandMetadata, useNavigation,
  Clipboard, LocalStorage, Cache,
  AI, OAuth, BrowserExtension, WindowManagement, Tool,
};
