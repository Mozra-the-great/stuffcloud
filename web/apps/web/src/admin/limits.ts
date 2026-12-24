import { isRecord } from '../account/answers.ts';
import { stopOf, type Stop } from '../account/desk/lists.ts';
import type { Reply, SessionStore } from '../account/session.ts';
import { MAX_SITES, wholeNumber } from './groups.ts';

/** The limits of one account (SPEC 8.4, SF53, ADR 0047 addendum), of a person or a program. */

export interface AccountLimits {
  /** How many sites an admin gave this account; `null`: as many as every account of the instance. */
  readonly sites: number | null;
  /** How many it may have now, whoever said so. */
  readonly most: number;
  /** How many it has, with the names that are kept for it. */
  readonly used: number;
  readonly etag: string;
}

export interface LimitsRead {
  readonly kind: 'read';
  readonly limits: AccountLimits;
}

function limitsOf(document: unknown): AccountLimits | undefined {
  if (!isRecord(document) || !isRecord(document['meta'])) {
    return undefined;
  }
  const { sites, meta } = document;
  const { etag, in_effect: effect, used } = meta;
  const most = isRecord(effect) ? effect['sites'] : undefined;
  const taken = isRecord(used) ? used['sites'] : undefined;
  return (sites === null || typeof sites === 'number') &&
    typeof most === 'number' &&
    typeof taken === 'number' &&
    typeof etag === 'string'
    ? { sites, most, used: taken, etag }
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

/** Sets how many sites the account may have, from the version the visitor has seen; the answer has the limits after it. */
export async function putLimits(
  session: SessionStore,
  login: string,
  sites: number | null,
  { etag }: AccountLimits,
): Promise<LimitsRead | Stop> {
  const reply = await session.write((client) =>
    client.PUT('/api/v1/admin/users/{login}/limits', {
      params: { path: { login }, header: { 'If-Match': etag } },
      body: { sites },
    }),
  );
  const data: unknown = reply?.data;
  return readOf(isRecord(data) ? data['resource'] : undefined, reply);
}

/** The number of sites that was typed, 0 to `MAX_SITES`; `undefined` when it is none. */
export function sitesTyped(text: string): number | undefined {
  const sites = wholeNumber(text);
  return sites <= MAX_SITES ? sites : undefined;
}
