// Las apps propias de Spotify (las «Personal») ya no pueden usar varias
// direcciones de la API que las extensiones siguen pidiendo, porque la app de
// Raycast sí puede. Aquí se cambian por las nuevas y la respuesta vuelve con la
// forma de antes. La lista: https://developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide

const { send } = require("./channel");

const API = "https://api.spotify.com/v1";
/** Lo máximo por página al buscar y en los álbumes de un artista. */
const PAGE = 10;
/** Cuántos se pueden guardar, quitar o revisar por vez. */
const URIS = 40;
/** Si Spotify pide esperar más que esto (segundos), se avisa en vez de esperar. */
const PATIENCE = 10;

const json = (data, status = 200) =>
  new Response(JSON.stringify(data), { status, headers: { "content-type": "application/json" } });

/** Las playlists traen `items` donde antes traían `tracks`. */
function oldPlaylist(playlist) {
  return playlist?.items && !playlist.tracks ? { ...playlist, tracks: oldPage(playlist.items) } : playlist;
}

/** Y cada canción de una playlist, `item` donde antes traía `track`. */
function oldPage(page) {
  if (!Array.isArray(page?.items)) return page;
  return { ...page, items: page.items.map((i) => (i?.item && !i.track ? { ...i, track: i.item } : i)) };
}

/** `ids` de la dirección o de lo que se manda (ahí también puede ser la lista sola). */
function idsOf(url, body) {
  const inUrl = url.searchParams.get("ids");
  if (inUrl) return inUrl.split(",").filter(Boolean);
  return (Array.isArray(body) ? body : body?.ids) || [];
}

/** `fetch` para `api.spotify.com` con las direcciones de ahora. `say(es, en)`
 * elige el idioma de los avisos. */
