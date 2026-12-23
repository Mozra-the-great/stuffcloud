import { t, type AdminKey } from '../i18n/pages/admin.ts';
import type { FieldErrors } from './groups.ts';
import { AREAS, DEFAULT_DAYS, expiryOf, isTokenName, type Area } from './tokens.ts';

/** The form of a new API token: what is typed into it, and what of it the server does not take. */

type Level = '' | 'read' | 'write';

export interface TokenFields {
  name: string;
  /** How many days it lives; empty: for ever. */
  days: string;
  levels: Record<Area, Level>;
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
  };
}

const chosen = ({ levels }: TokenFields): readonly Area[] =>
  AREAS.filter((area) => levels[area] !== '');

/** The scopes of the form, in the order of its fields. */
export function scopesOf(fields: TokenFields): readonly string[] {
  return chosen(fields).map((area) => `${area}:${fields.levels[area]}`);
}

/** What can be said before asking the server; the first wrong field comes first. */
export function checkForm(fields: TokenFields): FieldErrors {
  return {
    ...(isTokenName(fields.name) ? {} : { name: (): string => t('admin.token.nameInvalid') }),
    ...(expiryOf(fields.days, new Date(0)) === false
      ? { expires_at: (): string => t('admin.token.daysInvalid') }
      : {}),
    ...(chosen(fields).length === 0
      ? { [AREAS[0]]: (): string => t('admin.token.scopesMissing') }
      : {}),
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
