import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../answers.ts';
import { every, refusalOf, stopOf, type ListResult, type Stop } from '../desk/lists.ts';
import type { Reply, SessionStore } from '../session.ts';
import { filesOf, SITE_STATES, type Files, type SiteState } from '../usage/usage.ts';
import { carrying } from './carry.ts';

/** What the upload asks the API: the own sites, one of them, and the three writes about its new version (#52, ADR 0065). */

/** An own site, by the two parts of its address in the API. */
export interface Target {
  readonly domain: string;
  readonly name: string;
  readonly address: string;
}

const VERSION_STATES = [
  'draft',
  'receiving',
  'publishing',
] as const satisfies readonly components['schemas']['VersionState'][];

/** The version of a site that is not published. There is one at most. */
export interface NewVersion {
  readonly id: string;
  readonly state: components['schemas']['VersionState'];
  readonly files: Files;
}

/** A site as it is now. */
export interface SiteNow {
  readonly kind: 'site';
  /** For `If-Match`: what is written is based on this state. */
  readonly etag: string;
  readonly state: SiteState;
  readonly version: NewVersion | undefined;
}

/** What the instance says about hosting. */
export interface Hosting {
  readonly enabled: boolean;
  /** What one version of a site may have. */
  readonly most: Files;
  /** How many times its own size may come out of an archive. */
  readonly ratio: number;
}

const isText = (value: unknown): value is string => typeof value === 'string';

export async function readHosting(session: SessionStore): Promise<Hosting | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/hosting'));
  const data: unknown = reply?.data;
  if (!isRecord(data) || !isRecord(data['archives'])) {
    return undefined;
  }
  const most = filesOf(data['site_limits']);
  const { ratio } = data['archives'];
  return most === undefined || typeof ratio !== 'number'
    ? undefined
    : { enabled: data['enabled'] === true, most, ratio };
}

/** A site of the list, and whether it is a text: that one is replaced as a whole and takes no files (ADR 0067). */
interface Listed {
  readonly target: Target;
  readonly text: boolean;
}

function listed({ meta }: Readonly<Record<string, unknown>>): Listed | undefined {
  if (!isRecord(meta)) {
    return undefined;
  }
  const { zone, name, address, text } = meta;
  return isText(zone) && isText(name) && isText(address)
    ? { target: { domain: zone, name, address }, text: isRecord(text) }
    : undefined;
}

/** All own sites that take files. The server gives them in pages. */
export async function readTargets(session: SessionStore): Promise<ListResult<Target>> {
  const all: Target[] = [];
  let after: number | undefined;
  do {
    // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
    const query = after === undefined ? {} : { after };
    const reply = await session.ask((client) => client.GET('/api/v1/sites', { params: { query } }));
    const data: unknown = reply?.data;
    const part = isRecord(data) ? every(data['sites'], listed) : undefined;
    if (!isRecord(data) || part === undefined) {
      return refusalOf(reply);
    }
    all.push(...part.filter(({ text }) => !text).map(({ target }) => target));
    const { next } = data;
    // A list that does not go on would never end.
    after = typeof next === 'number' && next > (after ?? 0) ? next : undefined;
  } while (after !== undefined);
  return { kind: 'read', items: all };
}

function siteOf(resource: unknown): SiteNow | undefined {
  if (!isRecord(resource) || !isRecord(resource['meta'])) {
    return undefined;
  }
  const { etag, version } = resource['meta'];
  const { state: said } = resource['meta'];
  const state = SITE_STATES.find((one) => one === said);
  if (!isText(etag) || state === undefined) {
    return undefined;
  }
  if (!isRecord(version)) {
    return { kind: 'site', etag, state, version: undefined };
  }
  const { id } = version;
  const files = filesOf(version['usage']);
  const far = VERSION_STATES.find((one) => one === version['state']);
  return isText(id) && files !== undefined && far !== undefined
    ? { kind: 'site', etag, state, version: { id, state: far, files } }
    : undefined;
}

export async function readSite(
  session: SessionStore,
  { domain, name }: Target,
): Promise<SiteNow | Stop> {
  const reply = await session.ask((client) =>
    client.GET('/api/v1/sites/{domain}/{name}', { params: { path: { domain, name } } }),
  );
  return siteOf(reply?.data) ?? stopOf(reply);
}

