// El puente: corre un comando de una extensión hecha para Raycast y le cuenta
// a Vermar qué mostrar.
//
//   node host.js --ext <carpeta de la extensión> --command <nombre>
//                [--support <carpeta para sus datos>] [--cache <carpeta>]
//                [--prefs <archivo JSON con sus preferencias>]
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
const commandName = arg("command");
const manifest = JSON.parse(fs.readFileSync(path.join(extDir, "package.json"), "utf8"));
const command = (manifest.commands || []).find((c) => c.name === commandName);
if (!command) {
  fail(new Error(`La extensión no tiene el comando "${commandName}".`));
  process.exit(1);
}
const supportDir = path.resolve(arg("support", path.join(extDir, ".vermar", "support")));
const cacheDir = path.resolve(arg("cache", path.join(extDir, ".vermar", "build")));

/** Las preferencias: las que el usuario guardó y, si no, las de fábrica. */
function preferences() {
  let saved = {};
  const file = arg("prefs");
  if (file && fs.existsSync(file)) saved = JSON.parse(fs.readFileSync(file, "utf8"));
  const out = {};
  for (const p of [...(manifest.preferences || []), ...(command.preferences || [])]) {
    if (p.name in saved) out[p.name] = saved[p.name];
    else if (p.default !== undefined) out[p.name] = p.default;
    else if (p.type === "checkbox") out[p.name] = false;
    else if (p.type === "dropdown") out[p.name] = p.data?.[0]?.value;
  }
  return { ...out, ...saved };
}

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
    nodePaths: [path.join(extDir, "node_modules"), path.join(__dirname, "node_modules")],
    logLevel: "silent",
    loader: { ".node": "file", ".png": "file", ".svg": "text", ".md": "text" },
    plugins: [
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
  });
  return outfile;
}

async function main() {
  const api = require("./src/api");
  api.__setup({
    environment: {
      extensionName: manifest.name,
      commandName,
      commandMode: command.mode,
      assetsPath: path.join(extDir, "assets"),
      supportPath: supportDir,
      ownerOrAuthorName: manifest.owner || manifest.author,
    },
    preferences: preferences(),
  });
  const file = await bundle();
  const mod = require(file);
  const run = mod.default || mod;
  const props = { arguments: {}, launchType: "userInitiated", launchContext: undefined, fallbackText: undefined };

  if (command.mode !== "view") {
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

  const input = readline.createInterface({ input: process.stdin });
  input.on("line", (line) => {
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      return;
    }
    if (message.t === "reply") return reply(message);
    if (message.t === "pop") return api.__navigation()?.pop();
    if (message.t === "event") {
      const node = nodes.get(message.node);
      const fn = node && node.props[message.name];
      if (typeof fn !== "function") return;
      try {
        const result = fn(...(message.args || []));
        if (result && typeof result.catch === "function") result.catch(fail);
      } catch (e) {
        fail(e);
      }
    }
  });
  input.on("close", () => process.exit(0));
}

main().catch((e) => {
  fail(e);
  setImmediate(() => process.exit(1));
});
