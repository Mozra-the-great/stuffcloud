import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it, vi, type Mock } from 'vitest';
import {
  buildId,
  injectManifest,
  isInside,
  MANIFEST_PLACEHOLDER,
  PAGES_DIR,
  pageChunks,
  precacheList,
  SERVICE_WORKER_ENTRY,
  SERVICE_WORKER_FILE,
  serviceWorker,
  shellReferences,
  type BundleFile,
} from '../scripts/service-worker.ts';
import {
  ASSET_PREFIX,
  CACHE_PREFIX,
  cacheable,
  cacheName,
  SERVICE_WORKER_PATH,
  SHELL_PAGE,
  staleCaches,
  strategyFor,
  type OfflineManifest,
  type RequestFacts,
} from '../src/sw/policy.ts';
import { registerServiceWorker, WORKER_URL, type RegistrationHost } from '../src/sw/register.ts';
import {
  serveOffline,
  type ExtendableEventLike,
  type FetchEventLike,
  type WorkerScope,
} from '../src/sw/worker.ts';
import { appRoot } from './helpers.ts';

// T-25b (#190, ADR 0017): the offline worker, its registration and the build plugin that writes the
// precache list and the build id into it. The browser behaviour is in e2e/specs/offline.spec.ts.

const ORIGIN = 'https://app.example';
const ID = '0123456789abcdef';

function facts(overrides: Partial<RequestFacts> = {}): RequestFacts {
  return {
    method: 'GET',
    url: `${ORIGIN}/assets/a-1.js`,
    mode: 'cors',
    range: false,
    ...overrides,
  };
}

