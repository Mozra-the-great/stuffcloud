import type { components } from '@stuffcloud/api-client';
import { de as kernDe, en as kernEn, SEASON_SETS, isSeasonChoice } from '@mozra-the-great/kern';
import type { FieldErrors } from '../account/desk/lists.ts';
import { i18n } from '../i18n/index.ts';
import { t, type AdminKey } from '../i18n/pages/admin.ts';
import type { SecretProblem, SettingsApi } from './settings.ts';

/**
 * What a form of the admin area needs to know about its settings group: the requests, how the value turns
 * into the fields of the form and back, and how it reads as text (for a preview and for a conflict).
 */

export type { FieldErrors };

/** One line of a settings group in words. */
export interface Row<Label = AdminKey> {
  readonly label: Label;
  readonly text: string;
}

export interface SettingsGroup<Value, Draft extends object> {
  readonly api: SettingsApi<Value>;
  /** What applies while the group was never written; `undefined` when nothing does. */
  readonly defaults: Value | undefined;
  readonly toDraft: (value: Value | undefined) => Draft;
  /** What can be said before asking the server; it checks everything again. */
  readonly check: (draft: Draft) => FieldErrors;
  readonly toValue: (draft: Draft) => Value;
  readonly describe: (value: Value | undefined) => readonly Row[];
  /** The text for a field the server did not take. `places` are the entries of a list, counted from 1. */
  readonly invalid: Readonly<Record<string, (places: readonly number[]) => string>>;
  /** A reset can take the way in from accounts: the question before it says from how many. */
  readonly takesLogins?: true;
  /** A change that can take the way in from accounts, too: it is asked about before it is saved (#493). */
  readonly asksFirst?: {
    readonly when: (before: Value, after: Value) => boolean;
    readonly title: AdminKey;
    readonly what: AdminKey;
  };
  /** For a group with a secret: the field it is about, and what to say when the server refuses it. */
  readonly secret?: {
    readonly field: string;
    readonly texts: Readonly<Record<SecretProblem, AdminKey>>;
  };
}

type Signup = components['schemas']['Signup'];
type RequiredFactor = components['schemas']['RequiredFactor'];
type ProviderOnly = components['schemas']['ProviderOnly'];
type ReservedNames = components['schemas']['ReservedNames'];
type TokenLimits = components['schemas']['TokenLimits'];
type Quotas = components['schemas']['Quotas'];
type Lifetimes = components['schemas']['Lifetimes'];
type TextSettings = components['schemas']['TextSettings'];
type ArchiveSettings = components['schemas']['ArchiveSettings'];
type AnonymousSites = components['schemas']['AnonymousSites'];
type BlocklistLimits = components['schemas']['BlocklistLimits'];
type Appearance = components['schemas']['Appearance'];

export const SIGNUP_MODES = [
  'open',
  'invite-only',
  'oidc-only',
] as const satisfies readonly Signup['mode'][];

const MODE_TEXTS: Readonly<Record<Signup['mode'], AdminKey>> = {
  open: 'admin.signup.open',
  'invite-only': 'admin.signup.invite',
  'oidc-only': 'admin.signup.oidc',
};

export const signup: SettingsGroup<Signup, { mode: string }> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/signup'),
    put: (client, body, params) => client.PUT('/api/v1/settings/signup', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/signup', { params }),
    parse: ({ mode }) => {
      const known = SIGNUP_MODES.find((one) => one === mode);
      return known === undefined ? undefined : { mode: known };
    },
  },
  defaults: { mode: 'invite-only' },
  toDraft: (value) => ({ mode: value?.mode ?? 'invite-only' }),
  check: () => ({}),
  toValue: ({ mode }) => ({ mode: mode as Signup['mode'] }),
  describe: (value) =>
    value === undefined ? [] : [{ label: 'admin.signup.mode', text: t(MODE_TEXTS[value.mode]) }],
  invalid: {},
};

/** Whom the server can ask for a second factor, from nobody to everybody. */
export const FACTOR_CHOICES = [
  'nobody',
  'administrators',
  'everybody',
] as const satisfies readonly RequiredFactor['required_for'][];

