import type { BrowserContext, Page, Request, WebSocket } from '@playwright/test';

/** What the privacy test remembers of a request: only what left the page, never the answer. */
export interface RecordedRequest {
  readonly url: string;
  readonly method: string;
  readonly resourceType: string;
  readonly headers: Readonly<Record<string, string>>;
  readonly body: Buffer | null;
  /** Sent by the service worker (its own fetches), not by a page or a page's worker. */
  readonly serviceWorker: boolean;
}

export type Rule = 'origin' | 'method' | 'body' | 'path' | 'query' | 'content' | 'websocket';

export interface Violation {
  readonly rule: Rule;
  readonly url: string;
  readonly detail: string;
}

/** A piece of a file that must not show up in any request, and the form it was looked for in. */
export interface Needle {
  readonly form: string;
  readonly bytes: Buffer;
}

const WINDOW = 24;
const ENCODED_WINDOW = 32;

/** Start, middle and end of something `length` long, for a window of `size`. */
function windows(length: number, size: number): number[] {
  if (length <= size) {
    return [0];
  }
  return [...new Set([0, Math.floor((length - size) / 2), length - size])];
}

/**
 * What to look for when a file must not leave the page: windows (start, middle, end) of the
 * bytes as they are, as hex, as base64 and base64url (all three alignments, since a chunk may
 * start anywhere in the file) and as `%XX` escapes. A file shorter than a window is searched whole.
 */
export function fileNeedles(file: Buffer): Needle[] {
  if (file.length === 0) {
    throw new RangeError('an empty file has nothing to look for');
  }
  const needles: Needle[] = [];
  for (const at of windows(file.length, WINDOW)) {
    const piece = file.subarray(at, at + WINDOW);
    needles.push(
      { form: 'raw', bytes: piece },
      { form: 'hex', bytes: Buffer.from(piece.toString('hex'), 'latin1') },
      {
        form: 'percent',
        bytes: Buffer.from(
          [...piece].map((byte) => `%${byte.toString(16).padStart(2, '0')}`).join(''),
          'latin1',
        ),
      },
    );
  }
  for (let shift = 0; shift < 3 && shift < file.length; shift += 1) {
    const rest = file.subarray(shift);
    const plain = rest.toString('base64').replace(/=+$/, '');
    const urlSafe = rest.toString('base64url');
    for (const at of windows(plain.length, ENCODED_WINDOW)) {
      const piece = plain.slice(at, at + ENCODED_WINDOW);
      needles.push(
        { form: `base64 (shift ${String(shift)})`, bytes: Buffer.from(piece, 'latin1') },
        {
          form: `base64 (shift ${String(shift)}), percent-escaped`,
          bytes: Buffer.from(encodeURIComponent(piece), 'latin1'),
        },
        {
          form: `base64url (shift ${String(shift)})`,
          bytes: Buffer.from(urlSafe.slice(at, at + ENCODED_WINDOW), 'latin1'),
        },
      );
    }
  }
  return needles;
}

/** Prefix of every file the build emits (`assets/<name>-<hash>.<ext>`). */
export const ASSET_PREFIX = '/assets/';

/** The offline service worker's script (ADR 0017): the one fixed path outside `/assets/`. */
export const SERVICE_WORKER_SCRIPT = '/sw.js';

/** The shell page the service worker precaches (every route of the app is this page). */
export const SHELL_PAGE = '/';

/**
 * The one API read of the shell (SPEC 12, #199): the settings group `appearance`, which says which
 * season decoration to show. A fixed `GET` without a query or a body, sent by the page as a `fetch`
 * before anything is uploaded, so it cannot carry tool data; the content rule still checks it.
 */
export const APPEARANCE_SETTING = '/api/v1/settings/appearance';

/**
 * The exemptions of the `path` rule (ADR 0017), each as narrow as the worker needs it, plus the shell's
 * read of `APPEARANCE_SETTING` (a page `fetch` without a query, never from the worker):
 * - the browser fetches the worker script `/sw.js` (no query; as a `script` to register it, as
 *   `other` to check for an update), never as a `fetch` or `xhr` of a page;
 * - the service worker itself fetches the shell page `/` (no query) into its cache at install, and
 *   passes a navigation of the page on to the network: the exact URL the page navigated to, which
 *   the record holds as a document request (and checks as one).
 * A query string, another path, a page `fetch` of `/sw.js` or a worker fetch of any other page stay
 * violations; the method, body, origin and content rules apply to these requests as to any other.
 */
function exempt(request: RecordedRequest, url: URL, navigations: ReadonlySet<string>): boolean {
  if (url.search !== '') {
    return false;
  }
  if (url.pathname === APPEARANCE_SETTING) {
    return request.resourceType === 'fetch' && !request.serviceWorker;
  }
  if (url.pathname === SERVICE_WORKER_SCRIPT) {
    // Chromium reports the registration fetch as `script` and an update check as `other`.
    return request.resourceType === 'script' || request.resourceType === 'other';
  }
  return request.serviceWorker && (url.pathname === SHELL_PAGE || navigations.has(request.url));
}

