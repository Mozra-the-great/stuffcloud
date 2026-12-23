import { isProblem, readFields } from './answers.ts';
import { failureOf, tokenParams, type Failure, type Reply, type SessionStore } from './session.ts';

/**
 * The writes of the account pages besides signing in and out: registration, the two halves of a password
 * reset and the password change. A password, a code or the secret of a link passes through and is not kept.
 */

/** The server names the fields that are wrong, with the kind of the problem. */
export interface WrongFields {
  readonly kind: 'fields';
  readonly fields: ReadonlyMap<string, string>;
}

/** An answer that is no success: the fields it complains about, or why it failed. */
function problemOf(reply: Reply | undefined): WrongFields | Failure {
  if (reply === undefined) {
    return { kind: 'unreachable' };
  }
  return reply.response.status === 422
    ? { kind: 'fields', fields: readFields(reply.error) }
    : failureOf(reply);
}

export interface Registration {
  readonly login: string;
  readonly email: string;
  readonly password: string;
  /** The secret of the invitation link. */
  readonly invitation: string | undefined;
}

export type RegisterResult =
  | { readonly kind: 'signed-in' }
  /** The sign-up mode does not take this registration. */
  | { readonly kind: 'closed' }
  | WrongFields
  | Failure;

/** Creates an account; the answer signs it in. */
export async function register(
  session: SessionStore,
  { login, email, password, invitation }: Registration,
): Promise<RegisterResult> {
  const reply = await session.write((client, token) =>
    client.POST('/api/v1/auth/register', {
      params: tokenParams(token),
      // Stryker disable next-line ConditionalExpression: a field that is `undefined` is not in the JSON that is sent; only its type asks for this
      body: { login, email, password, ...(invitation === undefined ? {} : { invitation }) },
    }),
  );
  if (session.adopt(reply?.data)) {
    return { kind: 'signed-in' };
  }
  if (isProblem(reply?.error, 'signup-closed')) {
    return { kind: 'closed' };
  }
  return reply?.data === undefined ? problemOf(reply) : { kind: 'unreachable' };
}

export type ResetMailResult =
  /** The same for every name: the server does not say whether there is such an account. */
  | { readonly kind: 'accepted' }
  /** The instance sends no mail (any more). */
  | { readonly kind: 'no-mail' }
  | Failure;

/** Asks for a reset link by mail. */
export async function requestReset(
  session: SessionStore,
  login: string,
  language: 'de' | 'en',
): Promise<ResetMailResult> {
  const reply = await session.write((client, token) =>
    client.POST('/api/v1/auth/password-reset/request', {
      params: tokenParams(token),
      body: { login, language },
    }),
  );
  if (reply === undefined) {
    return { kind: 'unreachable' };
  }
  if (reply.response.status === 202) {
    return { kind: 'accepted' };
  }
  return isProblem(reply.error, 'mail-not-configured') ? { kind: 'no-mail' } : failureOf(reply);
}

export type ResetResult = { readonly kind: 'done' } | WrongFields | Failure;

/** Sets a new password with the secret of a reset link. */
export async function resetPassword(
  session: SessionStore,
  secret: string,
  password: string,
): Promise<ResetResult> {
  const reply = await session.write((client, token) =>
    client.POST('/api/v1/auth/password-reset', {
      params: tokenParams(token),
      body: { token: secret, password },
    }),
  );
  return reply?.response.status === 204 ? { kind: 'done' } : problemOf(reply);
}

export interface PasswordChange {
  readonly current: string;
  readonly next: string;
  /** A code of the second factor, once the server has asked for one. */
  readonly code: string | undefined;
}

export type PasswordOutcome =
  | { readonly kind: 'done' }
  /** The account has a second factor and the session is not fresh: ask for a code. */
  | { readonly kind: 'code-needed' }
  | { readonly kind: 'code-wrong' }
  /** The session has ended; nothing was changed. */
  | { readonly kind: 'signed-out' }
  | WrongFields
  | Failure;

export type PasswordResult = PasswordOutcome & {
  /** How many recovery codes are left, when the confirmation used one (also when the change then failed). */
  readonly recoveryCodesLeft?: number | undefined;
};

/** The outcome of an answer that is no success, for a write that needs a session. */
function outcomeOf(reply: Reply | undefined): PasswordOutcome {
  return reply?.response.status === 401 ? { kind: 'signed-out' } : problemOf(reply);
}

/**
 * Changes the password. The server takes that only from a session that has confirmed its password in the
 * last five minutes (ADR 0020). The form has the current password, so an older session is confirmed with
 * it here, and only an account with a second factor is asked for more.
 */
export async function changePassword(
  session: SessionStore,
  { current, next, code }: PasswordChange,
): Promise<PasswordResult> {
  const send = (): Promise<Reply | undefined> =>
    session.write((client, token) =>
      client.POST('/api/v1/account/password', {
        params: tokenParams(token),
        body: { current_password: current, new_password: next },
      }),
    );
  if (code === undefined) {
    const first = await send();
    if (!isProblem(first?.error, 'step-up-required')) {
      return first?.response.status === 204 ? { kind: 'done' } : outcomeOf(first);
    }
  }
  const step = await session.write((client, token) =>
    client.POST('/api/v1/auth/step-up', {
      params: tokenParams(token),
      // Stryker disable next-line ConditionalExpression: a field that is `undefined` is not in the JSON that is sent; only its type asks for this
      body: { password: current, ...(code === undefined ? {} : { code }) },
    }),
  );
  const fresh = session.renew(step?.data);
  if (fresh === undefined) {
    // An answer that is a success but not one of this API is no answer.
    const outcome = outcomeOf(step?.data === undefined ? step : undefined);
    if (outcome.kind !== 'fields') {
      return outcome;
    }
    const problem = outcome.fields.get('code');
    if (problem !== undefined) {
      return { kind: problem === 'missing_field' ? 'code-needed' : 'code-wrong' };
    }
    // The step-up calls it `password`; on this page it is the current one.
    return outcome.fields.has('password')
      ? { kind: 'fields', fields: new Map([['current_password', 'invalid_value']]) }
      : outcome;
  }
  const second = await send();
  return {
    ...(second?.response.status === 204 ? ({ kind: 'done' } as const) : outcomeOf(second)),
    recoveryCodesLeft: fresh.recoveryCodesLeft,
  };
}
