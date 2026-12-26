// Iniciar sesión (OAuth) desde una extensión. En Raycast la respuesta del
// servicio vuelve por raycast.com; aquí la recibe el propio puente en
// `http://127.0.0.1:43821/callback`, la misma dirección que usa el Spotify de
// Vermar. Por eso hace falta que la app registrada en el servicio sea la de
// cada quien (ver `logins.json`), salvo cuando la extensión crea la suya.
//
// `logins.json`, por extensión:
//   app        el servicio donde se crea la app; si falta, no hay que crear nada
//   site       dónde se crea
//   id         el Client ID que trae la extensión: se cambia por el propio
//              ("*…": cualquiera que termine así)
//   pref       o la opción de la extensión donde va el propio
//   secretFor  la dirección que además pide el Client Secret
//   host       "localhost" si el servicio no acepta 127.0.0.1
//   command    el comando que inicia sesión, si no es el primero con vista
//              ("": ninguno, la pide al usarla)

const crypto = require("crypto");
const http = require("http");
const { send } = require("./channel");
const { withSpotify } = require("./spotify");

const LOGINS = require("./logins.json");
const PORT = Number(process.env.VERMAR_LOGIN_PORT) || 43821;
const WAIT = 5 * 60_000;

/** Lo de esta extensión (lo pone el host): `{ slug, clientId, clientSecret, tokens, en }`. */
let session = { tokens: {} };

function setup(data) {
  session = { ...data, tokens: data.tokens || {} };
  globalThis.fetch = ownFetch(globalThis.fetch);
}

const supported = (slug) => Object.hasOwn(LOGINS, slug);
const redirectURI = (slug = session.slug) => `http://${LOGINS[slug]?.host || "127.0.0.1"}:${PORT}/callback`;
const say = (es, en) => (session.en ? en : es);

/** El código de la extensión, con la dirección de Vermar y el Client ID propio. */
function adapt(source) {
  const login = LOGINS[session.slug];
  let out = source
    .replace(/https:\/\/raycast\.com\/redirect(\?packageName=\w+|\/extension)?/g, () => redirectURI())
    // `${REDIRECT}?packageName=Extension`
    .replace(/\}\?packageName=\w+/g, "}");
  if (login?.id && session.clientId) {
    out = login.id.startsWith("*")
      ? out.replace(new RegExp(`[\\w-]+${login.id.slice(1).replace(/\./g, "\\.")}`, "g"), () => session.clientId)
      : out.replaceAll(login.id, session.clientId);
  }
  return out;
}

/** `fetch` con lo que necesita una app propia. */
function ownFetch(original) {
  const login = LOGINS[session.slug];
  return login?.app === "Spotify" ? withSpotify(original, say) : withSecret(original);
}

/** Algunos servicios piden también el Client Secret, y las extensiones no lo
 * mandan: `fetch` con el secreto agregado, solo a lo que va a `secretFor`. */
function withSecret(original) {
  const address = LOGINS[session.slug]?.secretFor;
  const secret = session.clientSecret;
  if (!address || !secret) return original;
  return (input, init) => {
    const url = typeof input === "string" ? input : input?.url || String(input);
    const body = init?.body;
    if (url.split("?")[0] !== address || !body) return original(input, init);
    if (body instanceof URLSearchParams || body instanceof FormData) {
      if (!body.has("client_secret")) body.append("client_secret", secret);
      return original(input, init);
    }
    if (typeof body !== "string") return original(input, init);
    let next;
    if (body.trimStart().startsWith("{")) next = JSON.stringify({ client_secret: secret, ...JSON.parse(body) });
    else {
      const form = new URLSearchParams(body);
      if (!form.has("client_secret")) form.append("client_secret", secret);
      next = form.toString();
    }
    return original(input, { ...init, body: next });
  };
}

const random = (bytes) => crypto.randomBytes(bytes).toString("base64url");
const escape = (text) => String(text).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

function page(title, text) {
  return `<!doctype html><html lang="${say("es", "en")}"><meta charset="utf-8"><title>Vermar</title>
<style>body{font:16px system-ui;display:grid;place-content:center;min-height:100vh;margin:0;text-align:center;color-scheme:light dark}h1{font-size:22px;margin:0 0 8px}p{margin:0;opacity:.7}</style>
<main><h1>${escape(title)}</h1><p>${escape(text)}</p></main></html>`;
}

/** Suelta el inicio de sesión que estaba esperando (se cerró el navegador y se
 * vuelve a intentar): el nuevo usa la misma dirección. */
let cancel = async () => {};

/** Espera la respuesta del servicio y devuelve el código. Solo acepta la que
 * trae el mismo `state` que se mandó: ninguna otra página puede colarse. */
