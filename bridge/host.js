// El puente: corre un comando de una extensión hecha para Raycast y le cuenta
// a Vermar qué mostrar.
//
//   node host.js --ext <carpeta de la extensión> --command <nombre>
//                [--support <carpeta para sus datos>] [--cache <carpeta>]
//                [--prefs <archivo JSON con sus preferencias>]
//
// Las contraseñas de sus preferencias llegan en `VERMAR_SECRETS` (JSON) y lo
// de iniciar sesión en `VERMAR_LOGIN` (ver `src/oauth.js`).
//
// Salida: una línea JSON por mensaje (ver `src/channel.js`). Entrada: los
// eventos de Vermar (clic en una acción, lo que se escribe, Esc…).

const fs = require("fs");
const path = require("path");
const readline = require("readline");

// Lo que la extensión escriba con console.log va a los registros, no a Vermar.
for (const level of ["log", "info", "warn", "error", "debug"]) {
  console[level] = (...args) => process.stderr.write(args.map(String).join(" ") + "\n");
}

const { send, reply } = require("./src/channel");
const { moduleSource } = require("./src/rust");
const oauth = require("./src/oauth");

/** Cuánto se espera a que se deje de escribir (ms). */
const TYPING = 400;

// Se quita del entorno enseguida: los programas que abra la extensión no la heredan.
const secrets = JSON.parse(process.env.VERMAR_SECRETS || "{}");
delete process.env.VERMAR_SECRETS;
const login = JSON.parse(process.env.VERMAR_LOGIN || "{}");
delete process.env.VERMAR_LOGIN;
/** Con qué se abrió: los datos escritos al lado de la búsqueda, o lo que
 * mandó otro comando (`{ arguments, context, type }`). */
const launch = JSON.parse(process.env.VERMAR_LAUNCH || "{}");
delete process.env.VERMAR_LAUNCH;
const theme = process.env.VERMAR_THEME === "light" ? "light" : "dark";

function fail(error) {
  send({ t: "error", message: String(error?.message || error), stack: error?.stack });
}
process.on("uncaughtException", fail);
process.on("unhandledRejection", fail);

function arg(name, fallback) {
  const i = process.argv.indexOf("--" + name);
  return i > 0 ? process.argv[i + 1] : fallback;
}

const extDir = path.resolve(arg("ext"));
const slug = path.basename(extDir);
const commandName = arg("command");
const manifest = JSON.parse(fs.readFileSync(path.join(extDir, "package.json"), "utf8"));
const command = (manifest.commands || []).find((c) => c.name === commandName);
if (!command) {
  fail(new Error(`La extensión no tiene el comando "${commandName}".`));
  process.exit(1);
}
const supportDir = path.resolve(arg("support", path.join(extDir, ".vermar", "support")));
const cacheDir = path.resolve(arg("cache", path.join(extDir, ".vermar", "build")));

/** Las preferencias: las que el usuario guardó en Ajustes y, si no, las de
 * fábrica. Las de un comando se guardan como `<comando>/<nombre>`: dos
 * comandos pueden tener una con el mismo nombre. */
function preferences() {
  let saved = {};
  const file = arg("prefs");
  if (file && fs.existsSync(file)) saved = JSON.parse(fs.readFileSync(file, "utf8"));
  saved = { ...saved, ...secrets };
  const out = {};
  const read = (list, prefix) => {
    for (const p of list || []) {
      const key = prefix + p.name;
      // Algunas traen un valor distinto para Mac y para Windows.
      const own = p.default && typeof p.default === "object" ? p.default.Windows : p.default;
      if (key in saved) out[p.name] = saved[key];
      else if (own !== undefined) out[p.name] = own;
      else if (p.type === "checkbox") out[p.name] = false;
      else if (p.type === "dropdown") out[p.name] = p.data?.[0]?.value;
      if (p.type === "appPicker" && typeof out[p.name] === "string" && out[p.name]) {
        const app = out[p.name];
        out[p.name] = { name: path.basename(app, path.extname(app)), path: app };
      }
    }
  };
  read(manifest.preferences, "");
  read(command.preferences, command.name + "/");
  return out;
}

