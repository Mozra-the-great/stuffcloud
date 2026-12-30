import type { components, StuffcloudClient } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../account/answers.ts';
import { refusalOf, type Forbidden } from '../account/desk/lists.ts';
import type { SignedOut, WrongFields } from '../account/outcomes.ts';
import type { Failure, Reply, SessionStore } from '../account/session.ts';

/**
 * Reading and writing the settings groups (#39, SPEC 10.2). Every write names the version it is based on
 * (`If-Match`, or `If-None-Match: *` for a group that was never written), so a change of somebody else in
 * between is a conflict and never overwritten.
 */

interface DryRun {
  readonly query?: { readonly dry_run: true };
}

/** The parameters of a reset, as the API client takes them. */
export interface RemoveParams extends DryRun {
  readonly header: { readonly 'If-Match': string };
}

/** The parameters of a write, as the API client takes them. */
export interface WriteParams extends DryRun {
  readonly header: RemoveParams['header'] | { readonly 'If-None-Match': '*' };
}

/** The requests of one settings group. */
export interface SettingsApi<Value> {
  readonly get: (client: StuffcloudClient) => Promise<Reply>;
  readonly put: (client: StuffcloudClient, body: Value, params: WriteParams) => Promise<Reply>;
  readonly remove: (client: StuffcloudClient, params: RemoveParams) => Promise<Reply>;
  /** The writable part of an answer; `undefined` when it is none of this group. */
  readonly parse: (data: Readonly<Record<string, unknown>>) => Value | undefined;
}

/** A settings group as it is on the server. */
export interface Version<Value> {
  /** `undefined`: never written, or reset; the defaults apply. */
  readonly value: Value | undefined;
  readonly etag: string | undefined;
  readonly changed: Date | undefined;
  /** Whether it is managed as code: then a change by hand lasts until that is applied again (ADR 0010). */
  readonly managed: boolean;
}

export type ReadResult<Value> =
  { readonly kind: 'read'; readonly version: Version<Value> } | SignedOut | Forbidden | Failure;

/** Why a write with a secret is refused: no key to encrypt it with, or it belongs to another address. */
export const SECRET_PROBLEMS = ['secrets-not-configured', 'secret-needs-reentry'] as const;
export type SecretProblem = (typeof SECRET_PROBLEMS)[number];

export type Change = components['schemas']['WriteChange'];

/** The accounts that can no longer sign in through the provider after a write (ADR 0054). */
export interface LostLogins {
  readonly accounts: number;
  /** How many of them have neither a password nor a passkey. */
  readonly alone: number;
}

/** The accounts that a demand for a second factor is about (ADR 0077). */
export interface FactorDemand {
  /** How many have to set one up before they can do anything else. */
  readonly toSetUp: number;
  /** How many have no password here, and are left to the sign-in provider. */
  readonly toProvider: number;
  /** How many of the first are locked at once: their time was used up before (ADR 0080). */
  readonly locked: number;
}

export type WriteResult<Value> =
  | {
      readonly kind: 'written';
      readonly change: Change;
      /** The group after the write (after a dry run: as it would be). */
      readonly version: Version<Value>;
      /** The mark "managed as code" as the write left it; `undefined` when it did not change it. */
      readonly marked: boolean | undefined;
      readonly lost: LostLogins | undefined;
      readonly demand: FactorDemand | undefined;
    }
  /** The group is no longer the version the write was based on. */
  | { readonly kind: 'conflict' }
  /** The session has not confirmed its password lately. */
  | { readonly kind: 'step-up-needed' }
  /** It would ask a second factor of the own account, which has none (ADR 0077). */
  | { readonly kind: 'own-factor-missing' }
  /** The server cannot do that with the secret of the group (docs/api/problems.md). */
  | { readonly kind: 'secret'; readonly problem: SecretProblem }
  | SignedOut
  | Forbidden
  | WrongFields
  | Failure;

const CHANGES: readonly unknown[] = [
  'created',
  'updated',
  'unchanged',
  'deleted',
] satisfies Change[];

const NEVER_WRITTEN = {
  value: undefined,
  etag: undefined,
  changed: undefined,
  managed: false,
} as const;

const MARK = '/meta/managed';

