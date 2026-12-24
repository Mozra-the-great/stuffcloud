import type { components } from '@stuffcloud/api-client';
import { every } from '../account/desk/lists.ts';
import { t, type AdminKey } from '../i18n/pages/admin.ts';
import type { FieldErrors, SettingsGroup } from './groups.ts';
import {
  isWrongRef,
  readSecret,
  refOf,
  SECRET_PREFIX,
  secretFrom,
  secretOf,
  type SecretField,
  type SecretFrom,
} from './secret-field.ts';
import { storedSecret, type StoredSecret } from './secrets.ts';

/** The settings group `oidc`: the provider of single sign-on (#36, ADR 0043), with the client secret as a secret field. */

type Oidc = components['schemas']['Oidc'];
type GroupRole = components['schemas']['GroupRole'];
type Role = components['schemas']['Role'];

export type Provisioning = Oidc['provisioning'];

export const PROVISIONINGS = ['linked-only', 'create'] as const satisfies readonly Provisioning[];

const PROVISIONING_TEXTS: Readonly<Record<Provisioning, AdminKey>> = {
  'linked-only': 'admin.sso.linkedOnly',
  create: 'admin.sso.create',
};

/** The roles, highest first: in this order their groups are in the form and are sent. */
export const ROLES = ['admin', 'moderator', 'user'] as const satisfies readonly Role[];

export const ROLE_TEXTS: Readonly<Record<Role, AdminKey>> = {
  admin: 'admin.sso.admins',
  moderator: 'admin.sso.moderators',
  user: 'admin.sso.users',
};

/** The group as the server has it: the secret is never in it, only that there is one. */
export interface OidcState extends Required<Oidc> {
  readonly client_secret: SecretField | null;
  readonly groups_claim: string | null;
  /** What is known about the stored secret. */
  readonly secret: StoredSecret | undefined;
}

export interface OidcDraft {
  name: string;
  issuer: string;
  clientId: string;
  secretFrom: string;
  ref: string;
  /** The secret while it is typed: it lives in the form only, and goes with it. */
  value: string;
  /** Separated by spaces, as the protocol has them. */
  scopes: string;
  provisioning: string;
  claim: string;
  /** The groups that give a role, one per line. */
  readonly groups: Record<Role, string>;
  readonly secret: StoredSecret | undefined;
}

function groupRole(entry: Readonly<Record<string, unknown>>): GroupRole | undefined {
  const role = ROLES.find((one) => one === entry['role']);
  return typeof entry['group'] === 'string' && role !== undefined
    ? { group: entry['group'], role }
    : undefined;
}

function parse(data: Readonly<Record<string, unknown>>): OidcState | undefined {
  const { name, issuer, client_id: clientId, scopes, groups_claim: claim } = data;
  const provisioning = PROVISIONINGS.find((one) => one === data['provisioning']);
  const secret = readSecret(data['client_secret']);
  const roles = every(data['roles'], groupRole);
  if (
    typeof name !== 'string' ||
    typeof issuer !== 'string' ||
    typeof clientId !== 'string' ||
    !Array.isArray(scopes) ||
    provisioning === undefined ||
    secret === undefined ||
    roles === undefined
  ) {
    return undefined;
  }
  return {
    name,
    issuer,
    client_id: clientId,
    client_secret: secret,
    scopes: scopes.map(String),
    provisioning,
    groups_claim: typeof claim === 'string' ? claim : null,
    roles: [...roles],
    secret: storedSecret(data, 'client_secret'),
  };
}

function groupsWith(role: Role, roles: readonly GroupRole[]): readonly string[] {
  return roles.filter((one) => one.role === role).map(({ group }) => group);
}

function toDraft(value: OidcState | undefined): OidcDraft {
  const secret = value?.client_secret ?? null;
  const lines = (role: Role): string =>
    value === undefined ? '' : groupsWith(role, value.roles).join('\n');
  return {
    name: value?.name ?? '',
    issuer: value?.issuer ?? '',
    clientId: value?.client_id ?? '',
    // A new provider usually has a secret, and this is the place to type it.
    secretFrom: value === undefined ? 'value' : secretFrom(secret),
    ref: refOf(secret),
    value: '',
    scopes: (value?.scopes ?? ['profile', 'email']).join(' '),
    provisioning: value?.provisioning ?? 'linked-only',
    claim: value?.groups_claim ?? '',
    groups: { admin: lines('admin'), moderator: lines('moderator'), user: lines('user') },
    secret: value?.secret,
  };
}

/** The parts of a text, without the empty ones. */
function parts(text: string, separator: RegExp): string[] {
  return text
    .split(separator)
    .map((part) => part.trim())
    .filter((part) => part !== '');
}

