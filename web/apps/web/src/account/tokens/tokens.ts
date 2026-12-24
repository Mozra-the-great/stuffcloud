import type { components, StuffcloudClient } from '@stuffcloud/api-client';
import { isRecord } from '../answers.ts';
import type { Reply, SessionStore } from '../session.ts';
import { every, readList, stopOf, timeOf, type ListResult, type Stop } from '../desk/lists.ts';

/**
 * API tokens (#39, #418, SPEC 10.4, ADR 0023): those of the person who is signed in, and for the admin area
 * those of others (`TokenApi`). The secret of a token comes in the answer that creates or rotates
 * it and never again; a list has only its first characters.
 */

export interface ApiToken {
  readonly owner: string;
  readonly name: string;
  /** The first characters of the secret, to tell which one it is. */
  readonly prefix: string;
  readonly etag: string;
  readonly scopes: readonly string[];
  readonly created: Date;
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
  const created = timeOf(meta['created_at']);
  return typeof owner !== 'string' ||
    typeof name !== 'string' ||
    typeof prefix !== 'string' ||
    typeof etag !== 'string' ||
    created === undefined ||
    used === false
    ? undefined
    : { owner, name, prefix, etag, scopes: scopes.map(String), created, expires, used };
}

/** The parameters of a write that can be a dry run. */
interface DryRun {
  readonly query?: { readonly dry_run: true };
}
/** The version a write is based on, or that there must be none yet. */
interface BasedOn extends DryRun {
  readonly header: { readonly 'If-Match': string };
}
interface Written extends DryRun {
  readonly header: BasedOn['header'] | { readonly 'If-None-Match': '*' };
}
type Spec = components['schemas']['TokenSpec'];

/** Which token: the account it belongs to counts only where there is more than one. */
type TokenKey = Pick<ApiToken, 'owner' | 'name'>;

/** The requests for the tokens of one or more accounts; a program finds the same ones in the API. */
export interface TokenApi {
  readonly list: (client: StuffcloudClient) => Promise<Reply>;
  readonly put: (
    client: StuffcloudClient,
    key: TokenKey,
    body: Spec,
    params: Written,
  ) => Promise<Reply>;
  readonly revoke: (client: StuffcloudClient, key: TokenKey, params: BasedOn) => Promise<Reply>;
  readonly rotate: (client: StuffcloudClient, key: TokenKey, params: BasedOn) => Promise<Reply>;
  readonly revokeAll: (client: StuffcloudClient, owner: string, params: DryRun) => Promise<Reply>;
}

/** The tokens of the person who is signed in. */
export const ownTokens: TokenApi = {
  list: (client) => client.GET('/api/v1/tokens'),
  put: (client, { name }, body, params) =>
    client.PUT('/api/v1/tokens/{name}', { params: { path: { name }, ...params }, body }),
  revoke: (client, { name }, params) =>
    client.DELETE('/api/v1/tokens/{name}', { params: { path: { name }, ...params } }),
  rotate: (client, { name }, params) =>
    client.POST('/api/v1/tokens/{name}/rotate', { params: { path: { name }, ...params } }),
  revokeAll: (client, _owner, params) => client.DELETE('/api/v1/tokens', { params }),
};

const dry = (dryRun: boolean): DryRun => (dryRun ? { query: { dry_run: true } } : {});

export function readTokens(session: SessionStore, api: TokenApi): Promise<ListResult<ApiToken>> {
  return readList(session, api.list, 'tokens', tokenOf);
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

function specOf({ scopes, expires }: Omit<TokenDraft, 'name'>): Spec {
  return {
    scopes: [...scopes],
    expires_at: expires === undefined ? null : timestamp(expires),
  };
}

/** Creates a token; one that is there already is never changed (`changed`). */
export async function createToken(
  session: SessionStore,
  api: TokenApi,
  owner: string,
  draft: TokenDraft,
): Promise<TokenDone | Stop> {
  const key = { owner, name: draft.name };
  return doneOf(
    await session.write((client) =>
      api.put(client, key, specOf(draft), { header: { 'If-None-Match': '*' } }),
    ),
  );
}

/** Changes what a token may do and when it ends, from the version the visitor has seen. Its secret stays. */
export async function updateToken(
  session: SessionStore,
  api: TokenApi,
  token: ApiToken,
  draft: Omit<TokenDraft, 'name'>,
  dryRun: boolean,
): Promise<TokenDone | Stop> {
  return doneOf(
    await session.write((client) =>
      api.put(client, token, specOf(draft), {
        header: { 'If-Match': token.etag },
        ...dry(dryRun),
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
  api: TokenApi,
  owner: string,
  dryRun: boolean,
): Promise<AllRevoked | Stop> {
  const reply = await session.write((client) => api.revokeAll(client, owner, dry(dryRun)));
  const data = reply?.data;
  const tokens = isRecord(data) ? every(data['tokens'], tokenOf) : undefined;
  return tokens === undefined ? stopOf(reply) : { kind: 'done', tokens };
}

/** What can be done with a token that is there. */
export type TokenAction = 'revoke' | 'rotate';

/** Revokes a token or gives it a new secret; `dryRun` only says which other tokens go with it. */
export async function changeToken(
  session: SessionStore,
  api: TokenApi,
  action: TokenAction,
  token: ApiToken,
  dryRun: boolean,
): Promise<TokenDone | Stop> {
  const params = { header: { 'If-Match': token.etag }, ...dry(dryRun) };
  return doneOf(await session.write((client) => api[action](client, token, params)));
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

type Role = components['schemas']['Role'];

/** What the tokens of a role can be allowed: the matrix of docs/api/permissions.md, which the server decides by. */
export const ROLE_AREAS: Readonly<Record<Role, readonly Area[]>> = {
  user: ['sites', 'account', 'tokens'],
  moderator: ['sites', 'account', 'tokens', 'admin:blocklist', 'moderation'],
  admin: AREAS,
};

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
