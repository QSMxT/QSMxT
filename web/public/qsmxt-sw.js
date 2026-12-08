// QSMxT's service worker: scope "./qsmxt" (qsmxt.html and qsmxt/…) beside other pages, or the
// page's own folder (qsmbly's terminal/), the longest scope there, in place of the site's other
// isolation worker. It does what isolation.js does (adds the cross-origin isolation headers a static host
// cannot send, which shared wasm memory needs) and keeps the app for offline use:
//
// - Only this site's own files are cached: the page, its built scripts and styles (assets/, whose
//   names carry a content hash), qsmxt.wasm, the icons, fonts and manifest. Nothing from other
//   sites (example data, models) and no data the page makes.
// - assets/ are cache-first: a new build has new names, so a cached file is never stale.
// - Everything else cached is network-first with revalidation (a 304 when unchanged), so a new
//   page or qsmxt.wasm is used as soon as it is published; the cached copy is for offline.
// - A new version of this file replaces the cache's name, and the old caches are removed.

const CACHE = "qsmxt-v2";
const SCOPE = new URL("./", self.registration.scope.replace(/qsmxt$/, "")).pathname;
/** At most this many hashed assets are kept (older builds' files go first). */
const MAX_ASSETS = 400;

self.addEventListener("install", (event) => event.waitUntil(self.skipWaiting()));
self.addEventListener("activate", (event) => event.waitUntil((async () => {
  for (const name of await caches.keys()) if (name.startsWith("qsmxt-") && name !== CACHE) await caches.delete(name);
  await self.clients.claim();
})()));

function isolated(response) {
  if (response.type === "opaqueredirect" || response.status === 0) return response;
  const headers = new Headers(response.headers);
  headers.set("Cross-Origin-Opener-Policy", "same-origin");
  headers.set("Cross-Origin-Embedder-Policy", "require-corp");
  return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
}

function needsIsolation(request) {
  return request.mode === "navigate" || request.destination === "worker" || request.destination === "sharedworker";
}

/** How a same-origin path is cached: "hashed", "fresh" (network-first) or not at all. */
function policy(path) {
  if (!path.startsWith(SCOPE)) return undefined;
  const rest = path.slice(SCOPE.length);
  // Stable names now (web/dist is committed): revalidated like the page.
  if (rest.startsWith("assets/")) return "fresh";
  if (rest === "" || rest === "index.html" || rest === "qsmxt.html" || rest === "qsmxt/qsmxt.wasm" || rest === "qsmxt/qsmxt.wasm.gz" || rest === "qsmxt.webmanifest"
    || rest === "isolation.js" || /^(brand|fonts)\/[\w.-]+$/.test(rest)) return "fresh";
  return undefined;
}

async function trim(cache) {
  const keys = (await cache.keys()).filter((r) => new URL(r.url).pathname.startsWith(`${SCOPE}assets/`));
  for (const old of keys.slice(0, Math.max(0, keys.length - MAX_ASSETS))) await cache.delete(old);
}

async function cached(request, how) {
  const cache = await caches.open(CACHE);
  // The page's own URL with a query (?wasm=…, ?cpus=…) is the same page.
  const key = request.mode === "navigate" ? new URL(request.url).pathname : request;
  if (how === "hashed") {
    const hit = await cache.match(key);
    if (hit) return hit;
    const response = await fetch(request);
    if (response.ok && response.type === "basic") {
      await cache.put(key, response.clone());
      void trim(cache);
    }
    return response;
  }
  try {
    // A navigation cannot be re-made with options; the browser revalidates the page itself.
    const response = await (request.mode === "navigate" ? fetch(request) : fetch(request, { cache: "no-cache" }));
    if (response.ok && response.type === "basic") await cache.put(key, response.clone());
    return response;
  } catch (error) {
    const hit = await cache.match(key);
    if (hit) return hit;
    throw error;
  }
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin || request.method !== "GET") return;
  if (request.cache === "only-if-cached" && request.mode !== "same-origin") return;
  // A range request (a partial download) goes to the network as it is.
  const how = request.headers.has("range") ? undefined : policy(url.pathname);
  const isolate = needsIsolation(request);
  if (!how && !isolate) return;
  event.respondWith((async () => {
    const response = how ? await cached(request, how) : await fetch(request);
    return isolate ? isolated(response) : response;
  })());
});
