import { isRecord } from '../account/answers.ts';
import type { SessionStore } from '../account/session.ts';
import { readList, stopOf, timeOf, type ListResult, type Stop } from '../account/desk/lists.ts';

/**
 * Invitations and reset links (#39, SPEC 6). The link is a secret that comes in one answer and never again:
 * it goes to the page that shows it and is kept nowhere.
 */

export const MAX_HOURS = 720;
export const DEFAULT_HOURS = 168;

/** A pending invitation; the server does not say its link. */
export interface Invitation {
  readonly id: number;
  /** The only address it works for; `undefined`: for everybody. */
  readonly email: string | undefined;
  readonly created: Date;
  readonly expires: Date;
  /** The login name of the admin who made it; `undefined`: the operator did, on the host. */
  readonly by: string | undefined;
  /** The same as the audit log names it, with the session or the token; not always known. */
  readonly actor: string | undefined;
}

function invitationOf(entry: Readonly<Record<string, unknown>>): Invitation | undefined {
  const { id, email, created_by: by, actor } = entry;
  const created = timeOf(entry['created_at']);
  const expires = timeOf(entry['expires_at']);
  return typeof id !== 'number' || created === undefined || expires === undefined
    ? undefined
    : {
        id,
        email: typeof email === 'string' ? email : undefined,
        created,
        expires,
        by: typeof by === 'string' ? by : undefined,
        actor: typeof actor === 'string' ? actor : undefined,
      };
}

export function readInvitations(session: SessionStore): Promise<ListResult<Invitation>> {
  return readList(
    session,
    (client) => client.GET('/api/v1/admin/invitations'),
    'invitations',
    invitationOf,
  );
}

/** A link, the one time it is there. */
export interface Link {
  readonly kind: 'link';
  readonly link: string;
  readonly expires: Date;
}

function linkOf(data: unknown): Link | undefined {
  if (!isRecord(data) || typeof data['link'] !== 'string') {
    return undefined;
  }
  const expires = timeOf(data['expires_at']);
  return expires === undefined ? undefined : { kind: 'link', link: data['link'], expires };
}

export async function createInvitation(
  session: SessionStore,
  email: string,
  hours: number,
): Promise<Link | Stop> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/admin/invitations', {
      body: { ...(email === '' ? {} : { email }), expires_in_hours: hours },
    }),
  );
  return linkOf(reply?.data) ?? stopOf(reply);
}

export async function withdrawInvitation(
  session: SessionStore,
  id: number,
): Promise<{ readonly kind: 'done' } | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/admin/invitations/{id}', { params: { path: { id: String(id) } } }),
  );
  return reply?.response.status === 204 ? { kind: 'done' } : stopOf(reply);
}

/** A link with which the account sets a new password. An older one of the account stops working. */
export async function createResetLink(session: SessionStore, login: string): Promise<Link | Stop> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/admin/users/{login}/password-reset', { params: { path: { login } } }),
  );
  return linkOf(reply?.data) ?? stopOf(reply);
}
