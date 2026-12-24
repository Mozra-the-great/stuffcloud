import type { components } from '@stuffcloud/api-client';
import { t, type AdminKey } from '../i18n/pages/admin.ts';
import { wholeNumber, type FieldErrors, type SettingsGroup } from './groups.ts';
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

/** The settings group `smtp`: the mail server, with the password as a secret field (#152, ADR 0010). */

type Smtp = components['schemas']['Smtp'];

export type Security = Smtp['security'];

export const SECURITIES = ['starttls', 'tls', 'none'] as const satisfies readonly Security[];

export const SECURITY_TEXTS: Readonly<Record<Security, AdminKey>> = {
  starttls: 'admin.smtp.starttls',
  tls: 'admin.smtp.tls',
  none: 'admin.smtp.plain',
};

export const MAX_PORT = 65_535;

/** The group as the server has it: the password is never in it, only that there is one. */
export interface SmtpState extends Required<Smtp> {
  readonly username: string | null;
  readonly password: SecretField | null;
  readonly from_name: string | null;
  /** What is known about the stored password. */
  readonly secret: StoredSecret | undefined;
}

export interface SmtpDraft {
  host: string;
  port: string;
  security: string;
  passwordFrom: string;
  username: string;
  ref: string;
  /** The password while it is typed: it lives in the form only, and goes with it. */
  value: string;
  from: string;
  fromName: string;
  readonly secret: StoredSecret | undefined;
}

function isText(value: unknown): value is string {
  return typeof value === 'string';
}

function parse(data: Readonly<Record<string, unknown>>): SmtpState | undefined {
  const { host, port, from, username, from_name: fromName } = data;
  const security = SECURITIES.find((one) => one === data['security']);
  const password = readSecret(data['password']);
  if (
    !isText(host) ||
    typeof port !== 'number' ||
    !isText(from) ||
    security === undefined ||
    password === undefined
  ) {
    return undefined;
  }
  return {
    host,
    port,
    security,
    username: isText(username) ? username : null,
    password,
    from,
    from_name: isText(fromName) ? fromName : null,
    secret: storedSecret(data, 'password'),
  };
}

function toDraft(value: SmtpState | undefined): SmtpDraft {
  const password = value?.password ?? null;
  return {
    host: value?.host ?? '',
    port: String(value?.port ?? 587),
    security: value?.security ?? 'starttls',
    passwordFrom: secretFrom(password),
    username: value?.username ?? '',
    ref: refOf(password),
    value: '',
    from: value?.from ?? '',
    fromName: value?.from_name ?? '',
    secret: value?.secret,
  };
}

function toValue(draft: SmtpDraft): SmtpState {
  const password = secretOf(draft.passwordFrom as SecretFrom, draft);
  const fromName = draft.fromName.trim();
  return {
    host: draft.host.trim(),
    port: wholeNumber(draft.port),
    security: draft.security as Security,
    username: password === null ? null : draft.username.trim(),
    password,
    from: draft.from.trim(),
    from_name: fromName === '' ? null : fromName,
    secret: draft.secret,
  };
}

const INVALID = {
  host: () => t('admin.smtp.hostInvalid'),
  port: () => t('admin.smtp.portInvalid', { max: String(MAX_PORT) }),
  security: () => t('admin.smtp.securityInvalid'),
  username: () => t('admin.smtp.usernameInvalid'),
  password: () => t('admin.smtp.passwordInvalid'),
  'password/ref': () => t('admin.smtp.refInvalid', { prefix: SECRET_PREFIX }),
  'password/value': () => t('admin.smtp.valueInvalid'),
  from: () => t('admin.smtp.fromInvalid'),
  from_name: () => t('admin.smtp.fromNameInvalid'),
} as const;

/** What is plainly missing; the server knows the rules. */
function check(draft: SmtpDraft): FieldErrors {
  const { host, port, security, username, password, from } = toValue(draft);
  const kind = secretFrom(password);
  const wrong: Readonly<Record<string, boolean>> = {
    host: host === '',
    port: !(port >= 1 && port <= MAX_PORT),
    security: security === 'none' && kind !== 'none',
    username: username === '',
    'password/ref': isWrongRef(kind, draft.ref),
    'password/value': kind === 'value' && draft.value === '',
    from: !from.includes('@'),
  };
  return Object.fromEntries(Object.entries(INVALID).filter(([name]) => wrong[name] === true));
}

/** The password in words: what it comes from, never what it is. */
function passwordText(password: SecretField): string {
  if ('ref' in password) {
    return t('admin.smtp.refText', { name: password.ref });
  }
  const stored = 'stored' in password;
  return t(stored ? 'admin.smtp.storedText' : 'admin.smtp.valueText');
}

export const smtp: SettingsGroup<SmtpState, SmtpDraft> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/smtp'),
    put: (client, { host, port, security, username, password, from, from_name }, params) =>
      client.PUT('/api/v1/settings/smtp', {
        body: { host, port, security, username, password, from, from_name },
        params,
      }),
    remove: (client, params) => client.DELETE('/api/v1/settings/smtp', { params }),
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
    const { password, username, from_name: fromName } = value;
    return [
      { label: 'admin.smtp.host', text: value.host },
      { label: 'admin.smtp.port', text: String(value.port) },
      { label: 'admin.smtp.security', text: t(SECURITY_TEXTS[value.security]) },
      ...(username !== null ? [{ label: 'admin.smtp.username' as const, text: username }] : []),
      ...(password === null
        ? []
        : [{ label: 'admin.smtp.password' as const, text: passwordText(password) }]),
      { label: 'admin.smtp.from', text: value.from },
      ...(fromName !== null ? [{ label: 'admin.smtp.fromName' as const, text: fromName }] : []),
    ];
  },
  invalid: INVALID,
  secret: {
    field: 'password',
    texts: {
      'secrets-not-configured': 'admin.smtp.noKey',
      'secret-needs-reentry': 'admin.smtp.reentry',
    },
  },
};
