import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../answers.ts';
import type { PasskeysKey } from '../../i18n/pages/passkeys.ts';
import { ceremonyOf, CLOSE_BEFORE_MS, type Ceremony, type PasskeyTrouble } from '../ceremony.ts';
import { refusedOf, type Refused } from '../second-factor/second-factor.ts';
import { tokenParams, type SessionStore } from '../session.ts';
import { promptNew } from '../webauthn.ts';

/**
 * Managing the passkeys of the account (#34, ADR 0031). The recovery codes that come with the first second
 * factor are in the answer of `addPasskey` only: they are returned once and kept by nobody here.
 */

export interface Passkey {
  readonly id: string;
  readonly name: string;
  /** The version a rename is based on. */
  readonly etag: string;
  readonly added: Date;
  /** The last sign-in or confirmation with it. */
  readonly used: Date | undefined;
  /** Whether it was synced between devices; one that is not is lost with its device. */
  readonly synced: boolean;
  /** Whether it logs in: `stateText` says why not. `host` is the address it was made for. */
  readonly usable: boolean;
  readonly host: string;
}

/** What the list says about a passkey; `hostname` is the one of the page. */
export function stateText(passkey: Passkey, hostname: string): PasskeysKey {
  if (passkey.usable) {
    return passkey.synced ? 'passkeys.synced' : 'passkeys.notSynced';
  }
  // Made for this address and not usable all the same: the server cannot check its key (ADR 0034).
  return passkey.host === hostname ? 'passkeys.oldKey' : 'passkeys.otherHost';
}

function passkeyOf(document: unknown): Passkey | undefined {
  const meta = isRecord(document) ? document['meta'] : undefined;
  if (
    !isRecord(document) ||
    typeof document['name'] !== 'string' ||
    !isRecord(meta) ||
    typeof meta['id'] !== 'string'
  ) {
    return undefined;
  }
  const { id, etag, created_at, last_used_at, synced, usable, rp_id } =
    meta as unknown as components['schemas']['PasskeyMeta'];
  return {
    id,
    name: document['name'],
    etag,
    added: new Date(created_at),
    used: typeof last_used_at === 'string' ? new Date(last_used_at) : undefined,
    synced,
    usable,
    host: rp_id,
  };
}

/** The passkeys of the account, oldest first; `undefined` when the server gives no usable answer. */
export async function readPasskeys(session: SessionStore): Promise<readonly Passkey[] | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/account/passkeys'));
  const list = isRecord(reply?.data) ? reply.data['passkeys'] : undefined;
  if (!Array.isArray(list)) {
    return undefined;
  }
  const passkeys = list.map(passkeyOf);
  return passkeys.includes(undefined) ? undefined : (passkeys as readonly Passkey[]);
}

/** A registration the server has started. */
export interface Registration extends Ceremony<components['schemas']['CreationOptions']> {
  /** When, in milliseconds of `Date.now()`. */
  readonly startedAt: number;
}

export type StartResult =
  | { readonly kind: 'started'; readonly registration: Registration }
  /** The account has as many passkeys as it may. */
  | { readonly kind: 'limit' }
  | Extract<PasskeyTrouble, { kind: 'passkeys-off' }>
  | Refused;

/** Starts a registration; the server takes this only from a session that has just confirmed itself. */
export async function startRegistration(session: SessionStore): Promise<StartResult> {
  // Before the request: the five minutes of the server begin no earlier than this.
  const startedAt = Date.now();
  const reply = await session.write((client, token) =>
    // Stryker disable next-line ObjectLiteral: the client's middleware sets the same header (see `tokenParams`), and there is no other parameter
    client.POST('/api/v1/account/passkeys/options', { params: tokenParams(token) }),
  );
  const started = ceremonyOf<Registration['options']>(reply?.data);
  if (started !== undefined) {
    return { kind: 'started', registration: { ...started, startedAt } };
  }
  if (isProblem(reply?.error, 'limit-reached')) {
    return { kind: 'limit' };
  }
  return isProblem(reply?.error, 'passkeys-unavailable')
    ? { kind: 'passkeys-off' }
    : refusedOf(reply);
}

/** A registration older than this is not begun with: the person needs time for the prompt too. */
export const RENEW_AFTER_MS = 120_000;

/** What is known after the server was asked to add it. */
export interface Sent {
  /** The device has made a passkey that the account does not have: the person has to delete it there. */
  readonly orphan: boolean;
}