function withSpotify(original, say) {
  /** Los nombres de los artistas que ya pasaron, para no volver a pedirlos. */
  const names = new Map();
  /** Sus canciones y álbumes, y la fila para pedirlos de a uno: la extensión
   * los pide por cada artista de la lista, y el límite de Spotify es por persona. */
  const known = new Map();
  let line = Promise.resolve();
  /** Hasta cuándo no hay que pedir cada cosa (`/search`…). */
  const paused = new Map();

  const later = (key, get) => {
    if (!known.has(key)) {
      const answer = line.then(get).then(async (res) => {
        if (!res.ok) known.delete(key);
        return { status: res.status, data: await res.json() };
      });
      answer.catch(() => known.delete(key));
      line = answer.catch(() => {});
      known.set(key, answer);
    }
    return known.get(key).then(({ status, data }) => json(data, status));
  };

  /** ¿Están en la biblioteca? Las listas preguntan fila por fila: lo que se
   * pregunta casi a la vez va en un solo pedido. */
  let batch;
  const saved = (uris, init) => {
    if (!batch || batch.uris.length + uris.length > URIS) {
      const mine = { uris: [] };
      mine.answer = new Promise((ok) => setTimeout(ok, 50)).then(async () => {
        if (batch === mine) batch = undefined;
        const some = encodeURIComponent(mine.uris.join(","));
        const res = await ask(`${API}/me/library/contains?uris=${some}`, { ...init, body: undefined, signal: undefined });
        return { status: res.status, data: await res.json() };
      });
      batch = mine;
    }
    const from = batch.uris.push(...uris) - uris.length;
    return batch.answer.then(({ status, data }) =>
      json(Array.isArray(data) ? data.slice(from, from + uris.length) : data, status));
  };

  /** Pide, y si Spotify manda a esperar mucho, lo dice y no insiste. */
  const ask = async (address, init) => {
    const kind = new URL(address).pathname.replace(/\/(?=[^/]*\d)[\w]{15,}/g, "/*");
    const wait = () => {
      const minutes = Math.ceil((paused.get(kind) - Date.now()) / 60_000);
      const time = minutes < 60 ? `${minutes} min` : `${Math.ceil(minutes / 60)} h`;
      const message = say(`Spotify pide esperar ${time}: se le pidieron muchas cosas.`,
        `Spotify asks to wait ${time}: too many requests.`);
      return json({ error: { status: 403, message } }, 403);
    };
    if (paused.get(kind) > Date.now()) return wait();
    const res = await original(address, init);
    const seconds = Number(res.headers.get("retry-after")) || 0;
    if (res.status !== 429 || seconds <= PATIENCE) return res;
    paused.set(kind, Date.now() + seconds * 1000);
    return wait();
  };

  return async (input, init = {}) => {
    const address = typeof input === "string" ? input : input?.url || String(input);
    if (!address.startsWith(API + "/") || typeof input?.clone === "function") return original(input, init);

    const url = new URL(address);
    const path = url.pathname.slice("/v1".length);
    const method = (init.method || "GET").toUpperCase();
    let body;
    try {
      body = JSON.parse(init.body);
    } catch {
      // No manda nada, o no es JSON.
    }

    const call = (to, options = {}) => ask(API + to, { ...init, ...options });
    /** Pide y arregla la respuesta; los errores pasan tal cual. */
    const change = async (to, fix, options) => {
      const res = await call(to, options);
      return res.ok ? json(fix(await res.json()), res.status) : res;
    };
    let m;

    // Guardar, quitar y revisar en la biblioteca: todo con `uris`.
    const library = async (uris, check) => {
      const all = [];
      let last = json([]);
      for (let i = 0; i < uris.length; i += URIS) {
        const some = uris.slice(i, i + URIS);
        last = check
          ? await saved(some, init)
          : await call(`/me/library?uris=${encodeURIComponent(some.join(","))}`, { body: undefined });
        if (!last.ok) return last;
        if (check) all.push(...(await last.json()));
      }
      return check ? json(all) : last;
    };
    if ((m = /^\/me\/(track|album|episode|show|audiobook)s(\/contains)?$/.exec(path)) && (m[2] || method !== "GET")) {
      return library(idsOf(url, body).map((id) => `spotify:${m[1]}:${id}`), m[2]);
    }
    if ((m = /^\/me\/following(\/contains)?$/.exec(path)) && (m[1] || method !== "GET")) {
      const kind = url.searchParams.get("type") || "artist";
      return library(idsOf(url, body).map((id) => `spotify:${kind}:${id}`), m[1]);
    }
    if ((m = /^\/playlists\/([^/]+)\/followers(\/contains)?$/.exec(path))) {
      return library([`spotify:playlist:${m[1]}`], m[2]);
    }

    // Playlists.
    if ((m = /^\/playlists\/([^/]+)\/(?:tracks|items)$/.exec(path))) {
      const to = `/playlists/${m[1]}/items`;
      if (method === "GET") {
        const fields = url.searchParams.get("fields");
        if (fields) url.searchParams.set("fields", fields.replace(/\btrack\b/g, "item"));
        return change(to + url.search, oldPage);
      }
      if (body?.tracks) return call(to, { body: JSON.stringify({ ...body, tracks: undefined, items: body.tracks }) });
      return call(to + url.search);
    }
    if (method === "GET" && /^\/playlists\/[^/]+$/.test(path)) {
      const fields = url.searchParams.get("fields");
      if (fields) {
        url.searchParams.set("fields", fields.replace(/\btracks\b/g, "items").replace(/\btrack\b/g, "item"));
      }
      return change(path + url.search, oldPlaylist);
    }
    if (/^\/(me|users\/[^/]+)\/playlists$/.test(path)) {
      if (method === "POST") return change("/me/playlists", oldPlaylist);
      return change("/me/playlists" + url.search, (d) => ({ ...d, items: d.items?.map(oldPlaylist) }));
    }

    // Buscar: de a 10.
    if (path === "/search") {
      if (Number(url.searchParams.get("limit")) > PAGE) url.searchParams.set("limit", PAGE);
      return change(path + url.search, (found) => {
        for (const artist of found.artists?.items || []) if (artist) names.set(artist.id, artist.name);
        if (found.playlists?.items) found.playlists.items = found.playlists.items.map(oldPlaylist);
        return found;
      });
    }

    // Artistas. Sus canciones más conocidas ya no se dan: son las primeras
    // suyas que salen al buscarlo, como en el Spotify de Vermar.
    if (/^\/artists\/[^/]+\/albums$/.test(path)) {
      if (Number(url.searchParams.get("limit")) > PAGE) url.searchParams.set("limit", PAGE);
      return later(path + url.search, () => call(path + url.search));
    }
    if ((m = /^\/artists\/([^/]+)\/top-tracks$/.exec(path))) {
      return later(path, async () => {
        if (!names.has(m[1])) {
          const res = await call(`/artists/${m[1]}`);
          if (!res.ok) return res;
          names.set(m[1], (await res.json()).name);
        }
        const query = new URLSearchParams({ q: `artist:"${names.get(m[1])}"`, type: "track", limit: PAGE });
        return change(`/search?${query}`, (d) => ({
          tracks: (d.tracks?.items || []).filter((t) => t?.artists?.some((a) => a.id === m[1])),
        }));
      });
    }

    // La radio: Spotify ya no da las recomendaciones, así que se abre la suya.
    // La extensión pide la lista y después la reproduce; la lista es la radio.
    if (path === "/recommendations") {
      const [track] = (url.searchParams.get("seed_tracks") || "").split(",");
      const [artist] = (url.searchParams.get("seed_artists") || "").split(",");
      const uri = track ? `spotify:radio:track:${track}` : artist && `spotify:radio:artist:${artist}`;
      return json({ seeds: [], tracks: uri ? [{ type: "track", uri }] : [] });
    }
    if (path === "/me/player/play" && body?.uris?.[0]?.startsWith("spotify:radio:")) {
      send({ t: "open", target: body.uris[0] });
      return new Response(null, { status: 204 });
    }

    return ask(address, init);
  };
}

module.exports = { withSpotify };
