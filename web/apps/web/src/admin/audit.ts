import { isRecord } from '../account/answers.ts';
import type { SessionStore } from '../account/session.ts';
import {
  every,
  refusalOf,
  stopOf,
  timeOf,
  type Refusal,
  type Stop,
} from '../account/desk/lists.ts';
import { AREA_TEXTS } from '../account/tokens/token-form.ts';
import { timestamp } from '../account/tokens/tokens.ts';
import { i18n } from '../i18n/index.ts';
import { t, type AuditKey } from '../i18n/pages/audit.ts';
import { actorText } from './actor.ts';
import type { NamedFilter } from './filters.ts';
import { ROLE_TEXTS } from './resources.ts';

/** The audit log (#39, ADR 0035): who did what to which object, newest first. A row holds ids and fixed names. */

export interface AuditRow {
  readonly id: number;
  readonly at: Date;
  /** `undefined`: the operator on the host, the app itself, or a request nobody was signed in for. */
  readonly actor: string | undefined;
  readonly action: string;
  readonly kind: string;
  readonly key: string;
  readonly category: string;
  readonly before: string | undefined;
  readonly after: string | undefined;
}

function textOf(value: unknown): string | undefined {
  return typeof value === 'string' ? value : undefined;
}

function rowOf(entry: Readonly<Record<string, unknown>>): AuditRow | undefined {
  const { id, action, kind, key, category } = entry;
  const at = timeOf(entry['at']);
  return typeof id !== 'number' ||
    typeof action !== 'string' ||
    typeof kind !== 'string' ||
    typeof key !== 'string' ||
    typeof category !== 'string' ||
    at === undefined
    ? undefined
    : {
        id,
        at,
        actor: textOf(entry['actor']),
        action,
        kind,
        key,
        category,
        before: textOf(entry['before']),
        after: textOf(entry['after']),
      };
}

/** What the log is asked for; an empty text asks for everything. */
export interface AuditFilter {
  /** `user:7` (with its sessions and tokens), or `none` for the rows without an actor. */
  readonly actor: string;
  readonly action: string;
  readonly kind: string;
  readonly key: string;
  readonly category: string;
  readonly from: Date | undefined;
  /** Not part of what is found itself. */
  readonly until: Date | undefined;
}

export const NO_AUDIT_FILTER: AuditFilter = {
  actor: '',
  action: '',
  kind: '',
  key: '',
  category: '',
  from: undefined,
  until: undefined,
};

/** The actor that stands for the rows without one. */
export const NOBODY = 'none';

export const CATEGORIES = ['resource', 'security'] as const;

const MAX_FILTER = 256;

/** What the server takes as the text of a filter: at most 256 bytes, no control characters. */
export function isFilterText(text: string): boolean {
  return new TextEncoder().encode(text).length <= MAX_FILTER && !/\p{Cc}/u.test(text);
}

/** The time of a field for a date and time, in the local zone: nothing for an empty one, `false` for none. */
export function timeIn(text: string): Date | undefined | false {
  if (text === '') {
    return undefined;
  }
  const time = new Date(text);
  return !Number.isNaN(time.getTime()) && time;
}

type AuditPage =
  | {
      readonly kind: 'read';
      readonly rows: readonly AuditRow[];
      /** Where to go on; only its absence is the end, a page can be short or empty. */
      readonly next: number | undefined;
    }
  | Refusal;

async function readPage(
  session: SessionStore,
  { actor, action, kind, key, category, from, until }: AuditFilter,
  after: number | undefined,
): Promise<AuditPage> {
  const query = {
    ...(actor === '' ? {} : { actor }),
    ...(action === '' ? {} : { action }),
    ...(kind === '' ? {} : { kind }),
    ...(key === '' ? {} : { key }),
    ...(category === '' ? {} : { category }),
    ...(from === undefined ? {} : { from: timestamp(from) }),
    ...(until === undefined ? {} : { until: timestamp(until) }),
    // Stryker disable next-line ConditionalExpression: the client leaves a parameter that is undefined out of the address, so `{ after: undefined }` asks for the same
    ...(after === undefined ? {} : { after }),
  };
  const reply = await session.ask((client) =>
    client.GET('/api/v1/admin/audit', { params: { query } }),
  );
  const data = reply?.data;
  if (isRecord(data)) {
    const rows = every(data['entries'], rowOf);
    if (rows !== undefined) {
      const { next } = data;
      return { kind: 'read', rows, next: typeof next === 'number' ? next : undefined };
    }
  }
  return refusalOf(reply);
}