function toValue(draft: OidcDraft): OidcState {
  const claim = draft.claim.trim();
  return {
    name: draft.name.trim(),
    issuer: draft.issuer.trim(),
    client_id: draft.clientId.trim(),
    client_secret: secretOf(draft.secretFrom as SecretFrom, draft),
    scopes: parts(draft.scopes, /\s/),
    provisioning: draft.provisioning as Provisioning,
    groups_claim: claim === '' ? null : claim,
    // The name of a group can have spaces and commas in it, never a line break.
    roles: ROLES.flatMap((role) =>
      parts(draft.groups[role], /\n/).map((group) => ({ group, role })),
    ),
    secret: draft.secret,
  };
}

const INVALID = {
  name: () => t('admin.sso.nameInvalid'),
  issuer: () => t('admin.sso.issuerInvalid'),
  client_id: () => t('admin.sso.clientIdInvalid'),
  client_secret: () => t('admin.sso.secretInvalid'),
  'client_secret/ref': () => t('admin.smtp.refInvalid', { prefix: SECRET_PREFIX }),
  'client_secret/value': () => t('admin.sso.valueInvalid'),
  scopes: () => t('admin.sso.scopesInvalid'),
  provisioning: () => t('admin.sso.provisioningInvalid'),
  groups_claim: () => t('admin.sso.claimInvalid'),
  roles: (places: readonly number[]) =>
    places.length === 0
      ? t('admin.sso.rolesMissing')
      : t('admin.sso.rolesInvalid', { places: places.join(', ') }),
} as const;

/** What is plainly missing; the server knows the rules. */
function check(draft: OidcDraft): FieldErrors {
  const value = toValue(draft);
  const kind = secretFrom(value.client_secret);
  const mapped = value.roles.length > 0;
  const wrong: Readonly<Record<string, boolean>> = {
    name: value.name === '',
    issuer: !/^https?:\/\//.test(value.issuer),
    client_id: value.client_id === '',
    'client_secret/ref': isWrongRef(kind, draft.ref),
    'client_secret/value': kind === 'value' && draft.value === '',
    groups_claim: mapped && value.groups_claim === null,
    roles: !mapped && value.groups_claim !== null,
  };
  return Object.fromEntries(
    Object.entries(INVALID)
      .filter(([name]) => wrong[name] === true)
      .map(([name, text]) => [name, () => text([])]),
  );
}

/** The secret in words: what it comes from, never what it is. */
function secretText(secret: SecretField): string {
  if ('ref' in secret) {
    return t('admin.smtp.refText', { name: secret.ref });
  }
  const stored = 'stored' in secret;
  return t(stored ? 'admin.sso.storedText' : 'admin.sso.valueText');
}

export const oidc: SettingsGroup<OidcState, OidcDraft> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/oidc'),
    put: (
      client,
      { name, issuer, client_id, client_secret, scopes, provisioning, groups_claim, roles },
      params,
    ) =>
      client.PUT('/api/v1/settings/oidc', {
        body: { name, issuer, client_id, client_secret, scopes, provisioning, groups_claim, roles },
        params,
      }),
    remove: (client, params) => client.DELETE('/api/v1/settings/oidc', { params }),
    parse,
  },
  defaults: undefined,
  toDraft,
  check,
  toValue,
  describe: (value) => {
    if (value === undefined) {
      return [];
    }
    const { client_secret: secret, groups_claim: claim } = value;
    return [
      { label: 'admin.sso.name', text: value.name },
      { label: 'admin.sso.issuer', text: value.issuer },
      { label: 'admin.sso.clientId', text: value.client_id },
      {
        label: 'admin.sso.secret',
        text: secret === null ? t('admin.sso.noSecret') : secretText(secret),
      },
      { label: 'admin.sso.scopes', text: ['openid', ...value.scopes].join(' ') },
      { label: 'admin.sso.provisioning', text: t(PROVISIONING_TEXTS[value.provisioning]) },
      ...(claim === null ? [] : [{ label: 'admin.sso.claim' as const, text: claim }]),
      ...ROLES.flatMap((role) => {
        const groups = groupsWith(role, value.roles);
        return groups.length === 0 ? [] : [{ label: ROLE_TEXTS[role], text: groups.join(', ') }];
      }),
    ];
  },
  invalid: INVALID,
  takesLogins: true,
  asksFirst: {
    when: (before, after) => before.issuer !== after.issuer,
    title: 'admin.sso.askIssuer',
    what: 'admin.sso.askIssuerWhat',
  },
  secret: {
    field: 'client_secret',
    texts: {
      'secrets-not-configured': 'admin.sso.noKey',
      'secret-needs-reentry': 'admin.sso.reentry',
    },
  },
};

/**
 * Whether the groups give roles and none gives the one of an admin: then every admin who signs in through the
 * provider loses it, except the last usable one (ADR 0043).
 */
export function mapsNoAdmin(draft: OidcDraft): boolean {
  const { roles } = toValue(draft);
  return roles.length > 0 && !roles.some(({ role }) => role === 'admin');
}

export function provisioningText(provisioning: Provisioning): string {
  return t(PROVISIONING_TEXTS[provisioning]);
}