/** Las partes que no son JavaScript: `rust:` corre el programa de Windows y
 * `swift:` (Mac) solo falla si de verdad se usa. */
const nativeParts = {
  name: "vermar-native",
  setup(build) {
    build.onResolve({ filter: /^(rust|swift):/ }, (a) => {
      const [, kind, rel] = /^(rust|swift):(.*)$/.exec(a.path);
      return { path: path.resolve(a.resolveDir, rel), namespace: "vermar-" + kind };
    });
    build.onLoad({ filter: /.*/, namespace: "vermar-rust" }, (a) => ({
      contents: moduleSource(extDir, a.path),
      resolveDir: __dirname,
      loader: "js",
    }));
    build.onLoad({ filter: /.*/, namespace: "vermar-swift" }, () => ({
      // Como prototipo: esbuild copia los módulos y así cualquier nombre sigue sirviendo.
      contents: `module.exports = Object.create(new Proxy({}, {
        get: (_, name) => typeof name === "symbol" || name === "then" ? undefined
          : () => { throw new Error("Esta parte es solo para Mac."); },
      }));`,
      loader: "js",
    }));
  },
};

/** El inicio de sesión: el código de la extensión usa la dirección de Vermar. */
const oauthFile = path.join(__dirname, "src", "oauth.js");
const ownLogin = {
  name: "vermar-login",
  setup(build) {
    const src = path.join(extDir, "src") + path.sep;
    build.onLoad({ filter: /\.[cm]?[jt]sx?$/ }, async (a) => {
      if (!a.path.startsWith(src)) return undefined;
      const loader = path.extname(a.path).replace(/^\.[cm]?/, "");
      return { contents: oauth.adapt(await fs.promises.readFile(a.path, "utf8")), loader };
    });
    // Las que no usan el `fetch` de Node, también con lo de la app propia.
    build.onResolve({ filter: /^node-fetch$/ }, (a) =>
      a.namespace === "file" && a.importer.startsWith(src) ? { path: a.resolveDir, namespace: "vermar-fetch" } : undefined);
    build.onLoad({ filter: /.*/, namespace: "vermar-fetch" }, (a) => ({
      contents: `import real from "node-fetch"; import { ownFetch } from ${JSON.stringify(oauthFile)};
        export * from "node-fetch"; export default ownFetch(real);`,
      resolveDir: a.path,
      loader: "js",
    }));
  },
};

/** Empaqueta el comando (TypeScript, JSX) en un solo archivo. React, el API y
 * el renderer quedan afuera: tienen que ser los mismos que usa el puente. */
async function bundle() {
  const esbuild = require("esbuild");
  const base = path.join(extDir, "src", commandName);
  const entry = [".tsx", ".ts", ".jsx", ".js", "/index.tsx", "/index.ts", "/index.jsx", "/index.js"]
    .map((ext) => base + ext)
    .find((f) => fs.existsSync(f));
  if (!entry) throw new Error(`No encuentro el código del comando "${commandName}".`);
  const outfile = path.join(cacheDir, commandName + ".js");
  const shared = {
    react: require.resolve("react"),
    "react/jsx-runtime": require.resolve("react/jsx-runtime"),
    "react/jsx-dev-runtime": require.resolve("react/jsx-dev-runtime"),
    "@raycast/api": require.resolve("./src/api"),
  };
  await esbuild.build({
    entryPoints: [entry],
    outfile,
    bundle: true,
    platform: "node",
    format: "cjs",
    target: "node22",
    jsx: "automatic",
    absWorkingDir: extDir,
    // `require` de un módulo de Node por su ruta (ver `src/rust.js`).
    external: [path.join(__dirname, "src", "rust.js"), oauthFile],
    nodePaths: [path.join(extDir, "node_modules"), path.join(__dirname, "node_modules")],
    logLevel: "silent",
    loader: { ".node": "file", ".png": "file", ".svg": "text", ".md": "text" },
    plugins: [
      nativeParts,
      ...(oauth.supported(slug) ? [ownLogin] : []),
      {
        name: "vermar-shared",
        setup(build) {
          build.onResolve({ filter: /^(react(\/jsx-(dev-)?runtime)?|@raycast\/api)$/ }, (a) => ({
            path: shared[a.path],
            external: true,
          }));
        },
      },
    ],
  }).catch((e) => {
    // Solo el motivo, sin la lista de archivos de esbuild.
    throw e.errors?.length ? new Error(e.errors[0].text) : e;
  });
  return outfile;
}

