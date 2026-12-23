import { isRecord } from '../account/answers.ts';
import type { Reply, SessionStore } from '../account/session.ts';
import { every, readList, stopOf, timeOf, type ListResult, type Stop } from './resources.ts';

/**
 * API tokens (#39, SPEC 10.4, ADR 0023). The secret of a token comes in the answer that creates or rotates
 * it and never again; a list has only its first characters.
 */

export interface ApiToken {
  readonly owner: string;
  readonly name: string;
  /** The first characters of the secret, to tell which one it is. */
  readonly prefix: string;
  readonly etag: string;
  readonly scopes: readonly string[];
  /** `undefined`: never. */
  readonly expires: Date | undefined;
  /** `undefined`: not since it was created or rotated. */
  readonly used: Date | undefined;
}

/** A time that may be missing; `false` when there is one that is none. */
function optionalTime(value: unknown): Date | undefined | false {
  return value === undefined || value === null ? undefined : (timeOf(value) ?? false);
}

/** A token of an answer. */
export function tokenOf(entry: Readonly<Record<string, unknown>>): ApiToken | undefined {
  const { meta, scopes } = entry;
  const expires = optionalTime(entry['expires_at']);
  if (!isRecord(meta) || !Array.isArray(scopes) || expires === false) {
    return undefined;
  }
  const { owner, name, prefix, etag } = meta;
  const used = optionalTime(meta['last_used_at']);
  return typeof owner !== 'string' ||
    typeof name !== 'string' ||
    typeof prefix !== 'string' ||
    typeof etag !== 'string' ||
    used === false
    ? undefined
    : { owner, name, prefix, etag, scopes: scopes.map(String), expires, used };
}

/** The tokens of an account, or of all of them. */
export function readTokens(session: SessionStore, owner?: string): Promise<ListResult<ApiToken>> {
  return readList(
    session,
    (client) =>
      owner === undefined
        ? client.GET('/api/v1/admin/tokens')
        : client.GET('/api/v1/admin/users/{login}/tokens', { params: { path: { login: owner } } }),
    'tokens',
    tokenOf,
  );
}

/** A write that worked. */
export interface TokenDone {
  readonly kind: 'done';
  /** The new secret; `undefined` when the write makes none (a dry run, a revocation). */
  readonly secret: string | undefined;
  /** The other tokens that were revoked with it (after a dry run: that would be). */
  readonly cascaded: readonly ApiToken[];
}

function doneOf(reply: Reply | undefined): TokenDone | Stop {
  const data = reply?.data;
  // Missing when there are none.
  const cascaded = isRecord(data) ? every(data['cascaded'] ?? [], tokenOf) : undefined;
  if (!isRecord(data) || cascaded === undefined) {
    return stopOf(reply);
  }
  const { secret } = data;
  return { kind: 'done', secret: typeof secret === 'string' ? secret : undefined, cascaded };
}

/** What a new token may do and until when. */
export interface TokenDraft {
  readonly name: string;
  readonly scopes: readonly string[];
  readonly expires: Date | undefined;
}

/** A time as the server takes it: UTC, whole seconds. */
export function timestamp(time: Date): string {
  return time.toISOString().replace(/\.\d+Z/, 'Z');
}

/** Whether these are the same rights, in any order. */
export function sameScopes(one: readonly string[], other: readonly string[]): boolean {
  return String(one.toSorted()) === String(other.toSorted());
}

/** Whether the token is as `draft` wants it; the server keeps whole seconds. */
export function isAs(token: ApiToken, draft: Omit<TokenDraft, 'name'>): boolean {
  const end = ({ expires }: Pick<TokenDraft, 'expires'>): string | undefined =>
    expires === undefined ? undefined : timestamp(expires);
  return sameScopes(token.scopes, draft.scopes) && end(token) === end(draft);
}

