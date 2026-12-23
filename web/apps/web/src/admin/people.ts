import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../account/answers.ts';
import type { Reply, SessionStore } from '../account/session.ts';
import { i18n } from '../i18n/index.ts';
import { t } from '../i18n/pages/admin.ts';
import { every, ROLES, stopOf, timeOf, type Role, type Stop } from './resources.ts';
import { refusalOf, type Refusal } from './settings.ts';

/** The accounts of people (#39, ADR 0033): the list, and changing the role or the state of one. */

export type State = components['schemas']['AccountState'];
export const STATES = ['active', 'disabled'] as const satisfies readonly State[];

export interface Person {
  readonly login: string;
  readonly email: string | undefined;
  readonly role: Role;
  readonly state: State;
  readonly secondFactor: boolean;
  /** The account was an admin once: links for a new password come only from the host (ADR 0037). */
  readonly formerAdmin: boolean;
  readonly etag: string;
  readonly created: Date;
}

/** What the list is asked for; an empty text asks for everything. */
export interface Filter {
  readonly search: string;
  readonly role: Role | '';
  readonly state: State | '';
}

export const NO_FILTER: Filter = { search: '', role: '', state: '' };

/** The longest text the server searches for, in bytes. */
const MAX_SEARCH = 254;

export function isSearch(text: string): boolean {
  return new TextEncoder().encode(text).length <= MAX_SEARCH;
}

function personOf(entry: Readonly<Record<string, unknown>>): Person | undefined {
  const { meta } = entry;
  const role = ROLES.find((one) => one === entry['role']);
  const state = STATES.find((one) => one === entry['state']);
  if (role === undefined || state === undefined || !isRecord(meta)) {
    return undefined;
  }
  const { login, etag, email } = meta;
  const created = timeOf(meta['created_at']);
  return typeof login !== 'string' || typeof etag !== 'string' || created === undefined
    ? undefined
    : {
        login,
        email: typeof email === 'string' ? email : undefined,
        role,
        state,
        secondFactor: meta['second_factor'] === true,
        formerAdmin: typeof meta['admin_until'] === 'string',
        etag,
        created,
      };
}

export type PeopleResult =
  | {
      readonly kind: 'read';
      readonly items: readonly Person[];
      /** Where the next page starts; `undefined` on the last one. */
      readonly next: string | undefined;
    }
  | Refusal;

/** One page of the list, from behind `after`. */
export async function readPeople(
  session: SessionStore,
  { search, role, state }: Filter,
  after?: string,
): Promise<PeopleResult> {
  const query = {
    ...(search === '' ? {} : { search }),
    ...(role === '' ? {} : { role }),
    ...(state === '' ? {} : { state }),
    ...(after === undefined ? {} : { after }),
  };
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/users', { params: { query } }),
  );
  const data = reply?.data;
  if (isRecord(data)) {
    const items = every(data['users'], personOf);
    if (items !== undefined) {
      const { next } = data;
      return { kind: 'read', items, next: typeof next === 'string' ? next : undefined };
    }
  }
  return refusalOf(reply);
}

/** One account as it is now; `undefined` when the server does not say. */
export async function readPerson(
  session: SessionStore,
  login: string,
): Promise<Person | undefined> {
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/users/{login}', { params: { path: { login } } }),
  );
  return isRecord(reply?.data) ? personOf(reply.data) : undefined;
}

/** What somebody wants to make of an account. */
export interface Change {
  readonly person: Person;
  readonly role: Role;
  readonly state: State;
}

/** What ends with a change, as the server counts it. */
export type Ended = components['schemas']['AdminAccountEnded'];

/** Rules that protect the instance and the person who works here (docs/api/problems.md). */
const RULES = [{ kind: 'last-admin' }, { kind: 'own-account' }] as const;

export type ChangeResult =
  | { readonly kind: 'done'; readonly ended: Ended }
  | { readonly kind: 'last-admin' }
  | { readonly kind: 'own-account' }
  | Stop;

function endedOf(reply: Reply | undefined): Ended | undefined {
  const ended = isRecord(reply?.data) ? reply.data['ended'] : undefined;
  if (!isRecord(ended)) {
    return undefined;
  }
  const { sessions, tokens, invitations } = ended;
  return typeof sessions === 'number' &&
    typeof tokens === 'number' &&
    typeof invitations === 'number'
    ? { sessions, tokens, invitations }
    : undefined;
}

/** Changes the account from the version the visitor has seen; `dryRun` only asks what would end. */
export async function changePerson(
  session: SessionStore,
  { person: { login, etag }, role, state }: Change,
  dryRun: boolean,
): Promise<ChangeResult> {
  const reply = await session.write((client) =>
    client.PUT('/api/v1/admin/users/{login}', {
      params: {
        path: { login },
        header: { 'If-Match': etag },
        ...(dryRun ? { query: { dry_run: true } } : {}),
      },
      body: { role, state },
    }),
  );
  const ended = endedOf(reply);
  if (ended !== undefined) {
    return { kind: 'done', ended };
  }
  const rule = RULES.find(({ kind }) => isProblem(reply?.error, kind));
  return rule ?? stopOf(reply);
}

/** What ends, in words; `undefined` when nothing does. */
export function endedText({ sessions, tokens, invitations }: Ended): string | undefined {
  const parts = [
    ...(sessions === 0 ? [] : [t('admin.people.sessions', { count: sessions })]),
    ...(tokens === 0 ? [] : [t('admin.people.tokens', { count: tokens })]),
    ...(invitations === 0 ? [] : [t('admin.people.invitations', { count: invitations })]),
  ];
  return parts.length === 0
    ? undefined
    : new Intl.ListFormat(i18n.locale, { style: 'long', type: 'conjunction' }).format(parts);
}

/** Whether the change takes the role admin away. */
export function isDemotion({ person, role }: Change): boolean {
  return person.role === 'admin' && role !== 'admin';
}

/**
 * Whether the person may have made service accounts that outlive the change (#399): only an admin can make
 * one, and neither a lower role nor disabling the account ends it.
 */
export function leavesServices(change: Change): boolean {
  const { person, state } = change;
  const disabling = person.state === 'active' && state === 'disabled';
  return isDemotion(change) || (disabling && (person.role === 'admin' || person.formerAdmin));
}
