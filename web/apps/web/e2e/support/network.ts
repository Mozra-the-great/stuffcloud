import type { BrowserContext, Page, Request, WebSocket } from '@playwright/test';
import { TOOL_CATEGORIES } from '@stuffcloud/tools';
import type { ServedRequest } from '../../scripts/static-server.ts';

/** What the privacy test remembers of a request: only what left the page, never the answer. */
export interface RecordedRequest {
  readonly url: string;
  readonly method: string;
  readonly resourceType: string;
  readonly headers: Readonly<Record<string, string>>;
  readonly body: Buffer | null;
  /** Sent by the service worker (its own fetches), not by a page or a page's worker. */
  readonly serviceWorker: boolean;
  /**
   * The address of the page (its main frame, not a frame inside it) at the moment of the request;
   * absent for the service worker, for a page that has no address yet and in the record of a server.
   */
  readonly page?: string | undefined;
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
 * The first of the two API reads of the shell (SPEC 12, #199): the settings group `appearance`, which says
 * which season decoration to show. A fixed `GET` without a query or a body, sent by the page as a `fetch`
 * before anything is uploaded, so it cannot carry tool data; the content rule still checks it.
 */
export const APPEARANCE_SETTING = '/api/v1/settings/appearance';

/** The other one (ADR 0038): the settings group `tools`, which tools are switched off. The same rules hold. */
export const TOOLS_SETTING = '/api/v1/settings/tools';

/**
 * The two public pages about the server (A-12, ADR 0044) and what they read: the operator's texts and the
 * periods. Fixed `GET`s like the two above, and only from these pages (`isLegalRead`).
 */
export const LEGAL_PAGES: readonly string[] = ['/privacy', '/imprint'];
export const LEGAL_SETTING = '/api/v1/settings/legal';
export const FEATURES = '/api/v1/features';

/** The API of the app. */
export const API_PREFIX = '/api/v1/';

/**
 * The pages that may talk to the API (#141, ADR 0028), and only in a test that uses the mocked API
 * (the `api` fixture). A new account page is added here; a tool page never is.
 */
export const ACCOUNT_PAGES: readonly string[] = [
  '/login',
  '/login/oidc',
  '/register',
  '/password-reset',
  '/account',
  '/account/password',
  '/account/second-factor',
  '/account/passkeys',
  '/account/provider',
  '/account/sessions',
  '/account/tokens',
  '/account/data',
  '/account/usage',
  '/account/upload',
  '/account/texts',
  '/edit',
  '/upload',
  '/admin',
  '/admin/users',
  '/admin/sign-up',
  '/admin/second-factor',
  '/admin/single-sign-on',
  '/admin/provider-only',
  '/admin/invitations',
  '/admin/reset-link',
  '/admin/mail',
  '/admin/secrets',
  '/admin/reserved-names',
  '/admin/zones',
  '/admin/quotas',
  '/admin/usage',
  '/admin/reports',
  '/admin/lifetimes',
  '/admin/texts',
  '/admin/archives',
  '/admin/anonymous-sites',
  '/admin/service-accounts',
  '/admin/tokens',
  '/admin/token-limits',
  '/admin/tools',
  '/admin/legal',
  '/admin/audit',
  '/admin/season',
];

/** What an admin page may ask for as a dry run (SPEC 10.2), the one query it may send to the API. */
const SETTINGS_PREFIX = `${API_PREFIX}settings/`;
const REWRAP = `${API_PREFIX}admin/secrets/rewrap`;
/** One token of an account, and its rotation: the two names have no character that needs an escape. */
const TOKEN_CALL = /^\/api\/v1\/admin\/users\/[a-z0-9._-]+\/tokens\/[a-z0-9._-]+(?:\/rotate)?$/;
/** All tokens of an account at once. */
const TOKENS_CALL = /^\/api\/v1\/admin\/users\/[a-z0-9._-]+\/tokens$/;
/** One service account. */
const SERVICE_ACCOUNT = /^\/api\/v1\/admin\/service-accounts\/[a-z0-9._-]+$/;
/** One zone (#46). */
const ZONE = /^\/api\/v1\/zones\/[a-z0-9.-]+$/;
/** One kept name of a zone, and the page that releases it. */
const HELD_NAME = /^\/api\/v1\/zones\/[a-z0-9.-]+\/held-names\/[a-z0-9-]+$/;
const ZONES_PAGE = '/admin/zones';
/** The own API tokens, one of them and its rotation, and the page of them (#418). */
const OWN_TOKENS = /^\/api\/v1\/tokens(?:\/[a-z0-9._-]+(?:\/rotate)?)?$/;
const OWN_TOKENS_PAGE = '/account/tokens';
/** The own account, which its owner can delete, and the page for that (#41). */
const OWN_ACCOUNT = `${API_PREFIX}account`;
const DATA_PAGE = '/account/data';
const DRY_RUN = '?dry_run=true';
/** The copy of the own account, and the one question about it: with the files of the sites (#49). */
const COPY = `${OWN_ACCOUNT}/export`;
const WITH_FILES = '?files=true';

/** The list of the accounts of people, and one of them. */
const PEOPLE = `${API_PREFIX}admin/users`;
const PERSON = /^\/api\/v1\/admin\/users\/[a-z0-9._-]+$/;
const PEOPLE_PAGE = '/admin/users';
/** How one of them can sign in (ADR 0081). */
const PERSON_SIGN_IN = /^\/api\/v1\/admin\/users\/[a-z0-9._-]+\/sign-in$/;
/** The sessions of one of them, and what may end with them (#512). */
const PERSON_SESSIONS = /^\/api\/v1\/admin\/users\/[a-z0-9._-]+\/sessions$/;
const SIGN_OUT_ALONG: ReadonlySet<string> = new Set([
  '?revoke_tokens=true',
  '?end_edit_links=true',
  '?revoke_tokens=true&end_edit_links=true',
]);
/** What the page of the accounts may filter their list by, each at most once; `search` is what the admin typed. */
const PEOPLE_FILTERS: Readonly<Record<string, RegExp>> = {
  search: /^.{1,254}$/,
  role: /^(?:user|moderator|admin)$/,
  state: /^(?:active|disabled)$/,
  after: /^[a-z0-9._-]+$/,
};

/** The audit log (ADR 0035), its page, and what that may filter it by; `actor` and `key` are what the admin typed. */
const AUDIT = `${API_PREFIX}admin/audit`;
const AUDIT_PAGE = '/admin/audit';
const TIME = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/;
const AUDIT_FILTERS: Readonly<Record<string, RegExp>> = {
  actor: /^.{1,256}$/,
  action: /^[a-z0-9_.]{1,64}$/,
  kind: /^[a-z0-9_:-]{1,64}$/,
  key: /^.{1,256}$/,
  category: /^(?:resource|security)$/,
  from: TIME,
  until: TIME,
  after: /^\d{1,19}$/,
};

/** The own sites and the usage of all accounts (#50): their pages only turn the list. */
const SITES = `${API_PREFIX}sites`;
const OWN_USAGE_PAGE = '/account/usage';
/** The upload to an own site (#52), and the one request that is no `fetch`, because that cannot say how much has gone. */
const UPLOAD_PAGE = '/account/upload';
const ARCHIVE = /^\/api\/v1\/sites\/[a-z0-9.-]+\/[a-z0-9-]+\/archive$/;
/** The own texts and their edit links (#51): the page goes through the list too. */
const TEXTS_PAGE = '/account/texts';
/** The page for sites without an account (#54): its first save of a text says how long that is there. */
const ANONYMOUS_PAGE = '/upload';
const ANONYMOUS_TEXT = `${API_PREFIX}anonymous-site/text`;
const ANONYMOUS_LIFETIME = /^\?lifetime=(?:1h|1d|7d|30d)$/;
const OWN_SITES_TURN: Readonly<Record<string, RegExp>> = { after: /^\d{1,19}$/ };
const USAGE = `${API_PREFIX}admin/usage`;
const USAGE_PAGE = '/admin/usage';
const USAGE_TURN: Readonly<Record<string, RegExp>> = { after: /^\d{1,19}-[a-z0-9._-]+$/ };

/** The reports about sites and the blocked ones (#55): the page picks a list and turns it. */
const REPORTS = `${API_PREFIX}admin/reports`;
const REPORTS_PAGE = '/admin/reports';
const REPORTS_TURN: Readonly<Record<string, RegExp>> = {
  state: /^(?:open|handled)$/,
  after: /^\d{1,19}$/,
};
const SITE_BLOCKS = `${API_PREFIX}admin/site-blocks`;

/** Whether every parameter of `url` is one of `known`, once, with a value it takes. */
function hasOnly(url: URL, known: Readonly<Record<string, RegExp>>): boolean {
  const filters = [...url.searchParams];
  return (
    new Set(filters.map(([name]) => name)).size === filters.length &&
    filters.every(([name, value]) => known[name]?.test(value) === true)
  );
}

/** Whether `url` is a dry run of a write that the page may make: an admin page of what it manages, the others of the own tokens or of the own account. */
function isDryRun(request: RecordedRequest, { pathname, search }: URL, page: URL): boolean {
  if (search !== DRY_RUN || request.method === 'GET') {
    return false;
  }
  return page.pathname.startsWith('/admin/')
    ? pathname.startsWith(SETTINGS_PREFIX) ||
        pathname === REWRAP ||
        PERSON.test(pathname) ||
        PERSON_SIGN_IN.test(pathname) ||
        SERVICE_ACCOUNT.test(pathname) ||
        ZONE.test(pathname) ||
        TOKENS_CALL.test(pathname) ||
        TOKEN_CALL.test(pathname)
    : (page.pathname === OWN_TOKENS_PAGE && OWN_TOKENS.test(pathname)) ||
        (page.pathname === DATA_PAGE && pathname === OWN_ACCOUNT && request.method === 'DELETE');
}

/** Whether `url` is the copy of the own account with the files of its sites, asked for by the page of the own data. */
function isCopyWithFiles(request: RecordedRequest, { pathname, search }: URL, page: URL): boolean {
  return (
    request.method === 'POST' &&
    search === WITH_FILES &&
    page.pathname === DATA_PAGE &&
    pathname === COPY
  );
}

/** Whether `url` ends all sessions of the own account and the edit links of its texts, asked for by the account page (#51). */
function isSignOutWithLinks(
  request: RecordedRequest,
  { pathname, search }: URL,
  page: URL,
): boolean {
  return (
    request.method === 'DELETE' &&
    search === '?end_edit_links=true' &&
    page.pathname === '/account' &&
    pathname === `${API_PREFIX}auth/sessions`
  );
}

/** Whether `url` is the first save of a text without an account, with how long it is there (#54). */
function isAnonymousText(request: RecordedRequest, { pathname, search }: URL, page: URL): boolean {
  return (
    request.method === 'PUT' &&
    page.pathname === ANONYMOUS_PAGE &&
    pathname === ANONYMOUS_TEXT &&
    ANONYMOUS_LIFETIME.test(search)
  );
}

/** Whether `url` ends the sessions of one person, with the choice what goes along, asked for by the page of the accounts (#512). */
function isPersonSignOut(request: RecordedRequest, { pathname, search }: URL, page: URL): boolean {
  return (
    request.method === 'DELETE' &&
    page.pathname === PEOPLE_PAGE &&
    PERSON_SESSIONS.test(pathname) &&
    SIGN_OUT_ALONG.has(search)
  );
}

/** Whether `url` is the release of a former address of the server, with the confirmation it needs (SF53). */
function isFormerAppRelease(
  request: RecordedRequest,
  { pathname, search }: URL,
  page: URL,
): boolean {
  return (
    request.method === 'DELETE' &&
    search === '?former_app=true' &&
    page.pathname === ZONES_PAGE &&
    HELD_NAME.test(pathname)
  );
}

/** Whether `url` is a list with a filter or a later page of one, asked for by the page of that list. */
function isListSearch(request: RecordedRequest, url: URL, page: URL): boolean {
  return (
    request.method === 'GET' &&
    ((page.pathname === PEOPLE_PAGE && url.pathname === PEOPLE && hasOnly(url, PEOPLE_FILTERS)) ||
      (page.pathname === AUDIT_PAGE && url.pathname === AUDIT && hasOnly(url, AUDIT_FILTERS)) ||
      ([OWN_USAGE_PAGE, UPLOAD_PAGE, TEXTS_PAGE].includes(page.pathname) &&
        url.pathname === SITES &&
        hasOnly(url, OWN_SITES_TURN)) ||
      (page.pathname === REPORTS_PAGE &&
        ((url.pathname === REPORTS && hasOnly(url, REPORTS_TURN)) ||
          (url.pathname === SITE_BLOCKS && hasOnly(url, OWN_SITES_TURN)))) ||
      (page.pathname === USAGE_PAGE && url.pathname === USAGE && hasOnly(url, USAGE_TURN)))
  );
}

/** The login page leads back to one of the account pages; nothing else is put in its address by the app. */
const LOGIN_QUERIES: ReadonlySet<string> = new Set(
  ACCOUNT_PAGES.map((path) => `?next=${encodeURIComponent(path)}`),
);

/** The page a provider of single sign-on sends the browser back to, and what it may put in the address, each at most once. */
const PROVIDER_PAGE = '/login/oidc';
const PROVIDER_ANSWER: Readonly<Record<string, RegExp>> = {
  state: /^[0-9a-f]{64}$/,
  code: /^[A-Za-z0-9_-]{1,64}$/,
  iss: /^https:\/\/id\.example\.com\/$/,
  error: /^[a-z_]{1,32}$/,
};

/** The page that lists the tools; its address may have the category filter as its query string. */
const TOOLS_PAGE = '/tools';

/** The only query the app itself puts in an address: the category filter of the tool list. */
const CATEGORY_QUERY = '?category=';

/**
 * Whether the address of a page is one the app itself navigates to: no query string, or exactly
 * `/tools?category=<id>` with `<id>` one of the closed list of categories (SPEC 7). A reload or a
 * deep link of the filtered list sends that address as a document request; a value from a fixed
 * list of seven words cannot carry what a person put into a tool. Anything else, a second
 * parameter, another path or an unknown value, is not an address of the app. The same goes for the
 * login page: `/login?next=<page>` with `<page>` one of `ACCOUNT_PAGES`, percent-encoded, and for the way back from
 * a provider (`PROVIDER_ANSWER`): that address is written by the provider, never by a page.
 */
export function isAppAddress(url: URL): boolean {
  if (url.search === '') {
    return true;
  }
  if (url.pathname === '/login') {
    return LOGIN_QUERIES.has(url.search);
  }
  if (url.pathname === PROVIDER_PAGE) {
    return hasOnly(url, PROVIDER_ANSWER);
  }
  if (url.pathname !== TOOLS_PAGE || !url.search.startsWith(CATEGORY_QUERY)) {
    return false;
  }
  return (TOOL_CATEGORIES as readonly string[]).includes(url.search.slice(CATEGORY_QUERY.length));
}

/**
 * The navigations the pages made, as a count per URL: each one lets the service worker pass exactly
 * one request for that URL on to the network (ADR 0017), so a repeat of that request is no longer
 * covered by it. `take` uses one up; build a new one for every pass over the requests.
 */
export class Navigations {
  readonly #open = new Map<string, number>();

  /** The document requests the pages made (those of the service worker are not navigations). */
  static of(requests: readonly RecordedRequest[]): Navigations {
    const navigations = new Navigations();
    for (const request of requests) {
      if (!request.serviceWorker && request.resourceType === 'document') {
        navigations.add(request.url);
      }
    }
    return navigations;
  }

  add(url: string): void {
    this.#open.set(url, (this.#open.get(url) ?? 0) + 1);
  }

  /** Uses up one navigation to exactly `url`; false when there is none left. */
  take(url: string): boolean {
    const left = this.#open.get(url) ?? 0;
    if (left === 0) {
      return false;
    }
    this.#open.set(url, left - 1);
    return true;
  }
}

/**
 * The exemptions of the `path` rule (ADR 0017), each as narrow as the worker needs it, plus the shell's
 * reads of `APPEARANCE_SETTING` and `TOOLS_SETTING` (a page `fetch` without a query, never from the worker):
 * - the browser fetches the worker script `/sw.js` (no query; as a `script` to register it, as
 *   `other` to check for an update), never as a `fetch` or `xhr` of a page;
 * - the service worker itself fetches (resource type `fetch`, no query) the shell page `/` into its
 *   cache at install, and passes a navigation of the page on to the network: the exact URL the page
 *   navigated to, once for each navigation (`Navigations`), as the page's document request is
 *   recorded and checked as well.
 * A query string, another path, a page `fetch` of `/sw.js`, a worker request of any other type, a
 * worker fetch of any other page and a second pass-through of one navigation stay violations; the
 * method, body, origin and content rules apply to these requests as to any other.
 */
function exempt(request: RecordedRequest, url: URL, navigations: Navigations): boolean {
  if (url.search !== '') {
    // Only the worker's pass-through of a navigation to an address of the app (`isAppAddress`).
    return (
      request.serviceWorker &&
      request.resourceType === 'fetch' &&
      isAppAddress(url) &&
      navigations.take(request.url)
    );
  }
  if (url.pathname === APPEARANCE_SETTING || url.pathname === TOOLS_SETTING) {
    return request.resourceType === 'fetch' && !request.serviceWorker;
  }
  if (url.pathname === SERVICE_WORKER_SCRIPT) {
    // Chromium reports the registration fetch as `script` and an update check as `other`.
    return request.resourceType === 'script' || request.resourceType === 'other';
  }
  if (!request.serviceWorker || request.resourceType !== 'fetch') {
    return false;
  }
  return url.pathname === SHELL_PAGE || navigations.take(request.url);
}

/** Whether it is the archive of a site, sent by the page for that. */
function isArchive(request: RecordedRequest, { pathname }: URL, page: URL): boolean {
  return (
    request.resourceType === 'xhr' &&
    request.method === 'POST' &&
    page.pathname === UPLOAD_PAGE &&
    ARCHIVE.test(pathname)
  );
}

/**
 * The exemption for the account pages (#141, ADR 0028): a `fetch` of a page whose own address is one of
 * `ACCOUNT_PAGES`, to `/api/v1/…` of the same origin, without a query string (an admin page may add
 * exactly `?dry_run=true` to a write of a settings group, of the stored secrets, of one account or of its API
 * tokens or of a zone, the page of the own tokens the same to a write of those, `isDryRun`, the pages of the accounts
 * and of the audit log may filter their list, `isListSearch`, the page of the zones confirms the release of a former
 * address of the server, `isFormerAppRelease`, the page of the own data asks for its copy with the files of the
 * sites, `isCopyWithFiles`, the page for sites without an account says how long a text is there, `isAnonymousText`, the account page signs out everywhere with the edit links, `isSignOutWithLinks`, and the page
 * of the accounts signs a person out with what goes along, `isPersonSignOut`). The archive of a site is sent with an `XMLHttpRequest` (`isArchive`). It may
 * be a write with a body. A tool page, a frame inside one, the service worker, another origin, another path and a query
 * string stay violations, and a watched file must not be in such a request either.
 */
function isAccountCall(request: RecordedRequest, url: URL, appOrigin: string): boolean {
  if (request.serviceWorker || request.page === undefined) {
    return false;
  }
  const page = new URL(request.page);
  return (
    (request.resourceType === 'fetch' || isArchive(request, url, page)) &&
    page.origin === appOrigin &&
    ACCOUNT_PAGES.includes(page.pathname) &&
    url.origin === appOrigin &&
    url.pathname.startsWith(API_PREFIX) &&
    (url.search === '' ||
      isListSearch(request, url, page) ||
      isDryRun(request, url, page) ||
      isCopyWithFiles(request, url, page) ||
      isSignOutWithLinks(request, url, page) ||
      isPersonSignOut(request, url, page) ||
      isAnonymousText(request, url, page) ||
      isFormerAppRelease(request, url, page))
  );
}

/** Whether one of `LEGAL_PAGES` reads what it shows; the method, body and content rules still apply. */
function isLegalRead(request: RecordedRequest, url: URL, appOrigin: string): boolean {
  if (request.serviceWorker || request.resourceType !== 'fetch' || request.page === undefined) {
    return false;
  }
  const page = new URL(request.page);
  return (
    page.origin === appOrigin &&
    LEGAL_PAGES.includes(page.pathname) &&
    (url.pathname === LEGAL_SETTING || url.pathname === FEATURES) &&
    url.search === ''
  );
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
 *   offline worker adds three narrow exemptions (`exempt` above, ADR 0017), the shell two
 *   (the page's `fetch` of `APPEARANCE_SETTING` and of `TOOLS_SETTING`), the pages `LEGAL_PAGES` two
 *   (`isLegalRead`). The page itself may be any route but has no
 *   query string except `/tools?category=<id>` (`isAppAddress`);
 * - `content`: no needle (a piece of a watched file, in any encoding) in the URL, the headers
 *   or the body.
 * Every request is checked against every rule, so a leak reports every way it was caught.
 * `navigations` are the navigations the pages made (their document requests); a worker request
 * passing one on uses one up. `accountApi` says that the test runs with the mocked API: then the
 * calls of the account pages (`isAccountCall`) are free of the `method`, `body` and `path` rules.
 */
export function inspect(
  request: RecordedRequest,
  appOrigin: string,
  needles: readonly Needle[] = [],
  navigations: Navigations = new Navigations(),
  accountApi = false,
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
  const accountCall = accountApi && isAccountCall(request, url, appOrigin);
  if (!accountCall && request.method !== 'GET' && request.method !== 'HEAD') {
    add('method', `${request.method} request`);
  }
  if (!accountCall && request.body !== null && request.body.length > 0) {
    add('body', `${String(request.body.length)} bytes of body`);
  }
  // A document request of the service worker is no navigation of the page: it is exempt only as one
  // the page made (`exempt`), never for its resource type alone. The page itself may be any route
  // (an unknown one shows the not-found page), but its address carries no query string of its own
  // making: a navigation to `/?d=<data>` is a way out for data like any other request.
  const document = request.resourceType === 'document' && !request.serviceWorker;
  if (document) {
    if (!isAppAddress(url)) {
      add(
        'query',
        `a document request carries a query string of ${String(url.search.length)} characters`,
      );
    }
  } else if (
    !accountCall &&
    !isLegalRead(request, url, appOrigin) &&
    !exempt(request, url, navigations)
  ) {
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
 * A request as the end-to-end server received it, in the shape the rules take. The server has what
 * Playwright's `request` event misses in Firefox (a service worker's own requests) but not who sent
 * a request or its resource type; it reads both from the `Sec-Fetch-Dest` header, which the browser
 * sets and no page code can:
 * - `document`: a navigation the browser made, which is what `inspect` already exempts for a page;
 * - `serviceworker`: the browser fetching the worker script (read as `script`);
 * - anything else: a `fetch` that may be the service worker's (`serviceWorker: true`), so the
 *   exemptions of the worker are open to it, and nothing else; a `fetch` of `/sw.js` or any
 *   other `Sec-Fetch-Dest` for it is a violation (stricter than the browser's record, which accepts
 *   a `script` or `other` request). What the page sends is checked as such by the browser's record
 *   in both browsers; the server's record is the second look at everything that reached the server.
 * The origin is the one the request was addressed to (`Host`); a target in absolute form (a proxy
 * request) is taken as it is.
 */
export function recordedFromServer(served: ServedRequest, appOrigin: string): RecordedRequest {
  const dest = served.headers['sec-fetch-dest'];
  const host = served.headers['host'];
  const origin = host === undefined ? appOrigin : `${new URL(appOrigin).protocol}//${host}`;
  return {
    url: served.target.startsWith('/') ? `${origin}${served.target}` : served.target,
    method: served.method,
    resourceType: dest === 'document' ? 'document' : dest === 'serviceworker' ? 'script' : 'fetch',
    headers: served.headers,
    body: served.body,
    serviceWorker: dest !== 'document',
  };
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

/** The address of the page a request comes from; none for a service worker or a page still opening. */
function pageOf(request: Request): string | undefined {
  try {
    const address = request.frame().page().url();
    return URL.canParse(address) ? address : undefined;
  } catch {
    // Playwright throws when a request belongs to no frame (a service worker) or no page yet.
    return undefined;
  }
}

/** Formats violations for an assertion message. */
export function describeViolations(violations: readonly Violation[]): string {
  return violations.map((v) => `[${v.rule}] ${v.url} (${v.detail})`).join('\n');
}

/** What the end-to-end server received so far (`BuildCopy.requests`), read afresh at every check. */
export type ServerLog = () => readonly ServedRequest[];

/**
 * Records every request of a browser context (pages, their workers and the service worker: a leak
 * from a worker is still a leak) and every WebSocket, from creation until `dispose`. Chromium
 * reports the service worker's own fetches (verified for Playwright 1.65.1, where it is on unless
 * `PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK` is set, which the config refuses); Firefox did not
 * report them in Playwright 1.65.1 (ADR 0017). A test that runs against its own server
 * (`serveBuildCopy`) hands over that server's log: every request that reached the server is then
 * checked against the same rules a second time (`recordedFromServer`), in both browsers.
 */
export class NetworkRecorder {
  readonly requests: RecordedRequest[] = [];
  readonly sockets: string[] = [];
  readonly #needles: Needle[] = [];
  readonly #appOrigin: string;
  readonly #context: BrowserContext;
  readonly #ignored: readonly string[];
  readonly #serverLog: ServerLog | undefined;
  #accountApi = false;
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
      page: pageOf(request),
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
    serverLog?: ServerLog,
  ) {
    this.#context = context;
    this.#appOrigin = appOrigin;
    this.#ignored = ignored;
    this.#serverLog = serverLog;
    context.on('request', this.#onRequest);
    context.on('page', this.#onPage);
  }

  /** From now on a piece of `file` in any request is a violation. */
  watch(file: Buffer): void {
    this.#needles.push(...fileNeedles(file));
  }

  /** The test runs with the mocked API: the account pages may call it (`isAccountCall`). */
  allowAccountApi(): void {
    this.#accountApi = true;
  }

  /** The rules applied to what the browser reported (Playwright's `request` event) and to the WebSockets. */
  browserViolations(): Violation[] {
    const navigations = Navigations.of(this.requests);
    return [
      ...this.requests.flatMap((request) =>
        inspect(request, this.#appOrigin, this.#needles, navigations, this.#accountApi),
      ),
      ...this.sockets.map((url): Violation => ({
        rule: 'websocket',
        url,
        detail: 'a WebSocket was opened',
      })),
    ];
  }

  /**
   * The same rules applied to what reached the end-to-end server (none without a server log). The
   * navigations are the pages' own document requests, which the browser reports in both browsers;
   * the server's record is counted against them separately from the browser's record.
   */
  serverViolations(): Violation[] {
    const navigations = Navigations.of(this.requests);
    return (this.#serverLog?.() ?? []).flatMap((served) =>
      inspect(
        recordedFromServer(served, this.#appOrigin),
        this.#appOrigin,
        this.#needles,
        navigations,
      ).map((violation) => ({ ...violation, detail: `${violation.detail}; reached the server` })),
    );
  }

  violations(): Violation[] {
    return [...this.browserViolations(), ...this.serverViolations()];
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
