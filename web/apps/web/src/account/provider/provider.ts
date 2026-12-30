import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord, readFields } from '../answers.ts';
import { stopOf, type Stop } from '../desk/lists.ts';
import { outcomeOf, type SignedOut, type WrongFields } from '../outcomes.ts';
import {
  failureOf,
  isOverdue,
  tokenParams,
  type Failure,
  type Reply,
  type SessionStore,
} from '../session.ts';

/** Signing in, linking and confirming a session through the provider of single sign-on (#36, ADR 0043). A code or a ticket passes through and is not kept. */

/** What can go wrong with the provider, besides the failures of every request. */
export type ProviderTrouble =
  /** The instance has no single sign-on (any more). */
  | { readonly kind: 'provider-off' }
  /** The provider does not answer the server as it should. */
  | { readonly kind: 'provider-silent' };

function providerTrouble(reply: Reply | undefined): ProviderTrouble | undefined {
  if (isProblem(reply?.error, 'oidc-not-configured')) {
    return { kind: 'provider-off' };
  }
  return isProblem(reply?.error, 'provider-unavailable') ? { kind: 'provider-silent' } : undefined;
}

function troubleOf(reply: Reply | undefined): ProviderTrouble | Failure {
  // An answer that is a success but not one of this API is no answer.
  return reply?.error === undefined
    ? { kind: 'unreachable' }
    : (providerTrouble(reply) ?? failureOf(reply));
}

/** The address at the provider to go to. */
export interface Leave {
  readonly kind: 'leave';
  readonly address: string;
}

function leaveOf(reply: Reply | undefined): Leave | undefined {
  const data = reply?.data;
  const address = String(isRecord(data) ? data['authorization_url'] : undefined);
  // Never a `javascript:` address, whatever answers.
  return /^https?:\/\//.test(address) ? { kind: 'leave', address } : undefined;
}

export type BeginResult = Leave | ProviderTrouble | Failure;

/** Begins a sign-in: the address at the provider to go to. */
export async function beginSignIn(session: SessionStore): Promise<BeginResult> {
  const reply = await session.writeAsAnybody((client, token) =>
    // Stryker disable next-line ObjectLiteral: the client's middleware sets the same header (see `tokenParams`), and there is no other parameter
    client.POST('/api/v1/auth/oidc/options', { params: tokenParams(token) }),
  );
  return leaveOf(reply) ?? troubleOf(reply);
}

/** Begins to link the account with one at the provider; the session has to be confirmed. */
export async function beginLink(session: SessionStore): Promise<Leave | ProviderTrouble | Stop> {
  const reply = await session.write((client, token) =>
    // Stryker disable next-line ObjectLiteral: the client's middleware sets the same header (see `tokenParams`), and there is no other parameter
    client.POST('/api/v1/account/identities/options', { params: tokenParams(token) }),
  );
  return leaveOf(reply) ?? providerTrouble(reply) ?? stopOf(reply);
}

export type BeginStepUpResult =
  | Leave
  /** The account is not linked with one at the provider (any more). */
  | { readonly kind: 'not-linked' }
  | ProviderTrouble
  | SignedOut
  | WrongFields
  | Failure;

/** Begins a confirmation of the session: the provider asks for a new login. */
export async function beginStepUp(session: SessionStore): Promise<BeginStepUpResult> {
  const reply = await session.write((client, token) =>
    // Stryker disable next-line ObjectLiteral: the client's middleware sets the same header (see `tokenParams`), and there is no other parameter
    client.POST('/api/v1/auth/step-up/oidc/options', { params: tokenParams(token) }),
  );
  if (isProblem(reply?.error, 'conflict')) {
    return { kind: 'not-linked' };
  }
  return (
    leaveOf(reply) ??
    providerTrouble(reply) ??
    outcomeOf(reply?.data === undefined ? reply : undefined)
  );
}

/** A person who is new here and has to choose a login name; the ticket is in memory only. */
export interface NameNeeded {
  readonly kind: 'name-needed';
  readonly ticket: string;
  /** Their name at the provider, when somebody has it here; else it cannot be a login name. */
  readonly taken: string | undefined;
  /** Until when the ticket works. */
  readonly until: Date | undefined;
}

export type FinishResult =
  | { readonly kind: 'signed-in' }
  | NameNeeded
  /** The answer was not accepted, or nobody here may sign in with it: the server does not say which. */
  | { readonly kind: 'invalid' }
  /** The time for setting up a second factor here is over (ADR 0080). */
  | { readonly kind: 'overdue' }
  | ProviderTrouble
  | Failure;