/** What was found so far. */
export interface Trail {
  readonly rows: readonly AuditRow[];
  /** Where to go on; `undefined`: this is everything. */
  readonly next: number | undefined;
}

export const NO_TRAIL: Trail = { rows: [], next: undefined };

/** How many rows a search brings before it waits to be asked for more. */
export const ENOUGH = 50;

/**
 * Looks for `ENOUGH` more rows behind `trail`. The server looks at a part of the log at a time (ADR 0035), so
 * this can take several requests: `step` gets what was found after each that was not enough, and says whether to
 * go on. What was found before a failure is kept: `refusal` says what went wrong, and `next` where to go on.
 */
export async function lookFor(
  session: SessionStore,
  filter: AuditFilter,
  trail: Trail,
  step: (found: Trail) => boolean,
): Promise<{ readonly trail: Trail; readonly refusal: Refusal | undefined }> {
  let found = trail;
  for (;;) {
    const page = await readPage(session, filter, found.next);
    if (page.kind !== 'read') {
      return { trail: found, refusal: page };
    }
    found = { rows: [...found.rows, ...page.rows], next: page.next };
    const enough = found.rows.length - trail.rows.length >= ENOUGH;
    if (found.next === undefined || enough || !step(found)) {
      return { trail: found, refusal: undefined };
    }
  }
}

/** The number of the account with this login name, of a person or of a program. */
export async function findAccount(
  session: SessionStore,
  login: string,
): Promise<{ readonly kind: 'found'; readonly id: number } | Stop> {
  const path = { login };
  let reply = await session.ask((client) =>
    client.GET('/api/v1/admin/users/{login}', { params: { path } }),
  );
  if (stopOf(reply).kind === 'gone') {
    reply = await session.ask((client) =>
      client.GET('/api/v1/admin/service-accounts/{login}', { params: { path } }),
    );
  }
  const data = reply?.data;
  const meta = isRecord(data) ? data['meta'] : undefined;
  const id = isRecord(meta) ? meta['id'] : undefined;
  return typeof id === 'number' ? { kind: 'found', id } : stopOf(reply);
}