const FACTOR_TEXTS: Readonly<Record<RequiredFactor['required_for'], AdminKey>> = {
  nobody: 'admin.factor.nobody',
  administrators: 'admin.factor.admins',
  everybody: 'admin.factor.everybody',
};

/** The most days an account can have to set up a second factor. */
export const MAX_FACTOR_DAYS = 365;

function factorDaysInvalid(): string {
  return t('admin.factor.daysInvalid', { max: MAX_FACTOR_DAYS });
}

/** ADR 0077, ADR 0080. */
export const requiredFactor: SettingsGroup<
  RequiredFactor,
  { required_for: string; deadline_days: string }
> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/second-factor'),
    put: (client, body, params) => client.PUT('/api/v1/settings/second-factor', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/second-factor', { params }),
    parse: ({ required_for: whom, deadline_days: days }) => {
      const known = FACTOR_CHOICES.find((one) => one === whom);
      return known === undefined || typeof days !== 'number'
        ? undefined
        : { required_for: known, deadline_days: days };
    },
  },
  defaults: { required_for: 'nobody', deadline_days: 30 },
  toDraft: (value) => ({
    required_for: value?.required_for ?? 'nobody',
    deadline_days: String(value?.deadline_days ?? 30),
  }),
  check: (draft) => {
    const days = wholeNumber(draft.deadline_days);
    return days >= 1 && days <= MAX_FACTOR_DAYS ? {} : { deadline_days: factorDaysInvalid };
  },
  toValue: (draft) => ({
    required_for: draft.required_for as RequiredFactor['required_for'],
    deadline_days: wholeNumber(draft.deadline_days),
  }),
  describe: (value) =>
    value === undefined
      ? []
      : [
          { label: 'admin.factor.who', text: t(FACTOR_TEXTS[value.required_for]) },
          {
            label: 'admin.factor.days',
            text: t('admin.factor.daysText', { count: value.deadline_days }),
          },
        ],
  invalid: { deadline_days: factorDaysInvalid },
  // More people than before: they find the set-up at their next request.
  asksFirst: {
    when: (before, after) =>
      FACTOR_CHOICES.indexOf(after.required_for) > FACTOR_CHOICES.indexOf(before.required_for),
    title: 'admin.factor.ask',
    what: 'admin.factor.askWhat',
  },
};

/** The most days an account can be used after its last sign-in at the provider. */
export const MAX_ACCESS_DAYS = 90;

function accessDaysInvalid(): string {
  return t('admin.factor.daysInvalid', { max: MAX_ACCESS_DAYS });
}

/** ADR 0081. */
export const providerOnly: SettingsGroup<
  ProviderOnly,
  { access_days: string; new_accounts: boolean }
> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/provider-only'),
    put: (client, body, params) => client.PUT('/api/v1/settings/provider-only', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/provider-only', { params }),
    parse: ({ access_days: days, new_accounts: fresh }) =>
      typeof days === 'number' && typeof fresh === 'boolean'
        ? { access_days: days, new_accounts: fresh }
        : undefined,
  },
  defaults: { access_days: 7, new_accounts: false },
  toDraft: (value) => ({
    access_days: String(value?.access_days ?? 7),
    new_accounts: value?.new_accounts ?? false,
  }),
  check: (draft) => {
    const days = wholeNumber(draft.access_days);
    return days >= 1 && days <= MAX_ACCESS_DAYS ? {} : { access_days: accessDaysInvalid };
  },
  toValue: (draft) => ({
    access_days: wholeNumber(draft.access_days),
    new_accounts: draft.new_accounts,
  }),
  describe: (value) =>
    value === undefined
      ? []
      : [
          {
            label: 'admin.provider.days',
            text: t('admin.factor.daysText', { count: value.access_days }),
          },
          {
            label: 'admin.provider.fresh',
            text: t(value.new_accounts ? 'admin.people.yes' : 'admin.people.no'),
          },
        ],
  invalid: { access_days: accessDaysInvalid },
};

/** The names of a text: one per line, or separated by commas or spaces; small letters, as the server wants them. */
export function namesOf(text: string): string[] {
  return text
    .toLowerCase()
    .split(/[\s,]/)
    .filter((name) => name !== '');
}