/** Lo que manda Vermar, un mensaje por renglón. */
function listen(handle) {
  const input = readline.createInterface({ input: process.stdin });
  input.on("line", (line) => {
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      return;
    }
    handle(message);
  });
  input.on("close", () => process.exit(0));
}

async function main() {
  oauth.setup({ slug, ...login });
  const api = require("./src/api");
  api.__setup({
    environment: {
      extensionName: manifest.name,
      commandName,
      commandMode: command.mode,
      launchType: launch.type || "userInitiated",
      appearance: theme,
      theme,
      assetsPath: path.join(extDir, "assets"),
      supportPath: supportDir,
      ownerOrAuthorName: manifest.owner || manifest.author,
    },
    preferences: preferences(),
  });
  const file = await bundle();
  const mod = require(file);
  const run = mod.default || mod;
  // Los que no se llenan llegan vacíos.
  const args = Object.fromEntries((command.arguments || []).map((a) => [a.name, ""]));
  const props = {
    arguments: { ...args, ...launch.arguments },
    launchType: launch.type || "userInitiated",
    launchContext: launch.context,
    fallbackText: launch.fallbackText,
  };

  if (command.mode !== "view") {
    listen((message) => message.t === "reply" ? reply(message) : undefined);
    await run(props);
    send({ t: "done" });
    return setImmediate(() => process.exit(0));
  }

  const React = require("react");
  const { createRenderer, serialize, nodes } = require("./src/renderer");
  const root = { children: [] };
  let pending = false;
  const flush = () => {
    pending = false;
    const views = root.children.filter((v) => v.type === "View");
    const top = views[views.length - 1];
    const view = top && top.children.find((c) => !c.hidden && c.type !== "#text");
    send({ t: "render", depth: views.length, root: view ? serialize(view) : null });
  };
  const renderer = createRenderer(() => {
    if (!pending) {
      pending = true;
      setImmediate(flush);
    }
  });
  const container = renderer.createContainer(root, 1, null, false, null, "", fail, fail, fail, null);
  const Root = api.NavigationRoot;
  renderer.updateContainer(React.createElement(Root, { root: React.createElement(run, props) }), container, null, null);

  const dispatch = (message) => {
    const node = nodes.get(message.node);
    const fn = node && node.props[message.name];
    if (typeof fn !== "function") return;
    try {
      const result = fn(...(message.args || []));
      if (result && typeof result.catch === "function") result.catch(fail);
    } catch (e) {
      fail(e);
    }
  };
  // Con `throttle`, la extensión busca cuando se deja de escribir, no en cada letra.
  let typing;
  listen((message) => {
    if (message.t === "reply") return reply(message);
    if (message.t === "toastAction") return Promise.resolve(api.__toastAction()).catch(fail);
    if (message.t === "pop") return api.__navigation()?.pop();
    if (message.t !== "event") return;
    if (message.name === "onSearchTextChange") {
      clearTimeout(typing);
      if (message.args[0] && nodes.get(message.node)?.props.throttle) {
        typing = setTimeout(dispatch, TYPING, message);
        return;
      }
    }
    dispatch(message);
  });
}

main().catch((e) => {
  fail(e);
  setImmediate(() => process.exit(1));
});
