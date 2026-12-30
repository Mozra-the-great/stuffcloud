import {
  cacheable,
  cacheName,
  SHELL_PAGE,
  staleCaches,
  strategyFor,
  type OfflineManifest,
} from './policy.ts';

// The service worker (T-25b, #190, ADR 0017). `sw.ts` is the entry the build emits as `/sw.js`;
// this module holds the behaviour against a small interface of the worker scope, so the unit
// tests run it with fakes. The DOM library has no service-worker types, hence the interfaces here.

/**
 * How a request is looked up: by URL alone. A server may send `Vary: Origin` (`vite preview` does)
 * or `Vary: Accept-Encoding`, and a module script sends an `Origin` header the precache request did
 * not, so with the `Vary` rule a cached file would never match. Hashed assets are the same bytes for
 * every request, and the shell page is one page, so ignoring `Vary` is safe here.
 */
const MATCH: CacheQueryOptions = { ignoreVary: true };

/** `install`, `activate`: the worker stays in the phase until the promise settles. */
export interface ExtendableEventLike {
  waitUntil(promise: Promise<unknown>): void;
}

export interface FetchEventLike extends ExtendableEventLike {
  readonly request: Request;
  respondWith(response: Promise<Response>): void;
}

/** What the worker uses of `ServiceWorkerGlobalScope`. */
export interface WorkerScope {
  readonly location: { readonly origin: string };
  readonly caches: CacheStorage;
  readonly clients: { claim(): Promise<void> };
  fetch(request: Request): Promise<Response>;
  skipWaiting(): Promise<void>;
  addEventListener(
    type: 'install' | 'activate',
    listener: (event: ExtendableEventLike) => void,
  ): void;
  addEventListener(type: 'fetch', listener: (event: FetchEventLike) => void): void;
}

/**
 * Fetches every file of the shell into the cache of this build, then takes over at once. When a
 * single file fails, the install fails, the old worker (and its cache) stays in charge and the
 * browser tries again later: `skipWaiting` never runs before the new shell is complete.
 */
async function install(
  scope: WorkerScope,
  cache: string,
  manifest: OfflineManifest,
): Promise<void> {
  const store = await scope.caches.open(cache);
  // The shell page is revalidated (the server sends it `no-cache` anyway); the hashed assets may
  // come from the HTTP cache, since their name changes with their content.
  await store.addAll(
    manifest.precache.map((path) => {
      const url = new URL(path, scope.location.origin).href;
      return path === SHELL_PAGE ? new Request(url, { cache: 'no-cache' }) : new Request(url);
    }),
  );
  await scope.skipWaiting();
}

/**
 * Deletes the caches of older builds, then takes control of the open pages, without waiting until that is
 * done. Until a worker is activated the browser holds back every navigation to the origin, and in Firefox
 * `claim()` sometimes does not settle when a page is opening at that moment: no page of the app opened any
 * more (#381, ADR 0017 addendum).
 */
async function activate(scope: WorkerScope, cache: string): Promise<void> {
  const stale = staleCaches(await scope.caches.keys(), cache);
  await Promise.all(stale.map((name) => scope.caches.delete(name)));
  // When a claim fails, the open pages stay without the worker until their next navigation.
  scope.clients.claim().catch(() => undefined);
}

/**
 * Network first; when the network fails, the shell page of this build (every route of the app is
 * the same page). An answer of the server, an error status included, is passed on as it is.
 */
async function navigation(scope: WorkerScope, cache: string, request: Request): Promise<Response> {
  try {
    return await scope.fetch(request);
  } catch (error: unknown) {
    const store = await scope.caches.open(cache);
    const shell = await store.match(new URL(SHELL_PAGE, scope.location.origin).href, MATCH);
    if (shell === undefined) {
      throw error;
    }
    return shell;
  }
}

/** Cache first; a miss is fetched and, when complete and successful, stored for next time. */
async function asset(scope: WorkerScope, cache: string, event: FetchEventLike): Promise<Response> {
  const store = await scope.caches.open(cache);
  const hit = await store.match(event.request, MATCH);
  if (hit !== undefined) {
    return hit;
  }
  const response = await scope.fetch(event.request);
  if (cacheable(response)) {
    event.waitUntil(store.put(event.request, response.clone()));
  }
  return response;
}

/** Installs the listeners of the worker for the build described by `manifest`. */
export function serveOffline(scope: WorkerScope, manifest: OfflineManifest): void {
  const cache = cacheName(manifest.buildId);
  scope.addEventListener('install', (event) => {
    event.waitUntil(install(scope, cache, manifest));
  });
  scope.addEventListener('activate', (event) => {
    event.waitUntil(activate(scope, cache));
  });
  scope.addEventListener('fetch', (event) => {
    const { request } = event;
    const strategy = strategyFor(
      {
        method: request.method,
        url: request.url,
        mode: request.mode,
        range: request.headers.has('range'),
      },
      scope.location.origin,
    );
    switch (strategy) {
      case 'navigation':
        event.respondWith(navigation(scope, cache, request));
        return;
      case 'asset':
        event.respondWith(asset(scope, cache, event));
        return;
      case 'pass':
        return;
    }
  });
}
