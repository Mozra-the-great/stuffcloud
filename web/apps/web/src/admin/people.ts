import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../account/answers.ts';
import { deletionOf, type DeletionResult } from '../account/data/data.ts';
import type { Reply, SessionStore } from '../account/session.ts';
import {
  every,
  refusalOf,
  stillServedOf,
  stopOf,
  timeOf,
  type Refusal,
  type StillServed,
  type Stop,
} from '../account/desk/lists.ts';
import { tokenOf, type ApiToken } from '../account/tokens/tokens.ts';
import { i18n } from '../i18n/index.ts';
import { t } from '../i18n/pages/admin.ts';
import { hostingMovesOf, type HostingMoves } from './hosting-moves.ts';
import { ROLES, type Role } from './resources.ts';
import { restrictionOf, type Restriction } from './sign-in.ts';

/** The accounts of people (#39, ADR 0033): the list, and changing the role or the state of one. */

export type State = components['schemas']['AccountState'];
export const STATES = ['active', 'disabled'] as const satisfies readonly State[];

export interface Person extends Restriction {
  /** What the audit log names the account by. */
  readonly id: number;
  readonly login: string;
  readonly email: string | undefined;
  readonly role: Role;
  readonly state: State;
  readonly secondFactor: boolean;
  /** Until when it has time to set up the second factor it needs and lacks; `undefined`: it lacks none (ADR 0080). */
  readonly factorUntil: Date | undefined;
  /** The account is locked, because that time is over. */
  readonly factorOverdue: boolean;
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
  const { id, login, etag, email } = meta;
  const created = timeOf(meta['created_at']);
  return typeof id !== 'number' ||
    typeof login !== 'string' ||
    typeof etag !== 'string' ||
    created === undefined
    ? undefined
    : {
        id,
        login,
        email: typeof email === 'string' ? email : undefined,
        role,
        state,
        secondFactor: meta['second_factor'] === true,
        factorUntil: timeOf(meta['second_factor_until']),
        factorOverdue: meta['second_factor_overdue'] === true,
        formerAdmin: typeof meta['admin_until'] === 'string',
        ...restrictionOf(meta),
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

/** One page of the list, from behind `after` (nothing: the first one). */
export async function readPeople(
  session: SessionStore,
  { search, role, state }: Filter,
  after = '',
): Promise<PeopleResult> {
  const query = {
    ...(search === '' ? {} : { search }),
    ...(role === '' ? {} : { role }),
    ...(state === '' ? {} : { state }),
    ...(after === '' ? {} : { after }),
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

/** Deletes the account from the version the visitor has seen (ADR 0045); `dryRun` only asks what would go. */
export async function deletePerson(
  session: SessionStore,
  { login, etag }: Person,
  dryRun: boolean,
): Promise<DeletionResult | StillServed> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/admin/users/{login}', {
      params: {
        path: { login },
        header: { 'If-Match': etag },
        ...(dryRun ? { query: { dry_run: true } } : {}),
      },
    }),
  );
  return stillServedOf(reply) ?? deletionOf(reply);
}

/**
 * Whether the account is still there after a deletion without an answer; `undefined` when the server does not
 * say. Somebody else can have the login name by now, so the number decides.
 */
export async function isThere(
  session: SessionStore,
  { login, id }: Person,
): Promise<boolean | undefined> {
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/users/{login}', { params: { path: { login } } }),
  );
  const now = isRecord(reply?.data) ? personOf(reply.data) : undefined;
  if (now !== undefined) {
    return now.id === id;
  }
  return stopOf(reply).kind === 'gone' ? false : undefined;
}

/** What the list says about the second factor of an account at `now`. */
export function factorText(
  { secondFactor, factorUntil, factorOverdue }: Person,
  now: Date,
): string {
  if (factorUntil === undefined) {
    return t(secondFactor ? 'admin.people.yes' : 'admin.people.no');
  }
  if (factorOverdue) {
    return t('admin.people.factorLocked');
  }
  return factorUntil <= now
    ? t('admin.people.factorOver')
    : t('admin.people.factorUntil', { date: i18n.date(factorUntil, { dateStyle: 'medium' }) });
}

/** Gives a person the whole time to set up a second factor again, whether the account is locked or not (ADR 0080). */
export async function releasePerson(
  session: SessionStore,
  login: string,
): Promise<{ readonly kind: 'released' } | { readonly kind: 'own-account' } | Stop> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/admin/users/{login}/second-factor/release', {
      params: { path: { login } },
    }),
  );
  if (isRecord(reply?.data) && isRecord(reply.data['resource'])) {
    return { kind: 'released' };
  }
  return isProblem(reply?.error, 'own-account') ? { kind: 'own-account' } : stopOf(reply);
}

/** What goes along when somebody is signed out everywhere (#512). */
export interface Along {
  readonly tokens: boolean;
  readonly links: boolean;
}

