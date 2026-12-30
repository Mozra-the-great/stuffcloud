import type { components } from '@stuffcloud/api-client';
import { isRecord } from '../account/answers.ts';
import {
  every,
  refusalOf,
  stillServedOf,
  stopOf,
  timeOf,
  type Refusal,
  type StillServed,
  type Stop,
} from '../account/desk/lists.ts';
import type { SessionStore } from '../account/session.ts';
import { SITE_STATES, type SiteState } from '../account/usage/usage.ts';

/**
 * What visitors reported about sites, and the sites that a moderator took down (#55, ADR 0082). Everything in a
 * report comes from a stranger, or from a script of the site itself.
 */

type Schemas = components['schemas'];
export type Reason = Schemas['Reason'];
export type Visibility = Schemas['Visibility'];
export type Intake = Schemas['Intake'];
/** Open ones, or those that somebody has dealt with. */
export type CaseState = 'open' | 'handled';

export const REASONS = [
  'phishing',
  'malware',
  'illegal',
  'rights',
  'other',
] as const satisfies readonly Reason[];
const VISIBILITIES = ['public', 'internal'] as const satisfies readonly Visibility[];
const INTAKES = ['off', 'on', 'failing'] as const satisfies readonly Intake[];

/** The longest note of a moderator, in characters. */
export const MAX_NOTE = 1000;

/** A site as a moderator sees it. */
export interface ReportedSite {
  readonly id: number;
  readonly address: string;
  /** The login name; `undefined` for a site of nobody. */
  readonly owner: string | undefined;
  readonly visibility: Visibility;
  readonly hasPassword: boolean;
  /** Without the block. */
  readonly state: SiteState;
  readonly blockedSince: Date | undefined;
  readonly etag: string;
}

/** What came of a case. */
export interface Handling {
  readonly at: Date;
  readonly takenDown: boolean;
  readonly note: string;
}

/** How often a reason was given. */
export interface ReasonCount {
  readonly reason: Reason;
  readonly count: number;
}

/** Everything that was reported about one site until somebody dealt with it. */
export interface Case {
  readonly id: number;
  /** The address when the site was reported first. */
  readonly address: string;
  readonly count: number;
  readonly reasons: readonly ReasonCount[];
  readonly first: Date;
  readonly last: Date;
  /** `undefined`: it is deleted, or the server cannot read it. */
  readonly site: ReportedSite | undefined;
  /** `undefined`: it waits. */
  readonly handling: Handling | undefined;
  readonly etag: string;
}

export interface Report {
  readonly reason: Reason;
  readonly note: string;
  readonly at: Date;
}

export interface WholeCase extends Case {
  readonly reports: readonly Report[];
  /** How many others there were. */
  readonly notKept: number;
}

type Fields = Readonly<Record<string, unknown>>;

const reasonOf = (value: unknown): Reason | undefined => REASONS.find((one) => one === value);

function reasonCountOf({ reason: name, count }: Fields): ReasonCount | undefined {
  const reason = reasonOf(name);
  return reason !== undefined && typeof count === 'number' ? { reason, count } : undefined;
}

export function siteOf(entry: Fields): ReportedSite | undefined {
  const { id, address, owner, has_password: hasPassword, blocked_since: blocked, etag } = entry;
  const visibility = VISIBILITIES.find((one) => one === entry['visibility']);
  const state = SITE_STATES.find((one) => one === entry['state']);
  // Missing (or null) when it is not blocked, which is no time.
  const blockedSince = timeOf(blocked);
  return typeof id === 'number' &&
    typeof address === 'string' &&
    typeof hasPassword === 'boolean' &&
    typeof etag === 'string' &&
    visibility !== undefined &&
    state !== undefined &&
    (typeof blocked === 'string') === (blockedSince !== undefined)
    ? {
        id,
        address,
        owner: typeof owner === 'string' ? owner : undefined,
        visibility,
        hasPassword,
        state,
        blockedSince,
        etag,
      }
    : undefined;
}

function handlingOf(entry: Fields): Handling | undefined {
  const { taken_down: takenDown, note } = entry;
  const at = timeOf(entry['handled_at']);
  return typeof takenDown === 'boolean' && typeof note === 'string' && at !== undefined
    ? { at, takenDown, note }
    : undefined;
}