/** Every action the server writes, by its name in the log; a test compares them with its sources. */
export const ACTION_TEXTS = {
  created: 'audit.action.created',
  updated: 'audit.action.updated',
  repaired: 'audit.action.repaired',
  released: 'audit.action.released',
  deleted: 'audit.action.deleted',
  bootstrap: 'audit.action.bootstrap',
  'access.denied': 'audit.action.accessDenied',
  'identity.linked': 'audit.action.identityLinked',
  'identity.login': 'audit.action.identityLogin',
  'identity.step_up': 'audit.action.identityStepUp',
  'identity.unlinked': 'audit.action.identityUnlinked',
  'invitation.created': 'audit.action.invitationCreated',
  'invitation.revoked': 'audit.action.invitationRevoked',
  'invitation.used': 'audit.action.invitationUsed',
  'login.failed': 'audit.action.loginFailed',
  'login.refused': 'audit.action.loginRefused',
  'login.refused_last_admin': 'audit.action.loginLastAdmin',
  'login.second_factor_failed': 'audit.action.loginFactorFailed',
  'login.second_factor_overdue': 'audit.action.loginFactorOverdue',
  'login.second_factor_passkey_failed': 'audit.action.loginPasskeyFailed',
  'login.second_step_started': 'audit.action.loginSecondStep',
  'managed.cleared': 'audit.action.managedCleared',
  'managed.set': 'audit.action.managedSet',
  'passkey.added': 'audit.action.passkeyAdded',
  'passkey.counter_regressed': 'audit.action.passkeyCounter',
  'passkey.login': 'audit.action.passkeyLogin',
  'passkey.removed': 'audit.action.passkeyRemoved',
  'passkey.renamed': 'audit.action.passkeyRenamed',
  'passkey.step_up': 'audit.action.passkeyStepUp',
  'passkeys.reset_by_operator': 'audit.action.passkeysReset',
  'password.changed': 'audit.action.passwordChanged',
  'password.reset': 'audit.action.passwordReset',
  'password.reset_issued': 'audit.action.resetIssued',
  'password.reset_requested': 'audit.action.resetRequested',
  'recovery_code.used': 'audit.action.recoveryUsed',
  'recovery_codes.regenerated': 'audit.action.recoveryNew',
  'second_factor.locked': 'audit.action.factorLocked',
  'report.handled': 'audit.action.reportHandled',
  'site.content_blocked': 'audit.action.siteContentBlocked',
  'site.content_allowed': 'audit.action.siteContentAllowed',
  'site.content_refused': 'audit.action.siteContentRefused',
  'site.block_changed': 'audit.action.siteBlockChanged',
  'site.block_appealed': 'audit.action.siteBlockAppealed',
  'report.owner_banned': 'audit.action.reportOwnerBanned',
  'secret.clear': 'audit.action.secretClear',
  'secret.rewrap': 'audit.action.secretRewrap',
  'secret.set': 'audit.action.secretSet',
  'session.created': 'audit.action.sessionCreated',
  'session.ended': 'audit.action.sessionEnded',
  'session.ended_all': 'audit.action.sessionEndedAll',
  'pass_keys.replaced': 'audit.action.passKeysReplaced',
  'session.ended_by_deletion': 'audit.action.sessionDeletion',
  'session.ended_by_disabling': 'audit.action.sessionDisabling',
  'session.ended_by_password_change': 'audit.action.sessionPasswordChange',
  'session.ended_by_password_reset': 'audit.action.sessionPasswordReset',
  'session.ended_remotely': 'audit.action.sessionEndedRemotely',
  'session.ended_by_provider_only': 'audit.action.sessionProviderOnly',
  'session.ended_by_release': 'audit.action.sessionFactorRelease',
  'session.ended_by_role_change': 'audit.action.sessionRoleChange',
  'session.ended_by_second_factor_change': 'audit.action.sessionFactorChange',
  'session.evicted': 'audit.action.sessionEvicted',
  'session.expired': 'audit.action.sessionExpired',
  'session.replaced': 'audit.action.sessionReplaced',
  'session.rotated': 'audit.action.sessionRotated',
  'step_up.granted': 'audit.action.stepUp',
  'step_up.second_factor_failed': 'audit.action.stepUpFactorFailed',
  'site.blocked': 'audit.action.siteBlocked',
  'site.edit_link_removed': 'audit.action.siteEditLinkRemoved',
  'site.edit_link_set': 'audit.action.siteEditLinkSet',
  'site.end_changed': 'audit.action.siteEndChanged',
  'site.expired': 'audit.action.siteExpired',
  'site.files_to_text': 'audit.action.siteFilesToText',
  'site.hosting_ended': 'audit.action.siteHostingEnded',
  'site.hosting_lost': 'audit.action.siteHostingLost',
  'site.hosting_resumed': 'audit.action.siteHostingResumed',
  'site.hosting_returned': 'audit.action.siteHostingReturned',
  'site.password_removed': 'audit.action.sitePasswordRemoved',
  'site.password_set': 'audit.action.sitePasswordSet',
  'site.published': 'audit.action.sitePublished',
  'site.released': 'audit.action.siteReleased',
  'site.text_confirmed_unread': 'audit.action.siteTextConfirmedUnread',
  'site.text_presumed_read': 'audit.action.siteTextPresumedRead',
  'site.text_read': 'audit.action.siteTextRead',
  'site.text_read_unknown': 'audit.action.siteTextReadUnknown',
  'site.text_to_files': 'audit.action.siteTextToFiles',
  'site.unpublished': 'audit.action.siteUnpublished',
  'site.version_dropped': 'audit.action.siteVersionDropped',
  'site.version_stored': 'audit.action.siteVersionStored',
  'token.created': 'audit.action.tokenCreated',
  'token.expired': 'audit.action.tokenExpired',
  'token.known_secret': 'audit.action.tokenKnown',
  'token.revoked': 'audit.action.tokenRevoked',
  'token.rotated': 'audit.action.tokenRotated',
  'token.updated': 'audit.action.tokenUpdated',
  'token.woken': 'audit.action.tokenWoken',
  'totp.confirmation_failed': 'audit.action.totpNotConfirmed',
  'totp.disabled': 'audit.action.totpDisabled',
  'totp.enabled': 'audit.action.totpEnabled',
  'totp.enrolment_started': 'audit.action.totpStarted',
  'totp.reset_by_operator': 'audit.action.totpReset',
  'user.created': 'audit.action.userCreated',
  'user.deleted': 'audit.action.userDeleted',
  'user.disabled': 'audit.action.userDisabled',
  'user.enabled': 'audit.action.userEnabled',
  'user.exported': 'audit.action.userExported',
  'user.provider_restriction_lifted': 'audit.action.userProviderLifted',
  'user.reset_allowed': 'audit.action.userResetAllowed',
  'user.restricted_to_provider': 'audit.action.userProviderOnly',
  'user.role_changed': 'audit.action.userRole',
  'user.second_factor_overdue': 'audit.action.userFactorOverdue',
  'user.second_factor_released': 'audit.action.userFactorReleased',
  'user.site_files_limit_changed': 'audit.action.userSiteFilesLimit',
  'user.site_folders_limit_changed': 'audit.action.userSiteFoldersLimit',
  'user.site_limit_changed': 'audit.action.userSiteLimit',
  'user.site_size_limit_changed': 'audit.action.userSiteSizeLimit',
  'user.storage_limit_changed': 'audit.action.userStorageLimit',
} as const satisfies Readonly<Record<string, AuditKey>>;

