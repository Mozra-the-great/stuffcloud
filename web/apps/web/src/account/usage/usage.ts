import type { components } from '@stuffcloud/api-client';
import { isRecord } from '../answers.ts';
import { every, refusalOf, stopOf, timeOf, type Refusal, type Stop } from '../desk/lists.ts';
import type { SessionStore } from '../session.ts';

/** What the own sites use of the limits of the account (#50, ADR 0062): the whole, and each site. */

/** What the files of a version of a site use. */
export type Files = components['schemas']['UsageDocument'];
export type SiteState = components['schemas']['SiteState'];
export const SITE_STATES = [
  'draft',
  'published',
  'expired',
  'unpublished',
] as const satisfies readonly SiteState[];

/** The longest appeal, in characters. */
export const MAX_APPEAL = 1000;

export interface OwnSite {
  /** The number that a page of the list goes on after. */
  readonly id: number;
  readonly address: string;
  /** The zone and the name in it: how the API calls the site. */
  readonly zone: string;
  readonly name: string;
  readonly state: SiteState;
  /** A moderator took it down (#55): it is offline, whatever its state is. */
  readonly blocked: boolean;
  /** What a moderator wrote about that; `undefined`: nothing. */
  readonly message: string | undefined;
  /** When the owner sent an appeal against it. */
  readonly appealedAt: Date | undefined;
  /** The published version. */
  readonly files: Files;
  /** The one that is not published yet. */
  readonly version: Files | undefined;
}

/** The account as a whole. */
export interface Whole {
  readonly sites: number;
  readonly mostSites: number;
  readonly bytes: number;
  readonly mostBytes: number;
  /** What one version of a site may have. */
  readonly site: Files;
  /** What each file and folder counts on top of its content. */
  readonly entryBytes: number;
}

const isCount = (value: unknown): value is number => typeof value === 'number';

export function filesOf(document: unknown): Files | undefined {
  if (!isRecord(document)) {
    return undefined;
  }
  const { bytes, files, folders } = document;
  return isCount(bytes) && isCount(files) && isCount(folders)
    ? { bytes, files, folders }
    : undefined;
}

/** What the files count for the storage of the account. */
export function storageOf({ bytes, files, folders }: Files, entryBytes: number): number {
  return bytes + (files + folders) * entryBytes;
}

/** What the site counts, with the version that is not published yet. */
export function storageOfSite({ files, version }: OwnSite, entryBytes: number): number {
  return (
    storageOf(files, entryBytes) + (version === undefined ? 0 : storageOf(version, entryBytes))
  );
}

/** The limits of the account and what it uses; `undefined` when the server gives no usable answer. */
export async function readWhole(session: SessionStore): Promise<Whole | undefined> {
  const [limits, hosting] = await Promise.all([
    session.ask((client) => client.GET('/api/v1/account/limits')),
    session.ask((client) => client.GET('/api/v1/hosting')),
  ]);
  const document: unknown = limits?.data;
  const options: unknown = hosting?.data;
  if (
    !isRecord(document) ||
    !isRecord(document['in_effect']) ||
    !isRecord(document['used']) ||
    !isRecord(options)
  ) {
    return undefined;
  }
  const { sites: mostSites, storage_bytes: mostBytes } = document['in_effect'];
  const { sites, storage_bytes: bytes } = document['used'];
  const { entry_bytes: entryBytes } = options;
  const site = filesOf(options['site_limits']);
  return isCount(sites) &&
    isCount(mostSites) &&
    isCount(bytes) &&
    isCount(mostBytes) &&
    isCount(entryBytes) &&
    site !== undefined
    ? { sites, mostSites, bytes, mostBytes, site, entryBytes }
    : undefined;
}

/** Whether the `meta` of an own site says that a moderator took it down. */
export const isBlocked = (meta: Readonly<Record<string, unknown>>): boolean =>
  typeof meta['blocked_since'] === 'string';

function siteOf({ meta }: Readonly<Record<string, unknown>>): OwnSite | undefined {
  if (!isRecord(meta)) {
    return undefined;
  }
  const { id, address, zone, name, version, blocked_message: message } = meta;
  const state = SITE_STATES.find((one) => one === meta['state']);
  const files = filesOf(meta['usage']);
  // Missing (or null) when there is none.
  const coming = isRecord(version) ? filesOf(version['usage']) : undefined;
  return isCount(id) &&
    typeof address === 'string' &&
    typeof zone === 'string' &&
    typeof name === 'string' &&
    state !== undefined &&
    files !== undefined &&
    isRecord(version) === (coming !== undefined)
    ? {
        id,
        address,
        zone,
        name,
        state,
        blocked: isBlocked(meta),
        message: typeof message === 'string' ? message : undefined,
        appealedAt: timeOf(meta['appealed_at'] ?? ''),
        files,
        version: coming,
      }
    : undefined;
}

export type SitesResult =
  | {
      readonly kind: 'read';
      readonly items: readonly OwnSite[];
      /** Where the next page starts; `undefined` on the last one. */
      readonly next: number | undefined;
      /** How many sites of the page the server cannot read itself. */
      readonly unreadable: number;
    }
  | Refusal;

/** One page of the own sites, from behind `after` (nothing: the first one). */
export async function readSites(session: SessionStore, after?: number): Promise<SitesResult> {
  // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
  const query = after === undefined ? {} : { after };
  const reply = await session.ask((client) => client.GET('/api/v1/sites', { params: { query } }));
  const data: unknown = reply?.data;
  if (isRecord(data)) {
    const items = every(data['sites'], siteOf);
    if (items !== undefined) {
      const { next, unreadable } = data;
      return {
        kind: 'read',
        items,
        next: isCount(next) ? next : undefined,
        unreadable: Array.isArray(unreadable) ? unreadable.length : 0,
      };
    }
  }
  return refusalOf(reply);
}

/** Says something against the block of an own site. The moderators read it; the server takes one for each block. */
export async function sendAppeal(
  session: SessionStore,
  { zone, name }: OwnSite,
  text: string,
): Promise<{ readonly kind: 'done' } | Stop> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/sites/{domain}/{name}/appeal', {
      params: { path: { domain: zone, name } },
      body: { text },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : stopOf(reply);
}