describe('policy', () => {
  it('names the cache after the build id and accepts 16 to 64 lowercase hex digits only', () => {
    expect(cacheName(ID)).toBe(`stuffcloud-${ID}`);
    expect(cacheName('a'.repeat(64))).toBe(`${CACHE_PREFIX}${'a'.repeat(64)}`);
    for (const bad of [
      '',
      'a'.repeat(15),
      'a'.repeat(65),
      'ABCDEF0123456789',
      `${ID}g`,
      ` ${ID}`,
    ]) {
      expect(() => cacheName(bad)).toThrow(
        new RangeError(`not a build id: ${JSON.stringify(bad)}`),
      );
    }
  });

  it('shares the worker path with the registration', () => {
    expect(SERVICE_WORKER_PATH).toBe('/sw.js');
    expect(WORKER_URL).toBe(SERVICE_WORKER_PATH);
    expect(SHELL_PAGE).toBe('/');
    expect(ASSET_PREFIX).toBe('/assets/');
  });

  it('serves hashed assets cache first', () => {
    expect(strategyFor(facts(), ORIGIN)).toBe('asset');
    expect(strategyFor(facts({ url: `${ORIGIN}/assets/x.woff2`, mode: 'no-cors' }), ORIGIN)).toBe(
      'asset',
    );
  });

  it('serves navigations network first, wherever they go on the own origin', () => {
    for (const path of ['/', '/tools/base64', '/gallery.html', '/nowhere?q=1']) {
      expect(strategyFor(facts({ url: `${ORIGIN}${path}`, mode: 'navigate' }), ORIGIN)).toBe(
        'navigation',
      );
    }
  });

  it('never touches anything but GETs of the own origin', () => {
    for (const method of ['POST', 'PUT', 'DELETE', 'HEAD', 'get']) {
      expect(strategyFor(facts({ method }), ORIGIN)).toBe('pass');
      expect(strategyFor(facts({ method, mode: 'navigate' }), ORIGIN)).toBe('pass');
    }
    for (const url of [
      'https://other.example/assets/a-1.js',
      'http://app.example/assets/a-1.js',
      'https://app.example:8443/assets/a-1.js',
      'https://sub.app.example/assets/a-1.js',
    ]) {
      expect(strategyFor(facts({ url }), ORIGIN)).toBe('pass');
      expect(strategyFor(facts({ url, mode: 'navigate' }), ORIGIN)).toBe('pass');
    }
    expect(strategyFor(facts({ url: 'not a url' }), ORIGIN)).toBe('pass');
  });

  it('never touches the API, not even a navigation to it', () => {
    for (const path of ['/api', '/api/', '/api/v1/settings', '/api/assets/x.js']) {
      expect(strategyFor(facts({ url: `${ORIGIN}${path}` }), ORIGIN)).toBe('pass');
      expect(strategyFor(facts({ url: `${ORIGIN}${path}`, mode: 'navigate' }), ORIGIN)).toBe(
        'pass',
      );
    }
    // Only the API itself: a path that merely starts with the letters is an app route.
    expect(strategyFor(facts({ url: `${ORIGIN}/apis`, mode: 'navigate' }), ORIGIN)).toBe(
      'navigation',
    );
  });

  it('leaves the worker script, range requests and anything that is not a plain asset alone', () => {
    expect(strategyFor(facts({ url: `${ORIGIN}/sw.js` }), ORIGIN)).toBe('pass');
    expect(strategyFor(facts({ url: `${ORIGIN}/sw.js`, mode: 'navigate' }), ORIGIN)).toBe('pass');
    expect(strategyFor(facts({ range: true }), ORIGIN)).toBe('pass');
    expect(strategyFor(facts({ range: true, mode: 'navigate' }), ORIGIN)).toBe('pass');
    for (const path of [
      '/assets/',
      '/assets/a-1.js?v=2',
      '/asset/a.js',
      '/a.js',
      '/assets/..%2fapi/x',
      '/assets/sub/a.js',
      '/assets/a%20b.js',
      '/assets/a b.js',
      '/assets/a.js/',
    ]) {
      expect(strategyFor(facts({ url: `${ORIGIN}${path}` }), ORIGIN), path).toBe('pass');
    }
    expect(strategyFor(facts({ url: `${ORIGIN}/assets/a` }), ORIGIN)).toBe('asset');
  });

  it('finds the caches of older builds and leaves foreign caches alone', () => {
    const current = cacheName(ID);
    expect(
      staleCaches(
        [current, 'stuffcloud-1111111111111111', 'other-cache', 'Stuffcloud-x', 'stuffcloud-'],
        current,
      ),
    ).toEqual(['stuffcloud-1111111111111111', 'stuffcloud-']);
    expect(staleCaches([current], current)).toEqual([]);
    expect(staleCaches([], current)).toEqual([]);
  });

  it('stores only complete, successful same-origin answers', () => {
    const plain = new Headers();
    expect(cacheable({ status: 200, type: 'basic', headers: plain })).toBe(true);
    expect(cacheable({ status: 206, type: 'basic', headers: plain })).toBe(false);
    expect(cacheable({ status: 201, type: 'basic', headers: plain })).toBe(false);
    expect(cacheable({ status: 404, type: 'basic', headers: plain })).toBe(false);
    expect(cacheable({ status: 200, type: 'opaque', headers: plain })).toBe(false);
    expect(cacheable({ status: 200, type: 'cors', headers: plain })).toBe(false);
    const control = (value: string): Headers => new Headers({ 'cache-control': value });
    for (const value of [
      'no-store',
      'private',
      'Private, max-age=60',
      'max-age=0,no-store',
      'no-cache, private="x-trace"',
    ]) {
      expect(cacheable({ status: 200, type: 'basic', headers: control(value) }), value).toBe(false);
    }
    for (const value of [
      'public, max-age=31536000, immutable',
      'no-cache',
      'x-no-store',
      'max-age=0',
    ]) {
      expect(cacheable({ status: 200, type: 'basic', headers: control(value) }), value).toBe(true);
    }
  });
});

/** An in-memory Cache API: one map of URL to response per cache name. */
class FakeCaches {
  readonly stores = new Map<string, Map<string, Response>>();
  readonly fetched: string[] = [];
  failAt: string | undefined;

  constructor(readonly fetcher: (request: Request) => Promise<Response>) {}

  storage(): CacheStorage {
    const open = (name: string): Promise<Cache> => {
      let entries = this.stores.get(name);
      if (entries === undefined) {
        entries = new Map();
        this.stores.set(name, entries);
      }
      const store = entries;
      const key = (request: RequestInfo | URL): string =>
        typeof request === 'string' ? request : request instanceof URL ? request.href : request.url;
      const cache = {
        // As the Cache API: a stored response with a `Vary` header only matches with `ignoreVary`
        // (the fakes never send the headers it names).
        match: (request: RequestInfo | URL, options?: CacheQueryOptions) => {
          const found = store.get(key(request));
          if (found?.headers.has('vary') === true && options?.ignoreVary !== true) {
            return Promise.resolve(undefined);
          }
          return Promise.resolve(found?.clone());
        },
        put: (request: RequestInfo | URL, response: Response) => {
          store.set(key(request), response);
          return Promise.resolve();
        },
        addAll: async (requests: Request[]) => {
          const answers: [string, Response][] = [];
          for (const request of requests) {
            this.fetched.push(`${request.url} ${request.cache}`);
            const response = await this.fetcher(request);
            if (!response.ok) {
              throw new TypeError(`addAll: ${request.url} answered ${String(response.status)}`);
            }
            answers.push([request.url, response]);
          }
          for (const [url, response] of answers) {
            store.set(url, response);
          }
        },
      };
      return Promise.resolve(cache as unknown as Cache);
    };
    const storage = {
      open,
      keys: () => Promise.resolve([...this.stores.keys()]),
      delete: (name: string) => Promise.resolve(this.stores.delete(name)),
    };
    return storage as unknown as CacheStorage;
  }
}

