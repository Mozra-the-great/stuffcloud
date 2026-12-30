import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../answers.ts';
import { outcomeOf, type SignedOut, type WrongFields } from '../outcomes.ts';
import { tokenParams, type Failure, type Reply, type SessionStore } from '../session.ts';

/**
 * Managing the second factor of the account (#347, ADR 0020). The secret and the recovery codes are in the
 * answers of these functions only: they are returned once, kept by nobody here and never in an error.
 */

export interface SecondFactor {
  readonly status: 'off' | 'pending' | 'active';
  readonly enabledAt: Date | undefined;
  readonly codesLeft: number;
  /** Wrong codes in a row since the last right one. */
  readonly failedAttempts: number;
  /** How many passkeys the account has: each is a second factor too (ADR 0031). */
  readonly passkeys: number;
  /** The server asks a second factor of this account, whether it has one or not (ADR 0077). */
  readonly required: boolean;
  /** Until when it has time to set one up, or would have without the one it has (ADR 0080). */
  readonly setUpUntil: Date | undefined;
}

const STATUSES: readonly unknown[] = [
  'off',
  'pending',
  'active',
] satisfies components['schemas']['TotpStatus'][];

function dateOf(value: unknown): Date | undefined {
  const date = new Date(String(value));
  return Number.isNaN(date.getTime()) ? undefined : date;
}

/** The state of the second factor; `undefined` when the server gives no usable answer. */
export async function readSecondFactor(session: SessionStore): Promise<SecondFactor | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/account/second-factor'));
  const data: unknown = reply?.data;
  if (
    !isRecord(data) ||
    !STATUSES.includes(data['totp']) ||
    typeof data['recovery_codes_remaining'] !== 'number'
  ) {
    return undefined;
  }
  return {
    status: data['totp'] as SecondFactor['status'],
    enabledAt: dateOf(data['enabled_at']),
    codesLeft: data['recovery_codes_remaining'],
    failedAttempts: Number(data['failed_attempts'] ?? 0),
    passkeys: Number(data['passkeys'] ?? 0),
    required: data['required'] === true,
    setUpUntil: dateOf(data['set_up_until']),
  };
}

/** What an authenticator app needs, shown once. */
export interface Enrolment {
  /** For typing it in: base32. */
  readonly secret: string;
  /** The content of the QR code. */
  readonly uri: string;
  /** Who the app lists the account under. */
  readonly issuer: string;
}

/** The outcomes every write here can have besides its success. */
export type Refused =
  /** The session has not confirmed its password or a passkey lately. */
  | { readonly kind: 'step-up-needed' }
  /** The second factor is not in the state this needs: another tab or device has changed it. */
  | { readonly kind: 'changed' }
  /** Without it nothing could pass the second step, which a passkey that does not work here keeps on (ADR 0042). */
  | { readonly kind: 'last-factor' }
  /** An admin has restricted the account to the sign-in provider: it can have no factor here (ADR 0081). */
  | { readonly kind: 'provider-only' }
  | SignedOut
  | WrongFields
  | Failure;

/** The outcome of an answer that is no success, for a write that may need a fresh session. */
export function refusedOf(reply: Reply | undefined): Refused {
  if (isProblem(reply?.error, 'step-up-required')) {
    return { kind: 'step-up-needed' };
  }
  if (isProblem(reply?.error, 'last-second-factor')) {
    return { kind: 'last-factor' };
  }
  if (isProblem(reply?.error, 'provider-only')) {
    return { kind: 'provider-only' };
  }
  const status = reply?.response.status;
  if (status === 409 || status === 404) {
    return { kind: 'changed' };
  }
  // An answer that is a success but not one of this API is no answer.
  return outcomeOf(reply?.data === undefined ? reply : undefined);
}

export type EnrolmentResult = { readonly kind: 'started'; readonly enrolment: Enrolment } | Refused;

/** Starts an enrolment; one that was started before stops working. */
export async function startEnrolment(session: SessionStore): Promise<EnrolmentResult> {
  const reply = await session.write((client, token) =>
    // Stryker disable next-line ObjectLiteral: the client's middleware sets the same header (see `tokenParams`), and there is no other parameter
    client.POST('/api/v1/account/totp', { params: tokenParams(token) }),
  );
  const data = reply?.data;
  if (
    isRecord(data) &&
    typeof data['secret'] === 'string' &&
    typeof data['uri'] === 'string' &&
    typeof data['issuer'] === 'string'
  ) {
    return {
      kind: 'started',
      enrolment: { secret: data['secret'], uri: data['uri'], issuer: data['issuer'] },
    };
  }
  return refusedOf(reply);
}

export type CodesResult = { readonly kind: 'codes'; readonly codes: readonly string[] } | Refused;

function codesOf(reply: Reply | undefined): CodesResult {
  const codes = isRecord(reply?.data) ? reply.data['codes'] : undefined;
  return Array.isArray(codes) && codes.length > 0
    ? { kind: 'codes', codes: codes.map(String) }
    : refusedOf(reply);
}

/** Activates the authenticator with its first code; the answer has the recovery codes, once. */
export async function confirmEnrolment(session: SessionStore, code: string): Promise<CodesResult> {
  const reply = await session.write((client, token) =>
    client.POST('/api/v1/account/totp/confirm', { params: tokenParams(token), body: { code } }),
  );
  session.renew(reply?.data);
  return codesOf(reply);
}

/** Makes new recovery codes; the old ones stop working. */
export async function renewCodes(session: SessionStore): Promise<CodesResult> {
  return codesOf(
    await session.write((client, token) =>
      // Stryker disable next-line ObjectLiteral: the client's middleware sets the same header (see `tokenParams`), and there is no other parameter
      client.POST('/api/v1/account/recovery-codes', { params: tokenParams(token) }),
    ),
  );
}

export type TurnOffResult = { readonly kind: 'off' } | Refused;

/** Removes the authenticator and the recovery codes. */
export async function turnOff(session: SessionStore): Promise<TurnOffResult> {
  const reply = await session.write((client, token) =>
    // Stryker disable next-line ObjectLiteral: the client's middleware sets the same header (see `tokenParams`), and there is no other parameter
    client.DELETE('/api/v1/account/totp', { params: tokenParams(token) }),
  );
  return session.renew(reply?.data) === undefined ? refusedOf(reply) : { kind: 'off' };
}
