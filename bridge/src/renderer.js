// Dibuja con React lo que muestra una extensión, pero en vez de pantalla arma
// un árbol de datos (List, List.Item, Action, …) que se manda a Vermar.

const Reconciler = require("react-reconciler");
const { DefaultEventPriority } = require("react-reconciler/constants");
const React = require("react");

let nextId = 1;
/** id → nodo, para encontrar a quién le llega cada evento de Vermar. */
const nodes = new Map();
let currentPriority = DefaultEventPriority;

function makeNode(type, props) {
  const node = { id: nextId++, type, props, children: [], hidden: false };
  nodes.set(node.id, node);
  return node;
}

function forget(node) {
  nodes.delete(node.id);
  for (const child of node.children) forget(child);
}

function insert(parent, child, before) {
  const list = parent.children;
  const old = list.indexOf(child);
  if (old >= 0) list.splice(old, 1);
  const at = before ? list.indexOf(before) : -1;
  if (at >= 0) list.splice(at, 0, child);
  else list.push(child);
}

function remove(parent, child) {
  const at = parent.children.indexOf(child);
  if (at >= 0) parent.children.splice(at, 1);
  forget(child);
}

function createRenderer(onCommit) {
  const config = {
    rendererPackageName: "vermar-bridge",
    rendererVersion: "0.1.0",
    supportsMutation: true,
    supportsPersistence: false,
    supportsHydration: false,
    supportsMicrotasks: true,
    supportsResources: false,
    supportsSingletons: false,
    supportsTestSelectors: false,
    isPrimaryRenderer: true,
    warnsIfNotActing: false,
    noTimeout: -1,
    NotPendingTransition: null,
    HostTransitionContext: React.createContext(null),

    createInstance: (type, props) => makeNode(type, props),
    // El texto suelto no se muestra en Raycast: se guarda pero no se manda.
    createTextInstance: (text) => makeNode("#text", { text }),
    appendInitialChild: (parent, child) => parent.children.push(child),
    appendChild: (parent, child) => insert(parent, child),
    appendChildToContainer: (root, child) => insert(root, child),
    insertBefore: (parent, child, before) => insert(parent, child, before),
    insertInContainerBefore: (root, child, before) => insert(root, child, before),
    removeChild: remove,
    removeChildFromContainer: remove,
    clearContainer: (root) => {
      root.children.forEach(forget);
      root.children = [];
    },
    commitUpdate: (node, _type, _old, props) => {
      node.props = props;
    },
    commitTextUpdate: (node, _old, text) => {
      node.props = { text };
    },
    resetTextContent: () => {},
    hideInstance: (node) => (node.hidden = true),
    unhideInstance: (node) => (node.hidden = false),
    hideTextInstance: (node) => (node.hidden = true),
    unhideTextInstance: (node) => (node.hidden = false),
    detachDeletedInstance: () => {},
    finalizeInitialChildren: () => false,
    commitMount: () => {},
    shouldSetTextContent: () => false,
    getRootHostContext: () => ({}),
    getChildHostContext: (parent) => parent,
    getPublicInstance: (node) => node,
    prepareForCommit: () => null,
    resetAfterCommit: () => onCommit(),
    preparePortalMount: () => {},
    scheduleTimeout: setTimeout,
    cancelTimeout: clearTimeout,
    scheduleMicrotask: queueMicrotask,
    getInstanceFromNode: () => null,
    beforeActiveInstanceBlur: () => {},
    afterActiveInstanceBlur: () => {},
    prepareScopeUpdate: () => {},
    getInstanceFromScope: () => null,
    setCurrentUpdatePriority: (p) => (currentPriority = p),
    getCurrentUpdatePriority: () => currentPriority,
    resolveUpdatePriority: () => currentPriority || DefaultEventPriority,
    resolveEventType: () => null,
    resolveEventTimeStamp: () => -1.1,
    trackSchedulerEvent: () => {},
    shouldAttemptEagerTransition: () => false,
    requestPostPaintCallback: () => {},
    maySuspendCommit: () => false,
    maySuspendCommitOnUpdate: () => false,
    maySuspendCommitInSyncRender: () => false,
    preloadInstance: () => true,
    startSuspendingCommit: () => {},
    suspendInstance: () => {},
    waitForCommitToBeReady: () => null,
    getSuspendedCommitReason: () => null,
    resetFormInstance: () => {},
    bindToConsole: (method, args) => Function.prototype.bind.apply(console[method], [console].concat(args)),
  };
  // Lo que esta versión de React pida y no esté arriba (vistas de transición,
  // hidratación…) no se usa aquí: una función vacía basta.
  const safe = new Proxy(config, {
    get(target, key) {
      if (key in target) return target[key];
      if (typeof key === "string" && /^(supports|is|warns)/.test(key)) return false;
      return () => null;
    },
  });
  return Reconciler(safe);
}

/** Lo que se le manda a Vermar de un nodo: sus datos (sin funciones), qué
 * eventos escucha y sus hijos. Los `Slot` (acciones, detalle…) van aparte. */
function serialize(node) {
  const props = {};
  const on = [];
  for (const [key, value] of Object.entries(node.props || {})) {
    if (key === "children" || key === "key" || key === "ref") continue;
    if (typeof value === "function") on.push(key);
    else if (value !== undefined && !React.isValidElement(value)) props[key] = plain(value);
  }
  const out = { id: node.id, type: node.type, props };
  if (on.length) out.on = on;
  const children = [];
  for (const child of node.children) {
    if (child.hidden || child.type === "#text") continue;
    if (child.type === "Slot") {
      const inner = child.children.find((c) => !c.hidden && c.type !== "#text");
      if (inner) (out.slots ||= {})[child.props.name] = serialize(inner);
    } else if (child.type === "Fragment") {
      for (const c of child.children) if (!c.hidden && c.type !== "#text") children.push(serialize(c));
    } else {
      children.push(serialize(child));
    }
  }
  if (children.length) out.children = children;
  return out;
}

/** Quita funciones, elementos y referencias circulares de un valor. */
function plain(value, seen = new Set()) {
  if (value === null || typeof value !== "object") return typeof value === "function" ? undefined : value;
  if (value instanceof Date) return value.toISOString();
  if (seen.has(value) || React.isValidElement(value)) return undefined;
  seen.add(value);
  if (Array.isArray(value)) return value.map((v) => plain(v, seen));
  const out = {};
  for (const [k, v] of Object.entries(value)) {
    const p = plain(v, seen);
    if (p !== undefined) out[k] = p;
  }
  return out;
}

module.exports = { createRenderer, serialize, nodes };