function decoded(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/**
 * The rules of the privacy test for one request, against the origin of the app:
 * - `data:` and `blob:` never leave the browser and are ignored;
 * - `origin`: nothing goes to another origin, with or without a body;
 * - `method`: only `GET` and `HEAD`;
 * - `body`: no request body at all;
 * - `path` / `query`: apart from the page itself (a document), a request is one of the app's own
 *   assets, `/assets/<file>` without a query string, so loading an asset cannot carry data; the
 *   offline worker adds three narrow exemptions (`exempt` above, ADR 0017), the season layer one
 *   (the page's `fetch` of `APPEARANCE_SETTING`);
 * - `content`: no needle (a piece of a watched file, in any encoding) in the URL, the headers
 *   or the body.
 * Every request is checked against every rule, so a leak reports every way it was caught.
 * `navigations` are the URLs the pages navigated to (their document requests).
 */
export function inspect(
  request: RecordedRequest,
  appOrigin: string,
  needles: readonly Needle[] = [],
  navigations: ReadonlySet<string> = new Set(),
): Violation[] {
  const url = new URL(request.url);
  if (url.protocol === 'data:' || url.protocol === 'blob:') {
    return [];
  }
  const found: Violation[] = [];
  const add = (rule: Rule, detail: string): void => {
    found.push({ rule, url: request.url.slice(0, 160), detail });
  };
  if (url.origin !== appOrigin) {
    add('origin', `${url.origin} is not ${appOrigin}`);
  }
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    add('method', `${request.method} request`);
  }
  if (request.body !== null && request.body.length > 0) {
    add('body', `${String(request.body.length)} bytes of body`);
  }
  // A document request of the service worker is no navigation of the page: it is exempt only as one
  // the page made (`exempt`), never for its resource type alone.
  const document = request.resourceType === 'document' && !request.serviceWorker;
  if (!document && !exempt(request, url, navigations)) {
    if (!url.pathname.startsWith(ASSET_PREFIX)) {
      const sender = request.serviceWorker ? ', sent by the service worker' : '';
      add(
        'path',
        `${url.pathname} is not under ${ASSET_PREFIX} (${request.resourceType}${sender})`,
      );
    } else if (url.search !== '') {
      add(
        'query',
        `an asset request carries a query string of ${String(url.search.length)} characters`,
      );
    }
  }
  const haystack = Buffer.concat([
    Buffer.from(request.url, 'latin1'),
    Buffer.from(decoded(request.url), 'latin1'),
    Buffer.from(JSON.stringify(request.headers), 'latin1'),
    request.body ?? Buffer.alloc(0),
  ]);
  const hit = needles.find((needle) => haystack.includes(needle.bytes));
  if (hit !== undefined) {
    add('content', `file content found (${hit.form})`);
  }
  return found;
}

/**
 * Hosts whose requests are left out of the record, from `E2E_IGNORE_HOSTS` (comma separated; a
 * host also covers its subdomains). Empty by default and never set in CI: it exists for a
 * developer machine whose security software injects its own traffic into the browser, which
 * would otherwise turn every run red. Anything the app itself sends still counts.
 */
export function ignoredHosts(value: string | undefined): readonly string[] {
  return (value ?? '')
    .split(',')
    .map((host) => host.trim().toLowerCase())
    .filter((host) => host !== '');
}

/** Whether `hostname` is one of `hosts` or a subdomain of one. */
export function isIgnoredHost(hostname: string, hosts: readonly string[]): boolean {
  const name = hostname.toLowerCase();
  return hosts.some((host) => name === host || name.endsWith(`.${host}`));
}

/** Formats violations for an assertion message. */
export function describeViolations(violations: readonly Violation[]): string {
  return violations.map((v) => `[${v.rule}] ${v.url} (${v.detail})`).join('\n');
}

/**
 * Records every request of a browser context (pages, their workers and the service worker: a leak
 * from a worker is still a leak) and every WebSocket, from creation until `dispose`. Chromium
 * reports the service worker's own fetches (verified for Playwright 1.65.1, where it is on unless
 * `PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK` is set, which the config refuses); Firefox did not
 * report them in Playwright 1.65.1 (ADR 0017).
 */
export class NetworkRecorder {
  readonly requests: RecordedRequest[] = [];
  readonly sockets: string[] = [];
  readonly #needles: Needle[] = [];
  readonly #appOrigin: string;
  readonly #context: BrowserContext;
  readonly #ignored: readonly string[];
  readonly #onRequest = (request: Request): void => {
    if (isIgnoredHost(new URL(request.url()).hostname, this.#ignored)) {
      return;
    }
    this.requests.push({
      url: request.url(),
      method: request.method(),
      resourceType: request.resourceType(),
      headers: request.headers(),
      body: request.postDataBuffer(),
      serviceWorker: request.serviceWorker() !== null,
    });
  };
  readonly #onWebSocket = (socket: WebSocket): void => {
    this.sockets.push(socket.url());
  };
  readonly #onPage = (page: Page): void => {
    page.on('websocket', this.#onWebSocket);
  };

  constructor(
    context: BrowserContext,
    appOrigin: string,
    ignored: readonly string[] = ignoredHosts(process.env['E2E_IGNORE_HOSTS']),
  ) {
    this.#context = context;
    this.#appOrigin = appOrigin;
    this.#ignored = ignored;
    context.on('request', this.#onRequest);
    context.on('page', this.#onPage);
  }

  /** From now on a piece of `file` in any request is a violation. */
  watch(file: Buffer): void {
    this.#needles.push(...fileNeedles(file));
  }

  violations(): Violation[] {
    const navigations = new Set(
      this.requests
        .filter((request) => !request.serviceWorker && request.resourceType === 'document')
        .map((request) => request.url),
    );
    return [
      ...this.requests.flatMap((request) =>
        inspect(request, this.#appOrigin, this.#needles, navigations),
      ),
      ...this.sockets.map((url): Violation => ({
        rule: 'websocket',
        url,
        detail: 'a WebSocket was opened',
      })),
    ];
  }

  /** Throws when anything that left the page broke a rule. */
  assertClean(): void {
    const violations = this.violations();
    if (violations.length > 0) {
      throw new Error(`the page sent something it must not:\n${describeViolations(violations)}`);
    }
  }

  dispose(): void {
    this.#context.off('request', this.#onRequest);
    this.#context.off('page', this.#onPage);
  }
}
