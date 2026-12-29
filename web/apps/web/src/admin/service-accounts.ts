import { isProblem, isRecord } from '../account/answers.ts';
import type { SessionStore } from '../account/session.ts';
import {
  every,
  readList,
  stopOf,
  timeOf,
  type ListResult,
  type Stop,
} from '../account/desk/lists.ts';
import { tokenOf, type ApiToken } from '../account/tokens/tokens.ts';
import { hostingMovesOf, type HostingMoves } from './hosting-moves.ts';
import { ROLES, type Role } from './resources.ts';
import { strandedOf, type Stranded } from './zones.ts';

/** Service accounts (#39, SPEC 10.4): accounts of programs, with tokens and without a password. */

export interface ServiceAccount {
  /** What the audit log names it by. */
  readonly id: number;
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
  const { id, login, etag } = meta;
  const created = timeOf(meta['created_at']);
  return typeof id !== 'number' ||
    typeof login !== 'string' ||
    typeof etag !== 'string' ||
    created === undefined
    ? undefined
    : { id, login, role, etag, created };
}

export function readServiceAccounts(session: SessionStore): Promise<ListResult<ServiceAccount>> {
  return readList(
    session,
    (client) => client.GET('/api/v1/admin/service-accounts'),
    'service_accounts',
    accountOf,
  );
}

/** A new or another role, and the tokens that are revoked with it (after a dry run: that would be). */
export interface RoleGiven {
  readonly kind: 'done';
  /** Tokens that a token of the account made, beyond the new role. Its own stay and are not named. */
  readonly tokens: readonly ApiToken[];
  /** Tokens that a lower role had put to sleep and that work again. */
  readonly woken: readonly ApiToken[];
  /** The published sites that it may not host any more with the new role, or may host again. */
  readonly hosting: HostingMoves;
}

/** Creates the account, or gives it another role (`base`: the version the visitor has seen; `dryRun`: only asks). */
export async function putServiceAccount(
  session: SessionStore,
  login: string,
  role: Role,
  base?: ServiceAccount,
  dryRun = false,
): Promise<RoleGiven | Stop> {
  const header = base === undefined ? { 'If-None-Match': '*' as const } : { 'If-Match': base.etag };
  const reply = await session.write((client) =>
    client.PUT('/api/v1/admin/service-accounts/{login}', {
      params: { path: { login }, header, ...(dryRun ? { query: { dry_run: true } } : {}) },
      body: { role },
    }),
  );
  const data = reply?.data;
  // Missing when there are none.
  const listOf = (name: string): readonly ApiToken[] | undefined =>
    isRecord(data) ? every(data[name] ?? [], tokenOf) : undefined;
  const tokens = listOf('affected_tokens');
  const woken = listOf('woken_tokens');
  return !isRecord(data) || tokens === undefined || woken === undefined
    ? stopOf(reply)
    : { kind: 'done', tokens, woken, hosting: hostingMovesOf(data) };
}

/** Deletes the account and with it every token it has, unless it has sites (SF50) or files of them that nobody would
 * delete (#527). `dryRun` only asks. */
export async function deleteServiceAccount(
  session: SessionStore,
  { login, etag }: ServiceAccount,
  dryRun: boolean,
): Promise<{ readonly kind: 'done' } | { readonly kind: 'site-files-remain' } | Stranded | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/admin/service-accounts/{login}', {
      params: {
        path: { login },
        header: { 'If-Match': etag },
        ...(dryRun ? { query: { dry_run: true } } : {}),
      },
    }),
  );
  if (isRecord(reply?.data)) {
    return { kind: 'done' };
  }
  return isProblem(reply?.error, 'site-files-remain')
    ? { kind: 'site-files-remain' }
    : (strandedOf(reply) ?? stopOf(reply));
}