function answer(body: string, status = 200, type: ResponseType = 'basic'): Response {
  // Every answer varies, as `vite preview` and Caddy (compression) send it.
  const response = new Response(body, { status, headers: { vary: 'Origin, Accept-Encoding' } });
  Object.defineProperty(response, 'type', { value: type });
  return response;
}

interface Harness {
  readonly scope: WorkerScope;
  readonly caches: FakeCaches;
  readonly listeners: Map<string, (event: never) => void>;
  readonly skipWaiting: Mock<() => Promise<void>>;
  readonly claim: Mock<() => Promise<void>>;
  readonly network: Mock<(request: Request) => Promise<Response>>;
}

function harness(network: (request: Request) => Promise<Response>): Harness {
  const fetcher = vi.fn(network);
  const caches = new FakeCaches(fetcher);
  const listeners = new Map<string, (event: never) => void>();
  const skipWaiting = vi.fn<() => Promise<void>>(() => Promise.resolve());
  const claim = vi.fn<() => Promise<void>>(() => Promise.resolve());
  const scope = {
    location: { origin: ORIGIN },
    caches: caches.storage(),
    clients: { claim },
    fetch: fetcher,
    skipWaiting,
    addEventListener: (type: string, listener: (event: never) => void) => {
      listeners.set(type, listener);
    },
  } as unknown as WorkerScope;
  return { scope, caches, listeners, skipWaiting, claim, network: fetcher };
}

const MANIFEST: OfflineManifest = {
  buildId: ID,
  precache: ['/', '/assets/index-1.js', '/assets/font-1.woff2'],
};

async function lifecycle(h: Harness, type: 'install' | 'activate'): Promise<void> {
  const waits: Promise<unknown>[] = [];
  const event: ExtendableEventLike = {
    waitUntil: (promise) => {
      waits.push(promise);
    },
  };
  (h.listeners.get(type) as (event: ExtendableEventLike) => void)(event);
  expect(waits).toHaveLength(1);
  await waits[0];
}

interface Dispatched {
  readonly response: Promise<Response> | undefined;
  readonly waits: Promise<unknown>[];
}

function dispatchFetch(h: Harness, request: Request): Dispatched {
  let response: Promise<Response> | undefined;
  const waits: Promise<unknown>[] = [];
  const event: FetchEventLike = {
    request,
    respondWith: (promise) => {
      response = promise;
    },
    waitUntil: (promise) => {
      waits.push(promise);
    },
  };
  (h.listeners.get('fetch') as (event: FetchEventLike) => void)(event);
  return { response, waits };
}

/** A navigation: Node's `Request` cannot be built with mode `navigate`, so the mode is set on it. */
function navigationTo(path: string, method = 'GET'): Request {
  const request = new Request(`${ORIGIN}${path}`, { method });
  Object.defineProperty(request, 'mode', { value: 'navigate' });
  return request;
}

