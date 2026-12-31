import type { StuffcloudClient } from '@stuffcloud/api-client';
import { isRecord } from '../answers.ts';
import { every, timeOf } from '../desk/lists.ts';
import type { Reply, SessionStore } from '../session.ts';
import {
  bodyOf,
  refusedOf,
  savedOf,
  textOf,
  type Draft,
  type LinkedText,
  type Refused,
} from '../texts/linked.ts';
import { hostingOff, versionOf, type HostingOff, type NewVersion } from '../upload/site.ts';
import { filesOf, SITE_STATES, type Files, type SiteState } from '../usage/usage.ts';

/**
 * Sites without an account in the API (#54, ADR 0083): what can be made here, a new site, and everything that whoever has the
 * key of one does with it. The key goes into the header `Authorization` and nowhere else.
 */

export const LIFETIMES = ['1h', '1d', '7d', '30d'] as const;
export type Lifetime = (typeof LIFETIMES)[number];
const DAYS: Readonly<Record<Lifetime, number>> = { '1h': 1 / 24, '1d': 1, '7d': 7, '30d': 30 };

/** What the instance offers without an account. */
export interface AnonymousHosting {
  readonly available: boolean;
  /** The domains of the zones that have it. */
  readonly zones: readonly string[];
  /** What a site can last, the shortest first; `maxDays` is never less than a day. */
  readonly lifetimes: readonly Lifetime[];
  readonly defaultLifetime: Lifetime;
  readonly maxDays: number;
  /** What one version of a site may have. */
  readonly most: Files;
}

export type Refusal = Refused | HostingOff;

const isText = (value: unknown): value is string => typeof value === 'string';

function hostingOf(data: unknown): AnonymousHosting | undefined {
  if (!isRecord(data)) {
    return undefined;
  }
  const { max_days: maxDays, default_lifetime: usual } = data;
  const most = filesOf(data['site_limits']);
  const zones = every(data['zones'], ({ domain }) => (isText(domain) ? domain : undefined));
  const lifetimes = LIFETIMES.filter((one) => DAYS[one] <= Number(maxDays));
  const longest = lifetimes.at(-1);
  if (
    typeof maxDays !== 'number' ||
    longest === undefined ||
    most === undefined ||
    zones === undefined
  ) {
    return undefined;
  }
  return {
    available: data['available'] === true && zones.length > 0,
    zones,
    lifetimes,
    // The server cuts a default that is too long, so the longest one is the nearest to it.
    defaultLifetime: lifetimes.find((one) => one === usual) ?? longest,
    maxDays,
    most,
  };
}

/** `undefined` when the server gives no usable answer. */
export async function readAnonymousHosting(
  session: SessionStore,
): Promise<AnonymousHosting | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/anonymous-hosting'));
  return hostingOf(reply?.data);
}

/** The site of a key. */
export interface KeySite {
  readonly address: string;
  readonly state: SiteState;
  /** A moderator took it down. */
  readonly blocked: boolean;
  /** When its time is over; `undefined` before it was published. */
  readonly ends: Date | undefined;
  /** It shows a text, and not files of its own. */
  readonly text: boolean;
  readonly version: NewVersion | undefined;
}

function siteOf(resource: unknown): KeySite | undefined {
  if (!isRecord(resource) || !isRecord(resource['meta'])) {
    return undefined;
  }
  const { meta } = resource;
  const { address, state: said, blocked_since: blocked, expires_at: ends } = meta;
  const state = SITE_STATES.find((one) => one === said);
  return isText(address) && state !== undefined
    ? {
        address,
        state,
        blocked: isText(blocked),
        ends: isText(ends) ? timeOf(ends) : undefined,
        text: isRecord(meta['text']),
        version: versionOf(meta['version']),
      }
    : undefined;
}

export interface Done {
  readonly kind: 'done';
  readonly site: KeySite;
}

const refusalOf = (reply: Reply | undefined): Refusal => hostingOff(reply) ?? refusedOf(reply);

function doneOf(reply: Reply | undefined): Done | Refusal {
  const site = isRecord(reply?.data) ? siteOf(reply.data['resource']) : undefined;
  return site === undefined ? refusalOf(reply) : { kind: 'done', site };
}

/** Folders stay folders in the address. */
const inFolders = (path: string): string => path.split('/').map(encodeURIComponent).join('/');

interface KeyHeader {
  readonly Authorization: string;
  readonly 'X-CSRF-Token': string;
}

/** One site, for whoever has its key. */
export class KeyClient {
  readonly #session: SessionStore;
  readonly #key: string;

  constructor(session: SessionStore, key: string) {
    this.#session = session;
    this.#key = key;
  }

  /** For the one place that shows it. */
  get key(): string {
    return this.#key;
  }

