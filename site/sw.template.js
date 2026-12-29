// The service worker: the app opens offline. It keeps only this site's own files, by version.
// Pages come from the network first, so a new version is never held back; the version before is kept
// one round for tabs still open on it. The models keep their own store across versions.
const VERSION = "__VERSION__";
const CACHE = `app-${VERSION}`;
const MODELS = "models-__MODELS__";
const SHELL = ["__SHELL__"];
const root = new URL("./", self.location);

self.addEventListener("install", (e) => {
  e.waitUntil(
    caches
      .open(CACHE)
      .then((c) => c.addAll(SHELL.map((f) => new Request(new URL(f, root), { cache: "reload" }))))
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

async function page(request) {
  const slow = new AbortController();
  const timer = setTimeout(() => slow.abort(), 4000);
  try {
    return await keep(CACHE, request, await fetch(request, { signal: slow.signal }));
  } catch (e) {
    const kept = (await caches.match(request, { ignoreSearch: true })) || (await caches.match(root));
    if (kept) return kept;
    return fetch(request); // slow, and nothing kept: wait for it
  } finally {
    clearTimeout(timer);
  }
}

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== root.origin || !url.pathname.startsWith(root.pathname)) return;
  // the free songs' files are the library's to keep (IndexedDB), not the cache's
  if (url.pathname.startsWith(`${root.pathname}free/`)) return;
  if (e.request.mode === "navigate") return e.respondWith(page(e.request));
  const name = url.pathname.includes("/engine/models/") ? MODELS : CACHE;
  e.respondWith(
    caches.match(e.request).then((kept) => kept || fetch(e.request).then((res) => keep(name, e.request, res))),
  );
});
