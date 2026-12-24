import { isRecord } from '../account/answers.ts';
import { every, stopOf, timeOf, type Stop } from '../account/desk/lists.ts';
import type { SessionStore } from '../account/session.ts';

/**
 * The names that are kept in a zone (#457, ADR 0047 addenda): of deleted sites for their last owner, and of the former
 * addresses of this server for nobody (SF53). Reading and releasing them.
 */

export interface HeldName {
  readonly name: string;
  readonly address: string;
  /** The account that can take it; `undefined` when it is deleted, then nobody can. */
  readonly owner: string | undefined;
  readonly until: Date;
  /** The former addresses of this server that the name leads to; mostly none. */
  readonly formerApp: readonly string[];
}

export interface HeldNames {
  readonly items: readonly HeldName[];
  /** Where the next page starts; `undefined` on the last one. */
  readonly next: string | undefined;
}

const isTexts = (value: unknown): value is readonly string[] =>
  Array.isArray(value) && value.every((one) => typeof one === 'string');

export function heldNameOf(entry: Readonly<Record<string, unknown>>): HeldName | undefined {
  // Missing when there are none.
  const { name, address, owner, former_app: formerApp = [] } = entry;
  const until = timeOf(entry['held_until']);
  return typeof name === 'string' &&
    typeof address === 'string' &&
    until !== undefined &&
    isTexts(formerApp)
    ? { name, address, owner: typeof owner === 'string' ? owner : undefined, until, formerApp }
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

/** Lets everybody take the name again. For a former address of this server the visitor was asked about exactly that. */
export async function releaseName(
  session: SessionStore,
  domain: string,
  { name, formerApp }: HeldName,
): Promise<{ readonly kind: 'done' } | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/zones/{domain}/held-names/{name}', {
      params: {
        path: { domain, name },
        ...(formerApp.length > 0 ? { query: { former_app: true } } : {}),
      },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : stopOf(reply);
}