function nameNeeded(data: unknown): NameNeeded | undefined {
  if (!isRecord(data) || typeof data['ticket'] !== 'string') {
    return undefined;
  }
  const until = new Date(String(data['expires_at']));
  return {
    kind: 'name-needed',
    ticket: data['ticket'],
    taken: typeof data['taken'] === 'string' ? data['taken'] : undefined,
    until: Number.isNaN(until.getTime()) ? undefined : until,
  };
}

/** Hands what the provider sent back to the server, which signs the person in or asks for a login name. */
export async function finishSignIn(
  session: SessionStore,
  answer: components['schemas']['ProviderAnswer'],
): Promise<FinishResult> {
  const reply = await session.writeAsAnybody((client, token) =>
    client.POST('/api/v1/auth/oidc', { params: tokenParams(token), body: answer }),
  );
  if (session.adopt(reply?.data)) {
    return { kind: 'signed-in' };
  }
  if (isOverdue(reply)) {
    return { kind: 'overdue' };
  }
  const status = reply?.response.status;
  // 422: a parameter of an impossible form; somebody has changed the address.
  return status === 401 || status === 422
    ? { kind: 'invalid' }
    : (nameNeeded(reply?.data) ?? troubleOf(reply));
}

export type InSessionFailure =
  | { readonly kind: 'invalid' }
  /** The provider does not say when somebody signed in there: this cannot work until the operator changes that. */
  | { readonly kind: 'no-login-time' }
  /** The account at the provider belongs to somebody else here, or this account is linked already. */
  | { readonly kind: 'link-conflict' }
  | ProviderTrouble
  | SignedOut
  | Failure;

/** `undefined` when it worked. */
function failureInSession(
  session: SessionStore,
  reply: Reply | undefined,
): InSessionFailure | undefined {
  // Both answers bring new tokens.
  if (session.renew(reply?.data) !== undefined) {
    return undefined;
  }
  const trouble = providerTrouble(reply);
  if (trouble !== undefined) {
    return trouble;
  }
  if (isProblem(reply?.error, 'conflict')) {
    return { kind: 'link-conflict' };
  }
  if (isProblem(reply?.error, 'provider-without-login-time')) {
    return { kind: 'no-login-time' };
  }
  const outcome = outcomeOf(reply?.data === undefined ? reply : undefined);
  return outcome.kind === 'fields' ? { kind: 'invalid' } : outcome;
}

/** A name of the provider for a sentence: isolated, so that its direction of writing cannot turn the rest around. */
export function isolated(name: string): string {
  return `\u2068${name}\u2069`;
}

/** `name`: what the provider calls the account that was linked; the server says it this once. */
export interface Linked {
  readonly kind: 'linked';
  readonly name: string | undefined;
}

/** Links the account with the one at the provider that has answered. */
export async function finishLink(
  session: SessionStore,
  answer: components['schemas']['ProviderAnswer'],
): Promise<Linked | InSessionFailure> {
  const reply = await session.write((client, token) =>
    client.POST('/api/v1/account/identities', { params: tokenParams(token), body: answer }),
  );
  const data = reply?.data;
  const name = isRecord(data) ? data['account_name'] : undefined;
  return (
    failureInSession(session, reply) ?? {
      kind: 'linked',
      name: typeof name === 'string' ? name : undefined,
    }
  );
}

/** Confirms the session with the new login at the provider. */
export async function finishStepUp(
  session: SessionStore,
  answer: components['schemas']['ProviderAnswer'],
): Promise<{ readonly kind: 'confirmed' } | InSessionFailure> {
  const reply = await session.write((client, token) =>
    client.POST('/api/v1/auth/step-up/oidc', { params: tokenParams(token), body: answer }),
  );
  return failureInSession(session, reply) ?? { kind: 'confirmed' };
}

export type NameResult =
  | { readonly kind: 'signed-in' }
  | { readonly kind: 'name-refused'; readonly taken: boolean }
  /** The ticket does not work (any more). */
  | { readonly kind: 'over' }
  | ProviderTrouble
  | Failure;

/** Creates the account of a person who has chosen a login name, and signs them in. */
export async function chooseName(
  session: SessionStore,
  ticket: string,
  login: string,
): Promise<NameResult> {
  const reply = await session.writeAsAnybody((client, token) =>
    client.POST('/api/v1/auth/oidc/account', {
      params: tokenParams(token),
      body: { ticket, login },
    }),
  );
  if (session.adopt(reply?.data)) {
    return { kind: 'signed-in' };
  }
  if (reply?.response.status === 401) {
    return { kind: 'over' };
  }
  const problem = readFields(reply?.error).get('login');
  return problem === undefined
    ? troubleOf(reply)
    : { kind: 'name-refused', taken: problem === 'taken' };
}
