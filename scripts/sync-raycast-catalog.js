// Genera crates/vermar-extensions/data/catalog.json a partir del fork de
// extensiones de Raycast (ver0nica1/raycast-extensions), tomando todas las
// extensiones compatibles con Windows con sus descripciones de comandos y
// colaboradores.
//
// Uso:
//   node scripts/sync-raycast-catalog.js

const fs = require("fs");
const path = require("path");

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

async function main() {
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
        const res = await fetch(
          `https://raw.githubusercontent.com/${REPO}/${BRANCH}/extensions/${slug}/package.json`
        );
        if (!res.ok) {
          errors++;
          continue;
        }
        const pkg = await res.json();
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
        entries.push(entry);
      } catch {
        errors++;
      }
    }
  }

  await Promise.all(Array.from({ length: 50 }, worker));
  entries.sort((a, b) => a.t.localeCompare(b.t, "en", { sensitivity: "base" }));

  fs.mkdirSync(path.dirname(OUT), { recursive: true });
  fs.writeFileSync(OUT, JSON.stringify(entries));
  const kb = (fs.statSync(OUT).size / 1024).toFixed(1);
  console.log(`Listo: ${entries.length} extensiones de Windows guardadas en ${OUT} (${kb} KB, errores: ${errors}).`);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
