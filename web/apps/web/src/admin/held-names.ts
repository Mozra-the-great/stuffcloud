import { isRecord } from '../account/answers.ts';
import { every, stopOf, timeOf, type Stop } from '../account/desk/lists.ts';
import type { SessionStore } from '../account/session.ts';

/** The names of deleted sites that are kept for their last owner (#457, ADR 0047 addendum): reading and releasing them. */

export interface HeldName {
  readonly name: string;
  readonly address: string;
  /** The account that can take it; `undefined` when it is deleted, then nobody can. */
  readonly owner: string | undefined;
  readonly until: Date;
}

export interface HeldNames {
  readonly items: readonly HeldName[];
  /** Where the next page starts; `undefined` on the last one. */
  readonly next: string | undefined;
}

export function heldNameOf(entry: Readonly<Record<string, unknown>>): HeldName | undefined {
  const { name, address, owner } = entry;
  const until = timeOf(entry['held_until']);
  return typeof name === 'string' && typeof address === 'string' && until !== undefined
    ? { name, address, owner: typeof owner === 'string' ? owner : undefined, until }
    : undefined;
}

/** One page of the kept names of a zone, from behind `after` (nothing: the first one). */
export async function readHeldNames(
  session: SessionStore,
  domain: string,
  after?: string,
): Promise<({ readonly kind: 'read' } & HeldNames) | Stop> {
  // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
  const query = after === undefined ? {} : { after };
  const reply = await session.ask((client) =>
    client.GET('/api/v1/zones/{domain}/held-names', { params: { path: { domain }, query } }),
  );
  const data = reply?.data;
  if (isRecord(data)) {
    const items = every(data['held_names'], heldNameOf);
    if (items !== undefined) {
      const { next } = data;
      return { kind: 'read', items, next: typeof next === 'string' ? next : undefined };
    }
  }
  return stopOf(reply);
}

/** Lets everybody take the name again. */
export async function releaseName(
  session: SessionStore,
  domain: string,
  name: string,
): Promise<{ readonly kind: 'done' } | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/zones/{domain}/held-names/{name}', {
      params: { path: { domain, name } },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : stopOf(reply);
}
