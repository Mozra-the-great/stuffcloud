import type { components } from '@stuffcloud/api-client';
import { isRecord } from '../account/answers.ts';
import { t, type AdminKey } from '../i18n/pages/admin.ts';
import { wholeNumber, type FieldErrors, type SettingsGroup } from './groups.ts';
import { storedSecret, type StoredSecret } from './secrets.ts';

/** The settings group `smtp`: the mail server, with the password as a secret field (#152, ADR 0010). */

type Smtp = components['schemas']['Smtp'];

export type Security = Smtp['security'];

type Password = NonNullable<Smtp['password']>;

export const SECURITIES = ['starttls', 'tls', 'none'] as const satisfies readonly Security[];

export const SECURITY_TEXTS: Readonly<Record<Security, AdminKey>> = {
  starttls: 'admin.smtp.starttls',
  tls: 'admin.smtp.tls',
  none: 'admin.smtp.plain',
};

/** Every variable that can hold a secret begins like this. */
export const SECRET_PREFIX = 'STUFFCLOUD_SECRET_';

export const MAX_PORT = 65_535;

/** The group as the server has it: the password is never in it, only that there is one. */
export interface SmtpState extends Required<Smtp> {
  readonly username: string | null;
  readonly password: Password | null;
  readonly from_name: string | null;
  /** What is known about the stored password. */
  readonly secret: StoredSecret | undefined;
}

/** Where the password comes from: no sign-in, the stored one, a variable of the server, or typed in now. */
export type PasswordFrom = 'none' | 'stored' | 'ref' | 'value';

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

function readPassword(value: unknown): Password | null | undefined {
  if (value === null || value === undefined) {
    return null;
  }
  if (isRecord(value)) {
    if (isText(value['ref'])) {
      return { ref: value['ref'] };
    }
    if (value['stored'] === true) {
      return { stored: true };
    }
  }
  return undefined;
}

function parse(data: Readonly<Record<string, unknown>>): SmtpState | undefined {
  const { host, port, from, username, from_name: fromName } = data;
  const security = SECURITIES.find((one) => one === data['security']);
  const password = readPassword(data['password']);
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

function passwordFrom(password: Password | null): PasswordFrom {
  if (password === null) {
    return 'none';
  }
  return 'ref' in password ? 'ref' : 'stored' in password ? 'stored' : 'value';
}

function toDraft(value: SmtpState | undefined): SmtpDraft {
  const password = value?.password ?? null;
  return {
    host: value?.host ?? '',
    port: String(value?.port ?? 587),
    security: value?.security ?? 'starttls',
    passwordFrom: passwordFrom(password),
    username: value?.username ?? '',
    ref: password !== null && 'ref' in password ? password.ref : '',
    value: '',
    from: value?.from ?? '',
    fromName: value?.from_name ?? '',
    secret: value?.secret,
  };
}

function passwordOf(draft: SmtpDraft): Password | null {
  switch (draft.passwordFrom as PasswordFrom) {
    case 'none':
      return null;
    case 'stored':
      return { stored: true };
    case 'ref':
      return { ref: draft.ref.trim() };
    case 'value':
      return { value: draft.value };
  }
}

function toValue(draft: SmtpDraft): SmtpState {
  const password = passwordOf(draft);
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
  const kind = passwordFrom(password);
  const wrong: Readonly<Record<string, boolean>> = {
    host: host === '',
    port: !(port >= 1 && port <= MAX_PORT),
    security: security === 'none' && kind !== 'none',
    username: username === '',
    'password/ref': kind === 'ref' && !draft.ref.trim().startsWith(SECRET_PREFIX),
    'password/value': kind === 'value' && draft.value === '',
    from: !from.includes('@'),
  };
  return Object.fromEntries(Object.entries(INVALID).filter(([name]) => wrong[name] === true));
}

/** The password in words: what it comes from, never what it is. */
function passwordText(password: Password): string {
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
