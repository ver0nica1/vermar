// Qué necesita una extensión además de Node, mirando su código. Lo usan el
// instalador (`install.js`) y el catálogo (`scripts/sync-raycast-catalog.js`).

const fs = require("fs");
const path = require("path");

/** Archivos de código (no pruebas ni tipos). */
function isSource(file) {
  return /\.(ts|tsx|js|jsx|mjs|cjs)$/.test(file) && !/\.d\.ts$|\.test\.|\.spec\.|(^|[\\/])__tests__[\\/]/.test(file);
}

/** ¿Pide iniciar sesión con las cuentas de Raycast (OAuth)? Las que también
 * aceptan una clave propia sí funcionan: usan `personalAccessToken` o tienen
 * una contraseña opcional en sus opciones (la obligatoria, o el «secreto» de
 * una app propia, son parte del inicio de sesión). */
function needsOAuth(manifest, sources) {
  let oauth = false;
  let ownToken = (manifest.preferences || []).some(
    (p) => p.type === "password" && !p.required && !/secret/i.test(p.name),
  );
  for (const text of sources) {
    if (/\bnew\s+OAuth\.PKCEClient\b|\bnew\s+OAuthService\b|\bOAuthService\.\w+\(/.test(text)) oauth = true;
    if (/\bpersonalAccessToken\b/.test(text)) ownToken = true;
  }
  return oauth && !ownToken;
}

/** Lo que se importa con `rust:` (rutas relativas al archivo que lo importa). */
function rustImports(text) {
  return [...text.matchAll(/(?:from|import)\s*\(?\s*["']rust:([^"']+)["']/g)].map((m) => m[1]);
}

/** Todos los archivos de código de la carpeta `src` de una extensión. */
function sourceFiles(extDir) {
  const out = [];
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (isSource(full)) out.push(full);
    }
  };
  const src = path.join(extDir, "src");
  if (fs.existsSync(src)) walk(src);
  return out;
}

/** Revisa una extensión en disco: `{ oauth, crates }`. `crates` son las
 * carpetas de los programas en Rust que usa (dentro de la extensión). */
function inspect(extDir) {
  const manifest = JSON.parse(fs.readFileSync(path.join(extDir, "package.json"), "utf8"));
  const texts = [];
  const crates = new Set();
  const root = path.resolve(extDir) + path.sep;
  for (const file of sourceFiles(extDir)) {
    const text = fs.readFileSync(file, "utf8");
    texts.push(text);
    for (const rel of rustImports(text)) {
      const dir = path.resolve(path.dirname(file), rel);
      if (!dir.startsWith(root)) throw new Error(`Ruta de Rust fuera de la extensión: ${rel}`);
      crates.add(dir);
    }
  }
  return { oauth: needsOAuth(manifest, texts), crates: [...crates] };
}

module.exports = { inspect, isSource, needsOAuth, rustImports };
