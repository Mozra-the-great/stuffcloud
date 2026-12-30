import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../account/answers.ts';
import { every, stopOf, timeOf, type Stop } from '../account/desk/lists.ts';
import type { Reply, SessionStore } from '../account/session.ts';
import { tokenOf, type ApiToken } from '../account/tokens/tokens.ts';
import { i18n } from '../i18n/index.ts';
import { t } from '../i18n/pages/admin.ts';
import type { Role } from './resources.ts';

/** Accounts that can sign in through the provider only (#526, ADR 0081): reading that of a person, and changing it. */

/** What an account can sign in with, as the list has it. */
export interface Restriction {
  readonly providerOnly: boolean;
  /** Until when it can be used without a new sign-in at the provider; `undefined`: it has to sign in there first. */
  readonly accessUntil: Date | undefined;
}

/** The two facts out of the read-only part of an account. */
export function restrictionOf(meta: Readonly<Record<string, unknown>>): Restriction {
  return {
    providerOnly: typeof meta['provider_only_since'] === 'string',
    accessUntil: timeOf(meta['provider_access_until']),
  };
}

/** What the list says about it at `now`. */
export function signInText({ providerOnly, accessUntil }: Restriction, now: Date): string {
  if (!providerOnly) {
    return t('admin.people.everyWay');
  }
  return accessUntil === undefined || accessUntil <= now
    ? t('admin.people.providerAgain')
    : t('admin.people.providerUntil', { date: i18n.date(accessUntil, { dateStyle: 'medium' }) });
}

type Removed = components['schemas']['RemovedSignInWays'];

/** What the server says about a change it made, or would make. */
export interface SignInOutcome {
  readonly kind: 'done';
  readonly removed: Removed;
  readonly sessions: number;
  /** How many API tokens wait until the person signs in at the provider. */
  readonly waiting: number;
  /** How many API tokens go on after the restriction ended, from then on without a sign-in at the provider. */
  readonly continuing: number;
  /** The API tokens that go, because they waited when the restriction ended. */
  readonly tokens: readonly ApiToken[];
  /** This server asked a second factor of the account, and does so no longer. */
  readonly leftToProvider: boolean;
}

const RULES = [
  { kind: 'last-admin' },
  { kind: 'own-account' },
  { kind: 'no-linked-provider' },
] as const;

export type SignInResult = SignInOutcome | (typeof RULES)[number] | Stop;

function removedOf(value: unknown): Removed | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const { password, authenticator, recovery_codes, passkeys, reset_link } = value;
  return typeof password === 'boolean' &&
    typeof authenticator === 'boolean' &&
    typeof recovery_codes === 'number' &&
    typeof passkeys === 'number' &&
    typeof reset_link === 'boolean'
    ? { password, authenticator, recovery_codes, passkeys, reset_link }
    : undefined;
}

function outcomeOf(reply: Reply | undefined): SignInOutcome | undefined {
  const data = isRecord(reply?.data) ? reply.data : {};
  const { ended_sessions: sessions, waiting_tokens: waiting, continuing_tokens: continuing } = data;
  const removed = removedOf(data['removed']);
  // Missing when there are none.
  const tokens = every(data['affected_tokens'] ?? [], tokenOf);
  return removed === undefined ||
    tokens === undefined ||
    typeof sessions !== 'number' ||
    typeof waiting !== 'number' ||
    typeof continuing !== 'number'
    ? undefined
    : {
        kind: 'done',
        removed,
        sessions,
        waiting,
        continuing,
        tokens,
        leftToProvider: data['second_factor_left_to_provider'] === true,
      };
}

/** How the person can sign in now, with the version of it. */
export interface SignIn {
  readonly kind: 'read';
  readonly providerOnly: boolean;
  readonly etag: string;
}

export async function readSignIn(session: SessionStore, login: string): Promise<SignIn | Stop> {
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/users/{login}/sign-in', { params: { path: { login } } }),
  );
  const data = isRecord(reply?.data) ? reply.data : {};
  const { provider_only: providerOnly, meta } = data;
  return typeof providerOnly === 'boolean' && isRecord(meta) && typeof meta['etag'] === 'string'
    ? { kind: 'read', providerOnly, etag: meta['etag'] }
    : stopOf(reply);
}

/** Restricts the account to the provider, or ends that, from the version `etag`; `dryRun` only asks what would go. */
export async function changeSignIn(
  session: SessionStore,
  login: string,
  { providerOnly, etag }: Pick<SignIn, 'providerOnly' | 'etag'>,
  dryRun: boolean,
): Promise<SignInResult> {
  const reply = await session.write((client) =>
    client.PUT('/api/v1/admin/users/{login}/sign-in', {
      params: {
        path: { login },
        header: { 'If-Match': etag },
        ...(dryRun ? { query: { dry_run: true } } : {}),
      },
      body: { provider_only: providerOnly },
    }),
  );
  return (
    outcomeOf(reply) ?? RULES.find(({ kind }) => isProblem(reply?.error, kind)) ?? stopOf(reply)
  );
}

/** What is removed, in words; `undefined` when there is nothing. */
export function removedText(removed: Removed): string | undefined {
  const { password, authenticator, recovery_codes: codes, passkeys, reset_link: link } = removed;
  const parts = [
    ...(password ? [t('admin.people.itsPassword')] : []),
    ...(authenticator ? [t('admin.people.itsApp')] : []),
    ...(codes === 0 ? [] : [t('admin.people.itsCodes', { count: codes })]),
    ...(passkeys === 0 ? [] : [t('admin.people.itsPasskeys', { count: passkeys })]),
    ...(link ? [t('admin.people.itsLink')] : []),
  ];
  return parts.length === 0 ? undefined : new Intl.ListFormat(i18n.locale).format(parts);
}

/** Whose reset link only the operator can make (ADR 0037). */
export interface Subject {
  readonly login: string;
  readonly role: Role;
  readonly formerAdmin: boolean;
}

/** What the visitor has to know before the change, one paragraph each. */
export function signInWarnings(
  { login, role, formerAdmin }: Subject,
  providerOnly: boolean,
  { removed, sessions, waiting, continuing, tokens, leftToProvider }: SignInOutcome,
): readonly string[] {
  const what = removedText(removed);
  const ended =
    sessions === 0
      ? []
      : [t('admin.people.ends', { what: t('admin.people.sessions', { count: sessions }) })];
  if (!providerOnly) {
    return [
      t(role === 'admin' || formerAdmin ? 'admin.people.liftHost' : 'admin.people.liftLink', {
        login,
      }),
      ...ended,
      ...(continuing === 0 ? [] : [t('admin.people.continuing', { count: continuing })]),
      ...(tokens.length === 0 ? [] : [t('admin.people.liftTokens')]),
    ];
  }
  return [
    what === undefined ? t('admin.people.removesNothing') : t('admin.people.removes', { what }),
    ...ended,
    ...(waiting === 0 ? [] : [t('admin.people.waiting', { count: waiting })]),
    ...(leftToProvider ? [t('admin.people.factorToProvider')] : []),
  ];
}
