import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../answers.ts';
import { every, stillServedOf, stopOf, type StillServed, type Stop } from '../desk/lists.ts';
import type { Reply, SessionStore } from '../session.ts';
import { tokenOf, type ApiToken } from '../tokens/tokens.ts';
import { i18n } from '../../i18n/index.ts';
import { t, type en } from '../../i18n/pages/data.ts';

/**
 * A copy of the own account, and its deletion (#41, ADR 0045). What a deletion takes along is read here for the
 * admin area too (`src/admin/people.ts`).
 */

export type CopyResult =
  /** The whole archive, for the browser to save. Nobody else keeps it. */
  | {
      readonly kind: 'copy';
      readonly file: Blob;
      /** Whether files of the sites are missing in it. The document in it says which. */
      readonly incomplete: boolean;
      /** Why, as far as this page knows the reasons. */
      readonly reasons: readonly Reason[];
    }
  /** It ended before it was whole, or it is something else. */
  | { readonly kind: 'broken' }
  | Stop;

/** Why files can be missing (`FilesLeftOut` in `crates/app/src/account_data.rs`), with what it means for the person. */
const REASONS = {
  hosting_off: 'data.copy.hostingOff',
  storage_unavailable: 'data.copy.storage',
  lost: 'data.copy.lost',
  too_many: 'data.copy.tooMany',
  unreadable: 'data.copy.unreadable',
  busy: 'data.copy.busy',
} as const satisfies Readonly<
  // A new reason of the server needs a text here. The other two are of copies that this page does not ask for.
  Record<
    Exclude<components['schemas']['FilesLeftOut'], 'not_requested' | 'host_command'>,
    keyof typeof en
  >
>;
type Reason = (typeof REASONS)[keyof typeof REASONS];

/** The reasons in the first line of the comment: `left_out: lost, busy`. */
function reasonsOf(comment: string): readonly Reason[] {
  return Object.entries(REASONS).flatMap(([name, text]) =>
    new RegExp(`^left_out: (.*, )?${name}(,|\\n|$)`).test(comment) ? [text] : [],
  );
}

/** How a ZIP archive ends: this mark, the numbers of its directory, and the length of the comment that follows. */
const END_MARK = 0x06054b50;
const END_BYTES = 22;
/** The comments of the server are far shorter (`Files::comment` in the same file). */
const LONGEST_COMMENT = 1024;

/** The comment of the archive, which only one with missing files has; `undefined`: this is not a whole archive. */
async function commentOf(file: Blob): Promise<string | undefined> {
  const tail = new DataView(await file.slice(-(END_BYTES + LONGEST_COMMENT)).arrayBuffer());
  for (let at = tail.byteLength - END_BYTES; at >= 0; at -= 1) {
    const comment = tail.byteLength - at - END_BYTES;
    if (tail.getUint32(at, true) === END_MARK && tail.getUint16(at + 20, true) === comment) {
      return new TextDecoder().decode(new Uint8Array(tail.buffer, at + END_BYTES));
    }
  }
  return undefined;
}

/** Asks for the copy, with the files of the sites, and waits for all of it: the server sends it while it reads. */
export async function fetchCopy(session: SessionStore): Promise<CopyResult> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/account/export', {
      params: { query: { files: true } },
      parseAs: 'stream',
    }),
  );
  if (!(reply?.data instanceof ReadableStream)) {
    return stopOf(reply);
  }
  try {
    // A blob, because the browser keeps a large one on the disk.
    const headers = { 'content-type': 'application/zip' };
    const file = await new Response(reply.data, { headers }).blob();
    const comment = await commentOf(file);
    if (comment !== undefined) {
      return { kind: 'copy', file, incomplete: comment !== '', reasons: reasonsOf(comment) };
    }
  } catch {
    // The connection ended.
  }
  return { kind: 'broken' };
}

/** The name of the file, with the day of the person who saves it. */
export function copyName(now: Date): string {
  const day = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((part) =>
    String(part).padStart(2, '0'),
  );
  return `stuffcloud-account-${day.join('-')}.zip`;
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
const RULES = [
  { kind: 'last-admin' },
  { kind: 'own-account' },
  // Files of its sites would stay for good, because hosting is switched off (#527).
  { kind: 'site-files-remain' },
] as const;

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