export function caseOf(entry: Fields): Case | undefined {
  const { id, address, count, etag } = entry;
  const reasons = every(entry['reasons'], reasonCountOf);
  const first = timeOf(entry['first_reported_at']);
  const last = timeOf(entry['last_reported_at']);
  // Both are missing (or null) when there is none.
  const site = isRecord(entry['site']) ? siteOf(entry['site']) : undefined;
  const handling = isRecord(entry['handling']) ? handlingOf(entry['handling']) : undefined;
  return typeof id === 'number' &&
    typeof address === 'string' &&
    typeof count === 'number' &&
    typeof etag === 'string' &&
    reasons !== undefined &&
    first !== undefined &&
    last !== undefined &&
    isRecord(entry['site']) === (site !== undefined) &&
    isRecord(entry['handling']) === (handling !== undefined)
    ? { id, address, count, reasons, first, last, site, handling, etag }
    : undefined;
}

function reportOf(entry: Fields): Report | undefined {
  const { note } = entry;
  const reason = reasonOf(entry['reason']);
  const at = timeOf(entry['reported_at']);
  return reason !== undefined && typeof note === 'string' && at !== undefined
    ? { reason, note, at }
    : undefined;
}

export function wholeCaseOf(entry: unknown): WholeCase | undefined {
  if (!isRecord(entry)) {
    return undefined;
  }
  const found = caseOf(entry);
  const reports = every(entry['reports'], reportOf);
  const { not_kept: notKept } = entry;
  return found !== undefined && reports !== undefined && typeof notKept === 'number'
    ? { ...found, reports, notKept }
    : undefined;
}

const idOf = (value: unknown): number | undefined =>
  typeof value === 'number' ? value : undefined;

/** Where a page of a list starts: behind the entry with this id; `undefined`: the first one. */
export type Start = number | undefined;

export type CasesResult =
  | {
      readonly kind: 'read';
      readonly items: readonly Case[];
      readonly next: Start;
      readonly intake: Intake;
    }
  | Refusal;

/** One page of the cases: open ones, the oldest first, or handled ones, the newest first. */
export async function readCases(
  session: SessionStore,
  state: CaseState,
  after: Start,
): Promise<CasesResult> {
  // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
  const query = { state, ...(after === undefined ? {} : { after }) };
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/reports', { params: { query } }),
  );
  const data: unknown = reply?.data;
  if (isRecord(data)) {
    const items = every(data['cases'], caseOf);
    const intake = INTAKES.find((one) => one === data['intake']);
    if (items !== undefined && intake !== undefined) {
      return { kind: 'read', items, next: idOf(data['next']), intake };
    }
  }
  return refusalOf(reply);
}

export type CaseResult = { readonly kind: 'read'; readonly found: WholeCase } | Stop;

/** One case with its reports. */
export async function readCase(session: SessionStore, id: number): Promise<CaseResult> {
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/reports/{id}', { params: { path: { id: String(id) } } }),
  );
  const found = wholeCaseOf(reply?.data);
  return found === undefined ? stopOf(reply) : { kind: 'read', found };
}

export type Handled = { readonly kind: 'done' } | StillServed | Stop;

/**
 * Closes a case, and takes its site down if that is wanted. Without that the server gets the version that the
 * moderator has read: a report that came later is not closed unread. A site is taken down whatever came later,
 * or whoever goes on reporting it could hold that up.
 */
export async function handleCase(
  session: SessionStore,
  { id, etag }: Case,
  takeDown: boolean,
  note: string,
): Promise<Handled> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/admin/reports/{id}/handle', {
      params: {
        path: { id: String(id) },
        ...(takeDown ? {} : { header: { 'If-Match': etag } }),
      },
      body: { take_down: takeDown, note },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : (stillServedOf(reply) ?? stopOf(reply));
}

export type BlockedResult =
  | {
      readonly kind: 'read';
      readonly items: readonly ReportedSite[];
      readonly next: Start;
      /** How many sites of the page the server cannot read itself. */
      readonly unreadable: number;
    }
  | Refusal;

/** One page of the sites that a moderator took down. */
export async function readBlocked(session: SessionStore, after: Start): Promise<BlockedResult> {
  // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
  const query = after === undefined ? {} : { after };
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/site-blocks', { params: { query } }),
  );
  const data: unknown = reply?.data;
  if (isRecord(data)) {
    const items = every(data['sites'], siteOf);
    if (items !== undefined) {
      const { unreadable } = data;
      return {
        kind: 'read',
        items,
        next: idOf(data['next']),
        unreadable: Array.isArray(unreadable) ? unreadable.length : 0,
      };
    }
  }
  return refusalOf(reply);
}

/** Lets the site be online again, if its owner wants that. */
export async function releaseSite(
  session: SessionStore,
  { id, etag }: ReportedSite,
): Promise<{ readonly kind: 'done' } | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/admin/site-blocks/{site}', {
      params: { path: { site: String(id) }, header: { 'If-Match': etag } },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : stopOf(reply);
}