/** What a row can be about. A refused request is about the right it lacked: those have the names of the scopes. */
export const KIND_TEXTS = {
  settings: 'audit.kind.settings',
  zone: 'audit.kind.zone',
  'pass-keys': 'audit.kind.passKeys',
  site: 'audit.kind.site',
  'site-name': 'audit.kind.siteName',
  report: 'audit.kind.report',
  'blocklist-entry': 'audit.kind.blocklistEntry',
  'app-address': 'audit.kind.appAddress',
  user: 'audit.kind.user',
  session: 'audit.kind.session',
  token: 'audit.kind.token',
  passkey: 'audit.kind.passkey',
  identity: 'audit.kind.identity',
  invitation: 'audit.kind.invitation',
  secrets: 'audit.kind.secrets',
  totp_secrets: 'audit.kind.totpSecrets',
  instance: 'audit.kind.instance',
  public: 'audit.kind.public',
  ...AREA_TEXTS,
} as const satisfies Readonly<Record<string, AuditKey>>;

const CATEGORY_TEXTS = {
  resource: 'audit.category.resource',
  security: 'audit.category.security',
} as const satisfies Readonly<Record<(typeof CATEGORIES)[number], AuditKey>>;

/** The values a row can have before and after: roles, the states of an account and of a site, and no limit of its own. */
const VALUE_TEXTS = {
  ...ROLE_TEXTS,
  active: 'admin.people.active',
  disabled: 'admin.people.disabled',
  instance: 'audit.value.instance',
  draft: 'audit.value.draft',
  published: 'audit.value.published',
  expired: 'audit.value.expired',
  unpublished: 'audit.value.unpublished',
} as const satisfies Readonly<Record<string, AuditKey>>;

/** The name of `value`, or `value` itself: a newer server may know more than this page. */
function named(texts: Readonly<Record<string, AuditKey>>, value: string): string {
  const key = Object.hasOwn(texts, value) ? texts[value] : undefined;
  return key === undefined ? value : t(key);
}

export const actionText = (action: string): string => named(ACTION_TEXTS, action);
export const kindText = (kind: string): string => named(KIND_TEXTS, kind);
export const categoryText = (category: string): string => named(CATEGORY_TEXTS, category);

/** The filter in words; `account` is what was typed for the actor. */
export function namedFilters(filter: AuditFilter, account: string): readonly NamedFilter[] {
  const { actor, action, kind, key, category, from, until } = filter;
  const time = (at: Date | undefined): string =>
    at === undefined ? '' : i18n.date(at, { dateStyle: 'medium', timeStyle: 'short' });
  return [
    [t('audit.who'), actor === NOBODY ? t('audit.nobody') : actor === '' ? '' : account],
    [t('audit.what'), actionText(action)],
    [t('audit.about'), kindText(kind)],
    [t('audit.key'), key],
    [t('audit.category'), categoryText(category)],
    [t('audit.from'), time(from)],
    [t('audit.until'), time(until)],
  ];
}

export function whoText({ actor }: AuditRow): string {
  return actor === undefined ? t('audit.nobody') : actorText(actor);
}

/** What a row is about, and what became of it. */
export function objectText({ kind, key, before, after }: AuditRow): string {
  const object = t('audit.object', { kind: kindText(kind), key });
  return before === undefined || after === undefined
    ? object
    : t('audit.change', {
        object,
        before: named(VALUE_TEXTS, before),
        after: named(VALUE_TEXTS, after),
      });
}

interface Choice {
  readonly value: string;
  readonly label: string;
}

/** The choices of a filter: every name this page knows and those of the rows it shows, in the order of `locale`. */
export function choices(
  known: Readonly<Record<string, AuditKey>>,
  shown: readonly string[],
  locale: string,
): readonly Choice[] {
  return [...new Set([...Object.keys(known), ...shown])]
    .map((value) => ({ value, label: named(known, value) }))
    .sort((one, other) => one.label.localeCompare(other.label, locale));
}