/** What the server found wrong with an archive; a new kind of the server needs a text (`src/i18n/pages/upload.ts`). */
export type ArchiveFault = components['schemas']['ArchiveFault'];

export type Sent =
  | {
      readonly kind: 'stored';
      readonly version: NewVersion;
      readonly etag: string;
      /** The files of the archive that the site does not get: how many, and the names of the first. */
      readonly leftOut: { readonly count: number; readonly names: readonly string[] };
    }
  | {
      readonly kind: 'archive-refused';
      /** As the server calls it. */
      readonly reason: string | undefined;
      readonly entry: string | undefined;
    }
  /** The site or the account would have too much. */
  | { readonly kind: 'full'; readonly entry: string | undefined }
  | HostingOff
  | Stop;

export interface HostingOff {
  readonly kind: 'hosting-off';
}

const hostingOff = (reply: Reply | undefined): HostingOff | undefined =>
  isProblem(reply?.error, 'hosting-not-configured') ? { kind: 'hosting-off' } : undefined;

function sentOf(reply: Reply | undefined): Sent {
  const { data, error }: { data?: unknown; error?: unknown } = reply ?? {};
  if (isRecord(data) && isRecord(data['archive']) && isRecord(data['archive']['left_out'])) {
    const site = siteOf(data['resource']);
    const { count, names } = data['archive']['left_out'];
    if (site?.version !== undefined && typeof count === 'number' && Array.isArray(names)) {
      const { version, etag } = site;
      return { kind: 'stored', version, etag, leftOut: { count, names: names.map(String) } };
    }
  }
  const about = (member: string): string | undefined =>
    isRecord(error) && isText(error[member]) ? error[member] : undefined;
  if (isProblem(error, 'archive-refused')) {
    return { kind: 'archive-refused', reason: about('reason'), entry: about('entry') };
  }
  if (isProblem(error, 'limit-reached')) {
    return { kind: 'full', entry: about('entry') };
  }
  return hostingOff(reply) ?? stopOf(reply);
}

/**
 * Sends an archive as the new version of the site, which has to be as in `etag`. The server keeps all of it or nothing;
 * `unreachable`: nobody knows which. `sent` hears of the bytes that have gone.
 */
export async function sendArchive(
  session: SessionStore,
  { domain, name }: Target,
  etag: string,
  archive: Blob,
  sent: (bytes: number) => void,
  signal: AbortSignal,
): Promise<Sent> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/sites/{domain}/{name}/archive', {
      // The browser sets the length itself, from the body, and lets nobody else do it.
      params: {
        path: { domain, name },
        header: { 'Content-Length': archive.size, 'If-Match': etag },
      },
      // The document says "bytes", which is a list of numbers for the generator.
      body: archive as unknown as readonly number[],
      // The request itself has none: `carrying` sends the archive.
      bodySerializer: () => undefined,
      headers: { 'Content-Type': 'application/zip' },
      fetch: session.carrying(carrying(archive, sent, signal)),
    }),
  );
  return sentOf(reply);
}

/** Puts exactly this version online, when the site is still as in `etag`. */
export async function publishVersion(
  session: SessionStore,
  { domain, name }: Target,
  version: string,
  etag: string,
): Promise<{ readonly kind: 'published' } | HostingOff | Stop> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/sites/{domain}/{name}/versions/{version}/publish', {
      params: { path: { domain, name, version }, header: { 'If-Match': etag } },
      body: {},
    }),
  );
  return isRecord(reply?.data) ? { kind: 'published' } : (hostingOff(reply) ?? stopOf(reply));
}

/** Throws this version away, also while the server is still filling it. What is online stays. */
export async function dropVersion(
  session: SessionStore,
  { domain, name }: Target,
  version: string,
): Promise<{ readonly kind: 'dropped' } | HostingOff | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/sites/{domain}/{name}/versions/{version}', {
      params: { path: { domain, name, version } },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'dropped' } : (hostingOff(reply) ?? stopOf(reply));
}