  get #authorization(): { readonly Authorization: string } {
    return { Authorization: `SiteKey ${this.#key}` };
  }

  #header(token: string): KeyHeader {
    return { ...this.#authorization, 'X-CSRF-Token': token };
  }

  async #write(
    send: (client: StuffcloudClient, header: KeyHeader) => Promise<Reply>,
  ): Promise<Reply | undefined> {
    return this.#session.writeAsAnybody((client, token) => send(client, this.#header(token)));
  }

  async read(): Promise<Done | Refusal> {
    const reply = await this.#session.ask((client) =>
      client.GET('/api/v1/anonymous-site', { params: { header: this.#authorization } }),
    );
    const site = siteOf(reply?.data);
    return site === undefined ? refusalOf(reply) : { kind: 'done', site };
  }

  /** Starts a new version, which has no files yet. */
  async start(): Promise<Done | Refusal> {
    return doneOf(
      await this.#write((client, header) =>
        client.POST('/api/v1/anonymous-site/versions', { params: { header } }),
      ),
    );
  }

  async drop(version: string): Promise<Done | Refusal> {
    return doneOf(
      await this.#write((client, header) =>
        client.DELETE('/api/v1/anonymous-site/versions/{version}', {
          params: { path: { version }, header },
        }),
      ),
    );
  }

  /** Puts one file into a version, or in place of the one of this name, so it can be sent again. */
  async put(
    version: string,
    path: string,
    content: ArrayBuffer,
    signal: AbortSignal,
  ): Promise<{ readonly kind: 'stored' } | Refusal> {
    const reply = await this.#write((client, header) =>
      client.PUT('/api/v1/anonymous-site/versions/{version}/files/{path}', {
        // The browser sets the length itself, from the body, and lets nobody else do it.
        params: {
          path: { version, path },
          header: { ...header, 'Content-Length': content.byteLength },
        },
        // The document says "bytes", which is a list of numbers for the generator.
        body: content as unknown as readonly number[],
        bodySerializer: () => content,
        pathSerializer: (address) =>
          address.replace('{version}', version).replace('{path}', () => inFolders(path)),
        headers: { 'Content-Type': 'application/octet-stream' },
        signal,
      }),
    );
    return isRecord(reply?.data) ? { kind: 'stored' } : refusalOf(reply);
  }

  /** Without a lifetime the site keeps the end that it has. */
  async publish(version: string, lifetime: Lifetime | undefined): Promise<Done | Refusal> {
    return doneOf(
      await this.#write((client, header) =>
        client.POST('/api/v1/anonymous-site/versions/{version}/publish', {
          params: { path: { version }, header },
          body: { lifetime: lifetime ?? null },
        }),
      ),
    );
  }

  async takeDown(): Promise<Done | Refusal> {
    return doneOf(
      await this.#write((client, header) =>
        client.POST('/api/v1/anonymous-site/take-down', { params: { header } }),
      ),
    );
  }

  async putUp(): Promise<Done | Refusal> {
    return doneOf(
      await this.#write((client, header) =>
        client.POST('/api/v1/anonymous-site/put-up', { params: { header } }),
      ),
    );
  }

  /** Another end, counted from now. */
  async setEnd(lifetime: Lifetime): Promise<Done | Refusal> {
    return doneOf(
      await this.#write((client, header) =>
        client.PUT('/api/v1/anonymous-site/lifetime', { params: { header }, body: { lifetime } }),
      ),
    );
  }

  async remove(): Promise<{ readonly kind: 'deleted' } | Refusal> {
    const reply = await this.#write((client, header) =>
      client.DELETE('/api/v1/anonymous-site', { params: { header } }),
    );
    return isRecord(reply?.data) ? { kind: 'deleted' } : refusalOf(reply);
  }

  async readText(): Promise<{ readonly kind: 'read'; readonly text: LinkedText } | Refusal> {
    const reply = await this.#session.ask((client) =>
      client.GET('/api/v1/anonymous-site/text', { params: { header: this.#authorization } }),
    );
    const text = textOf(reply?.data);
    return text === undefined ? refusalOf(reply) : { kind: 'read', text };
  }

  /**
   * Makes the site show this text. `etag`: it takes the place of this one; `undefined`: there is none yet, and the site ends after
   * `lifetime`.
   */
  async saveText(
    draft: Draft,
    etag: string | undefined,
    lifetime: Lifetime | undefined,
  ): Promise<{ readonly kind: 'saved' } | Refusal> {
    const reply = await this.#write((client, header) =>
      client.PUT('/api/v1/anonymous-site/text', {
        params: {
          header: { ...header, 'If-Match': etag ?? null },
          query: lifetime === undefined ? {} : { lifetime },
        },
        body: bodyOf(draft),
      }),
    );
    if (doneOf(reply).kind === 'done') {
      return { kind: 'saved' };
    }
    const saved = await savedOf(refusalOf(reply), draft, etag, () => this.readText());
    return saved.kind === 'saved' ? { kind: 'saved' } : saved;
  }
}

/** Makes a site in the zone. Its key is in this answer and in no other. */
export async function createSite(
  session: SessionStore,
  zone: string,
): Promise<
  { readonly kind: 'made'; readonly client: KeyClient; readonly site: KeySite } | Refusal
> {
  const reply = await session.writeAsAnybody((client, token) =>
    client.POST('/api/v1/anonymous-sites', {
      params: { header: { 'X-CSRF-Token': token } },
      body: { zone },
    }),
  );
  const data: unknown = reply?.data;
  const done = doneOf(reply);
  if (done.kind !== 'done') {
    return done;
  }
  return isRecord(data) && isText(data['key'])
    ? { kind: 'made', client: new KeyClient(session, data['key']), site: done.site }
    : { kind: 'unreachable' };
}