export const reservedNames: SettingsGroup<ReservedNames, { names: string }> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/reserved-names'),
    put: (client, body, params) => client.PUT('/api/v1/settings/reserved-names', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/reserved-names', { params }),
    parse: ({ names }) => (Array.isArray(names) ? { names: names.map(String) } : undefined),
  },
  defaults: { names: [] },
  toDraft: (value) => ({ names: (value?.names ?? []).join('\n') }),
  check: () => ({}),
  toValue: ({ names }) => ({ names: namesOf(names) }),
  describe: (value) => [
    {
      label: 'admin.names.list',
      text:
        value === undefined || value.names.length === 0 ? t('admin.none') : value.names.join(', '),
    },
  ],
  invalid: {
    names: (places) =>
      places.length === 0
        ? t('admin.names.tooMany')
        : t('admin.names.invalid', { places: places.join(', ') }),
  },
};

export const MAX_TOKEN_DAYS = 365;

export const tokenLimits: SettingsGroup<TokenLimits, { admin_max_days: string }> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/tokens'),
    put: (client, body, params) => client.PUT('/api/v1/settings/tokens', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/tokens', { params }),
    parse: ({ admin_max_days: days }) =>
      typeof days === 'number' ? { admin_max_days: days } : undefined,
  },
  defaults: { admin_max_days: 90 },
  toDraft: (value) => ({ admin_max_days: String(value?.admin_max_days ?? 90) }),
  check: (draft) => {
    const number = wholeNumber(draft.admin_max_days);
    return number >= 1 && number <= MAX_TOKEN_DAYS ? {} : { admin_max_days: daysInvalid };
  },
  toValue: (draft) => ({ admin_max_days: wholeNumber(draft.admin_max_days) }),
  describe: (value) =>
    value === undefined
      ? []
      : [
          {
            label: 'admin.tokens.days',
            text: t('admin.tokens.daysText', { count: value.admin_max_days }),
          },
        ],
  invalid: { admin_max_days: daysInvalid },
};

function daysInvalid(): string {
  return t('admin.tokens.invalid', { max: MAX_TOKEN_DAYS });
}

const MAX_SITES = 100_000;

type Quota = keyof Quotas;

/** One of the limits, with what applies when nobody has set it. */
export interface QuotaField {
  readonly name: Quota;
  readonly start: number;
  readonly max: number;
  readonly label: AdminKey;
  readonly hint: AdminKey;
  readonly text: AdminKey;
}

/** The limits, in the order of the form. */
export const QUOTAS: readonly QuotaField[] = [
  {
    name: 'sites_per_account',
    start: 100,
    max: MAX_SITES,
    label: 'admin.quotas.sites',
    hint: 'admin.quotas.hint',
    text: 'admin.quotas.sitesText',
  },
  {
    name: 'storage_megabytes',
    start: 5_000,
    max: 100_000_000,
    label: 'admin.quotas.storage',
    hint: 'admin.quotas.storageHint',
    text: 'admin.quotas.megabytes',
  },
  {
    name: 'site_megabytes',
    start: 200,
    max: 100_000,
    label: 'admin.quotas.siteSize',
    hint: 'admin.quotas.siteSizeHint',
    text: 'admin.quotas.megabytes',
  },
  {
    name: 'site_files',
    start: 5_000,
    max: 100_000,
    label: 'admin.quotas.files',
    hint: 'admin.quotas.filesHint',
    text: 'admin.quotas.filesText',
  },
  {
    name: 'site_folders',
    start: 5_000,
    max: 100_000,
    label: 'admin.quotas.folders',
    hint: 'admin.quotas.foldersHint',
    text: 'admin.quotas.foldersText',
  },
];

/** What `of` gives for each limit. */
function eachQuota<Value>(of: (field: QuotaField) => Value): Record<Quota, Value> {
  return Object.fromEntries(QUOTAS.map((field) => [field.name, of(field)])) as Record<Quota, Value>;
}

const quotaInvalid = eachQuota(
  ({ max }) =>
    () =>
      t('admin.quotas.invalid', { max }),
);

