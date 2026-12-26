// @ts-check
/// <reference lib="webworker" />
// Keeps the program on the phone, so that it opens at once and also without a network. `pack` writes the
// two constants above this line's place: NAME, new with every version, and FILES.

const worker = /** @type {ServiceWorkerGlobalScope} */ (/** @type {unknown} */ (self));

/** Where a file that another app shares waits until the page has taken it. */
const SHARED = "shared";

worker.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      const cache = await caches.open(NAME);
      await cache.addAll(FILES);
      await worker.skipWaiting();
    })(),
  );
  // With these the browser answers by itself and does not have to start this script first.
  if ("addRoutes" in event) {
    // @ts-expect-error Not in the types yet.
    event.waitUntil(event.addRoutes([
      { condition: { urlPattern: { pathname: "/app/*" } }, source: "network" },
      { condition: { urlPattern: { pathname: "/api/*" } }, source: "network" },
      { condition: { urlPattern: { pathname: "/a/*" } }, source: { cacheName: NAME } },
      { condition: { urlPattern: { pathname: "/" }, requestMethod: "GET" }, source: { cacheName: NAME } },
    ]).catch(() => {}));
  }
});

worker.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const name of await caches.keys()) {
        if (name.startsWith("pages-") && name !== NAME) await caches.delete(name);
      }
      await worker.clients.claim();
    })(),
  );
});

worker.addEventListener("fetch", (event) => {
  const { request } = event;
  const { origin, pathname } = new URL(request.url);
  if (origin !== worker.location.origin) return;
  if (request.method === "POST" && pathname === "/files/add") {
    event.respondWith(take(request));
  } else if (request.method === "GET" && request.mode === "navigate" && !/^\/(app|api)\//.test(pathname)) {
    event.respondWith(kept("/", request));
  } else if (request.method === "GET" && FILES.includes(pathname)) {
    event.respondWith(kept(pathname, request));
  }
});

/**
 * @param {string} name
 * @param {Request} request
 */
async function kept(name, request) {
  const cache = await caches.open(NAME);
  return (await cache.match(name)) ?? fetch(request);
}

/**
 * Another app shares a file. It is stored here, and the page sends it on with its own header.
 * @param {Request} request
 */
async function take(request) {
  const file = (await request.formData()).get("file");
  if (!(file instanceof File)) return Response.redirect("/files/add", 303);
  const cache = await caches.open(SHARED);
  await cache.put("/shared", new Response(file, { headers: { "X-Name": encodeURIComponent(file.name) } }));
  return Response.redirect("/files/add?shared=1", 303);
}
