import type { components } from '@stuffcloud/api-client';
import { readList, stopOf, timeOf, type ListResult, type Stop } from '../desk/lists.ts';
import { tokenParams, type SessionStore } from '../session.ts';
import { t, type SessionsKey } from '../../i18n/pages/sessions.ts';

/** The sessions of the own account (#512, ADR 0075). */

type Way = components['schemas']['SignedInWith'];

export interface SessionEntry {
  readonly id: string;
  readonly began: Date;
  readonly used: Date;
  /** How the owner signed in; `undefined` when the server does not know, or names a way this page does not know. */
  readonly way: Way | undefined;
  /** Whether it is the one of this browser. */
  readonly current: boolean;
}

const WAYS: Readonly<Record<Way, SessionsKey>> = {
  password: 'sessions.password',
  passkey: 'sessions.passkey',
  provider: 'sessions.provider',
};

const isWay = (value: unknown): value is Way =>
  typeof value === 'string' && Object.hasOwn(WAYS, value);

function entryOf(entry: Readonly<Record<string, unknown>>): SessionEntry | undefined {
  const { id, current, signed_in_with: way } = entry;
  const began = timeOf(entry['created_at']);
  const used = timeOf(entry['last_used_at']);
  return typeof id === 'string' && began !== undefined && used !== undefined
    ? { id, began, used, way: isWay(way) ? way : undefined, current: current === true }
    : undefined;
}

/** The way of the sign-in in words; `undefined` when it is not known. */
export function wayText({ way }: SessionEntry): string | undefined {
  return way === undefined ? undefined : t(WAYS[way]);
}

export function readSessions(session: SessionStore): Promise<ListResult<SessionEntry>> {
  return readList(session, (client) => client.GET('/api/v1/account/sessions'), 'sessions', entryOf);
}

/** Ends one of the other sessions; the server takes this only from a session that has just confirmed itself. */
export async function endSession(
  session: SessionStore,
  { id }: SessionEntry,
): Promise<{ readonly kind: 'ended' } | Stop> {
  const reply = await session.write((client, token) =>
    client.DELETE('/api/v1/account/sessions/{id}', {
      params: { path: { id }, ...tokenParams(token) },
    }),
  );
  return reply?.response.status === 204 ? { kind: 'ended' } : stopOf(reply);
}