export const quotas: SettingsGroup<Quotas, Record<Quota, string>> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/quotas'),
    put: (client, body, params) => client.PUT('/api/v1/settings/quotas', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/quotas', { params }),
    parse: (document) =>
      QUOTAS.every(({ name }) => typeof document[name] === 'number')
        ? eachQuota(({ name }) => document[name] as number)
        : undefined,
  },
  defaults: eachQuota(({ start }) => start),
  toDraft: (value) => eachQuota(({ name, start }) => String(value?.[name] ?? start)),
  check: (draft) =>
    Object.fromEntries(
      QUOTAS.filter(({ name, max }) => {
        const number = wholeNumber(draft[name]);
        return !(number >= 1 && number <= max);
      }).map(({ name }) => [name, quotaInvalid[name]]),
    ),
  toValue: (draft) => eachQuota(({ name }) => wholeNumber(draft[name])),
  describe: (value) =>
    value === undefined
      ? []
      : QUOTAS.map(({ name, label, text }) => ({ label, text: t(text, { count: value[name] }) })),
  invalid: quotaInvalid,
};

export const LIFETIMES = [
  '1h',
  '1d',
  '7d',
  '30d',
  'permanent',
] as const satisfies readonly Lifetimes['default_lifetime'][];

const LIFETIME_TEXTS: Readonly<Record<Lifetimes['default_lifetime'], AdminKey>> = {
  '1h': 'admin.lifetimes.hour',
  '1d': 'admin.lifetimes.day',
  '7d': 'admin.lifetimes.week',
  '30d': 'admin.lifetimes.month',
  permanent: 'admin.lifetimes.permanent',
};

export function lifetimeText(lifetime: Lifetimes['default_lifetime']): string {
  return t(LIFETIME_TEXTS[lifetime]);
}

/** The smallest and the largest number of days. The latest end is never before the longest lifetime with a name. */
export const DAYS = {
  max_days: { min: 30, max: 3650 },
  grace_days: { min: 1, max: 90 },
} as const;

const lifetimesInvalid = {
  max_days: (): string => t('admin.lifetimes.invalid', DAYS.max_days),
  grace_days: (): string => t('admin.lifetimes.invalid', DAYS.grace_days),
};

export const lifetimes: SettingsGroup<
  Lifetimes,
  { default_lifetime: string; max_days: string; grace_days: string }
> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/lifetimes'),
    put: (client, body, params) => client.PUT('/api/v1/settings/lifetimes', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/lifetimes', { params }),
    parse: ({ default_lifetime: lifetime, max_days: most, grace_days: grace }) => {
      const known = LIFETIMES.find((one) => one === lifetime);
      return known === undefined || typeof most !== 'number' || typeof grace !== 'number'
        ? undefined
        : { default_lifetime: known, max_days: most, grace_days: grace };
    },
  },
  defaults: { default_lifetime: '30d', max_days: 365, grace_days: 7 },
  toDraft: (value) => ({
    default_lifetime: value?.default_lifetime ?? '30d',
    max_days: String(value?.max_days ?? 365),
    grace_days: String(value?.grace_days ?? 7),
  }),
  check: (draft) =>
    Object.fromEntries(
      (['max_days', 'grace_days'] as const)
        .filter((name) => {
          const number = wholeNumber(draft[name]);
          return !(number >= DAYS[name].min && number <= DAYS[name].max);
        })
        .map((name) => [name, lifetimesInvalid[name]]),
    ),
  toValue: (draft) => ({
    default_lifetime: draft.default_lifetime as Lifetimes['default_lifetime'],
    max_days: wholeNumber(draft.max_days),
    grace_days: wholeNumber(draft.grace_days),
  }),
  describe: (value) =>
    value === undefined
      ? []
      : [
          { label: 'admin.lifetimes.first', text: lifetimeText(value.default_lifetime) },
          {
            label: 'admin.lifetimes.latest',
            text: t('admin.lifetimes.days', { count: value.max_days }),
          },
          {
            label: 'admin.lifetimes.grace',
            text: t('admin.lifetimes.days', { count: value.grace_days }),
          },
        ],
  invalid: lifetimesInvalid,
};

/** The sizes of a text when nobody has set them. */
const USUAL_TEXT = { max_files: 50, file_kilobytes: 1000, text_kilobytes: 2000 } as const;