describe('serveOffline', () => {
  it('rejects a manifest with a bad build id before installing anything', () => {
    const h = harness(() => Promise.resolve(answer('x')));
    expect(() => {
      serveOffline(h.scope, { buildId: 'nope', precache: [] });
    }).toThrow(RangeError);
    expect(h.listeners.size).toBe(0);
  });

  it('install: precaches the shell into the cache of the build, then skips waiting', async () => {
    const h = harness((request) => Promise.resolve(answer(`body of ${request.url}`)));
    serveOffline(h.scope, MANIFEST);
    await lifecycle(h, 'install');

    // The shell page is revalidated, the hashed assets may come from the HTTP cache.
    expect(h.caches.fetched).toEqual([
      `${ORIGIN}/ no-cache`,
      `${ORIGIN}/assets/index-1.js default`,
      `${ORIGIN}/assets/font-1.woff2 default`,
    ]);
    expect([...h.caches.stores.keys()]).toEqual([`stuffcloud-${ID}`]);
    expect([...(h.caches.stores.get(`stuffcloud-${ID}`)?.keys() ?? [])]).toEqual([
      `${ORIGIN}/`,
      `${ORIGIN}/assets/index-1.js`,
      `${ORIGIN}/assets/font-1.woff2`,
    ]);
    expect(h.skipWaiting).toHaveBeenCalledTimes(1);
    expect(h.claim).not.toHaveBeenCalled();
  });

  it('install: one missing file fails the install and never skips waiting', async () => {
    const h = harness((request) =>
      Promise.resolve(request.url.endsWith('.woff2') ? answer('gone', 404) : answer('ok')),
    );
    serveOffline(h.scope, MANIFEST);
    await expect(lifecycle(h, 'install')).rejects.toThrow(/answered 404/);
    expect(h.skipWaiting).not.toHaveBeenCalled();
    expect(h.caches.stores.get(`stuffcloud-${ID}`)?.size).toBe(0);
  });

  it('install: a network failure fails the install too', async () => {
    const h = harness(() => Promise.reject(new TypeError('offline')));
    serveOffline(h.scope, MANIFEST);
    await expect(lifecycle(h, 'install')).rejects.toThrow('offline');
    expect(h.skipWaiting).not.toHaveBeenCalled();
  });

  it('activate: deletes the caches of older builds, keeps foreign ones, then claims the pages', async () => {
    const h = harness(() => Promise.resolve(answer('x')));
    for (const name of [`stuffcloud-${ID}`, 'stuffcloud-ffffffffffffffff', 'someone-else']) {
      h.caches.stores.set(name, new Map());
    }
    const order: string[] = [];
    h.claim.mockImplementation(() => {
      order.push(`claim with ${[...h.caches.stores.keys()].join(',')}`);
      return Promise.resolve();
    });
    serveOffline(h.scope, MANIFEST);
    await lifecycle(h, 'activate');
    expect([...h.caches.stores.keys()]).toEqual([`stuffcloud-${ID}`, 'someone-else']);
    expect(order).toEqual([`claim with stuffcloud-${ID},someone-else`]);
  });

  it('activate: is over before the claim is, and does not mind one that fails (#381)', async () => {
    const h = harness(() => Promise.resolve(answer('x')));
    serveOffline(h.scope, MANIFEST);
    // A browser that never answers: the navigations wait for the end of the activation, not for this.
    h.claim.mockImplementation(() => new Promise<void>(() => undefined));
    await lifecycle(h, 'activate');
    expect(h.claim).toHaveBeenCalledTimes(1);
    h.claim.mockImplementation(() => Promise.reject(new Error('not the active worker')));
    await lifecycle(h, 'activate');
    expect(h.claim).toHaveBeenCalledTimes(2);
  });

  it('fetch: passes requests it must not touch to the browser', () => {
    const h = harness(() => Promise.resolve(answer('x')));
    serveOffline(h.scope, MANIFEST);
    for (const request of [
      new Request(`${ORIGIN}/api/v1/settings`),
      new Request(`${ORIGIN}/assets/a.js`, { method: 'POST', body: 'x' }),
      new Request('https://other.example/assets/a.js'),
      new Request(`${ORIGIN}/assets/a.js`, { headers: { range: 'bytes=0-9' } }),
      new Request(`${ORIGIN}/sw.js`),
      navigationTo('/api/v1/x'),
      navigationTo('/tools', 'POST'),
    ]) {
      const { response, waits } = dispatchFetch(h, request);
      expect(response, request.url).toBeUndefined();
      expect(waits).toEqual([]);
    }
    expect(h.network).not.toHaveBeenCalled();
  });

  it('fetch: an asset comes from the cache when it is there', async () => {
    const h = harness(() => Promise.reject(new TypeError('must not fetch')));
    h.caches.stores.set(`stuffcloud-${ID}`, new Map([[`${ORIGIN}/assets/a.js`, answer('cached')]]));
    serveOffline(h.scope, MANIFEST);
    const { response } = dispatchFetch(h, new Request(`${ORIGIN}/assets/a.js`));
    expect(await (await response)?.text()).toBe('cached');
    expect(h.network).not.toHaveBeenCalled();
  });

  it('fetch: a missing asset is fetched and stored when the answer is complete', async () => {
    const h = harness(() => Promise.resolve(answer('fresh')));
    serveOffline(h.scope, MANIFEST);
    const { response, waits } = dispatchFetch(h, new Request(`${ORIGIN}/assets/b.js`));
    expect(await (await response)?.text()).toBe('fresh');
    expect(waits).toHaveLength(1);
    await Promise.all(waits);
    const stored = h.caches.stores.get(`stuffcloud-${ID}`)?.get(`${ORIGIN}/assets/b.js`);
    expect(await stored?.text()).toBe('fresh');
  });

  it('fetch: an error, a partial or an opaque answer is passed on and never stored', async () => {
    for (const bad of [answer('no', 404), answer('part', 206), answer('x', 200, 'opaque')]) {
      const h = harness(() => Promise.resolve(bad));
      serveOffline(h.scope, MANIFEST);
      const { response, waits } = dispatchFetch(h, new Request(`${ORIGIN}/assets/c.js`));
      expect(await response).toBe(bad);
      expect(waits).toEqual([]);
      expect(h.caches.stores.get(`stuffcloud-${ID}`)?.size ?? 0).toBe(0);
    }
  });

  it('fetch: an asset that is neither cached nor reachable fails as the network did', async () => {
    const h = harness(() => Promise.reject(new TypeError('offline')));
    serveOffline(h.scope, MANIFEST);
    const { response } = dispatchFetch(h, new Request(`${ORIGIN}/assets/d.js`));
    await expect(response).rejects.toThrow('offline');
  });

  it('fetch: a navigation goes to the network first, and its answer is passed on as it is', async () => {
    const page = answer('<p>fresh</p>');
    const missing = answer('not found', 404);
    const h = harness((request) => Promise.resolve(request.url.endsWith('/gone') ? missing : page));
    h.caches.stores.set(`stuffcloud-${ID}`, new Map([[`${ORIGIN}/`, answer('<p>cached</p>')]]));
    serveOffline(h.scope, MANIFEST);
    expect(await dispatchFetch(h, navigationTo('/tools/base64')).response).toBe(page);
    expect(await dispatchFetch(h, navigationTo('/gone')).response).toBe(missing);
    // The network answer never replaces the precached shell: it belongs to this build.
    expect(await h.caches.stores.get(`stuffcloud-${ID}`)?.get(`${ORIGIN}/`)?.text()).toBe(
      '<p>cached</p>',
    );
  });

  it('fetch: offline, any navigation gets the shell page of this build', async () => {
    const h = harness(() => Promise.reject(new TypeError('offline')));
    h.caches.stores.set(`stuffcloud-${ID}`, new Map([[`${ORIGIN}/`, answer('<p>shell</p>')]]));
    serveOffline(h.scope, MANIFEST);
    for (const path of ['/', '/tools/base64?x=1']) {
      const { response } = dispatchFetch(h, navigationTo(path));
      expect(await (await response)?.text()).toBe('<p>shell</p>');
    }
  });

  it('fetch: offline without a cached shell, the navigation fails as it would without a worker', async () => {
    const failure = new TypeError('offline');
    const h = harness(() => Promise.reject(failure));
    serveOffline(h.scope, MANIFEST);
    await expect(dispatchFetch(h, navigationTo('/tools')).response).rejects.toBe(failure);
  });
});

