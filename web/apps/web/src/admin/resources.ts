import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../account/answers.ts';
import type { Reply, SessionStore } from '../account/session.ts';
import type { AdminKey } from '../i18n/pages/admin.ts';
import { refusalOf, type Refusal } from './settings.ts';

/**
 * What the pages with a list have in common (#39): reading the list, and the reasons for which a write of one
 * entry changes nothing.
 */

export type Role = components['schemas']['Role'];
export const ROLES = ['user', 'moderator', 'admin'] as const satisfies readonly Role[];

export const ROLE_TEXTS: Readonly<Record<Role, AdminKey>> = {
  user: 'admin.role.user',
  moderator: 'admin.role.moderator',
  admin: 'admin.role.admin',
};

/** Whether `to` may do less than `from`. */
export function isLower(from: Role, to: Role): boolean {
  return ROLES.indexOf(to) < ROLES.indexOf(from);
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
  return isProblem(error, 'step-up-required') ? { kind: 'step-up-needed' } : refusalOf(reply);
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

/** What the server takes as a login name (`Login` in crates/core); said here before anything is sent. */
export function isLogin(text: string): boolean {
  return /^[a-z0-9][a-z0-9._-]{1,30}[a-z0-9]$/.test(text);
}