/** What has ended with the sessions of a person, as the server counts it. */
export interface SignedOutPerson {
  readonly kind: 'signed-out-person';
  readonly sessions: number;
  readonly tokens: number;
  readonly links: number;
}

/** Ends every session of a person; the account stays as it is. */
export async function signOutPerson(
  session: SessionStore,
  login: string,
  { tokens, links }: Along,
): Promise<SignedOutPerson | { readonly kind: 'own-account' } | Stop> {
  const query = {
    ...(tokens ? { revoke_tokens: true } : {}),
    ...(links ? { end_edit_links: true } : {}),
  };
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/admin/users/{login}/sessions', { params: { path: { login }, query } }),
  );
  const data = isRecord(reply?.data) ? reply.data : {};
  if (typeof data['ended'] === 'number') {
    return {
      kind: 'signed-out-person',
      sessions: data['ended'],
      tokens: count(data['revoked_tokens']),
      links: count(data['ended_edit_links']),
    };
  }
  return isProblem(reply?.error, 'own-account') ? { kind: 'own-account' } : stopOf(reply);
}

/** What the server ended, in words. */
export function signedOutText(login: string, ended: SignedOutPerson): string {
  const { sessions, tokens, links } = ended;
  return [
    t('admin.people.signOutDone', { login, count: sessions }),
    ...(tokens === 0 ? [] : [t('admin.people.signOutTokensDone', { count: tokens })]),
    ...(links === 0 ? [] : [t('admin.people.signOutLinksDone', { count: links })]),
  ].join(' ');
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

/** What the server says about a change it made, or would make. */
export interface Outcome {
  readonly kind: 'done';
  readonly ended: Ended;
  /**
   * When an admin loses the role or is disabled: the service accounts with more than the role `user` or with a
   * token beyond their role (#414). They and their tokens stay, also those this admin made (#399).
   */
  readonly toCheck: readonly string[];
  /** How many sites of the account go offline (it is disabled) or come back (it is enabled). */
  readonly sites: { readonly offline: number; readonly online: number };
  /** The published sites that it may not host any more with the new role, or may host again. */
  readonly hosting: HostingMoves;
  /** The API tokens that `ended` counts. */
  readonly tokens: readonly ApiToken[];
}

export type ChangeResult =
  Outcome | StillServed | { readonly kind: 'last-admin' } | { readonly kind: 'own-account' } | Stop;

/** A count of sites; missing when there are none. */
const count = (value: unknown): number => (typeof value === 'number' ? value : 0);

function outcomeOf(reply: Reply | undefined): Outcome | undefined {
  const data = isRecord(reply?.data) ? reply.data : {};
  const { ended, service_accounts_to_check: toCheck } = data;
  // Missing when there are none.
  const revoked = every(data['affected_tokens'] ?? [], tokenOf);
  if (!isRecord(ended) || revoked === undefined) {
    return undefined;
  }
  const { sessions, tokens, invitations, reset_links } = ended;
  return typeof sessions === 'number' &&
    typeof tokens === 'number' &&
    typeof invitations === 'number' &&
    typeof reset_links === 'number'
    ? {
        kind: 'done',
        ended: { sessions, tokens, invitations, reset_links },
        toCheck: Array.isArray(toCheck) ? toCheck.map(String) : [],
        sites: { offline: count(data['sites_offline']), online: count(data['sites_online']) },
        hosting: hostingMovesOf(data),
        tokens: revoked,
      }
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
  const outcome = outcomeOf(reply);
  if (outcome !== undefined) {
    return outcome;
  }
  const rule = RULES.find(({ kind }) => isProblem(reply?.error, kind));
  return rule ?? stillServedOf(reply) ?? stopOf(reply);
}

function listed(parts: readonly string[]): string {
  return new Intl.ListFormat(i18n.locale).format(parts);
}

/** What ends, in words; `undefined` when nothing does. */
export function endedText(ended: Ended): string | undefined {
  const { sessions, tokens, invitations, reset_links: links } = ended;
  const parts = [
    ...(sessions === 0 ? [] : [t('admin.people.sessions', { count: sessions })]),
    ...(tokens === 0 ? [] : [t('admin.people.tokens', { count: tokens })]),
    ...(invitations === 0 ? [] : [t('admin.people.invitations', { count: invitations })]),
    ...(links === 0 ? [] : [t('admin.people.resetLinks', { count: links })]),
  ];
  return parts.length === 0 ? undefined : listed(parts);
}

/** The service accounts to look at, in words; `undefined` when there are none. */
export function toCheckText(logins: readonly string[]): string | undefined {
  return logins.length === 0 ? undefined : t('admin.people.services', { logins: listed(logins) });
}

/** Whether the change takes the role admin away. */
export function isDemotion({ person, role }: Change): boolean {
  return person.role === 'admin' && role !== 'admin';
}
