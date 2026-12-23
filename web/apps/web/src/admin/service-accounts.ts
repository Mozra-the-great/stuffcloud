import { isRecord } from '../account/answers.ts';
import type { SessionStore } from '../account/session.ts';
import {
  readList,
  ROLES,
  stopOf,
  timeOf,
  type ListResult,
  type Role,
  type Stop,
} from './resources.ts';

/** Service accounts (#39, SPEC 10.4): accounts of programs, with tokens and without a password. */

export interface ServiceAccount {
  readonly login: string;
  readonly role: Role;
  readonly etag: string;
  readonly created: Date;
}

function accountOf(entry: Readonly<Record<string, unknown>>): ServiceAccount | undefined {
  const { meta } = entry;
  const role = ROLES.find((one) => one === entry['role']);
  if (role === undefined || !isRecord(meta)) {
    return undefined;
  }
  const { login, etag } = meta;
  const created = timeOf(meta['created_at']);
  return typeof login !== 'string' || typeof etag !== 'string' || created === undefined
    ? undefined
    : { login, role, etag, created };
}

export function readServiceAccounts(session: SessionStore): Promise<ListResult<ServiceAccount>> {
  return readList(
    session,
    (client) => client.GET('/api/v1/admin/service-accounts'),
    'service_accounts',
    accountOf,
  );
}

type Written = { readonly kind: 'done' } | Stop;

/** Creates the account, or gives it another role (`base`: the version the visitor has seen). */
export async function putServiceAccount(
  session: SessionStore,
  login: string,
  role: Role,
  base?: ServiceAccount,
): Promise<Written> {
  const header = base === undefined ? { 'If-None-Match': '*' as const } : { 'If-Match': base.etag };
  const reply = await session.write((client) =>
    client.PUT('/api/v1/admin/service-accounts/{login}', {
      params: { path: { login }, header },
      body: { role },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : stopOf(reply);
}

/** Deletes the account and with it every token it has. */
export async function deleteServiceAccount(
  session: SessionStore,
  { login, etag }: ServiceAccount,
): Promise<Written> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/admin/service-accounts/{login}', {
      params: { path: { login }, header: { 'If-Match': etag } },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : stopOf(reply);
}