/** The largest number of each size; the smallest is 1. Above the usual ones the server needs more memory (ADR 0067). */
export const TEXT_SIZES = {
  max_files: 200,
  file_kilobytes: 10_000,
  text_kilobytes: 10_000,
} as const;

type TextSize = keyof typeof TEXT_SIZES;
const TEXT_SIZE_NAMES = ['max_files', 'file_kilobytes', 'text_kilobytes'] as const;

const textsInvalid: Readonly<Record<TextSize, () => string>> = {
  max_files: () => t('admin.texts.invalid', { max: TEXT_SIZES.max_files }),
  file_kilobytes: () => t('admin.texts.invalid', { max: TEXT_SIZES.file_kilobytes }),
  text_kilobytes: () => t('admin.texts.invalid', { max: TEXT_SIZES.text_kilobytes }),
};

export const texts: SettingsGroup<TextSettings, Record<TextSize, string> & { pictures: boolean }> =
  {
    api: {
      get: (client) => client.GET('/api/v1/settings/texts'),
      put: (client, body, params) => client.PUT('/api/v1/settings/texts', { body, params }),
      remove: (client, params) => client.DELETE('/api/v1/settings/texts', { params }),
      parse: ({ max_files: files, file_kilobytes: file, text_kilobytes: text, pictures }) =>
        typeof files !== 'number' ||
        typeof file !== 'number' ||
        typeof text !== 'number' ||
        typeof pictures !== 'boolean'
          ? undefined
          : { max_files: files, file_kilobytes: file, text_kilobytes: text, pictures },
    },
    defaults: { ...USUAL_TEXT, pictures: true },
    toDraft: (value) => ({
      max_files: String(value?.max_files ?? USUAL_TEXT.max_files),
      file_kilobytes: String(value?.file_kilobytes ?? USUAL_TEXT.file_kilobytes),
      text_kilobytes: String(value?.text_kilobytes ?? USUAL_TEXT.text_kilobytes),
      pictures: value?.pictures ?? true,
    }),
    check: (draft) =>
      Object.fromEntries(
        TEXT_SIZE_NAMES.filter((name) => {
          const number = wholeNumber(draft[name]);
          return !(number >= 1 && number <= TEXT_SIZES[name]);
        }).map((name) => [name, textsInvalid[name]]),
      ),
    toValue: (draft) => ({
      max_files: wholeNumber(draft.max_files),
      file_kilobytes: wholeNumber(draft.file_kilobytes),
      text_kilobytes: wholeNumber(draft.text_kilobytes),
      pictures: draft.pictures,
    }),
    describe: (value) =>
      value === undefined
        ? []
        : [
            {
              label: 'admin.texts.files',
              text: t('admin.quotas.filesText', { count: value.max_files }),
            },
            {
              label: 'admin.texts.fileSize',
              text: t('admin.texts.kilobytes', { count: value.file_kilobytes }),
            },
            {
              label: 'admin.texts.textSize',
              text: t('admin.texts.kilobytes', { count: value.text_kilobytes }),
            },
            {
              label: 'admin.texts.pictures',
              text: t(value.pictures ? 'admin.texts.allowed' : 'admin.texts.forbidden'),
            },
          ],
    invalid: textsInvalid,
  };

/** The bounds of the numbers for archives. */
export const ARCHIVE_BOUNDS = {
  ratio: { min: 20, max: 1000 },
  at_once: { min: 1, max: 16 },
  at_once_per_account: { min: 1, max: 4 },
} as const;

type ArchiveNumber = keyof typeof ARCHIVE_BOUNDS;
const ARCHIVE_NUMBERS = ['ratio', 'at_once', 'at_once_per_account'] as const;

const archivesInvalid: Readonly<Record<ArchiveNumber, () => string>> = {
  ratio: () => t('admin.archives.invalid', ARCHIVE_BOUNDS.ratio),
  at_once: () => t('admin.archives.invalid', ARCHIVE_BOUNDS.at_once),
  // The server has one more reason, and both are said together.
  at_once_per_account: () => t('admin.archives.invalidOwn', ARCHIVE_BOUNDS.at_once_per_account),
};