/** What the differences of a write say about the mark "managed as code". */
function markOf(diff: unknown): boolean | undefined {
  const mark: unknown = Array.isArray(diff)
    ? diff.find((change) => isRecord(change) && change['pointer'] === MARK)
    : undefined;
  return isRecord(mark) ? mark['after'] === true : undefined;
}

function lostOf(data: unknown): LostLogins | undefined {
  return isRecord(data) &&
    typeof data['accounts'] === 'number' &&
    typeof data['without_other_login'] === 'number'
    ? { accounts: data['accounts'], alone: data['without_other_login'] }
    : undefined;
}

function demandOf(data: unknown): FactorDemand | undefined {
  return isRecord(data) &&
    typeof data['to_set_up'] === 'number' &&
    typeof data['without_password'] === 'number'
    ? {
        toSetUp: data['to_set_up'],
        toProvider: data['without_password'],
        locked: Number(data['locked'] ?? 0),
      }
    : undefined;
}

function versionOf<Value>(api: SettingsApi<Value>, data: unknown): Version<Value> | undefined {
  if (!isRecord(data) || !isRecord(data['meta']) || typeof data['meta']['etag'] !== 'string') {
    return undefined;
  }
  const value = api.parse(data);
  const changed = new Date(String(data['meta']['updated_at']));
  return value === undefined
    ? undefined
    : {
        value,
        etag: data['meta']['etag'],
        changed: Number.isNaN(changed.getTime()) ? undefined : changed,
        managed: data['meta']['managed'] === true,
      };
}

export async function readSettings<Value>(
  session: SessionStore,
  api: SettingsApi<Value>,
): Promise<ReadResult<Value>> {
  const reply = await session.ask(api.get);
  if (isProblem(reply?.error, 'not-found')) {
    return { kind: 'read', version: NEVER_WRITTEN };
  }
  const version = versionOf(api, reply?.data);
  if (version !== undefined) {
    return { kind: 'read', version };
  }
  const refusal = refusalOf(reply);
  return refusal.kind === 'fields' ? { kind: 'refused' } : refusal;
}

/**
 * Writes the group, or resets it to the defaults (`value` is `undefined`). `base` is the version the
 * visitor has seen; `dryRun` asks what would happen and changes nothing.
 */
export async function writeSettings<Value>(
  session: SessionStore,
  api: SettingsApi<Value>,
  value: Value | undefined,
  base: Version<Value>,
  dryRun: boolean,
): Promise<WriteResult<Value>> {
  const { etag } = base;
  const query: DryRun = dryRun ? { query: { dry_run: true } } : {};
  let reply: Reply | undefined;
  if (value !== undefined) {
    const header = etag === undefined ? { 'If-None-Match': '*' as const } : { 'If-Match': etag };
    reply = await session.write((client) => api.put(client, value, { header, ...query }));
  } else if (etag !== undefined) {
    const header = { 'If-Match': etag };
    reply = await session.write((client) => api.remove(client, { header, ...query }));
  } else {
    return {
      kind: 'written',
      change: 'unchanged',
      version: base,
      marked: undefined,
      lost: undefined,
      demand: undefined,
    };
  }
  if (isProblem(reply?.error, 'step-up-required')) {
    return { kind: 'step-up-needed' };
  }
  // Something to reset that is not there (any more) is a change of somebody else, too.
  if (reply?.response.status === 412 || isProblem(reply?.error, 'not-found')) {
    return { kind: 'conflict' };
  }
  if (isProblem(reply?.error, 'own-second-factor-missing')) {
    return { kind: 'own-factor-missing' };
  }
  const problem = SECRET_PROBLEMS.find((marker) => isProblem(reply?.error, marker));
  if (problem !== undefined) {
    return { kind: 'secret', problem };
  }
  const data = reply?.data;
  if (isRecord(data) && CHANGES.includes(data['result'])) {
    const change = data['result'] as Change;
    const version = change === 'deleted' ? NEVER_WRITTEN : versionOf(api, data['resource']);
    if (version !== undefined) {
      return {
        kind: 'written',
        change,
        version,
        marked: markOf(data['diff']),
        lost: lostOf(data['lost_logins']),
        demand: demandOf(data['factor_demand']),
      };
    }
  }
  return refusalOf(reply);
}
