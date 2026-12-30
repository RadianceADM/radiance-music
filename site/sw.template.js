// The service worker: the app and its text pages open offline. It keeps only this site's own files, by version.
// Pages come from the network first, so a new version is never held back; the version before is kept
// one round for tabs still open on it. The models keep their own store across versions.
// Never a mix of two builds: every page carries its build's version (sw.mjs). Once one arrives that
// isn't ours, a newer build is live, and a file whose name doesn't change is asked for again.
const VERSION = "__VERSION__";
const CACHE = `app-${VERSION}`;
const MODELS = "models-__MODELS__";
const SHELL = ["__SHELL__"];
const root = new URL("./", self.location);
/** A name under these is its content's hash: a copy of it, anyone's, is the file. */
const HASHED = /^(assets|pages-assets)\//;
const hashed = (url) => HASHED.test(url.pathname.slice(root.pathname.length));
/** The host has a newer build than this worker's (a page said so). */
let newer = false;

self.addEventListener("install", (e) => {
  e.waitUntil(
    caches
      .open(CACHE)
      // the page has just fetched much of this: a hashed name comes from the browser's cache, any other
      // is asked about (a 304 when unchanged, so never an older build's file)
      .then((c) => c.addAll(SHELL.map((f) => new URL(f, root)).map((u) => new Request(u, { cache: hashed(u) ? "default" : "no-cache" }))))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches
      .keys()
      .then((keys) => {
        const older = keys.filter((k) => k.startsWith("app-") && k !== CACHE);
        const gone = [...older.slice(0, -1), ...keys.filter((k) => k.startsWith("models-") && k !== MODELS)];
        return Promise.all(gone.map((k) => caches.delete(k)));
      })
      .then(() => self.clients.claim()),
  );
});

async function keep(name, request, response) {
  if (response.ok && response.status === 200) await (await caches.open(name)).put(request, response.clone());
  return response;
}

/** A kept copy: this version's first, else the one before's (`caches.match` alone answers the oldest). */
const found = async (request, options) => (await (await caches.open(CACHE)).match(request, options)) || caches.match(request, options);

async function page(request) {
  const slow = new AbortController();
  const timer = setTimeout(() => slow.abort(), 4000);
  try {
    const response = await fetch(request, { signal: slow.signal });
    if (response.ok && /^text\/html/.test(response.headers.get("Content-Type"))) {
      // another build's page isn't kept with ours
      if (!(await response.clone().text()).includes(`name="radiance-build" content="${VERSION}"`)) {
        newer = true;
        return response;
      }
    }
    return await keep(CACHE, request, response);
  } catch (e) {
    const kept = (await found(request, { ignoreSearch: true })) || (await other(new URL(request.url)));
    if (kept) return kept;
    return fetch(request); // slow, and nothing kept: wait for it
  } finally {
    clearTimeout(timer);
  }
}

/** An address not kept as asked: the app's own gets the app. A page never does: it's its folder
 * (or nothing, and the browser says it's offline). */
async function other(url) {
  const at = url.pathname.slice(root.pathname.length).replace(/index\.html$/, "");
  if (!at) return found(root);
  const folder = new URL(at.replace(/\/?$/, "/"), root);
  if (!(await found(folder))) return undefined;
  // (without its slash the page's own links would point wrong: send it there)
  return url.pathname === folder.pathname ? found(folder) : Response.redirect(folder.href);
}

/** Anything but a page: kept first. A fixed name comes from this version only, and from the host
 * while a newer build is live there; the version before's only when the host can't be reached. */
async function file(request, url) {
  const models = url.pathname.includes("/engine/models/");
  const name = models ? MODELS : CACHE;
  const fixed = !models && !hashed(url);
  const mine = await (await caches.open(name)).match(request);
  const passed = newer && fixed;
  const kept = passed ? undefined : mine || (fixed ? undefined : await caches.match(request));
  if (kept) return kept;
  try {
    const response = await fetch(request);
    return passed ? response : await keep(name, request, response);
  } catch (e) {
    const old = mine || (await caches.match(request));
    if (old) return old;
    throw e;
  }
}

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== root.origin || !url.pathname.startsWith(root.pathname)) return;
  // the free songs' files are the library's to keep (IndexedDB), not the cache's
  if (url.pathname.startsWith(`${root.pathname}free/`)) return;
  e.respondWith(e.request.mode === "navigate" ? page(e.request) : file(e.request, url));
});