export const archives: SettingsGroup<ArchiveSettings, Record<ArchiveNumber, string>> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/archives'),
    put: (client, body, params) => client.PUT('/api/v1/settings/archives', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/archives', { params }),
    parse: ({ ratio, at_once: all, at_once_per_account: own }) =>
      typeof ratio !== 'number' || typeof all !== 'number' || typeof own !== 'number'
        ? undefined
        : { ratio, at_once: all, at_once_per_account: own },
  },
  defaults: { ratio: 100, at_once: 8, at_once_per_account: 1 },
  toDraft: (value) => ({
    ratio: String(value?.ratio ?? 100),
    at_once: String(value?.at_once ?? 8),
    at_once_per_account: String(value?.at_once_per_account ?? 1),
  }),
  check: (draft) => {
    const outside = (name: ArchiveNumber): boolean => {
      const number = wholeNumber(draft[name]);
      return !(number >= ARCHIVE_BOUNDS[name].min && number <= ARCHIVE_BOUNDS[name].max);
    };
    // A number for all that is wrong itself is no reason to blame the one for an account.
    const moreThanAll =
      !outside('at_once') && wholeNumber(draft.at_once_per_account) > wholeNumber(draft.at_once);
    return Object.fromEntries(
      ARCHIVE_NUMBERS.filter(
        (name) => outside(name) || (name === 'at_once_per_account' && moreThanAll),
      ).map((name) => [name, archivesInvalid[name]]),
    );
  },
  toValue: (draft) => ({
    ratio: wholeNumber(draft.ratio),
    at_once: wholeNumber(draft.at_once),
    at_once_per_account: wholeNumber(draft.at_once_per_account),
  }),
  describe: (value) =>
    value === undefined
      ? []
      : [
          {
            label: 'admin.archives.ratio',
            text: t('admin.archives.times', { count: value.ratio }),
          },
          {
            label: 'admin.archives.atOnce',
            text: t('admin.archives.count', { count: value.at_once }),
          },
          {
            label: 'admin.archives.ownAtOnce',
            text: t('admin.archives.count', { count: value.at_once_per_account }),
          },
        ],
  invalid: archivesInvalid,
};

/** One limit of a group that has only such numbers: 1 at least, `max` at most, `start` when nobody set one. */
export interface LimitField<Name extends string> {
  readonly name: Name;
  readonly start: number;
  readonly max: number;
  readonly label: AdminKey;
  readonly hint: AdminKey;
  readonly text: AdminKey;
}

/** A settings group that has only such numbers. */
function limitsGroup<Name extends string>(
  limits: readonly LimitField<Name>[],
  requests: Omit<SettingsGroup<Record<Name, number>, Record<Name, string>>['api'], 'parse'>,
): SettingsGroup<Record<Name, number>, Record<Name, string>> {
  /** What `of` gives for each limit. */
  const each = <Value>(of: (field: LimitField<Name>) => Value): Record<Name, Value> =>
    Object.fromEntries(limits.map((field) => [field.name, of(field)])) as Record<Name, Value>;
  const invalid = each(
    ({ max }) =>
      () =>
        t('admin.quotas.invalid', { max }),
  );
  return {
    api: {
      ...requests,
      parse: (document) =>
        limits.every(({ name }) => typeof document[name] === 'number')
          ? each(({ name }) => document[name] as number)
          : undefined,
    },
    defaults: each(({ start }) => start),
    toDraft: (value) => each(({ name, start }) => String(value?.[name] ?? start)),
    check: (draft) =>
      Object.fromEntries(
        limits
          .filter(({ name, max }) => {
            const number = wholeNumber(draft[name]);
            return !(number >= 1 && number <= max);
          })
          .map(({ name }) => [name, invalid[name]]),
      ),
    toValue: (draft) => each(({ name }) => wholeNumber(draft[name])),
    describe: (value) =>
      value === undefined
        ? []
        : limits.map(({ name, label, text }) => ({ label, text: t(text, { count: value[name] }) })),
    invalid,
  };
}

/** One limit of the sites without an account (ADR 0083). */
export type AnonymousField = LimitField<keyof AnonymousSites>;

