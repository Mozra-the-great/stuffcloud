import { isProblem, isRecord } from '../answers.ts';
import { outcomeOf, type SignedOut, type WrongFields } from '../outcomes.ts';
import type { Failure, Reply, SessionStore } from '../session.ts';

/**
 * What the pages with a list have in common, those of the admin area and of the own API tokens (#39, #418):
 * reading the list, and the reasons for which a write of one entry changes nothing.
 */

/** What is wrong with the fields of a form, by their names. The texts are asked for when they are shown. */
export type FieldErrors = Readonly<Record<string, (() => string) | undefined>>;

/** The server does not let this account do it. */
export interface Forbidden {
  readonly kind: 'forbidden';
}

/** Why nothing came of a request, whatever it was about. */
export type Refusal = SignedOut | Forbidden | WrongFields | Failure;

/** An answer that is no success; one of something else than this API is no answer. */
export function refusalOf(reply: Reply | undefined): Refusal {
  return isProblem(reply?.error, 'forbidden')
    ? { kind: 'forbidden' }
    : outcomeOf(reply?.data === undefined ? reply : undefined);
}

/** Why a write changed nothing. */
export type Stop =
  /** The entry is another version than the page shows, or one of this name is there already. */
  | { readonly kind: 'changed' }
  /** There is no such entry (any more). */
  | { readonly kind: 'gone' }
  /** Something else has the name. */
  | { readonly kind: 'conflict' }
  /** There are as many as there may be. */
  | { readonly kind: 'limit' }
  /** Something of it is on the blocklist of the server (ADR 0084). It does not say what. */
  | { readonly kind: 'content-blocked' }
  /** The session has not confirmed its password lately. */
  | { readonly kind: 'step-up-needed' }
  | Refusal;

export function stopOf(reply: Reply | undefined): Stop {
  if (reply?.response.status === 412) {
    return { kind: 'changed' };
  }
  const { error } = reply ?? {};
  if (isProblem(error, 'not-found')) {
    return { kind: 'gone' };
  }
  if (isProblem(error, 'conflict')) {
    return { kind: 'conflict' };
  }
  if (isProblem(error, 'limit-reached')) {
    return { kind: 'limit' };
  }
  if (isProblem(error, 'content-blocked')) {
    return { kind: 'content-blocked' };
  }
  return isProblem(error, 'step-up-required') ? { kind: 'step-up-needed' } : refusalOf(reply);
}

/** The write is done, but a site that it takes away may still be there for its visitors (ADR 0050). */
export interface StillServed {
  readonly kind: 'still-served';
}

export function stillServedOf(reply: Reply | undefined): StillServed | undefined {
  return isProblem(reply?.error, 'still-served') ? { kind: 'still-served' } : undefined;
}

export type ListResult<Item> = { readonly kind: 'read'; readonly items: readonly Item[] } | Refusal;

/** Every entry of a list, or `undefined` when one of them is not what this page knows. */
export function every<Item>(
  list: unknown,
  parse: (entry: Readonly<Record<string, unknown>>) => Item | undefined,
): readonly Item[] | undefined {
  if (!Array.isArray(list)) {
    return undefined;
  }
  const items = (list as readonly unknown[])
    .map((entry) => (isRecord(entry) ? parse(entry) : undefined))
    .filter((item) => item !== undefined);
  return items.length === list.length ? items : undefined;
}

/** Reads the list `name` of an answer. One that is not understood is no answer: half a list would mislead. */
export async function readList<Item>(
  session: SessionStore,
  send: Parameters<SessionStore['ask']>[0],
  name: string,
  parse: (entry: Readonly<Record<string, unknown>>) => Item | undefined,
): Promise<ListResult<Item>> {
  const reply = await session.ask(send);
  const data = reply?.data;
  const items = isRecord(data) ? every(data[name], parse) : undefined;
  return items === undefined ? refusalOf(reply) : { kind: 'read', items };
}

/** A time of an answer; `undefined` when it is none. */
export function timeOf(value: unknown): Date | undefined {
  const time = new Date(String(value));
  return Number.isNaN(time.getTime()) ? undefined : time;
}
