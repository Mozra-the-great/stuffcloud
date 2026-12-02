// What the service worker does with a request, and which caches are its own (T-25b, #190,
// ADR 0017). Pure functions: the worker (`worker.ts`), the registration and the build plugin
// (`scripts/service-worker.ts`) share them, and the unit tests check every boundary.

/** Prefix of every cache the worker creates; caches with another name are never touched. */
export const CACHE_PREFIX = 'stuffcloud-';

/** The path the worker is served at and registered from; its scope is the whole origin. */
export const SERVICE_WORKER_PATH = '/sw.js';

/** The key of the shell page in the cache: every route of the app is this one `index.html`. */
export const SHELL_PAGE = '/';

/** Prefix of the hashed build output (immutable, safe to serve from the cache for good). */
export const ASSET_PREFIX = '/assets/';

/** What the build writes into the worker: the build id and the files of the shell. */
export interface OfflineManifest {
  /** Hex digest of the build output; it names the cache, so a new build gets a new cache. */
  readonly buildId: string;
  /** Same-origin paths fetched at install: the shell page first, then its assets. */
  readonly precache: readonly string[];
}

/** How the worker answers a request; `pass` leaves it to the browser as if there were no worker. */
export type Strategy = 'navigation' | 'asset' | 'pass';

/** The parts of a request the decision depends on. */
export interface RequestFacts {
  readonly method: string;
  readonly url: string;
  readonly mode: string;
  /** Whether the request asks for a byte range (the cache stores whole responses only). */
  readonly range: boolean;
}

const BUILD_ID = /^[0-9a-f]{16,64}$/;

/**
 * A file of the build: one path segment under `/assets/` of the characters Vite uses in a name
 * (letters, digits, `.`, `_`, `-`). No escapes, so `/assets/..%2fapi/x` is never taken for an asset.
 */
const ASSET_FILE = /^\/assets\/[A-Za-z0-9._-]+$/;

/** The cache name of a build; throws on an id that is not a lowercase hex digest of 16 to 64 digits. */
export function cacheName(buildId: string): string {
  if (!BUILD_ID.test(buildId)) {
    throw new RangeError(`not a build id: ${JSON.stringify(buildId)}`);
  }
  return `${CACHE_PREFIX}${buildId}`;
}

function isApi(pathname: string): boolean {
  return pathname === '/api' || pathname.startsWith('/api/');
}

/**
 * The strategy for a request seen by the worker at `origin`:
 * - anything but a `GET`, a range request, another origin, the API (`/api` and below) and the
 *   worker script itself: `pass`, the worker does not touch it;
 * - a navigation: `navigation` (network first, the cached shell page when the network fails);
 * - a hashed asset (`/assets/<file>` without a query string): `asset` (cache first);
 * - everything else: `pass`.
 */
export function strategyFor(request: RequestFacts, origin: string): Strategy {
  if (request.method !== 'GET' || request.range) {
    return 'pass';
  }
  let url: URL;
  try {
    url = new URL(request.url);
  } catch {
    return 'pass';
  }
  if (url.origin !== origin || isApi(url.pathname) || url.pathname === SERVICE_WORKER_PATH) {
    return 'pass';
  }
  if (request.mode === 'navigate') {
    return 'navigation';
  }
  if (ASSET_FILE.test(url.pathname) && url.search === '') {
    return 'asset';
  }
  return 'pass';
}

/** The caches of older builds: own prefix, another name. Foreign caches are left alone. */
export function staleCaches(names: readonly string[], current: string): string[] {
  return names.filter((name) => name.startsWith(CACHE_PREFIX) && name !== current);
}

/**
 * Whether a response may be stored: a complete, successful answer of the own origin that the server
 * did not mark `no-store` or `private`.
 */
export function cacheable(response: Pick<Response, 'status' | 'type' | 'headers'>): boolean {
  const control = (response.headers.get('cache-control') ?? '').toLowerCase();
  return (
    response.status === 200 &&
    response.type === 'basic' &&
    !/(?:^|[\s,])(?:no-store|private)(?:$|[\s,=])/.test(control)
  );
}