describe('registerServiceWorker', () => {
  function host(
    readyState: DocumentReadyState,
    container?: Pick<ServiceWorkerContainer, 'register'>,
  ): { readonly value: RegistrationHost; readonly load: () => void } {
    let onLoad: (() => void) | undefined;
    const value: RegistrationHost = {
      navigator: container === undefined ? {} : { serviceWorker: container },
      document: { readyState },
      addEventListener: (type, listener, options) => {
        expect(type).toBe('load');
        expect(options).toEqual({ once: true });
        onLoad = listener;
      },
    };
    return { value, load: () => onLoad?.() };
  }

  it('registers /sw.js for the whole origin after load, bypassing the HTTP cache for updates', async () => {
    const register = vi.fn(() => Promise.resolve({} as ServiceWorkerRegistration));
    const h = host('interactive', { register });
    const done = registerServiceWorker(h.value);
    await Promise.resolve();
    expect(register).not.toHaveBeenCalled();
    h.load();
    await done;
    expect(register).toHaveBeenCalledExactlyOnceWith('/sw.js', {
      scope: '/',
      updateViaCache: 'none',
    });
  });

  it('registers at once when the page has loaded already', async () => {
    const register = vi.fn(() => Promise.resolve({} as ServiceWorkerRegistration));
    const h = host('complete', { register });
    await registerServiceWorker(h.value);
    expect(register).toHaveBeenCalledTimes(1);
  });

  it('does nothing in a browser without service workers', async () => {
    const h = host('complete');
    await expect(registerServiceWorker(h.value)).resolves.toBeUndefined();
  });

  it('ignores a refused registration: the app stays usable online', async () => {
    const register = vi.fn(() => Promise.reject(new DOMException('denied', 'SecurityError')));
    await expect(
      registerServiceWorker(host('complete', { register }).value),
    ).resolves.toBeUndefined();
    const later = host('loading', { register });
    const done = registerServiceWorker(later.value);
    later.load();
    await expect(done).resolves.toBeUndefined();
    expect(register).toHaveBeenCalledTimes(2);
  });
});

