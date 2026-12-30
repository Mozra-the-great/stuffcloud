import type { components } from '@stuffcloud/api-client';
import { isProblem, type StepMethod } from './answers.ts';
import { ceremonyOf, CLOSE_BEFORE_MS, type Ceremony, type PasskeyTrouble } from './ceremony.ts';
import { outcomeOf, type SignedOut } from './outcomes.ts';
import { readPasskeys } from './passkeys/passkeys.ts';
import { readSecondFactor } from './second-factor/second-factor.ts';
import {
  failureOf,
  tokenParams,
  type Failure,
  type Reply,
  type SessionStore,
  type SignInResult,
} from './session.ts';
import type { StepUpResult } from './step-up.ts';
import { passkeyObstacle, promptSignature } from './webauthn.ts';

/** Signing in and confirming a session with a passkey (#34, ADR 0031). */

type RequestOptions = components['schemas']['RequestOptions'];
type SignedAnswer = components['schemas']['PasskeyAssertionRequest'];

/** Asks the device for a signature; the body for the server, or why there is none. */
async function sign(
  { ceremony, options }: Ceremony<RequestOptions>,
  leave: AbortSignal,
): Promise<SignedAnswer | Extract<PasskeyTrouble, { kind: 'prompt' }>> {
  const prompted = await promptSignature(options, options.timeout - CLOSE_BEFORE_MS, leave);
  return prompted.answer === undefined
    ? { kind: 'prompt', problem: prompted.problem }
    : { ceremony, credential: prompted.answer };
}

export type PasskeySignInResult =
  | Extract<SignInResult, { kind: 'signed-in' }>
  /** The password step this was to complete has ended. */
  | { readonly kind: 'sign-in-over' }
  | PasskeyTrouble
  | Failure;

function signInProblem(reply: Reply): PasskeySignInResult {
  return isProblem(reply.error, 'passkeys-unavailable')
    ? { kind: 'passkeys-off' }
    : failureOf(reply);
}

/**
 * Signs in with a passkey: alone, or as the second step of the password step with this `challenge`.
 * `leave` closes the prompt of the browser.
 */
export async function signInWithPasskey(
  session: SessionStore,
  challenge: string | undefined,
  leave: AbortSignal,
): Promise<PasskeySignInResult> {
  const reply = await session.writeAsAnybody((client, token) =>
    client.POST('/api/v1/auth/passkey/options', {
      params: tokenParams(token),
      // Stryker disable next-line ConditionalExpression: a field that is `undefined` is not in the JSON that is sent; only its type asks for this
      body: { ...(challenge === undefined ? {} : { challenge }) },
    }),
  );
  if (reply === undefined) {
    return { kind: 'unreachable' };
  }
  if (reply.response.status === 401) {
    return { kind: 'sign-in-over' };
  }
  const started = ceremonyOf<RequestOptions>(reply.data);
  if (started === undefined) {
    return reply.data === undefined ? signInProblem(reply) : { kind: 'unreachable' };
  }
  const signed = await sign(started, leave);
  if ('kind' in signed) {
    return signed;
  }
  const result = await session.enterWithPasskey(signed);
  switch (result.kind) {
    case 'invalid':
      return { kind: 'passkey-refused' };
    case 'second-step':
    case 'overdue':
      // A passkey is a second factor: an answer that asks for one is none of this API.
      return { kind: 'unreachable' };
    case 'signed-in':
    case 'wait':
    case 'locked':
    case 'app-unavailable':
    case 'unreachable':
    case 'refused':
      return result;
  }
}

export type PasskeyStepUpResult =
  Extract<StepUpResult, { kind: 'confirmed' }> | SignedOut | PasskeyTrouble | Failure;

function stepUpProblem(reply: Reply | undefined): PasskeyStepUpResult {
  if (isProblem(reply?.error, 'passkeys-unavailable')) {
    return { kind: 'passkeys-off' };
  }
  if (reply?.response.status === 409) {
    return { kind: 'no-passkey' };
  }
  // An answer that is a success but not one of this API is no answer.
  const outcome = outcomeOf(reply?.data === undefined ? reply : undefined);
  return outcome.kind === 'fields' ? { kind: 'passkey-refused' } : outcome;
}

/** Confirms the session with a passkey: no password and no code is needed. */
export async function stepUpWithPasskey(
  session: SessionStore,
  leave: AbortSignal,
): Promise<PasskeyStepUpResult> {
  const reply = await session.write((client, token) =>
    // Stryker disable next-line ObjectLiteral: the client's middleware sets the same header (see `tokenParams`), and there is no other parameter
    client.POST('/api/v1/auth/step-up/passkey/options', { params: tokenParams(token) }),
  );
  const started = ceremonyOf<RequestOptions>(reply?.data);
  if (started === undefined) {
    return stepUpProblem(reply);
  }
  const signed = await sign(started, leave);
  if ('kind' in signed) {
    return signed;
  }
  const finished = await session.write((client, token) =>
    client.POST('/api/v1/auth/step-up/passkey', { params: tokenParams(token), body: signed }),
  );
  return session.renew(finished?.data) === undefined
    ? stepUpProblem(finished)
    : { kind: 'confirmed', recoveryCodesLeft: undefined };
}

/** How the signed-in person can confirm the session. */
export interface Ways {
  /** Whether the account has a passkey that works here, and what keeps this browser from using it. */
  readonly passkey: 'usable' | 'insecure' | 'unsupported' | 'none';
  /** What can follow the password, in the order it is offered; never empty. */
  readonly methods: readonly StepMethod[];
}

/** Until the server has said what the account has: a code of either kind. */
export const UNKNOWN_WAYS: Ways = { passkey: 'none', methods: ['totp', 'recovery_code'] };

/** Asks what the account has. Without an answer the codes are offered: the server says when one does not fit. */
export async function readWays(session: SessionStore): Promise<Ways> {
  const [passkeys, factor] = await Promise.all([readPasskeys(session), readSecondFactor(session)]);
  const passkey =
    passkeys?.some((one) => one.usable) === true ? (passkeyObstacle() ?? 'usable') : 'none';
  return {
    passkey,
    methods: [
      ...(factor === undefined || factor.status === 'active' ? (['totp'] as const) : []),
      ...(passkey === 'usable' ? (['passkey'] as const) : []),
      'recovery_code',
    ],
  };
}
