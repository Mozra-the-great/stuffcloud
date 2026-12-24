import { isProblem } from '../answers.ts';
import { readList, stopOf, timeOf, type ListResult, type Stop } from '../desk/lists.ts';
import { readFeatures } from '../offers.ts';
import { tokenParams, type SessionStore } from '../session.ts';

/** The accounts at a provider that the own account is linked with (#36, ADR 0043). */

export interface Link {
  readonly id: string;
  /** The address of the provider. */
  readonly issuer: string;
  /** Whether it signs in: only while the settings of the server name this provider. */
  readonly usable: boolean;
  readonly added: Date | undefined;
  readonly used: Date | undefined;
}

function linkOf(entry: Readonly<Record<string, unknown>>): Link | undefined {
  const { id, issuer, usable } = entry;
  return typeof id === 'string' && typeof issuer === 'string'
    ? {
        id,
        issuer,
        usable: usable === true,
        added: timeOf(entry['created_at']),
        used: timeOf(entry['last_login_at']),
      }
    : undefined;
}

export function readLinks(session: SessionStore): Promise<ListResult<Link>> {
  return readList(
    session,
    (client) => client.GET('/api/v1/account/identities'),
    'identities',
    linkOf,
  );
}

/** What the provider that can confirm the session is called; `undefined` when none can. */
export async function confirmingProvider(session: SessionStore): Promise<string | undefined> {
  const links = await readLinks(session);
  return links.kind === 'read' && links.items.some(({ usable }) => usable)
    ? (await readFeatures(session))?.provider
    : undefined;
}

export type UnlinkResult =
  | { readonly kind: 'unlinked' }
  /** It is the only way to sign in that the account has. */
  | { readonly kind: 'last-way' }
  | Stop;

/** Removes a link; the server takes this only from a session that has just confirmed itself. */
export async function unlink(session: SessionStore, { id }: Link): Promise<UnlinkResult> {
  const reply = await session.write((client, token) =>
    client.DELETE('/api/v1/account/identities/{id}', {
      params: { path: { id }, ...tokenParams(token) },
    }),
  );
  if (session.renew(reply?.data) !== undefined) {
    return { kind: 'unlinked' };
  }
  return isProblem(reply?.error, 'last-login-method') ? { kind: 'last-way' } : stopOf(reply);
}
