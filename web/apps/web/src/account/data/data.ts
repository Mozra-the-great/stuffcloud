import { isProblem, isRecord } from '../answers.ts';
import { every, stillServedOf, stopOf, type StillServed, type Stop } from '../desk/lists.ts';
import type { Reply, SessionStore } from '../session.ts';
import { tokenOf, type ApiToken } from '../tokens/tokens.ts';
import { i18n } from '../../i18n/index.ts';
import { t } from '../../i18n/pages/data.ts';

/**
 * A copy of the own account, and its deletion (#41, ADR 0045). What a deletion takes along is read here for the
 * admin area too (`src/admin/people.ts`).
 */

export type CopyResult =
  /** The whole document, for the browser to save. Nobody else keeps it. */
  | { readonly kind: 'copy'; readonly file: Blob }
  /** It ended before it was whole, or it is something else. */
  | { readonly kind: 'broken' }
  | Stop;

/** Asks for the copy and waits for all of it: the server sends it while it reads. */
export async function fetchCopy(session: SessionStore): Promise<CopyResult> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/account/export', { parseAs: 'stream' }),
  );
  if (!(reply?.data instanceof ReadableStream)) {
    return stopOf(reply);
  }
  let read: { readonly text: string; readonly document: unknown } | undefined;
  try {
    const text = await new Response(reply.data).text();
    read = { text, document: JSON.parse(text) };
  } catch {
    // It broke off: the connection ended, or the text did, which is no JSON then.
  }
  return read !== undefined &&
    isRecord(read.document) &&
    typeof read.document['format'] === 'number'
    ? { kind: 'copy', file: new Blob([read.text], { type: 'application/json' }) }
    : { kind: 'broken' };
}

/** The name of the file, with the day of the person who saves it. */
export function copyName(now: Date): string {
  const day = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((part) =>
    String(part).padStart(2, '0'),
  );
  return `stuffcloud-account-${day.join('-')}.json`;
}

/** What is stored in numbers: the names of the API, with the texts for them. */
const COUNTS = [
  ['recovery_codes', 'data.goes.recoveryCodes'],
  ['passkeys', 'data.goes.passkeys'],
  ['identities', 'data.goes.identities'],
  ['sessions', 'data.goes.sessions'],
  ['tokens', 'data.goes.tokens'],
  ['invitations', 'data.goes.invitations'],
  ['reset_links', 'data.goes.resetLinks'],
  ['sign_in_changes', 'data.goes.signInChanges'],
  ['sites', 'data.goes.sites'],
] as const;

type Counted = (typeof COUNTS)[number][0];

/** What goes with an account, as the server says before and after. */
export interface Goes {
  readonly kind: 'done';
  readonly login: string;
  /** Which account the answer is about, for the deletion after a dry run; empty after a deletion. */
  readonly etag: string;
  readonly email: string | undefined;
  readonly password: boolean;
  readonly authenticatorApp: boolean;
  readonly counts: Readonly<Record<Counted, number>>;
  /** Names that were chosen for sites, also for deleted ones: they stay, for nobody. */
  readonly heldNames: number;
  /** The API tokens in the count. */
  readonly tokens: readonly ApiToken[];
  /** When it was an admin: the service accounts with more rights, which stay. */
  readonly toCheck: readonly string[];
}

/** The rules that keep an account (docs/api/problems.md). */
const RULES = [{ kind: 'last-admin' }, { kind: 'own-account' }] as const;

export type DeletionResult = Goes | (typeof RULES)[number] | Stop;

function goesOf(data: unknown): Goes | undefined {
  if (!isRecord(data) || typeof data['login'] !== 'string' || !isRecord(data['deleted'])) {
    return undefined;
  }
  const { login, deleted, service_accounts_to_check: toCheck } = data;
  // Missing when there are none.
  const tokens = every(data['affected_tokens'] ?? [], tokenOf);
  const counts = COUNTS.map(([name]) => [name, deleted[name]] as const);
  const { email, held_names: heldNames } = deleted;
  if (
    tokens === undefined ||
    typeof heldNames !== 'number' ||
    counts.some(([, count]) => typeof count !== 'number')
  ) {
    return undefined;
  }
  return {
    kind: 'done',
    login,
    etag: typeof data['etag'] === 'string' ? data['etag'] : '',
    email: typeof email === 'string' ? email : undefined,
    password: deleted['password'] === true,
    authenticatorApp: deleted['authenticator_app'] === true,
    counts: Object.fromEntries(counts) as Readonly<Record<Counted, number>>,
    heldNames,
    tokens,
    toCheck: Array.isArray(toCheck) ? toCheck.map(String) : [],
  };
}

/** The answer to a deletion or its dry run. */
export function deletionOf(reply: Reply | undefined): DeletionResult {
  return (
    goesOf(reply?.data) ?? RULES.find(({ kind }) => isProblem(reply?.error, kind)) ?? stopOf(reply)
  );
}

/** Asks what would go with the account of the session. */
export async function askDeletion(session: SessionStore): Promise<DeletionResult> {
  return deletionOf(
    await session.write((client) =>
      client.DELETE('/api/v1/account', { params: { query: { dry_run: true } } }),
    ),
  );
}

/**
 * Deletes the account that `asked` is about; the server refuses it for any other (`changed`). `still-served`: the
 * account is deleted, and one of its sites may still be up.
 */
export async function deleteAccount(
  session: SessionStore,
  asked: Goes,
): Promise<DeletionResult | StillServed> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/account', { params: { header: { 'If-Match': asked.etag } } }),
  );
  const result = stillServedOf(reply) ?? deletionOf(reply);
  if (result.kind === 'done' || result.kind === 'still-served') {
    session.left();
  }
  return result;
}

/** What became of a deletion without an answer. */
export type Fate =
  /** The account is still there. */
  | 'there'
  /** The session is gone, which a deletion does; it can have ended for another reason. */
  | 'left'
  /** The server does not say. */
  | 'unknown';

export async function fateOf(session: SessionStore, login: string): Promise<Fate> {
  // Only a session that is signed in has a login name.
  const view: { readonly kind: string; readonly login?: string } | undefined = await session.read();
  if (view === undefined) {
    return 'unknown';
  }
  return view.login === login ? 'there' : 'left';
}

/** Whether the browser is signed in now, but not as `login`. */
export async function signedInAsAnother(session: SessionStore, login: string): Promise<boolean> {
  const view = await session.read();
  return view?.kind === 'signed-in' && view.login !== login;
}

/** What goes, line by line; nothing about what there is none of. */
export function goesLines({ login, email, password, authenticatorApp, counts }: Goes): string[] {
  return [
    t('data.goes.account', { login }),
    ...(email === undefined ? [] : [t('data.goes.email', { email })]),
    ...(password ? [t('data.goes.password')] : []),
    ...(authenticatorApp ? [t('data.goes.app')] : []),
    ...COUNTS.filter(([name]) => counts[name] > 0).map(([name, text]) =>
      t(text, { count: counts[name] }),
    ),
    // Said to everybody with an address: whether there are any is not theirs to know (#438).
    ...(email === undefined ? [] : [t('data.goes.invited')]),
  ];
}

/** What stays, line by line. */
export function staysLines({ heldNames, toCheck }: Goes): string[] {
  return [
    t('data.stays.audit'),
    t('data.stays.backups'),
    t('data.stays.file'),
    ...(heldNames > 0 ? [t('data.stays.siteNames')] : []),
    ...(toCheck.length === 0
      ? []
      : [
          t('data.stays.services', {
            logins: new Intl.ListFormat(i18n.locale).format(toCheck),
          }),
        ]),
  ];
}
