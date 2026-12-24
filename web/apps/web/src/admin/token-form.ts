import { i18n } from '../i18n/index.ts';
import { t, type AdminKey } from '../i18n/pages/admin.ts';
import type { FieldErrors } from './groups.ts';
import {
  AREAS,
  DEFAULT_DAYS,
  expiryOf,
  isTokenName,
  sameScopes,
  type ApiToken,
  type Area,
  type TokenDraft,
} from './tokens.ts';

/** The form of a new API token, or of one that is changed: what is typed into it, and what of it the server does not take. */

type Level = '' | 'read' | 'write';

export interface TokenFields {
  name: string;
  /** How many days it lives; empty: for ever. */
  days: string;
  levels: Record<Area, Level>;
  /** Whether a token that is changed ends as before; `days` counts only without it. */
  expiry: 'keep' | 'new';
  /** Rights of a token that is changed which this page does not know: they stay. */
  readonly unknown: readonly string[];
}

export const AREA_TEXTS: Readonly<Record<Area, AdminKey>> = {
  sites: 'admin.token.area.sites',
  account: 'admin.token.area.account',
  tokens: 'admin.token.area.tokens',
  'admin:zones': 'admin.token.area.zones',
  'admin:users': 'admin.token.area.users',
  'admin:settings': 'admin.token.area.settings',
  'admin:blocklist': 'admin.token.area.blocklist',
  'admin:tokens': 'admin.token.area.allTokens',
  'admin:audit': 'admin.token.area.audit',
  moderation: 'admin.token.area.moderation',
};

/** When a token ends, or was used. */
export function endText(date: Date | undefined): string {
  return date === undefined
    ? t('admin.token.never')
    : i18n.date(date, { dateStyle: 'medium', timeStyle: 'short' });
}

export function emptyFields(): TokenFields {
  return {
    name: '',
    days: String(DEFAULT_DAYS),
    levels: {
      sites: '',
      account: '',
      tokens: '',
      'admin:zones': '',
      'admin:users': '',
      'admin:settings': '',
      'admin:blocklist': '',
      'admin:tokens': '',
      'admin:audit': '',
      moderation: '',
    },
    expiry: 'new',
    unknown: [],
  };
}

/** The form for a token that is there: what it may do, and that it ends as before. */
export function fieldsOf({ name, scopes }: ApiToken): TokenFields {
  const fields = emptyFields();
  const unknown: string[] = [];
  for (const scope of scopes) {
    const area = AREAS.find((one) => scope === `${one}:read` || scope === `${one}:write`);
    if (area === undefined) {
      unknown.push(scope);
    } else {
      fields.levels[area] = scope.endsWith(':write') ? 'write' : 'read';
    }
  }
  return { ...fields, name, expiry: 'keep', unknown };
}

const chosen = ({ levels }: TokenFields): readonly Area[] =>
  AREAS.filter((area) => levels[area] !== '');

/** The scopes of the form, in the order of its fields. */
export function scopesOf(fields: TokenFields): readonly string[] {
  return [...chosen(fields).map((area) => `${area}:${fields.levels[area]}`), ...fields.unknown];
}

/** What the form makes of a token that is there. */
export function changeOf(
  fields: TokenFields,
  token: ApiToken,
  now: Date,
): Omit<TokenDraft, 'name'> {
  const expires = fields.expiry === 'keep' ? token.expires : expiryOf(fields.days, now);
  return { scopes: scopesOf(fields), expires: expires === false ? undefined : expires };
}

/** What can be said before asking the server; the first wrong field comes first. `token`: the one that is changed. */
export function checkForm(fields: TokenFields, token?: ApiToken): FieldErrors {
  const same =
    token !== undefined && fields.expiry === 'keep' && sameScopes(scopesOf(fields), token.scopes);
  return {
    ...(isTokenName(fields.name) ? {} : { name: (): string => t('admin.token.nameInvalid') }),
    ...(fields.expiry === 'new' && expiryOf(fields.days, new Date(0)) === false
      ? { expires_at: (): string => t('admin.token.daysInvalid') }
      : {}),
    ...(scopesOf(fields).length === 0
      ? { [AREAS[0]]: (): string => t('admin.token.scopesMissing') }
      : {}),
    ...(same ? { [AREAS[0]]: (): string => t('admin.token.same') } : {}),
  };
}

/** The fields a `422` names; `undefined` when one is none of this form. A scope is named by its place in the list. */
export function formErrors(
  fields: TokenFields,
  wrong: ReadonlyMap<string, string>,
): FieldErrors | undefined {
  const sent = chosen(fields);
  const errors: Record<string, () => string> = {};
  for (const pointer of wrong.keys()) {
    const [name, place] = pointer.split('/');
    const area = name === 'scopes' ? sent[Number(place ?? 0)] : undefined;
    if (name === 'expires_at') {
      errors[name] = (): string => t('admin.token.daysRefused');
    } else if (area !== undefined) {
      errors[area] = (): string => t('admin.token.scopeRefused');
    } else {
      return undefined;
    }
  }
  return wrong.size === 0 ? undefined : errors;
}
