import { readFields } from './answers.ts';
import { failureOf, type Failure, type Reply } from './session.ts';

/** The server names the fields that are wrong, with the kind of the problem. */
export interface WrongFields {
  readonly kind: 'fields';
  readonly fields: ReadonlyMap<string, string>;
}

/** The session has ended; nothing was changed. */
export interface SignedOut {
  readonly kind: 'signed-out';
}

/** An answer that is no success: the fields it complains about, or why it failed. */
export function problemOf(reply: Reply | undefined): WrongFields | Failure {
  if (reply === undefined) {
    return { kind: 'unreachable' };
  }
  return reply.response.status === 422
    ? { kind: 'fields', fields: readFields(reply.error) }
    : failureOf(reply);
}

/** The outcome of an answer that is no success, for a write that needs a session. */
export function outcomeOf(reply: Reply | undefined): SignedOut | WrongFields | Failure {
  return reply?.response.status === 401 ? { kind: 'signed-out' } : problemOf(reply);
}
