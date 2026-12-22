// Instala una extensión: la copia a la carpeta de Vermar y baja sus
// librerías. `@raycast/api` y `@raycast/utils` no se bajan: los pone el puente.
//
//   node install.js <carpeta de la extensión> <carpeta destino>
//
// Escribe una línea JSON al terminar: {"ok":true} o {"ok":false,"error":"…"}.

const fs = require("fs");
const path = require("path");
const { execSync } = require("child_process");

const SKIP = new Set(["node_modules", ".git", ".vermar", "metadata", "media"]);

function copy(from, to) {
  fs.mkdirSync(to, { recursive: true });
  for (const entry of fs.readdirSync(from, { withFileTypes: true })) {
    if (SKIP.has(entry.name)) continue;
    const a = path.join(from, entry.name);
    const b = path.join(to, entry.name);
    if (entry.isDirectory()) copy(a, b);
    else fs.copyFileSync(a, b);
  }
}

function main() {
  const [from, to] = process.argv.slice(2).map((p) => path.resolve(p));
  const manifest = JSON.parse(fs.readFileSync(path.join(from, "package.json"), "utf8"));
  const platforms = manifest.platforms || ["macOS"];
  if (!platforms.includes("Windows")) {
    throw new Error("Esta extensión es solo para Mac.");
  }
  copy(from, to);
  const deps = { ...(manifest.dependencies || {}) };
  delete deps["@raycast/api"];
  delete deps["@raycast/utils"];
  // El package.json instalado solo lleva lo que hay que bajar.
  const installed = { ...manifest, dependencies: deps, devDependencies: {} };
  delete installed.scripts;
  fs.writeFileSync(path.join(to, "package.json"), JSON.stringify(installed, null, 2));
  fs.rmSync(path.join(to, "package-lock.json"), { force: true });
  if (Object.keys(deps).length) {
    execSync("npm install --omit=dev --no-audit --no-fund --legacy-peer-deps --ignore-scripts", {
      cwd: to,
      stdio: ["ignore", "ignore", "pipe"],
      windowsHide: true,
    });
  }
}

try {
  main();
  process.stdout.write(JSON.stringify({ ok: true }) + "\n");
} catch (e) {
  process.stdout.write(JSON.stringify({ ok: false, error: String(e.message || e) }) + "\n");
  process.exit(1);
}
