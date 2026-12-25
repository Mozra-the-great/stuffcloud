import type { components } from '@stuffcloud/api-client';
import { isRecord } from '../account/answers.ts';
import { stopOf, type FieldErrors, type Stop } from '../account/desk/lists.ts';
import type { Reply, SessionStore } from '../account/session.ts';
import { t, type AdminKey } from '../i18n/pages/admin.ts';
import { wholeNumber } from './groups.ts';

/** The limits of one account (SPEC 8.4, SF53, ADR 0053 and 0061), of a person or a program. */

export type OwnLimits = components['schemas']['AccountLimits'];
export type Limit = keyof OwnLimits;

/** One of the limits: what a number of its own can be, and how the form calls it. */
export interface LimitField {
  readonly name: Limit;
  /** 0 where it means that the account cannot add anything. */
  readonly min: 0 | 1;
  readonly max: number;
  readonly label: AdminKey;
}

/** The limits, in the order of the form. The largest numbers are those of the instance's (`QUOTAS`; a test compares them). */
export const LIMITS: readonly LimitField[] = [
  { name: 'sites', min: 0, max: 100_000, label: 'admin.limits.sites' },
  {
    name: 'storage_megabytes',
    min: 0,
    max: 100_000_000,
    label: 'admin.limits.storage',
  },
  {
    name: 'site_megabytes',
    min: 1,
    max: 100_000,
    label: 'admin.quotas.siteSize',
  },
  { name: 'site_files', min: 1, max: 100_000, label: 'admin.quotas.files' },
  { name: 'site_folders', min: 1, max: 100_000, label: 'admin.quotas.folders' },
];

function eachLimit<Value>(of: (field: LimitField) => Value): Record<Limit, Value> {
  return Object.fromEntries(LIMITS.map((field) => [field.name, of(field)])) as Record<Limit, Value>;
}

export interface AccountLimits {
  /** What an admin gave this account; `null`: as every account of the instance. */
  readonly own: OwnLimits;
  /** What applies to it now, whoever said so, in the units of the form. */
  readonly now: Readonly<Record<Limit, number>>;
  /** How many sites it has, with the names that are kept for it. */
  readonly sites: number;
  /** The bytes its sites take, as the limit counts them. */
  readonly bytes: number;
  readonly etag: string;
}

export interface LimitsRead {
  readonly kind: 'read';
  readonly limits: AccountLimits;
}

/** The limits are said in megabytes, what is used in bytes. */
export const MEGABYTE = 1_000_000;

/** The limits in the document of one account; `undefined` when it is something else. */
export function limitsOf(document: unknown): AccountLimits | undefined {
  if (!isRecord(document) || !isRecord(document['meta'])) {
    return undefined;
  }
  const { etag, in_effect: effect, used } = document['meta'];
  if (typeof etag !== 'string' || !isRecord(effect) || !isRecord(used)) {
    return undefined;
  }
  const megabytes = (bytes: unknown): unknown =>
    typeof bytes === 'number' ? bytes / MEGABYTE : undefined;
  const now: Readonly<Record<Limit, unknown>> = {
    sites: effect['sites'],
    storage_megabytes: megabytes(effect['storage_bytes']),
    site_megabytes: megabytes(effect['site_bytes']),
    site_files: effect['site_files'],
    site_folders: effect['site_folders'],
  };
  const { sites, storage_bytes: bytes } = used;
  return LIMITS.every(
    ({ name }) =>
      (document[name] === null || typeof document[name] === 'number') &&
      typeof now[name] === 'number',
  ) &&
    typeof sites === 'number' &&
    typeof bytes === 'number'
    ? {
        own: eachLimit(({ name }) => document[name] as number | null),
        now: now as Readonly<Record<Limit, number>>,
        sites,
        bytes,
        etag,
      }
    : undefined;
}

function readOf(document: unknown, reply: Reply | undefined): LimitsRead | Stop {
  const limits = limitsOf(document);
  return limits === undefined ? stopOf(reply) : { kind: 'read', limits };
}

export async function readLimits(session: SessionStore, login: string): Promise<LimitsRead | Stop> {
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/users/{login}/limits', { params: { path: { login } } }),
  );
  return readOf(reply?.data, reply);
}

/** Sets the limits of the account, from the version the visitor has seen; the answer has the limits after it. */
export async function putLimits(
  session: SessionStore,
  login: string,
  own: OwnLimits,
  { etag }: AccountLimits,
): Promise<LimitsRead | Stop> {
  const reply = await session.write((client) =>
    client.PUT('/api/v1/admin/users/{login}/limits', {
      params: { path: { login }, header: { 'If-Match': etag } },
      body: own,
    }),
  );
  const data: unknown = reply?.data;
  return readOf(isRecord(data) ? data['resource'] : undefined, reply);
}

/** What the form shows: the numbers of the account, and nothing where it has none. */
export type LimitsDraft = Record<Limit, string>;

export function draftOf({ own }: AccountLimits): LimitsDraft {
  return eachLimit(({ name }) => String(own[name] ?? ''));
}

/** What is wrong with what was typed. An empty field is fine: it takes the own number away. */
export function wrongLimits(draft: LimitsDraft): FieldErrors {
  return Object.fromEntries(
    LIMITS.filter(({ name, min, max }) => {
      const number = wholeNumber(draft[name]);
      return draft[name].trim() !== '' && !(number >= min && number <= max);
    }).map(({ name, min, max }) => [name, () => t('admin.limits.invalid', { min, max })]),
  );
}

/** The limits that a draft without a wrong field means. */
export function ownLimits(draft: LimitsDraft): OwnLimits {
  return eachLimit(({ name }) => (draft[name].trim() === '' ? null : wholeNumber(draft[name])));
}

export function sameLimits(one: OwnLimits, other: OwnLimits): boolean {
  return LIMITS.every(({ name }) => one[name] === other[name]);
}
