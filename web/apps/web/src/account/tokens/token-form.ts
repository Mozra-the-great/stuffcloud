import { i18n } from '../../i18n/index.ts';
import { t, type TokensKey } from '../../i18n/pages/tokens.ts';
import type { FieldErrors } from '../desk/lists.ts';
import {
  AREAS,
  DEFAULT_DAYS,
  expiryOf,
  isTokenName,
  ROLE_AREAS,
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

export const AREA_TEXTS: Readonly<Record<Area, TokensKey>> = {
  sites: 'token.area.sites',
  account: 'token.area.account',
  tokens: 'token.area.tokens',
  'admin:zones': 'token.area.zones',
  'admin:users': 'token.area.users',
  'admin:settings': 'token.area.settings',
  'admin:blocklist': 'token.area.blocklist',
  'admin:tokens': 'token.area.allTokens',
  'admin:audit': 'token.area.audit',
  moderation: 'token.area.moderation',
};

/** What it means in practice, where the name of the area leaves a question. */
export const AREA_HINTS: Readonly<Partial<Record<Area, TokensKey>>> = {
  sites: 'token.hint.sites',
  account: 'token.hint.account',
  tokens: 'token.hint.tokens',
  'admin:users': 'token.hint.users',
  'admin:settings': 'token.hint.settings',
  'admin:tokens': 'token.hint.allTokens',
};

/** The area of a scope and whether it is for changing; `undefined` for one this app does not know. */
function partsOf(scope: string): { readonly area: Area; readonly write: boolean } | undefined {
  const area = AREAS.find((one) => scope === `${one}:read` || scope === `${one}:write`);
  return area === undefined ? undefined : { area, write: scope.endsWith(':write') };
}

/** What scopes allow, in words; one that this app does not know stays as it is. */
export function rightsText(scopes: readonly string[]): string {
  return scopes
    .map((scope) => {
      const parts = partsOf(scope);
      return parts === undefined
        ? scope
        : t(parts.write ? 'token.mayWrite' : 'token.mayRead', { area: t(AREA_TEXTS[parts.area]) });
    })
    .join(', ');
}

/** The areas the form offers: those of the role, where it is known, and those the token has already. */
export function areasOf(
  role: keyof typeof ROLE_AREAS | undefined,
  token?: ApiToken,
): readonly Area[] {
  const has = (area: Area): boolean =>
    token?.scopes.some((scope) => partsOf(scope)?.area === area) === true;
  return AREAS.filter((area) => role === undefined || ROLE_AREAS[role].includes(area) || has(area));
}

/** When a token ends, or was used. */
export function endText(date: Date | undefined): string {
  return date === undefined
    ? t('token.never')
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
    const parts = partsOf(scope);
    if (parts === undefined) {
      unknown.push(scope);
    } else {
      fields.levels[parts.area] = parts.write ? 'write' : 'read';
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
    ...(isTokenName(fields.name) ? {} : { name: (): string => t('token.nameInvalid') }),
    ...(fields.expiry === 'new' && expiryOf(fields.days, new Date(0)) === false
      ? { expires_at: (): string => t('token.daysInvalid') }
      : {}),
    ...(scopesOf(fields).length === 0
      ? { [AREAS[0]]: (): string => t('token.scopesMissing') }
      : {}),
    ...(same ? { [AREAS[0]]: (): string => t('token.same') } : {}),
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
      errors[name] = (): string => t('token.daysRefused');
    } else if (area !== undefined) {
      errors[area] = (): string => t('token.scopeRefused');
    } else {
      return undefined;
    }
  }
  return wrong.size === 0 ? undefined : errors;
}