/** Creates a token for a service account; one that is there already is never changed (`changed`). */
export async function createToken(
  session: SessionStore,
  owner: string,
  { name, scopes, expires }: TokenDraft,
): Promise<TokenDone | Stop> {
  return doneOf(
    await session.write((client) =>
      client.PUT('/api/v1/admin/users/{login}/tokens/{name}', {
        params: { path: { login: owner, name }, header: { 'If-None-Match': '*' } },
        body: {
          scopes: [...scopes],
          expires_at: expires === undefined ? null : timestamp(expires),
        },
      }),
    ),
  );
}

/** Changes what a token may do and when it ends, from the version the visitor has seen. Its secret stays. */
export async function updateToken(
  session: SessionStore,
  { owner, name, etag }: ApiToken,
  { scopes, expires }: Omit<TokenDraft, 'name'>,
  dryRun: boolean,
): Promise<TokenDone | Stop> {
  return doneOf(
    await session.write((client) =>
      client.PUT('/api/v1/admin/users/{login}/tokens/{name}', {
        params: {
          path: { login: owner, name },
          header: { 'If-Match': etag },
          ...(dryRun ? { query: { dry_run: true } } : {}),
        },
        body: {
          scopes: [...scopes],
          expires_at: expires === undefined ? null : timestamp(expires),
        },
      }),
    ),
  );
}

/** The tokens that are revoked: those of an account and what they made, also for other accounts. */
export interface AllRevoked {
  readonly kind: 'done';
  readonly tokens: readonly ApiToken[];
}

/** Revokes every token of an account; `dryRun` only says which ones that are. */
export async function revokeAllTokens(
  session: SessionStore,
  owner: string,
  dryRun: boolean,
): Promise<AllRevoked | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/admin/users/{login}/tokens', {
      params: { path: { login: owner }, ...(dryRun ? { query: { dry_run: true } } : {}) },
    }),
  );
  const data = reply?.data;
  const tokens = isRecord(data) ? every(data['tokens'], tokenOf) : undefined;
  return tokens === undefined ? stopOf(reply) : { kind: 'done', tokens };
}

/** What can be done with a token that is there. */
export type TokenAction = 'revoke' | 'rotate';

/** Revokes a token or gives it a new secret; `dryRun` only says which other tokens go with it. */
export async function changeToken(
  session: SessionStore,
  action: TokenAction,
  { owner, name, etag }: ApiToken,
  dryRun: boolean,
): Promise<TokenDone | Stop> {
  const params = {
    path: { login: owner, name },
    header: { 'If-Match': etag },
    ...(dryRun ? { query: { dry_run: true } } : {}),
  };
  return doneOf(
    await session.write((client) =>
      action === 'revoke'
        ? client.DELETE('/api/v1/admin/users/{login}/tokens/{name}', { params })
        : client.POST('/api/v1/admin/users/{login}/tokens/{name}/rotate', { params }),
    ),
  );
}

/** What a token can be allowed (SPEC 10.4). Whether an account may have it is for the server to say. */
export const AREAS = [
  'sites',
  'account',
  'tokens',
  'admin:zones',
  'admin:users',
  'admin:settings',
  'admin:blocklist',
  'admin:tokens',
  'admin:audit',
  'moderation',
] as const;
export type Area = (typeof AREAS)[number];

export const MAX_DAYS = 3650;
export const DEFAULT_DAYS = 90;
const DAY = 86_400_000;

/** When a token made at `now` ends, for what was typed: nothing is never, `false` is no number of days. */
export function expiryOf(days: string, now: Date): Date | undefined | false {
  const digits = days.trim();
  if (digits === '') {
    return undefined;
  }
  const count = /^\d+$/.test(digits) ? Number(digits) : 0;
  return count >= 1 && count <= MAX_DAYS && new Date(now.getTime() + count * DAY);
}

/** What the server takes as the name of a token (`TokenName` in crates/core). */
export function isTokenName(text: string): boolean {
  return /^[a-z0-9][a-z0-9._-]{0,63}$/.test(text);
}
