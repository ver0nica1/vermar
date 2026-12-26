// Instala una extensión: la copia a la carpeta de Vermar y baja sus
// librerías. `@raycast/api` y `@raycast/utils` no se bajan: los pone el puente.
// Si tiene una parte en Rust, baja el programa ya compilado o lo compila.
//
//   node install.js <carpeta de la extensión> <carpeta destino> [<nombre>]
//
// Escribe una línea JSON al terminar: {"ok":true} o
// {"ok":false,"code":"…","error":"…"}; `code` es para que Vermar lo diga en el
// idioma elegido: "mac-only", "oauth", "rust-missing" o "rust-build".

const fs = require("fs");
const path = require("path");
const { execSync, spawnSync } = require("child_process");
const { inspect } = require("./src/compat");
const { supported: canSignIn } = require("./src/oauth");
const { programName, programPath } = require("./src/rust");

const SKIP = new Set(["node_modules", ".git", ".vermar", "target"]);
// Las capturas de la Tienda. Solo en la raíz: más adentro, una carpeta con ese
// nombre es parte del código.
const SKIP_ROOT = new Set(["metadata", "media"]);

/** Los programas en Rust ya compilados (`<extensión>--<programa>.exe`). */
const PROGRAMS =
  process.env.VERMAR_RUST_PROGRAMS ||
  "https://github.com/ver0nica1/raycast-extensions/releases/download/windows-rust";

function fail(code, message) {
  throw Object.assign(new Error(message), { code });
}

function copy(from, to, root = true) {
  fs.mkdirSync(to, { recursive: true });
  for (const entry of fs.readdirSync(from, { withFileTypes: true })) {
    if (SKIP.has(entry.name) || (root && SKIP_ROOT.has(entry.name))) continue;
    const a = path.join(from, entry.name);
    const b = path.join(to, entry.name);
    if (entry.isDirectory()) copy(a, b, false);
    else fs.copyFileSync(a, b);
  }
}

/** Baja el programa ya compilado. `false` si no está publicado. */
async function download(url, file) {
  try {
    const res = await fetch(url, { headers: { "User-Agent": "vermar" }, signal: AbortSignal.timeout(60_000) });
    if (!res.ok) return false;
    const bytes = Buffer.from(await res.arrayBuffer());
    if (bytes.subarray(0, 2).toString("latin1") !== "MZ") return false; // no es un .exe
    fs.writeFileSync(file, bytes);
    return true;
  } catch {
    return false;
  }
}

function hasCargo() {
  return spawnSync("cargo", ["--version"], { stdio: "ignore", windowsHide: true }).status === 0;
}

/** Compila la carpeta de Rust `crate` en este equipo y deja el .exe en `file`. */
function build(crate, file) {
  const target = path.join(crate, "target");
  const locked = fs.existsSync(path.join(crate, "Cargo.lock")) ? ["--locked"] : [];
  const run = spawnSync("cargo", ["build", "--release", ...locked, "--message-format=json", "--target-dir", target], {
    cwd: crate,
    encoding: "utf8",
    maxBuffer: 64 << 20,
    windowsHide: true,
  });
  const exe = (run.stdout || "")
    .split("\n")
    .filter((line) => line.includes('"compiler-artifact"'))
    .map((line) => JSON.parse(line).executable)
    .filter(Boolean)
    .pop();
  if (run.status !== 0 || !exe) {
    const why = (run.stderr || "").split("\n").find((l) => l.startsWith("error")) || run.error?.message || "";
    fail("rust-build", `No se pudo compilar la parte en Rust. ${why}`.trim());
  }
  fs.copyFileSync(exe, file);
  fs.rmSync(target, { recursive: true, force: true });
}

async function rustPrograms(name, to, crates) {
  for (const crate of crates) {
    const file = programPath(to, crate);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    if (await download(`${PROGRAMS}/${name}--${programName(to, crate)}.exe`, file)) continue;
    if (!fs.existsSync(path.join(crate, "Cargo.toml"))) fail("rust-build", "Falta su Cargo.toml.");
    if (!hasCargo()) {
      fail("rust-missing", "Esta extensión tiene una parte en Rust que todavía no está compilada.");
    }
    build(crate, file);
  }
}

async function main() {
  const [from, to] = process.argv.slice(2, 4).map((p) => path.resolve(p));
  const manifest = JSON.parse(fs.readFileSync(path.join(from, "package.json"), "utf8"));
  const name = process.argv[4] || manifest.name;
  const platforms = manifest.platforms || ["macOS"];
  if (!platforms.includes("Windows")) fail("mac-only", "Esta extensión es solo para Mac.");
  if (!canSignIn(name) && inspect(from).oauth) {
    fail("oauth", "Esta extensión inicia sesión a través de Raycast, y Vermar todavía no puede.");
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
  await rustPrograms(name, to, inspect(to).crates);
  if (Object.keys(deps).length) {
    execSync("npm install --omit=dev --no-audit --no-fund --legacy-peer-deps --ignore-scripts", {
      cwd: to,
      stdio: ["ignore", "ignore", "pipe"],
      windowsHide: true,
    });
  }
}

main().then(
  () => process.stdout.write(JSON.stringify({ ok: true }) + "\n"),
  (e) => {
    process.stdout.write(JSON.stringify({ ok: false, code: e.code, error: String(e.message || e) }) + "\n");
    process.exitCode = 1;
  },
);
