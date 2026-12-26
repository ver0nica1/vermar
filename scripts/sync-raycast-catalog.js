// Genera crates/vermar-extensions/data/catalog.json a partir del fork de
// extensiones de Raycast (ver0nica1/raycast-extensions), tomando todas las
// extensiones compatibles con Windows con sus descripciones de comandos y
// colaboradores.
//
// También revisa su código para marcar las que piden iniciar sesión con OAuth
// (`o`: Vermar todavía no puede) y las que tienen una parte en Rust (`r`).
//
// Van de la más a la menos descargada en Raycast (`w`), según su lista pública.
//
// Uso:
//   node scripts/sync-raycast-catalog.js [carpeta de un clon del fork]
//
// Del clon solo se usa la lista de archivos (sirve uno parcial). Si no se da,
// se baja uno temporal sin contenido.

const fs = require("fs");
const os = require("os");
const path = require("path");
const { execFileSync } = require("child_process");
const { isSource, needsOAuth, rustImports } = require("../bridge/src/compat");

const REPO = "ver0nica1/raycast-extensions";
const BRANCH = "main";
const OUT = path.join(__dirname, "..", "crates", "vermar-extensions", "data", "catalog.json");

const CATEGORY_MAP = {
  Productivity: 0,
  Applications: 0,
  Finance: 0,
  Other: 0,
  System: 1,
  Security: 1,
  "Developer Tools": 2,
  Documentation: 2,
  Data: 2,
  "Design Tools": 3,
  Media: 4,
  Fun: 4,
  Web: 5,
  News: 5,
  Communication: 5,
};

function mapCategories(raw) {
  const out = [];
  for (const name of raw || []) {
    const idx = CATEGORY_MAP[name];
    if (idx !== undefined && !out.includes(idx)) out.push(idx);
  }
  return out.length ? out : [0];
}

function uniquePeople(list, limit) {
  const seen = new Set();
  const out = [];
  for (const raw of list || []) {
    const name = typeof raw === "string" ? raw.trim() : "";
    if (!name) continue;
    const key = name.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(name);
    if (out.length >= limit) break;
  }
  return out;
}

/** Los archivos de código de cada extensión: `{ slug: [ruta, …] }`. */
function listSources() {
  let clone = process.argv[2];
  let temp;
  if (!clone) {
    temp = clone = fs.mkdtempSync(path.join(os.tmpdir(), "vermar-catalogo-"));
    execFileSync("git", ["clone", "--quiet", "--depth=1", "--filter=blob:none", "--no-checkout",
      `https://github.com/${REPO}`, clone]);
  }
  const files = execFileSync("git", ["-C", clone, "ls-tree", "-r", "--name-only", "HEAD", "extensions"], {
    encoding: "utf8",
    maxBuffer: 256 << 20,
  });
  if (temp) fs.rmSync(temp, { recursive: true, force: true });
  const out = {};
  for (const file of files.split("\n")) {
    const parts = file.split("/");
    if (parts[2] === "src" && isSource(file)) (out[parts[1]] ??= []).push(file);
  }
  return out;
}

const raw = (file) =>
  `https://raw.githubusercontent.com/${REPO}/${BRANCH}/${file.split("/").map(encodeURIComponent).join("/")}`;

/** Cuántas descargas a la vez: con muchas más, GitHub corta la conexión. */
let free = 32;
const queue = [];

/** Baja un texto, con varios intentos. */
async function text(url) {
  if (free > 0) free--;
  else await new Promise((next) => queue.push(next));
  try {
    for (let attempt = 0; ; attempt++) {
      try {
        const res = await fetch(url, { signal: AbortSignal.timeout(15_000) });
        if (res.ok) return await res.text();
        throw new Error(`HTTP ${res.status}: ${url}`);
      } catch (e) {
        if (attempt >= 4) throw e;
      }
      await new Promise((r) => setTimeout(r, 500 * 2 ** attempt));
    }
  } finally {
    const next = queue.shift();
    if (next) next();
    else free++;
  }
}

const STORE = "https://backend.raycast.com/api/v1";

