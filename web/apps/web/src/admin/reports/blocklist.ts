import type { components } from '@stuffcloud/api-client';
import { isRecord } from '../../account/answers.ts';
import { every, refusalOf, stopOf, type Refusal, type Stop } from '../../account/desk/lists.ts';
import type { SessionStore } from '../../account/session.ts';
import type { Start } from '../reports.ts';

/** The blocklist: what nobody can publish on this server (#55, ADR 0084). */

export type EntryKind = components['schemas']['EntryKind'];
export const ENTRY_KINDS = ['sha256', 'path', 'text'] as const satisfies readonly EntryKind[];

export interface Entry {
  /** The entry itself: the kind, a colon and what it is about. */
  readonly entry: string;
  readonly reason: string;
  /** The site whose block put it there; `undefined`: a moderator did. */
  readonly site: number | undefined;
  readonly etag: string;
}

export interface KindCount {
  readonly kind: EntryKind;
  readonly count: number;
  readonly most: number;
}

type Fields = Readonly<Record<string, unknown>>;

export function entryOf({ entry, reason, site, meta }: Fields): Entry | undefined {
  return typeof entry === 'string' &&
    typeof reason === 'string' &&
    isRecord(meta) &&
    typeof meta['etag'] === 'string'
    ? { entry, reason, site: typeof site === 'number' ? site : undefined, etag: meta['etag'] }
    : undefined;
}

function countOf({ kind: name, count, most }: Fields): KindCount | undefined {
  const kind = ENTRY_KINDS.find((one) => one === name);
  return kind !== undefined && typeof count === 'number' && typeof most === 'number'
    ? { kind, count, most }
    : undefined;
}

export type BlocklistResult =
  | {
      readonly kind: 'read';
      readonly items: readonly Entry[];
      readonly counts: readonly KindCount[];
      readonly next: Start;
    }
  | Refusal;

/** One page of the entries; `kind`: only those of one kind. */
export async function readBlocklist(
  session: SessionStore,
  after: Start,
  kind: EntryKind | undefined,
): Promise<BlocklistResult> {
  const query = {
    // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
    ...(after === undefined ? {} : { after }),
    // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ kind: undefined }` asks for the same
    ...(kind === undefined ? {} : { kind }),
  };
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/blocklist', { params: { query } }),
  );
  const data: unknown = reply?.data;
  if (isRecord(data)) {
    const items = every(data['entries'], entryOf);
    const counts = every(data['counts'], countOf);
    if (items !== undefined && counts !== undefined) {
      const { next } = data;
      return { kind: 'read', items, counts, next: typeof next === 'number' ? next : undefined };
    }
  }
  return refusalOf(reply);
}

/** The server cannot read the entry itself. */
export interface NoEntry {
  readonly kind: 'no-entry';
}

/** Puts something on the list that is not there yet. */
export async function addEntry(
  session: SessionStore,
  entry: string,
  reason: string,
): Promise<{ readonly kind: 'done' } | NoEntry | Stop> {
  const reply = await session.write((client) =>
    client.PUT('/api/v1/admin/blocklist/{entry}', {
      params: { path: { entry }, header: { 'If-None-Match': '*' } },
      body: { reason, site: null },
    }),
  );
  if (isRecord(reply?.data)) {
    return { kind: 'done' };
  }
  return reply?.response.status === 400 ? { kind: 'no-entry' } : stopOf(reply);
}

export async function removeEntry(
  session: SessionStore,
  { entry, etag }: Entry,
): Promise<{ readonly kind: 'done' } | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/admin/blocklist/{entry}', {
      params: { path: { entry }, header: { 'If-Match': etag } },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : stopOf(reply);
}