function waitForCode(state, open) {
  return new Promise((resolve, reject) => {
    const servers = [];
    const finish = (error, code) => {
      clearTimeout(timer);
      const closed = servers.splice(0).map((s) => new Promise((ok) => {
        s.close(ok);
        s.closeIdleConnections?.();
      }));
      if (error) reject(error);
      else resolve(code);
      return Promise.all(closed);
    };
    cancel = () => finish(new Error(say("No se terminó de iniciar sesión.", "Sign-in wasn't completed.")));
    const timer = setTimeout(() => cancel(), WAIT);
    const answer = (req, res) => {
      const url = new URL(req.url, "http://localhost");
      const reply = (status, title, text) => {
        res.writeHead(status, { "Content-Type": "text/html; charset=utf-8", Connection: "close" });
        res.end(page(title, text));
      };
      const code = url.searchParams.get("code");
      const denied = url.searchParams.get("error");
      if (url.pathname !== "/callback" || url.searchParams.get("state") !== state || !(code || denied)) {
        return reply(404, say("No encontrado", "Not found"), say("Vuelve a Vermar.", "Go back to Vermar."));
      }
      if (denied) {
        const why = url.searchParams.get("error_description") || denied;
        reply(200, say("No se inició sesión", "Not signed in"), why);
        return finish(new Error(`${say("No se inició sesión", "Not signed in")}: ${why}`));
      }
      reply(200, say("Listo, ya iniciaste sesión", "You're signed in"),
        say("Puedes cerrar esta pestaña y volver a Vermar.", "You can close this tab and go back to Vermar."));
      finish(null, code);
    };
    const listen = (address, required) =>
      new Promise((ok, fail) => {
        const server = http.createServer(answer);
        server.once("error", (e) => (required ? fail(e) : ok()));
        server.listen(PORT, address, () => {
          servers.push(server);
          ok();
        });
      });
    // `localhost` puede ser cualquiera de las dos; sin IPv6 basta la primera.
    listen("127.0.0.1", true)
      .then(() => listen("::1", false))
      .then(open)
      .catch((e) =>
        finish(e.code === "EADDRINUSE"
          ? new Error(say("Ya hay otro inicio de sesión abierto. Termínalo o espera unos minutos.",
            "Another sign-in is already open. Finish it or wait a few minutes."))
          : e),
      );
  });
}

class PKCEClient {
  constructor(options = {}) {
    this.options = options;
    this.providerId = options.providerId || options.providerName || "default";
  }

  async authorizationRequest({ endpoint, clientId, scope, extraParameters }) {
    if (!supported(session.slug)) {
      throw new Error(say("Esta extensión inicia sesión a través de Raycast, y Vermar todavía no puede.",
        "This extension signs in through Raycast, which Vermar can't do yet."));
    }
    const codeVerifier = random(48);
    return {
      codeVerifier,
      codeChallenge: crypto.createHash("sha256").update(codeVerifier).digest("base64url"),
      state: random(24),
      redirectURI: redirectURI(),
      toURL() {
        const url = new URL(endpoint);
        const params = {
          response_type: "code",
          client_id: clientId,
          redirect_uri: this.redirectURI,
          scope,
          state: this.state,
          code_challenge: this.codeChallenge,
          code_challenge_method: "S256",
          ...extraParameters,
        };
        for (const [name, value] of Object.entries(params)) {
          if (value !== undefined && value !== "") url.searchParams.set(name, value);
        }
        return url.toString();
      },
    };
  }

  async authorize(request) {
    const url = new URL(typeof request.toURL === "function" ? request.toURL() : request.url);
    const state = url.searchParams.get("state");
    if (!/^https?:$/.test(url.protocol) || !state) {
      throw new Error(say("La extensión pidió iniciar sesión de una forma que Vermar no conoce.",
        "The extension asked to sign in in a way Vermar doesn't know."));
    }
    await cancel();
    const code = await waitForCode(state, () => {
      send({ t: "open", target: url.toString() });
      send({ t: "toast", id: "login", style: "ANIMATED",
        title: say("Termina de iniciar sesión en el navegador", "Finish signing in in your browser") });
    });
    send({ t: "toast", id: "login", hide: true });
    send({ t: "signedIn" });
    return { authorizationCode: code };
  }

  async getTokens() {
    const saved = session.tokens[this.providerId];
    if (!saved) return undefined;
    return {
      ...saved,
      updatedAt: new Date(saved.updatedAt),
      isExpired: () =>
        saved.expiresIn !== undefined && Date.now() >= saved.updatedAt + (saved.expiresIn - 10) * 1000,
    };
  }

  /** Acepta la respuesta del servicio (`access_token`) o un juego ya leído (`accessToken`). */
  async setTokens(given) {
    const expires = given.expiresIn ?? given.expires_in;
    this._save({
      accessToken: given.accessToken ?? given.access_token,
      refreshToken: given.refreshToken ?? given.refresh_token,
      idToken: given.idToken ?? given.id_token,
      expiresIn: expires == null ? undefined : Number(expires),
      scope: given.scope,
      updatedAt: Date.now(),
    });
  }

  async removeTokens() {
    this._save(undefined);
  }

  /** Vermar los guarda cifrados. */
  _save(value) {
    if (value) session.tokens[this.providerId] = value;
    else delete session.tokens[this.providerId];
    send({ t: "tokens", tokens: session.tokens });
  }
}

const OAuth = { PKCEClient, RedirectMethod: { Web: "web", App: "app", AppURI: "appURI" } };

module.exports = { OAuth, adapt, setup, supported, ownFetch };
