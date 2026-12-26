// Las partes en Rust de una extensión (`import { medir } from "rust:../rust/x"`).
//
// En Raycast cada una es un programa aparte: se corre con el nombre de la
// función, recibe los argumentos en JSON por la entrada y contesta en JSON por
// la salida. Aquí igual. El programa ya compilado va en `.vermar/rust`.

const fs = require("fs");
const path = require("path");
const { spawn } = require("child_process");

/** El nombre del programa de una carpeta de Rust: la ruta dentro de la
 * extensión (`rust/ruler` → `rust-ruler`), para que no se repita. */
function programName(extDir, crateDir) {
  return path.relative(extDir, crateDir).split(path.sep).join("-").replace(/[^\w.-]/g, "_");
}

function programPath(extDir, crateDir) {
  return path.join(extDir, ".vermar", "rust", programName(extDir, crateDir) + ".exe");
}

/** Las funciones que una carpeta de Rust ofrece (las marcadas `#[raycast]`). */
function exportedFunctions(crateDir) {
  const names = new Set();
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name !== "target") walk(full);
      } else if (entry.name.endsWith(".rs")) {
        const text = fs.readFileSync(full, "utf8");
        // Entre `#[raycast]` y `fn` puede haber otros atributos o comentarios.
        const marked = /#\[(?:\w+::)*raycast\]\s*(?:(?:#\[[^\]]*\]|\/\/[^\n]*\n)\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)/g;
        for (const m of text.matchAll(marked)) names.add(m[1]);
      }
    }
  };
  walk(crateDir);
  return [...names];
}

/** Corre la función `name` del programa `exe` y devuelve lo que contesta. */
function call(exe, name, args) {
  return new Promise((resolve, reject) => {
    const fail = (message) => {
      // Muchas extensiones atrapan el error y solo dicen «falló»: se guarda
      // para agregarlo a ese aviso (ver `Toast` en api.js).
      globalThis.__vermarNativeError = message;
      console.error(`${path.basename(exe)} ${name}: ${message}`);
      reject(new Error(message));
    };
    // Sin `windowsHide`: escondería también las ventanas del programa.
    const child = spawn(exe, [name], { stdio: ["pipe", "pipe", "pipe"] });
    let out = "";
    let err = "";
    child.stdout.setEncoding("utf8").on("data", (d) => (out += d));
    child.stderr.setEncoding("utf8").on("data", (d) => (err += d));
    child.stdin.on("error", () => {});
    child.on("error", (e) => fail(e.message));
    child.on("close", (code) => {
      if (code !== 0) return fail(err.trim().replace(/^Error:\s*/, "") || `código ${code}`);
      const last = out.trim().split("\n").pop();
      try {
        resolve(last ? JSON.parse(last) : undefined);
      } catch {
        fail(`respuesta inesperada: ${last.slice(0, 200)}`);
      }
    });
    child.stdin.end(JSON.stringify(args.map((a) => (a === undefined ? null : a))));
  });
}

/** El módulo que ve la extensión: una función por cada una de Rust. */
function moduleSource(extDir, crateDir) {
  const exe = programPath(extDir, crateDir);
  if (!fs.existsSync(exe)) {
    throw new Error("Falta una parte de esta extensión. Desinstálala y vuelve a instalarla desde la Tienda.");
  }
  const lines = [`const { call } = require(${JSON.stringify(__filename)});`];
  for (const name of exportedFunctions(crateDir)) {
    lines.push(`export const ${name} = (...args) => call(${JSON.stringify(exe)}, ${JSON.stringify(name)}, args);`);
  }
  return lines.join("\n");
}

module.exports = { call, exportedFunctions, moduleSource, programName, programPath };