/** Las descargas en Raycast de cada extensión, por su carpeta en el repositorio. */
async function listDownloads() {
  const out = new Map();
  for (let page = 1; ; page++) {
    const { data } = JSON.parse(await text(`${STORE}/store_listings?page=${page}&per_page=500`));
    if (!data.length) return out;
    for (const e of data) out.set((e.relative_path || "").split("/")[1], e.download_count);
  }
}

/** Algunas no salen en la lista (Kill Process, Color Picker…): se piden aparte. */
async function downloadsOf(author, name) {
  const res = await fetch(`${STORE}/extensions/${author}/${name}`, { signal: AbortSignal.timeout(15_000) });
  if (res.status === 404) return 0;
  if (!res.ok) throw new Error(`Raycast HTTP ${res.status}: ${name}`);
  return (await res.json()).download_count;
}

async function main() {
  const sources = listSources();
  const downloads = await listDownloads();
  const treeRes = await fetch(
    `https://api.github.com/repos/${REPO}/git/trees/${BRANCH}:extensions`,
    { headers: { "User-Agent": "vermar" } }
  );
  if (!treeRes.ok) throw new Error(`GitHub tree HTTP ${treeRes.status}`);
  const tree = await treeRes.json();
  const slugs = tree.tree.filter((e) => e.type === "tree").map((e) => e.path);
  console.log(`Revisando ${slugs.length} extensiones en ${REPO}…`);

  const entries = [];
  let idx = 0;
  let errors = 0;

  async function worker() {
    while (idx < slugs.length) {
      const slug = slugs[idx++];
      try {
        const pkg = JSON.parse(await text(raw(`extensions/${slug}/package.json`)));
        const platforms = pkg.platforms || ["macOS"];
        if (!platforms.includes("Windows")) continue;

        const cmds = (pkg.commands || [])
          .filter((c) => c.mode !== "menu-bar")
          .map((c) => {
            const o = {
              n: c.name,
              t: c.title || c.name,
            };
            const desc = (c.description || "").trim();
            if (desc) o.d = desc;
            if (c.mode === "no-view") o.m = 1;
            return o;
          });
        if (cmds.length === 0) continue;

        const allPrefs = [
          ...(pkg.preferences || []),
          ...(pkg.commands || []).flatMap((c) => c.preferences || []),
        ];
        const needsPrefs = allPrefs.some(
          (p) => p.required && p.default === undefined
        );

        const author = (pkg.owner || pkg.author || "").trim();
        const contributors = uniquePeople(
          [...(pkg.contributors || []), ...(pkg.pastContributors || [])].filter(
            (u) => typeof u === "string" && u.trim().toLowerCase() !== author.toLowerCase()
          ),
          16
        );

        const entry = {
          s: slug,
          t: pkg.title || pkg.name || slug,
          d: (pkg.description || "").trim(),
          a: author,
          c: mapCategories(pkg.categories),
          i: pkg.icon || "",
          m: cmds,
        };
        if (contributors.length) entry.k = contributors;
        if (needsPrefs) entry.p = true;
        const code = await Promise.all((sources[slug] || []).map((f) => text(raw(f))));
        if (needsOAuth(pkg, code)) entry.o = true;
        if (code.some((t) => rustImports(t).length)) entry.r = true;
        entry.w = downloads.get(slug) ?? (await downloadsOf(author, pkg.name || slug));
        entries.push(entry);
      } catch (e) {
        console.error(`${slug}: ${e.message}`);
        errors++;
      }
    }
  }

  await Promise.all(Array.from({ length: 50 }, worker));
  // Con errores faltarían extensiones: mejor no tocar el catálogo.
  if (errors) throw new Error(`${errors} extensiones no se pudieron leer; el catálogo queda como estaba.`);
  entries.sort((a, b) => b.w - a.w || a.t.localeCompare(b.t, "en", { sensitivity: "base" }));

  fs.mkdirSync(path.dirname(OUT), { recursive: true });
  fs.writeFileSync(OUT, JSON.stringify(entries));
  const kb = (fs.statSync(OUT).size / 1024).toFixed(1);
  const count = (key) => entries.filter((e) => e[key]).length;
  console.log(`Piden OAuth: ${count("o")}; con una parte en Rust: ${count("r")}.`);
  console.log(`Listo: ${entries.length} extensiones de Windows guardadas en ${OUT} (${kb} KB, errores: ${errors}).`);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