export type AddResult =
  | {
      readonly kind: 'added';
      /** The recovery codes, when this is the first second factor of the account; else empty. */
      readonly codes: readonly string[];
      readonly orphan?: never;
    }
  /** Before the server was asked to add it: the registration can be used again. */
  | (NotAdded & { readonly orphan?: never })
  /** After it: the registration is used up. */
  | (NotAdded & Sent);

type NotAdded =
  /** The server does not take the name. */
  { readonly kind: 'name-refused' } | PasskeyTrouble | Exclude<StartResult, { kind: 'started' }>;

/**
 * Makes a passkey and adds it to the account. `registration` is the one the page has started; a new one is
 * started when it is too old or has been used.
 */
export async function addPasskey(
  session: SessionStore,
  registration: Registration | undefined,
  name: string,
  leave: AbortSignal,
): Promise<AddResult> {
  let current = registration;
  if (current === undefined || Date.now() - current.startedAt > RENEW_AFTER_MS) {
    const again = await startRegistration(session);
    if (again.kind !== 'started') {
      return again;
    }
    current = again.registration;
  }
  const { ceremony, options, startedAt } = current;
  const prompted = await promptNew(
    options,
    startedAt + options.timeout - CLOSE_BEFORE_MS - Date.now(),
    leave,
  );
  if (prompted.answer === undefined) {
    return { kind: 'prompt', problem: prompted.problem };
  }
  const credential = prompted.answer;
  const reply = await session.write((client, token) =>
    client.POST('/api/v1/account/passkeys', {
      params: tokenParams(token),
      body: { ceremony, name, credential },
    }),
  );
  const answer: unknown = reply?.data;
  if (session.renew(answer) !== undefined) {
    const recovery = isRecord(answer) ? answer['recovery_codes'] : undefined;
    const codes = isRecord(recovery) ? recovery['codes'] : undefined;
    return { kind: 'added', codes: Array.isArray(codes) ? codes.map(String) : [] };
  }
  if (isProblem(reply?.error, 'limit-reached')) {
    return { kind: 'limit', orphan: true };
  }
  if (isProblem(reply?.error, 'passkeys-unavailable')) {
    return { kind: 'passkeys-off', orphan: true };
  }
  const refused = refusedOf(reply);
  if (reply?.response.status === 409 && refused.kind !== 'provider-only') {
    return { kind: 'prompt', problem: 'exists', orphan: false };
  }
  if (refused.kind !== 'fields') {
    // Without an answer nobody knows: the list says it.
    return { ...refused, orphan: refused.kind !== 'unreachable' };
  }
  return { kind: refused.fields.has('name') ? 'name-refused' : 'passkey-refused', orphan: true };
}

export type RenameResult =
  { readonly kind: 'renamed' } | { readonly kind: 'name-refused' } | Refused;

/** Gives a passkey another name, unless somebody else has changed it since it was read. */
export async function renamePasskey(
  session: SessionStore,
  { id, etag }: Passkey,
  name: string,
): Promise<RenameResult> {
  const reply = await session.write((client, token) =>
    client.PUT('/api/v1/account/passkeys/{id}', {
      params: { path: { id }, header: { ...tokenParams(token).header, 'If-Match': etag } },
      body: { name },
    }),
  );
  if (isRecord(reply?.data) && typeof reply.data['result'] === 'string') {
    return { kind: 'renamed' };
  }
  if (reply?.response.status === 412) {
    return { kind: 'changed' };
  }
  const refused = refusedOf(reply);
  return refused.kind === 'fields' && refused.fields.has('name')
    ? { kind: 'name-refused' }
    : refused;
}

export type RemoveResult =
  | { readonly kind: 'removed' }
  /** It is the only way to sign in that the account has. */
  | { readonly kind: 'last-way' }
  | Refused;

/** Removes a passkey; the server takes this only from a session that has just confirmed itself. */
export async function removePasskey(session: SessionStore, { id }: Passkey): Promise<RemoveResult> {
  const reply = await session.write((client, token) =>
    client.DELETE('/api/v1/account/passkeys/{id}', {
      params: { path: { id }, ...tokenParams(token) },
    }),
  );
  if (session.renew(reply?.data) !== undefined) {
    return { kind: 'removed' };
  }
  return isProblem(reply?.error, 'last-login-method') ? { kind: 'last-way' } : refusedOf(reply);
}