function chunk(
  fileName: string,
  css: readonly string[] = [],
  assets: readonly string[] = [],
  code = `// ${fileName}`,
): BundleFile {
  return {
    type: 'chunk',
    fileName,
    code,
    viteMetadata: { importedCss: new Set(css), importedAssets: new Set(assets) },
  };
}

function asset(fileName: string, source: string | Uint8Array = fileName): BundleFile {
  return { type: 'asset', fileName, source };
}

const HTML = `<!doctype html><html><head>
<script type="module" crossorigin src="/assets/index-1.js"></script>
<link rel="modulepreload" crossorigin href="/assets/shared-2.js">
<link rel="stylesheet" crossorigin href="/assets/index-3.css">
<link rel="icon" href="data:,">
</head><body><a href="/tools">tools</a></body></html>`;

function bundleOf(...files: BundleFile[]): Record<string, BundleFile> {
  return Object.fromEntries(files.map((file) => [file.fileName, file]));
}

describe('the build plugin', () => {
  it('reads the files index.html loads, in page order, each once', () => {
    expect(shellReferences(HTML)).toEqual([
      '/assets/index-1.js',
      '/assets/shared-2.js',
      '/assets/index-3.css',
    ]);
    expect(shellReferences(`${HTML}<script src="/assets/index-1.js"></script>`)).toHaveLength(3);
    expect(
      shellReferences('<script src="/other/x.js"></script><a href="/assets/q.js?x=1">'),
    ).toEqual([]);
    expect(shellReferences('<p>nothing</p>')).toEqual([]);
  });

  it('precaches the shell page, its files and what they import, but no lazy chunk', () => {
    const bundle = bundleOf(
      chunk('assets/index-1.js', ['assets/index-3.css'], ['assets/logo-4.svg']),
      chunk('assets/shared-2.js', [], ['assets/font-5.woff2', 'assets/logo-4.svg']),
      asset('assets/index-3.css'),
      asset('assets/logo-4.svg'),
      asset('assets/font-5.woff2'),
      chunk('assets/Tool-9.js', ['assets/Tool-9.css'], ['assets/sticker-9.svg']),
      asset('index.html', HTML),
    );
    expect(precacheList(HTML, bundle)).toEqual([
      '/',
      '/assets/font-5.woff2',
      '/assets/index-1.js',
      '/assets/index-3.css',
      '/assets/logo-4.svg',
      '/assets/shared-2.js',
    ]);
  });

  it('adds the pages and follows static imports, each file once', () => {
    const page: BundleFile = {
      type: 'chunk',
      fileName: 'assets/Home-5.js',
      code: '',
      imports: ['assets/TileGrid-6.js', 'assets/shared-2.js'],
      viteMetadata: { importedCss: new Set(['assets/Home-5.css']), importedAssets: new Set() },
    };
    const bundle = bundleOf(
      chunk('assets/index-1.js'),
      chunk('assets/shared-2.js'),
      asset('assets/index-3.css'),
      page,
      asset('assets/Home-5.css'),
      chunk('assets/TileGrid-6.js', [], ['assets/sticker-7.svg']),
      asset('assets/sticker-7.svg'),
    );
    expect(precacheList(HTML, bundle, ['assets/Home-5.js'])).toEqual([
      '/',
      '/assets/Home-5.css',
      '/assets/Home-5.js',
      '/assets/TileGrid-6.js',
      '/assets/index-1.js',
      '/assets/index-3.css',
      '/assets/shared-2.js',
      '/assets/sticker-7.svg',
    ]);
    expect(() => precacheList(HTML, bundle, ['assets/Gone-1.js'])).toThrow(
      'the page list loads /assets/Gone-1.js, which is not in the build',
    );
    const broken: BundleFile = { ...page, imports: ['assets/missing-9.js'] };
    expect(() =>
      precacheList(HTML, { ...bundle, 'assets/Home-5.js': broken }, ['assets/Home-5.js']),
    ).toThrow('assets/Home-5.js loads /assets/missing-9.js, which is not in the build');
  });

  it('finds the chunks of the pages directory, whatever the slashes', () => {
    const dir = 'C:\\app\\src\\app\\pages';
    const made = (fileName: string, facadeModuleId: string | null | undefined): BundleFile =>
      facadeModuleId === undefined
        ? { type: 'chunk', fileName, code: '' }
        : { type: 'chunk', fileName, code: '', facadeModuleId };
    const bundle = bundleOf(
      made('assets/Tools-2.js', 'C:/app/src/app/pages/Tools.svelte'),
      made('assets/Home-1.js', 'C:\\app\\src\\app\\pages\\Home.svelte'),
      made('assets/Tool-3.js', 'C:/app/src/tools/base64/Tool.svelte'),
      made('assets/pagesX-4.js', 'C:/app/src/app/pagesX/Other.svelte'),
      made('assets/shared-5.js', null),
      made('assets/bare-6.js', undefined),
      asset('assets/pages.css'),
    );
    expect(pageChunks(bundle, dir)).toEqual(['assets/Home-1.js', 'assets/Tools-2.js']);
    expect(isInside('/srv/app/src/app/pages/Home.svelte', '/srv/app/src/app/pages')).toBe(true);
    expect(isInside('/srv/app/src/app/pages', '/srv/app/src/app/pages')).toBe(false);
    expect(isInside('/srv/app/src/app/pages-old/a.svelte', '/srv/app/src/app/pages')).toBe(false);
    expect(PAGES_DIR).toBe(resolve(appRoot, 'src/app/pages'));
  });

  it('accepts a chunk without Vite metadata', () => {
    const bare: BundleFile = { type: 'chunk', fileName: 'assets/index-1.js', code: '' };
    const bundle = bundleOf(bare, chunk('assets/shared-2.js'), asset('assets/index-3.css'));
    expect(precacheList(HTML, bundle)).toEqual([
      '/',
      '/assets/index-1.js',
      '/assets/index-3.css',
      '/assets/shared-2.js',
    ]);
  });

  it('fails the build when the page loads a file the build does not have', () => {
    expect(() => precacheList(HTML, bundleOf(chunk('assets/index-1.js')))).toThrow(
      'index.html loads /assets/shared-2.js, which is not in the build',
    );
  });

  it('derives a 16-digit build id from the name and content of every file but the worker and maps', () => {
    const base = bundleOf(
      chunk('assets/a-1.js'),
      asset('index.html', HTML),
      asset('assets/f.woff2', new Uint8Array([1, 2])),
    );
    const id = buildId(base);
    expect(id).toMatch(/^[0-9a-f]{16}$/);
    expect(cacheName(id)).toBe(`stuffcloud-${id}`);
    // The same build in another order: the same id.
    expect(buildId(Object.fromEntries(Object.entries(base).reverse()))).toBe(id);
    // The worker and the source maps do not count.
    expect(
      buildId({ ...base, [SERVICE_WORKER_FILE]: chunk(SERVICE_WORKER_FILE, [], [], 'x') }),
    ).toBe(id);
    expect(buildId({ ...base, 'assets/a-1.js.map': asset('assets/a-1.js.map', '{}') })).toBe(id);
    // Any other change does: content, a byte of a binary file, a new file, a renamed file.
    expect(buildId({ ...base, 'index.html': asset('index.html', `${HTML} `) })).not.toBe(id);
    expect(
      buildId({ ...base, 'assets/f.woff2': asset('assets/f.woff2', new Uint8Array([1, 3])) }),
    ).not.toBe(id);
    expect(buildId({ ...base, 'assets/b-2.js': chunk('assets/b-2.js') })).not.toBe(id);
    const { ['assets/a-1.js']: moved, ...rest } = base;
    expect(moved).toBeDefined();
    expect(buildId({ ...rest, 'assets/a-2.js': chunk('assets/a-1.js') })).not.toBe(id);
    // Name and content are separated: moving a character between them changes the id.
    expect(buildId(bundleOf(asset('ab', 'c')))).not.toBe(buildId(bundleOf(asset('a', 'bc'))));
  });

  it('writes the manifest in place of the one placeholder', () => {
    const manifest: OfflineManifest = { buildId: ID, precache: ['/', '/assets/a-1.js'] };
    expect(injectManifest(`run(self,${MANIFEST_PLACEHOLDER});`, manifest)).toBe(
      `run(self,{"buildId":"${ID}","precache":["/","/assets/a-1.js"]});`,
    );
    expect(() => injectManifest('run(self)', manifest)).toThrow(
      `the service worker must contain ${MANIFEST_PLACEHOLDER} exactly once, found 0`,
    );
    expect(() =>
      injectManifest(`${MANIFEST_PLACEHOLDER};${MANIFEST_PLACEHOLDER}`, manifest),
    ).toThrow('exactly once, found 2');
  });

  it('is a build-only, post plugin that emits the worker entry as /sw.js', () => {
    const plugin = serviceWorker();
    expect(plugin.name).toBe('stuffcloud:service-worker');
    expect(plugin.apply).toBe('build');
    expect(plugin.enforce).toBe('post');
    const emitFile = vi.fn();
    (plugin.buildStart as (this: unknown) => void).call({ emitFile });
    expect(emitFile).toHaveBeenCalledExactlyOnceWith({
      type: 'chunk',
      id: SERVICE_WORKER_ENTRY,
      fileName: 'sw.js',
    });
    expect(SERVICE_WORKER_ENTRY).toBe(resolve(appRoot, 'src/sw/sw.ts'));
    expect(readFileSync(SERVICE_WORKER_ENTRY, 'utf8')).toContain(MANIFEST_PLACEHOLDER);
  });

  function generate(bundle: Record<string, unknown>): void {
    const plugin = serviceWorker();
    const context = {
      error: (message: string): never => {
        throw new Error(message);
      },
    };
    (plugin.generateBundle as (this: unknown, options: unknown, bundle: unknown) => void).call(
      context,
      {},
      bundle,
    );
  }

  function workerChunk(
    code: string,
    imports: string[] = [],
    dynamicImports: string[] = [],
  ): Record<string, unknown> {
    return { type: 'chunk', fileName: 'sw.js', code, imports, dynamicImports };
  }

  it.each([
    ['text', HTML],
    ['bytes', new TextEncoder().encode(HTML)],
  ] as const)(
    'puts the precache list and the build id into the emitted worker (page as %s)',
    (_kind, page) => {
      const bundle: Record<string, unknown> = {
        ...bundleOf(
          chunk('assets/index-1.js'),
          chunk('assets/shared-2.js'),
          asset('assets/index-3.css'),
          asset('index.html', page),
        ),
        'sw.js': workerChunk(`go(${MANIFEST_PLACEHOLDER})`),
      };
      const expectedId = buildId(bundle as Record<string, BundleFile>);
      generate(bundle);
      const code = (bundle['sw.js'] as { code: string }).code;
      const manifest = JSON.parse(code.slice(3, -1)) as OfflineManifest;
      expect(manifest).toEqual({
        buildId: expectedId,
        precache: ['/', '/assets/index-1.js', '/assets/index-3.css', '/assets/shared-2.js'],
      });
    },
  );

  it('fails the build without the page, without the worker, or when the worker imports a chunk', () => {
    const page = asset('index.html', HTML);
    expect(() => {
      generate({ 'sw.js': workerChunk(MANIFEST_PLACEHOLDER) });
    }).toThrow('the build has no index.html or no sw.js');
    expect(() => {
      generate({ 'index.html': page });
    }).toThrow('the build has no index.html or no sw.js');
    expect(() => {
      generate({ 'index.html': chunk('index.html'), 'sw.js': workerChunk(MANIFEST_PLACEHOLDER) });
    }).toThrow('the build has no index.html or no sw.js');
    expect(() => {
      generate({ 'index.html': page, 'sw.js': asset('sw.js') });
    }).toThrow('the build has no index.html or no sw.js');
    expect(() => {
      generate({
        'index.html': page,
        'sw.js': workerChunk(MANIFEST_PLACEHOLDER, ['assets/policy-1.js']),
      });
    }).toThrow('sw.js must be one classic script, it imports assets/policy-1.js');
    expect(() => {
      generate({
        'index.html': page,
        'sw.js': workerChunk(MANIFEST_PLACEHOLDER, [], ['assets/x-1.js']),
      });
    }).toThrow('sw.js must be one classic script');
  });
});
