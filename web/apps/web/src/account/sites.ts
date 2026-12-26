import { isRecord } from './answers.ts';
import { every, refusalOf, type ListResult } from './desk/lists.ts';
import type { SessionStore } from './session.ts';

/** All own sites, which the server gives in pages, as `parse` reads each of them. */
export async function readAllSites<Item>(
  session: SessionStore,
  parse: (entry: Readonly<Record<string, unknown>>) => Item | undefined,
): Promise<ListResult<Item>> {
  const all: Item[] = [];
  let after: number | undefined;
  do {
    // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
    const query = after === undefined ? {} : { after };
    const reply = await session.ask((client) => client.GET('/api/v1/sites', { params: { query } }));
    const data: unknown = reply?.data;
    const part = isRecord(data) ? every(data['sites'], parse) : undefined;
    if (!isRecord(data) || part === undefined) {
      return refusalOf(reply);
    }
    all.push(...part);
    const { next } = data;
    // A list that does not go on would never end.
    after = typeof next === 'number' && next > (after ?? 0) ? next : undefined;
  } while (after !== undefined);
  return { kind: 'read', items: all };
}