export const ANONYMOUS_LIMITS: readonly AnonymousField[] = [
  {
    name: 'max_days',
    start: 30,
    max: 365,
    label: 'admin.anonymous.days',
    hint: 'admin.anonymous.daysHint',
    text: 'admin.lifetimes.days',
  },
  {
    name: 'site_megabytes',
    start: 10,
    max: 1000,
    label: 'admin.quotas.siteSize',
    hint: 'admin.quotas.siteSizeHint',
    text: 'admin.quotas.megabytes',
  },
  {
    name: 'site_files',
    start: 100,
    max: 10_000,
    label: 'admin.quotas.files',
    hint: 'admin.quotas.filesHint',
    text: 'admin.quotas.filesText',
  },
  {
    name: 'site_folders',
    start: 100,
    max: 10_000,
    label: 'admin.quotas.folders',
    hint: 'admin.quotas.foldersHint',
    text: 'admin.quotas.foldersText',
  },
  {
    name: 'sites',
    start: 100,
    max: 10_000,
    label: 'admin.anonymous.sites',
    hint: 'admin.anonymous.sitesHint',
    text: 'admin.quotas.sitesText',
  },
  {
    name: 'storage_megabytes',
    start: 1000,
    max: 1_000_000,
    label: 'admin.anonymous.storage',
    hint: 'admin.anonymous.storageHint',
    text: 'admin.quotas.megabytes',
  },
];

export const anonymousSites = limitsGroup<keyof AnonymousSites>(ANONYMOUS_LIMITS, {
  get: (client) => client.GET('/api/v1/settings/anonymous-sites'),
  put: (client, body, params) => client.PUT('/api/v1/settings/anonymous-sites', { body, params }),
  remove: (client, params) => client.DELETE('/api/v1/settings/anonymous-sites', { params }),
});

/** The most entries of one kind on the blocklist (ADR 0084). */
export type BlocklistField = LimitField<keyof BlocklistLimits>;

export const BLOCKLIST_LIMITS: readonly BlocklistField[] = [
  {
    name: 'hashes',
    start: 10_000,
    max: 100_000,
    label: 'admin.blocklist.hashes',
    hint: 'admin.blocklist.hashesHint',
    text: 'admin.quotas.filesText',
  },
  {
    name: 'paths',
    start: 100,
    max: 1000,
    label: 'admin.blocklist.paths',
    hint: 'admin.blocklist.pathsHint',
    text: 'admin.blocklist.pathsText',
  },
  {
    name: 'texts',
    start: 50,
    max: 200,
    label: 'admin.blocklist.texts',
    hint: 'admin.blocklist.textsHint',
    text: 'admin.blocklist.textsText',
  },
];

export const blocklistLimits = limitsGroup<keyof BlocklistLimits>(BLOCKLIST_LIMITS, {
  get: (client) => client.GET('/api/v1/settings/blocklist'),
  put: (client, body, params) => client.PUT('/api/v1/settings/blocklist', { body, params }),
  remove: (client, params) => client.DELETE('/api/v1/settings/blocklist', { params }),
});

/** A number typed into a field; `NaN` for anything but digits. */
export function wholeNumber(text: string): number {
  const digits = text.trim();
  return /^\d+$/.test(digits) ? Number(digits) : Number.NaN;
}

export const SEASONS: readonly Appearance['season'][] = ['auto', 'off', ...SEASON_SETS];

/** The name of a choice; those of the sets are kern's, in the language of the page. */
export function seasonText(season: Appearance['season']): string {
  if (season === 'auto') {
    return t('admin.season.auto');
  }
  if (season === 'off') {
    return t('admin.season.off');
  }
  return (i18n.locale === 'de' ? kernDe : kernEn).themeToggle.seasons[season];
}

export const appearance: SettingsGroup<Appearance, { season: string }> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/appearance'),
    put: (client, body, params) => client.PUT('/api/v1/settings/appearance', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/appearance', { params }),
    parse: ({ season }) => (isSeasonChoice(season) ? { season } : undefined),
  },
  defaults: { season: 'auto' },
  toDraft: (value) => ({ season: value?.season ?? 'auto' }),
  check: () => ({}),
  toValue: ({ season }) => ({ season: season as Appearance['season'] }),
  describe: (value) =>
    value === undefined ? [] : [{ label: 'admin.season.choice', text: seasonText(value.season) }],
  invalid: {},
};
