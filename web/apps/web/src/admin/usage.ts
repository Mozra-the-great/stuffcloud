import { isRecord } from '../account/answers.ts';
import { every, refusalOf, type Refusal } from '../account/desk/lists.ts';
import type { SessionStore } from '../account/session.ts';
import { LIMITS, limitsOf, MEGABYTE, type AccountLimits } from './limits.ts';

/** What the accounts use, and the disk with their sites (#50, ADR 0062). */

export interface AccountUsage {
  readonly login: string;
  readonly limits: AccountLimits;
}

/** Whether an admin gave the account a limit of its own. */
export function hasOwnLimits({ limits }: AccountUsage): boolean {
  return LIMITS.some(({ name }) => limits.own[name] !== null);
}

/** The storage that the account may use. */
export function mostBytes({ now }: AccountLimits): number {
  return now.storage_megabytes * MEGABYTE;
}

/** Whether the account has more than it may have: a limit became lower. */
export function isOver({ limits }: AccountUsage): boolean {
  return limits.sites > limits.now.sites || limits.bytes > mostBytes(limits);
}

export type UsageResult =
  | {
      readonly kind: 'read';
      readonly items: readonly AccountUsage[];
      /** Where the next page starts; `undefined` on the last one. */
      readonly next: string | undefined;
    }
  | Refusal;

function usageOf(entry: Readonly<Record<string, unknown>>): AccountUsage | undefined {
  const limits = limitsOf(entry);
  const { meta } = entry;
  const login = isRecord(meta) ? meta['login'] : undefined;
  return limits !== undefined && typeof login === 'string' ? { login, limits } : undefined;
}

/** One page of the accounts, those with the most storage first, from behind `after` (nothing: the first one). */
export async function readUsage(session: SessionStore, after?: string): Promise<UsageResult> {
  // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
  const query = after === undefined ? {} : { after };
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/usage', { params: { query } }),
  );
  const data: unknown = reply?.data;
  if (isRecord(data)) {
    const items = every(data['accounts'], usageOf);
    if (items !== undefined) {
      const { next } = data;
      return { kind: 'read', items, next: typeof next === 'string' ? next : undefined };
    }
  }
  return refusalOf(reply);
}

/** The disk with the sites. */
export interface Disk {
  /** Whether the instance hosts sites at all. */
  readonly hosting: boolean;
  /** `undefined` when the server cannot find out. */
  readonly free: number | undefined;
  /** What uploads leave free; 0: nothing. */
  readonly reserve: number;
  /** Uploads are refused at the moment. */
  readonly full: boolean;
}

/** `undefined` when the server gives no usable answer. */
export async function readDisk(session: SessionStore): Promise<Disk | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/admin/usage/disk'));
  const data: unknown = reply?.data;
  if (!isRecord(data)) {
    return undefined;
  }
  const { hosting, free_bytes: free, reserve_bytes: reserve, nearly_full: full } = data;
  return typeof hosting === 'boolean' && typeof reserve === 'number' && typeof full === 'boolean'
    ? { hosting, free: typeof free === 'number' ? free : undefined, reserve, full }
    : undefined;
}
