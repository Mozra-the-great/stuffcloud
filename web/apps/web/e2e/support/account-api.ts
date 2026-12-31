import type { BrowserContext, Request, Route } from '@playwright/test';
import type { components } from '@stuffcloud/api-client';
import { MockReports } from './mock-reports.ts';
import { MockTexts } from './mock-texts.ts';
import { API_PREFIX, APPEARANCE_SETTING, TOOLS_SETTING } from './network.ts';
import { answersCeremony, CEREMONY_MS, knownPasskey, type KnownPasskey } from './passkeys.ts';

// The mocked API of the account pages (#141): the preview server has none. It answers like `app` does
// (docs/api/openapi.json, docs/api/problems.md) for one account, checks the CSRF token of every write,
// and gives the session a new token at a login, so a page that keeps an old one fails here too.

type SessionState = components['schemas']['SessionState'];

/** The account of the mock. Nothing here is a real credential. */
export const ALICE = {
  login: 'alice',
  password: 'correct horse battery',
  code: '123456',
  recoveryCode: 'ABCD-EFGH-IJKL-MNOP',
  email: 'alice@example.com',
} as const;

/** Somebody else who can sign in in the same browser. */
export const BOB = {
  login: 'bob',
  password: 'staple battery horse',
  email: 'bob@example.com',
} as const;

/** The secrets of an invitation and of a reset link, once each. */
export const INVITATION = 'ab'.repeat(32);
export const RESET_LINK = 'cd'.repeat(32);

/** What the provider calls the person whose account is linked. */
export const PROVIDER_NAME = 'alice.there';

/** What the provider of single sign-on sends back: the state of the mock's one open sign-in, and a code. */
export const PROVIDER_STATE = '5a'.repeat(32);
export const PROVIDER_CODE = 'c0de_from-the-provider';
/** The account at the provider that the one of alice can be linked with. */
export const IDENTITY = {
  id: '7',
  issuer: 'https://id.example.com/',
  usable: true,
  created_at: '2026-12-20T08:00:00Z',
  last_login_at: null,
} as const satisfies components['schemas']['IdentityDocument'];
/** The ticket of somebody who has to choose a login name. */
export const NAME_TICKET = '6b'.repeat(32);

/** The secrets of an API token: the first one, and the one a rotation makes. */
export const API_SECRET = `sct_${'ef'.repeat(32)}`;
export const NEXT_API_SECRET = `sct_${'9a'.repeat(32)}`;

/** Something to search for in the copy of the account (#41). */
export const COPY_CANARY = 'copy.canary';

/** The copy of the account, as far as the page looks at it: something, and the end of an archive (#49). */
export function accountCopy(comment = ''): Buffer {
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(comment.length, 20);
  return Buffer.concat([Buffer.from(COPY_CANARY), end, Buffer.from(comment)]);
}

/** An API token of the mock. */
export interface MockToken {
  readonly owner: string;
  readonly name: string;
  readonly scopes: readonly string[];
  readonly expires: string | null;
  /** The name of the token (of the same account) that made it. */
  readonly madeBy?: string;
  /** The login name of the other account whose credential made it. */
  readonly maker?: string;
  readonly prefix?: string;
  readonly created?: string;
  readonly version?: number;
}

/** The secret of an enrolment, and the recovery codes made with it. */
export const TOTP_SECRET = 'STUFFBOX'.repeat(4);
export const RECOVERY_CODES: readonly string[] = 'KLMNPQRSTU'
  .split('')
  .map((letter) => Array.from({ length: 4 }, () => letter.repeat(4)).join('-'));

/** The challenge of the second step. */
export const CHALLENGE = 'c'.repeat(64);

export interface Answer {
  readonly status: number;
  readonly body?: unknown;
  readonly headers?: Readonly<Record<string, string>>;
}

/** An answer put in front of the mock's own, once; `lost` cuts the connection. */
type Planned = Answer | 'lost';

interface Call {
  readonly operation: string;
  readonly token: string | undefined;
}

/** A problem document as the server writes it. */
export function problem(
  status: number,
  marker: string,
  detail = '',
  headers: Readonly<Record<string, string>> = {},
): Answer {
  return {
    status,
    headers,
    body: { type: `https://docs.example/problems.md#${marker}`, title: marker, status, detail },
  };
}

/** A `422` that names one field. */
export function wrongField(field: string, code = 'invalid_value'): Answer {
  const { body, ...rest } = problem(422, 'validation-failed');
  return { ...rest, body: { ...(body as object), errors: [{ pointer: `/${field}`, code }] } };
}

/** The settings groups the admin area writes; for some a write needs a fresh step-up (ADR 0026). */
export type Group =
  | 'signup'
  | 'second-factor'
  | 'smtp'
  | 'oidc'
  | 'provider-only'
  | 'reserved-names'
  | 'tokens'
  | 'quotas'
  | 'lifetimes'
  | 'texts'
  | 'archives'
  | 'anonymous-sites'
  | 'blocklist'
  | 'appearance'
  | 'tools'
  | 'legal';
const STEP_UP_GROUPS: ReadonlySet<string> = new Set<Group>([
  'signup',
  'second-factor',
  'smtp',
  'oidc',
  'provider-only',
]);
const SETTINGS =
  /^(GET|PUT|DELETE) \/settings\/(signup|second-factor|smtp|oidc|provider-only|reserved-names|tokens|quotas|lifetimes|texts|archives|anonymous-sites|blocklist|appearance|tools|legal)$/;

/** What works for an account that has to set up a second factor first (docs/api/permissions.md), and what is public. */
const OPEN_WHILE_LOCKED =
  /^(?:\w+ \/auth\/(?:session|sessions|login)|GET \/(?:features|settings\/(?:signup|legal|appearance|tools)))$/;
const OPEN_WHILE_HELD =
  /^(?:\w+ \/auth\/|GET \/(?:features|settings\/(?:signup|legal|appearance|tools)|account(?:\/(?:second-factor|passkeys|identities))?)$|DELETE \/account$|POST \/account\/(?:totp(?:\/confirm)?|passkeys(?:\/options)?)$)/;

/** The periods of the mocked server: other ones than the defaults. */
export const RETENTION = {
  audit_log_days: 180,
  session_idle_minutes: 90,
  session_max_minutes: 1440,
} as const;

interface Stored {
  readonly value: Readonly<Record<string, unknown>>;
  readonly version: number;
}

/** The password of the mail server, as somebody types it into the form. */
export const SMTP_PASSWORD = 'MAILBOXES'.repeat(3);

/** A mail server with a stored password. */
export const SMTP = {
  host: 'smtp.example.com',
  port: 587,
  security: 'starttls',
  username: 'stuffcloud',
  password: { stored: true },
  from: 'noreply@example.com',
  from_name: null,
} as const;

/** The client secret of the provider, as somebody types it into the form. */
export const CLIENT_SECRET = 'PROVIDERS'.repeat(3);

/** Single sign-on with a stored secret. */
export const OIDC = {
  name: 'Example login',
  issuer: 'https://id.example.com/',
  client_id: 'stuffcloud',
  client_secret: { stored: true },
  scopes: ['profile', 'email'],
  provisioning: 'create',
  groups_claim: 'groups',
  roles: [{ group: 'cloud admins', role: 'admin' }],
} as const;

/** The secret field of a group, and the fields it belongs to. */
function secretField(group: Group): { readonly name: string; readonly binding: readonly string[] } {
  return group === 'oidc'
    ? { name: 'client_secret', binding: ['issuer'] }
    : { name: 'password', binding: ['host', 'port', 'security'] };
}

function isStored(secret: unknown): boolean {
  return typeof secret === 'object' && secret !== null && 'stored' in secret;
}

type ResetBody = components['schemas']['PasswordResetRequest'];
type Body<Name extends keyof components['schemas']> = components['schemas'][Name];

/** The account of a person, as the list of the admin area shows it. */
export interface MockPerson {
  readonly login: string;
  readonly email?: string;
  readonly role: Body<'Role'>;
  readonly state: Body<'AccountState'>;
  readonly sessions: number;
  readonly version: number;
  /** Whether it was an admin once. */
  readonly former?: boolean;
  /** Until when it has time for the second factor it lacks, and whether it is locked since (ADR 0080). */
  readonly factorUntil?: string;
  readonly factorOverdue?: boolean;
  /** Until when it has access without a new sign-in at the provider, when it can sign in only there (ADR 0081). */
  readonly providerUntil?: string | undefined;
}

/** A session of the own account, as the list of its page shows it (#512). */
export type MockSession = Body<'SessionEntry'>;

/** The sessions of the account: the one of this browser, and two others. */
export const SESSIONS: readonly MockSession[] = [
  {
    id: '0a'.repeat(16),
    created_at: '2026-12-22T11:58:00Z',
    last_used_at: '2026-12-22T12:00:00Z',
    signed_in_with: 'password',
    current: true,
  },
  {
    id: '0b'.repeat(16),
    created_at: '2026-12-21T07:15:00Z',
    last_used_at: '2026-12-21T19:42:00Z',
    signed_in_with: 'passkey',
    current: false,
  },
  {
    id: '0c'.repeat(16),
    created_at: '2026-12-20T21:03:00Z',
    last_used_at: '2026-12-20T21:09:00Z',
    current: false,
  },
];

/** The address of the app of the mock, as the zones see it. */
const APP_HOST = 'stuff.example.org';

/** A zone that sites are hosted on. */
export interface MockZone {
  readonly settings: Body<'Zone'>;
  readonly version: number;
  readonly managed?: boolean;
}

/** A site in a zone; the server lists it when a change would strand it. */
export interface MockSite {
  readonly zone: string;
  readonly name: string;
  readonly visibility: Body<'Visibility'>;
  /** The service account it belongs to, where that matters. */
  readonly owner?: string;
}

/** The settings of a zone nobody has changed. */
export const ZONE: Body<'Zone'> = {
  sub_level: null,
  enabled: true,
  hosting_roles: ['user', 'moderator', 'admin'],
  hosting_accounts: null,
  anonymous_hosting: false,
  public_sites: false,
  reserved_names: [],
  interstitial: true,
  dns_provider: null,
};

/** A row of the audit log. */
export type MockEntry = Body<'AuditRow'>;

interface NewPasskey {
  readonly ceremony: string;
  readonly name: string;
  readonly credential: Body<'NewCredential'>;
}

/** A site of the own account, as the page of its storage reads it. */
export type MockOwnSite = Pick<
  Body<'SiteMeta'>,
  'address' | 'state' | 'usage' | 'version' | 'blocked_since' | 'blocked_message' | 'appealed_at'
>;

/** One own site in the API, its archive, and its version with what is done with it (#52). */
const OWN_SITE =
  /^([A-Z]+) \/sites\/([a-z0-9.-]+)\/([a-z0-9-]+)(?:\/(archive|appeal|versions\/([0-9a-f]+)(\/publish)?))?$/;
/** What an archive becomes in the mock, which cannot look into it. */
const UPLOADED: Body<'UsageDocument'> = { bytes: 24_500, files: 3, folders: 1 };

const HOSTING: Body<'HostingDocument'> = {
  enabled: true,
  zones: [],
  default_lifetime: '30d',
  max_days: 365,
  grace_days: 7,
  texts: { files: 50, file_bytes: 1_000_000, bytes: 2_000_000, pictures: true },
  archives: { ratio: 100, free_bytes: 16_000_000, at_once: 1 },
  entry_bytes: 4096,
  storage_bytes: 5_000_000_000,
  storage_used_bytes: 0,
  site_limits: { bytes: 200_000_000, files: 5000, folders: 5000 },
  site_passwords: false,
  texts_read_once: false,
  site_password_min_length: 8,
};

export class AccountApi {
  /** Whether the browser has a session. */
  signedIn = false;
  /** Whose session it is. All tabs of the browser share it. */
  who: typeof ALICE | typeof BOB = ALICE;
  /** Hosting is switched off: accounts with files of sites stay (#527). They are named here. */
  filesOf: readonly string[] = [];
  /** The accounts that were deleted by their owners. */
  readonly deleted: string[] = [];
  /** Whether the account has a second factor. */
  secondFactor = false;
  /** Whether a set-up of one was started and not finished. */
  enrolling = false;
  /** Wrong codes in a row since the last right one. */
  failedAttempts = 0;
  /** The role of the account. */
  role: Body<'Role'> = 'user';
  /** The settings groups that were written. */
  readonly #settings = new Map<string, Stored>([
    ['appearance', { value: { season: 'off' }, version: 1 }],
  ]);
  #versions = 1;
  /** The keys for secrets; the first one is active. None: secrets cannot be stored. */
  keys: string[] = ['2026-12'];
  /** The key the SMTP password is encrypted with. */
  smtpKey = '2026-12';
  /** Whether the server of the stored password was changed in the database: then it does not open. */
  smtpMoved = false;
  /** The numbers of the pending invitations, and whom they are for. */
  readonly invitations = new Map<number, string | undefined>();
  /** Who made them, where it was no operator on the host. */
  readonly invitedBy = new Map<number, { created_by: string; actor: string }>();
  /** The service accounts: their role, and the version of it. */
  readonly services = new Map<string, { role: Body<'Role'>; version: number }>();
  /** The accounts with limits of their own, and what an account uses. */
  readonly ownLimits = new Map<string, Partial<Body<'AccountLimits'>>>();
  readonly limitsUsed = new Map<string, Body<'LimitsUsed'>>();
  /** The sites of the own account, what is special about the disk, and how many accounts the server puts on a page of their usage. */
  ownSites: readonly MockOwnSite[] = [];
  /** The texts of the own account, and their edit links; the list has them behind the other sites. */
  readonly texts: MockTexts;
  /** What was reported about sites, and the blocked ones. */
  readonly reports = new MockReports();
  /** What the owner said against the blocks of their sites. */
  readonly appeals: string[] = [];
  disk: Partial<Body<'DiskUsage'>> = {};
  usagePerPage = 50;
  /** The accounts of people, and how many of them the server puts on a page. */
  people: MockPerson[] = [
    { login: ALICE.login, role: 'admin', state: 'active', sessions: 1, version: 1 },
    {
      login: 'bob',
      email: 'bob@example.com',
      role: 'user',
      state: 'active',
      sessions: 2,
      version: 1,
    },
  ];
  peoplePerPage = 50;
  /** Nobody who lacks the second factor they need has time left. */
  outOfTime = false;
  /** The sessions of the own account. */
  sessions: readonly MockSession[] = SESSIONS;
  /** The zones by domain, and the sites in them. */
  readonly zones = new Map<string, MockZone>();
  sites: MockSite[] = [];
  /** The names of deleted sites, by the domain of their zone. */
  readonly heldNames = new Map<string, readonly Body<'HeldNameDocument'>[]>();
  /** The API tokens of all accounts. */
  tokens: MockToken[] = [];
  /** The audit log, newest first, and how many of its rows the server looks at for one answer. */
  audit: MockEntry[] = [];
  auditScan = 1000;
  /** The settings groups that a configuration file holds. */
  readonly managed = new Set<Group>();
  /** Whether the instance sends mail. */
  mail = true;
  /** Whether the session has confirmed its password or a passkey lately; a password change needs that. */
  fresh = false;
  /** The password that works right now. */
  password: string = ALICE.password;
  /** The passkeys of the account: each is a second factor too (ADR 0031). */
  readonly passkeys: KnownPasskey[] = [];
  /** What changed about how the account is signed in to, newest first. */
  changes: Body<'SignInChanges'>['changes'] = [];
  /** Whether the instance has passkeys at its address. */
  passkeysOffered = true;
  /** What the sign-in through a provider is called; `undefined`: there is none. */
  provider: string | undefined = undefined;
  /** Whether the person at the provider is new here and their name, here `alice`, is taken. */
  newcomer = false;
  /** Whether a sign-in through the provider is open; an answer uses it up. */
  providerOpen = false;
  #nameTries = 0;
  /** Whom a new issuer, or none, keeps from signing in through the provider. */
  lostLogins: components['schemas']['LostLoginsDocument'] | undefined;
  /** Whether the account of alice is linked with one at the provider. */
  linked = false;
  /** Whether the account can sign in without its passkeys. */
  hasPassword = true;
  /** Until when the own account has access, when an admin has restricted it to the provider (ADR 0081). */
  providerUntil: string | undefined;
  /** The ceremonies that were started, with the challenge of those that are still open. */
  readonly #ceremonies = new Map<string, string | undefined>();
  /** Every call so far, in order. */
  readonly calls: Call[] = [];
  /** Calls of operations the mock does not know. */
  readonly unknown: string[] = [];
  readonly #origin: string;
  readonly #planned = new Map<string, Planned[]>();
  #generation = 0;
  /** How many recovery codes are left. */
  codesLeft = 8;
  readonly #spent = new Set<string>();

  constructor(origin: string) {
    this.#origin = origin;
    this.texts = new MockTexts(origin);
  }

  /** Who may register; `undefined` while no admin has written the setting (then `invite-only` holds). */
  get signup(): Body<'SignupMode'> | undefined {
    return this.setting('signup')?.['mode'] as Body<'SignupMode'> | undefined;
  }

  set signup(mode: Body<'SignupMode'> | undefined) {
    this.write('signup', mode === undefined ? undefined : { mode });
  }

  /** What a settings group holds; `undefined` while it was never written. */
  setting(group: Group): Readonly<Record<string, unknown>> | undefined {
    return this.#settings.get(group)?.value;
  }

  /** Whether the server asks a second factor of this account (ADR 0077). */
  get #needsFactor(): boolean {
    const whom = this.setting('second-factor')?.['required_for'];
    return whom === 'everybody' || (whom === 'administrators' && this.role === 'admin');
  }

  /** Whether the account has to set one up before anything else works. */
  get held(): boolean {
    return this.signedIn && this.#needsFactor && !this.secondFactor && this.passkeys.length === 0;
  }

  /** Whether the time for that is over (ADR 0080). */
  get locked(): boolean {
    return this.outOfTime && this.held;
  }

  /** Writes a settings group as somebody else would: with a new version. `undefined` removes it. */
  write(group: Group, value: Readonly<Record<string, unknown>> | undefined): void {
    if (value === undefined) {
      this.#settings.delete(group);
    } else {
      this.#versions += 1;
      this.#settings.set(group, { value, version: this.#versions });
    }
  }

  async install(context: BrowserContext): Promise<void> {
    await context.route(`${this.#origin}${API_PREFIX}**`, (route) => this.#handle(route));
  }

  /** Answers the next call of `operation` (`POST /auth/login`) with `answer` instead of the usual one. */
  plan(operation: string, ...answers: readonly Planned[]): void {
    this.#planned.set(operation, [...(this.#planned.get(operation) ?? []), ...answers]);
  }

  /** The CSRF token that works right now. */
  get token(): string {
    return this.#generation.toString(16).padStart(64, '0');
  }

  /** What was called so far, as `METHOD /path`. */
  operations(): string[] {
    return this.calls.map((call) => call.operation);
  }

  /** The calls that changed something, or tried to. */
  writes(): string[] {
    return this.operations().filter((operation) => !operation.startsWith('GET '));
  }

  async #handle(route: Route): Promise<void> {
    const request = route.request();
    const { pathname } = new URL(request.url());
    // What the shell reads is the fixture's; only the admin page of the setting talks to the mock.
    const { pathname: page } = new URL(request.frame().url());
    if (
      (pathname === APPEARANCE_SETTING && page !== '/admin/season') ||
      (pathname === TOOLS_SETTING && page !== '/admin/tools')
    ) {
      await route.fallback();
      return;
    }
    const operation = `${request.method()} /${pathname.slice(API_PREFIX.length)}`;
    const token = request.headers()['x-csrf-token'];
    this.calls.push({ operation, token });
    const planned = this.#planned.get(operation)?.shift();
    if (planned === 'lost') {
      await route.abort('connectionreset');
      return;
    }
    const answer = planned ?? this.#answer(operation, request, token);
    await route.fulfill({
      status: answer.status,
      headers: { 'cache-control': 'no-store', ...answer.headers },
      ...(answer.body === undefined
        ? {}
        : {
            contentType: answer.status < 400 ? 'application/json' : 'application/problem+json',
            body: JSON.stringify(answer.body),
          }),
      // An answer that is no document.
      ...(answer.body instanceof Buffer
        ? { contentType: 'application/zip', body: answer.body }
        : {}),
    });
  }

  #answer(operation: string, request: Request, token: string | undefined): Answer {
    if (request.method() !== 'GET' && token !== this.token) {
      return problem(403, 'csrf-rejected', 'the CSRF token does not match');
    }
    if (this.locked && !OPEN_WHILE_LOCKED.test(operation)) {
      return problem(403, 'second-factor-overdue');
    }
    if (this.held && !OPEN_WHILE_HELD.test(operation)) {
      return problem(403, 'second-factor-setup-required');
    }
    if (operation.includes('/passkey')) {
      return this.#passkey(operation, request);
    }
    const [, method, group] = SETTINGS.exec(operation) ?? [];
    if (method !== undefined && group !== undefined) {
      return this.#setting(method, group as Group, request);
    }
    if (/^[A-Z]+ \/admin\/(?:audit|invitations|service-accounts|tokens|users)\b/.test(operation)) {
      return this.#administer(operation, request);
    }
    if (/^[A-Z]+ \/zones(?:\/|$)/.test(operation)) {
      return this.#zone(operation, request);
    }
    if (/^[A-Z]+ \/tokens(?:\/|$)/.test(operation)) {
      return this.#ownTokens(operation, request);
    }
    const ofReports = this.reports.answer(
      operation,
      request,
      this.signedIn && this.role !== 'user',
    );
    if (ofReports !== undefined) {
      return ofReports;
    }
    const ofText = this.texts.answer(operation, request, this.signedIn);
    if (ofText !== undefined) {
      return ofText;
    }
    if (OWN_SITE.test(operation)) {
      return this.#ownSite(operation, request);
    }
    if (/^[A-Z]+ \/account\/sessions(?:\/|$)/.test(operation)) {
      return this.#ownSessions(operation);
    }
    switch (operation) {
      case 'GET /auth/session':
        return { status: 200, body: this.#state() };
      case 'GET /admin/secrets':
      case 'POST /admin/secrets/rewrap':
        return this.#secrets(request);
      case 'GET /features':
        return {
          status: 200,
          body: {
            mail: this.mail,
            password_min_length: 12,
            passkeys: this.passkeysOffered,
            retention: RETENTION,
            ...(this.provider === undefined ? {} : { oidc: this.provider }),
          } satisfies Body<'Features'>,
        };
      case 'GET /account':
        return this.#profile();
      case 'GET /account/limits':
        return this.signedIn
          ? { status: 200, body: this.#amounts(ALICE.login) }
          : problem(401, 'unauthenticated');
      case 'GET /hosting':
        return this.signedIn ? { status: 200, body: HOSTING } : problem(401, 'unauthenticated');
      case 'GET /sites':
        return this.#sites(request);
      case 'GET /admin/usage':
      case 'GET /admin/usage/disk':
        return this.#usage(operation, request);
      case 'POST /account/export':
      case 'DELETE /account':
        return this.#ownData(operation, request);
      case 'GET /account/sign-in-changes':
        return this.signedIn
          ? { status: 200, body: { changes: this.changes } satisfies Body<'SignInChanges'> }
          : problem(401, 'unauthenticated');
      case 'GET /account/second-factor':
      case 'POST /account/totp':
      case 'POST /account/totp/confirm':
      case 'POST /account/recovery-codes':
      case 'DELETE /account/totp':
        return this.signedIn ? this.#manage(operation, request) : problem(401, 'unauthenticated');
      case 'POST /auth/register':
        return this.#register(request.postDataJSON() as Body<'RegisterRequest'>);
      case 'POST /auth/password-reset/request':
        return this.mail ? { status: 202 } : problem(409, 'mail-not-configured');
      case 'POST /auth/password-reset':
        return this.#reset(request.postDataJSON() as ResetBody);
      case 'POST /auth/step-up':
        return this.#stepUp(request.postDataJSON() as { password: string; code?: string });
      case 'POST /account/password':
        return this.#change(
          request.postDataJSON() as { current_password: string; new_password: string },
        );
      case 'GET /account/identities':
      case 'POST /account/identities/options':
      case 'POST /account/identities':
      case `DELETE /account/identities/${IDENTITY.id}`:
      case 'POST /auth/step-up/oidc/options':
      case 'POST /auth/step-up/oidc':
        return this.#identities(operation, request);
      case 'POST /auth/oidc/options':
      case 'POST /auth/oidc':
      case 'POST /auth/oidc/account':
        return this.#throughProvider(operation, request);
      case 'POST /auth/login':
        return this.#login(request.postDataJSON() as components['schemas']['LoginRequest']);
      case 'POST /auth/login/second-factor':
        return this.#confirm(
          request.postDataJSON() as components['schemas']['SecondFactorLoginRequest'],
        );
      case 'DELETE /auth/session':
        return this.#leave({ status: 204 });
      case 'DELETE /auth/sessions':
        return this.#leaveEverywhere(request);
      default:
        this.unknown.push(operation);
        return problem(404, 'not-found');
    }
  }

  /** The copy of the account that is signed in, and its deletion (ADR 0045). */
  #ownData(operation: string, request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (operation === 'POST /account/export') {
      const files = new URL(request.url()).searchParams.get('files');
      return files === 'true' ? { status: 200, body: accountCopy() } : problem(400, 'bad-request');
    }
    const { login: owner, email } = this.who;
    const others = this.people.filter(({ login }) => login !== owner);
    if (this.role === 'admin' && !others.some(({ role }) => role === 'admin')) {
      return problem(409, 'last-admin');
    }
    const dry = new URL(request.url()).searchParams.get('dry_run') === 'true';
    if (dry && this.filesOf.includes(owner)) {
      return problem(409, 'site-files-remain');
    }
    const etag = `"account-${owner}"`;
    if (dry) {
      return {
        status: 200,
        body: { etag, ...this.#gone(owner, email, 1, dry) },
        headers: { etag },
      };
    }
    const based = request.headers()['if-match'];
    if (based !== etag) {
      return based === undefined
        ? problem(428, 'precondition-required')
        : problem(412, 'precondition-failed');
    }
    if (this.filesOf.includes(owner)) {
      return problem(409, 'site-files-remain');
    }
    this.deleted.push(owner);
    return this.#leave({ status: 200, body: this.#gone(owner, email, 1, dry) });
  }

  /** What goes with an account, before or after its deletion. */
  #gone(login: string, email: string | undefined, sessions: number, dry: boolean): object {
    const tokens = this.tokens.filter((one) => one.owner === login || one.maker === login);
    if (!dry) {
      this.tokens = this.tokens.filter((one) => !tokens.includes(one));
    }
    const own = login === ALICE.login;
    return {
      dry_run: dry,
      login,
      deleted: {
        ...(email === undefined ? {} : { email }),
        password: own ? this.hasPassword : true,
        authenticator_app: own && this.secondFactor,
        recovery_codes: own && this.secondFactor ? this.codesLeft : 0,
        passkeys: own ? this.passkeys.length : 0,
        identities: 0,
        sessions,
        tokens: tokens.length,
        invitations: 0,
        reset_links: 0,
        sign_in_changes: own ? this.changes.length : 0,
        sites: 0,
        held_names: 0,
      } satisfies Body<'DeletedData'>,
      ...(tokens.length === 0 ? {} : { affected_tokens: tokens.map((one) => this.#token(one)) }),
    };
  }

  /** The API tokens of the account that is signed in (SPEC 10.4). */
  #ownTokens(operation: string, request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    const [method = '', path = ''] = operation.split(' ');
    const [, , name, rotate] = path.split('/');
    const { login } = ALICE;
    if (name !== undefined) {
      return this.#changeToken(method, login, name, rotate !== undefined, request);
    }
    return method === 'DELETE'
      ? this.#revokeAll(login, request)
      : {
          status: 200,
          body: {
            tokens: this.tokens
              .filter(({ owner }) => owner === login)
              .map((token) => this.#token(token)),
          },
        };
  }

  /** Invitations, reset links, service accounts and API tokens (SPEC 6 and 10.4). */
  #administer(operation: string, request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (this.role !== 'admin') {
      return problem(403, 'forbidden');
    }
    const [method = '', path = ''] = operation.split(' ');
    const [, , area, first = '', , name, rotate] = path.split('/');
    if (area === 'audit') {
      return this.#log(new URL(request.url()).searchParams);
    }
    if (area === 'invitations') {
      return this.#invite(method, first, request);
    }
    if (area === 'service-accounts') {
      return this.#service(method, first, request);
    }
    if (path.endsWith('/password-reset')) {
      return this.#resetLink(first);
    }
    if (path.endsWith('/limits')) {
      return this.#limits(method, first, request);
    }
    if (area === 'users' && method === 'DELETE' && path.endsWith('/sessions')) {
      return this.#signOutPerson(first, new URL(request.url()).searchParams);
    }
    if (area === 'users' && path.endsWith('/second-factor/release')) {
      return this.#release(first);
    }
    if (area === 'users' && path.endsWith('/sign-in')) {
      return this.#signInOf(method, first, request);
    }
    if (area === 'users' && !path.includes('/tokens')) {
      return this.#person(method, first, request);
    }
    if (method === 'GET') {
      const listed = this.tokens.filter(({ owner }) => area === 'tokens' || owner === first);
      return { status: 200, body: { tokens: listed.map((token) => this.#token(token)) } };
    }
    if (name === undefined) {
      return this.#revokeAll(first, request);
    }
    return this.#changeToken(method, first, name, rotate !== undefined, request);
  }

  /** A page of the own sites, 50 at once. */
  #sites(request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    const after = Number(new URL(request.url()).searchParams.get('after') ?? 0);
    const rest = [...this.ownSites, ...(this.texts.metas() as readonly MockOwnSite[])]
      .map((site, index) => {
        const [name = '', ...zone] = site.address.split('.');
        return { ...site, id: index + 1, name, zone: zone.join('.') };
      })
      .slice(after);
    const seen = rest.slice(0, 50);
    return {
      status: 200,
      body: {
        sites: seen.map((meta) => ({ visibility: 'public', meta })),
        ...(rest.length > seen.length ? { next: after + seen.length } : {}),
      },
    };
  }

  /** What a write of an own site is based on: every one changes it. */
  #siteVersion = 1;
  /** The files that the mock says are left out of the next archive. */
  leftOut: readonly string[] = [];

  /** One own site: read, given an archive, published, or without its new version. */
  #ownSite(operation: string, request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    const [, method, zone, name, , version, publish] = OWN_SITE.exec(operation) ?? [];
    const at = this.ownSites.findIndex(
      ({ address }) => address === `${String(name)}.${String(zone)}`,
    );
    const site = this.ownSites[at];
    if (site === undefined || (version !== undefined && version !== site.version?.id)) {
      return problem(404, 'not-found');
    }
    const etag = (): string => `"site-${String(this.#siteVersion)}"`;
    const document = (one: MockOwnSite): object => ({
      visibility: 'public',
      meta: { ...one, id: at + 1, zone, name, etag: etag() },
    });
    if (method === 'GET') {
      return { status: 200, body: document(site) };
    }
    const based = request.headers()['if-match'];
    if (based !== undefined && based !== etag()) {
      return problem(412, 'precondition-failed');
    }
    const now = '2026-12-25T10:00:00Z';
    if (operation.endsWith('/appeal')) {
      if (typeof site.blocked_since !== 'string' || typeof site.appealed_at === 'string') {
        return problem(409, 'conflict');
      }
      const appealed: MockOwnSite = { ...site, appealed_at: now };
      this.ownSites = this.ownSites.with(at, appealed);
      this.appeals.push((request.postDataJSON() as Body<'AppealRequest'>).text);
      return {
        status: 200,
        body: { result: 'updated', dry_run: false, diff: [], resource: document(appealed) },
      };
    }
    let next: MockOwnSite = { address: site.address, state: site.state, usage: site.usage };
    if (operation.endsWith('/archive')) {
      if (site.version) {
        return problem(409, 'conflict');
      }
      const id = '9f86d081884c7d659a2feaa0c55ad015';
      const made = {
        id,
        state: 'draft',
        usage: UPLOADED,
        created_at: now,
        updated_at: now,
      } as const;
      next = { ...next, version: made };
    } else if (publish !== undefined && site.version) {
      next = { ...next, state: 'published', usage: site.version.usage };
    }
    this.ownSites = this.ownSites.with(at, next);
    this.#siteVersion += 1;
    const written = { result: 'updated', dry_run: false, diff: [], resource: document(next) };
    return operation.endsWith('/archive')
      ? {
          status: 201,
          body: {
            ...written,
            archive: {
              usage: UPLOADED,
              left_out: { count: this.leftOut.length, names: this.leftOut.slice(0, 20) },
            },
          },
        }
      : { status: 200, body: written };
  }

  /** What all accounts use, the most storage first, and the disk (ADR 0062). */
  #usage(operation: string, request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (this.role !== 'admin') {
      return problem(403, 'forbidden');
    }
    if (operation === 'GET /admin/usage/disk') {
      const body: Body<'DiskUsage'> = {
        hosting: true,
        free_bytes: 80_000_000_000,
        reserve_bytes: 1_000_000_000,
        reserve_files: 61_035,
        nearly_full: false,
        ...this.disk,
      };
      return { status: 200, body };
    }
    const all = [...this.people.map(({ login }) => login), ...this.services.keys()]
      .map((login) => this.#limitsOf(login))
      .sort(
        (one, other) =>
          other.meta.used.storage_bytes - one.meta.used.storage_bytes ||
          (one.meta.login < other.meta.login ? -1 : 1),
      );
    const cursor = ({ meta }: Body<'AccountLimitsDocument'>): string =>
      `${String(meta.used.storage_bytes)}-${meta.login}`;
    const after = new URL(request.url()).searchParams.get('after');
    const rest = all.slice(all.findIndex((one) => cursor(one) === after) + 1);
    const accounts = rest.slice(0, this.usagePerPage);
    const last = accounts.at(-1);
    const more = rest.length > accounts.length && last !== undefined;
    return {
      status: 200,
      body: {
        accounts,
        ...(more ? { next: cursor(last) } : {}),
      } satisfies Body<'AccountUsageList'>,
    };
  }

  #limitsOf(login: string): Body<'AccountLimitsDocument'> {
    const own: Body<'AccountLimits'> = {
      sites: null,
      storage_megabytes: null,
      site_megabytes: null,
      site_files: null,
      site_folders: null,
      ...this.ownLimits.get(login),
    };
    const etag = `"l${Object.values(own).join('-')}"`;
    return { ...own, meta: { login, etag, ...this.#amounts(login) } };
  }

  /** What applies to an account and what it uses, over the settings group `quotas`. */
  #amounts(login: string): Body<'OwnLimits'> {
    const own = this.ownLimits.get(login) ?? {};
    const instance = (name: string, start: number): number =>
      Number(this.setting('quotas')?.[name] ?? start);
    return {
      in_effect: {
        sites: own.sites ?? instance('sites_per_account', 100),
        storage_bytes: (own.storage_megabytes ?? instance('storage_megabytes', 5000)) * 1_000_000,
        site_bytes: (own.site_megabytes ?? instance('site_megabytes', 200)) * 1_000_000,
        site_files: own.site_files ?? instance('site_files', 5000),
        site_folders: own.site_folders ?? instance('site_folders', 5000),
      },
      used: this.limitsUsed.get(login) ?? { sites: 0, storage_bytes: 0 },
    };
  }

  /** The limits of one account (ADR 0053). */
  #limits(method: string, login: string, request: Request): Answer {
    if (!this.services.has(login) && !this.people.some((one) => one.login === login)) {
      return problem(404, 'not-found');
    }
    const view = (): Body<'AccountLimitsDocument'> => this.#limitsOf(login);
    if (method === 'GET') {
      return { status: 200, body: view() };
    }
    if (request.headers()['if-match'] !== view().meta.etag) {
      return problem(412, 'precondition-failed');
    }
    const own = request.postDataJSON() as Body<'AccountLimits'>;
    if (Object.values(own).every((limit) => limit === null)) {
      this.ownLimits.delete(login);
    } else {
      this.ownLimits.set(login, own);
    }
    return {
      status: 200,
      body: { result: 'updated', dry_run: false, diff: [], resource: view() },
    };
  }

  #siteBase(domain: string, { sub_level: label }: Body<'Zone'>): string {
    return label === null ? domain : `${label}.${domain}`;
  }

  #zoneDocument(domain: string, { settings, version, managed }: MockZone): object {
    const base = this.#siteBase(domain, settings);
    const others = [...this.zones]
      .filter(([other]) => other !== domain)
      .map(([other, zone]) => ['zone', this.#siteBase(other, zone.settings)] as const);
    return {
      ...settings,
      meta: {
        id: domain,
        domain,
        site_base: base,
        derived_names: [['app', APP_HOST] as const, ...others]
          .filter(([, address]) => address.endsWith(`.${base}`))
          .map(([from, address]) => ({
            name: address
              .slice(0, -base.length - 1)
              .split('.')
              .at(-1),
            from,
            address,
          })),
        etag: `"z${String(version)}"`,
        created_at: '2026-12-20T12:00:00Z',
        updated_at: '2026-12-20T12:00:00Z',
        ...(managed === true ? { managed } : {}),
      },
    };
  }

  /** The sites a change of the zone strands (`after`: nothing for a delete), or `undefined` for none. */
  #stranded(domain: string, after: Body<'Zone'> | undefined): Answer | undefined {
    const before = this.zones.get(domain)?.settings;
    const base = after === undefined ? undefined : this.#siteBase(domain, after);
    const found = this.sites.flatMap((site) => {
      const { settings = ZONE } = this.zones.get(site.zone) ?? {};
      const address = `${site.name}.${this.#siteBase(site.zone, settings)}`;
      const own = site.zone === domain;
      const reasons: readonly (readonly [Body<'StrandingReason'>, boolean])[] = [
        ['zone_deleted', own && after === undefined],
        ['sub_level', own && after !== undefined && before?.sub_level !== after.sub_level],
        ['public_sites', own && after?.public_sites === false && site.visibility === 'public'],
        ['reserved_name', own && after?.reserved_names.includes(site.name) === true],
        ['nested_zone', !own && (base === address || base?.endsWith(`.${address}`) === true)],
      ];
      return reasons
        .filter(([, applies]) => applies)
        .map(([reason]) => ({ address, ...site, reason }));
    });
    return this.#inTheWay(found);
  }

  /** The refusal that lists the sites, or `undefined` for none. */
  #inTheWay(found: readonly object[]): Answer | undefined {
    if (found.length === 0) {
      return undefined;
    }
    const { body, ...rest } = problem(409, 'stranded-sites');
    return {
      ...rest,
      body: {
        ...(body as object),
        affected_sites: { total: found.length, sites: found.slice(0, 100) },
      },
    };
  }

  /** The zones (ADR 0047), with the refusals the page has a text for. */
  #zone(operation: string, request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (this.role !== 'admin') {
      return problem(403, 'forbidden');
    }
    const [method = '', path = ''] = operation.split(' ');
    const [, , domain = '', below, name] = path.split('/');
    if (below === 'held-names') {
      const names = this.heldNames.get(domain) ?? [];
      const released = names.find((one) => one.name === name);
      if (name === undefined) {
        return { status: 200, body: { held_names: names } satisfies Body<'HeldNameList'> };
      }
      const confirmed = new URL(request.url()).searchParams.get('former_app') === 'true';
      if ((released?.former_app ?? []).length > 0 && !confirmed) {
        return problem(409, 'former-app-address');
      }
      this.heldNames.set(
        domain,
        names.filter((one) => one !== released),
      );
      return released === undefined
        ? problem(404, 'not-found')
        : { status: 200, body: { dry_run: false, released } satisfies Body<'HeldNameReleased'> };
    }
    if (method === 'GET') {
      const list = [...this.zones].toSorted(([one], [other]) => (one < other ? -1 : 1));
      return {
        status: 200,
        body: { zones: list.map(([name, zone]) => this.#zoneDocument(name, zone)) },
      };
    }
    const headers = request.headers();
    const stored = this.zones.get(domain);
    const [match, noneMatch] = [headers['if-match'], headers['if-none-match']];
    if ((match === undefined) === (noneMatch === undefined)) {
      throw new Error('a write of a zone names the version it is based on, one way');
    }
    const dry = new URL(request.url()).searchParams.get('dry_run') === 'true';
    const wanted = method === 'DELETE' ? undefined : (request.postDataJSON() as Body<'Zone'>);
    if (wanted !== undefined && !/^(?:[a-z0-9-]+\.)+[a-z][a-z0-9-]*$/.test(domain)) {
      return problem(400, 'bad-request');
    }
    const logins = [...this.people.map(({ login }) => login), ...this.services.keys()];
    const unknown = (wanted?.hosting_accounts ?? []).findIndex((one) => !logins.includes(one));
    if (unknown >= 0) {
      return wrongField(`hosting_accounts/${String(unknown)}`);
    }
    if (
      match === undefined
        ? stored !== undefined
        : stored === undefined || match !== `"z${String(stored.version)}"`
    ) {
      return problem(412, 'precondition-failed');
    }
    if (
      wanted !== undefined &&
      [...this.zones].some(
        ([other, zone]) =>
          other !== domain &&
          this.#siteBase(other, zone.settings) === this.#siteBase(domain, wanted),
      )
    ) {
      return problem(409, 'conflict');
    }
    const stranded = this.#stranded(domain, wanted);
    if (stranded !== undefined) {
      return stranded;
    }
    if (wanted === undefined) {
      if (!dry) {
        this.zones.delete(domain);
      }
      return { status: 200, body: { result: 'deleted', dry_run: dry, diff: [] } };
    }
    const unchanged = JSON.stringify(wanted) === JSON.stringify(stored?.settings);
    const next: MockZone = unchanged
      ? { version: 1, ...stored, settings: wanted }
      : { ...stored, settings: wanted, version: (stored?.version ?? 0) + 1 };
    if (!dry) {
      this.zones.set(domain, next);
    }
    const result = stored === undefined ? 'created' : unchanged ? 'unchanged' : 'updated';
    return {
      status: result === 'created' && !dry ? 201 : 200,
      body: {
        result,
        dry_run: dry,
        diff: [],
        resource: this.#zoneDocument(domain, next),
        held_name: [...this.heldNames.values()].flat().find(({ address }) => address === domain),
      },
    };
  }

  /** The number of an account, as the audit log has it. */
  #id(login: string): number {
    const person = this.people.findIndex((one) => one.login === login);
    return person >= 0 ? person + 1 : [...this.services.keys()].indexOf(login) + 21;
  }

  /** The audit log (ADR 0035): an answer ends after `auditScan` rows, found or not. */
  #log(query: URLSearchParams): Answer {
    const [actor, from, until, after] = ['actor', 'from', 'until', 'after'].map(
      (name) => query.get(name) ?? '',
    );
    const rest = this.audit.filter(({ id }) => after === '' || id < Number(after));
    const seen = rest.slice(0, this.auditScan);
    const found = seen.filter(
      (row) =>
        (actor === '' ||
          (actor === 'none'
            ? (row.actor ?? '') === ''
            : `${row.actor ?? ''}/`.startsWith(`${actor ?? ''}/`))) &&
        (['action', 'kind', 'key', 'category'] as const).every((name) =>
          [null, row[name]].includes(query.get(name)),
        ) &&
        (from === '' || row.at >= (from ?? '')) &&
        (until === '' || row.at < (until ?? '')),
    );
    const last = seen.at(-1);
    return {
      status: 200,
      body: { entries: found, ...(rest.length > seen.length && last ? { next: last.id } : {}) },
    };
  }

  /** The tokens that the account made for others: they go with its rights. */
  #affected(login: string, dry: boolean): object {
    const gone = this.tokens.filter(({ maker }) => maker === login);
    if (!dry) {
      this.tokens = this.tokens.filter((one) => !gone.includes(one));
    }
    return gone.length === 0 ? {} : { affected_tokens: gone.map((one) => this.#token(one)) };
  }

  #revokeAll(owner: string, request: Request): Answer {
    const dry = new URL(request.url()).searchParams.get('dry_run') === 'true';
    const gone = this.tokens.filter((one) => one.owner === owner || one.maker === owner);
    if (!dry) {
      this.tokens = this.tokens.filter((one) => !gone.includes(one));
    }
    return {
      status: 200,
      body: { dry_run: dry, revoked: gone.length, tokens: gone.map((one) => this.#token(one)) },
    };
  }

  #invite(method: string, id: string, request: Request): Answer {
    const view = ([number, email]: readonly [number, string | undefined]): object => ({
      id: number,
      ...(email === undefined ? {} : { email }),
      ...this.invitedBy.get(number),
      created_at: '2026-12-22T12:00:00Z',
      expires_at: '2026-12-29T12:00:00Z',
    });
    if (method === 'GET') {
      return { status: 200, body: { invitations: [...this.invitations].map(view) } };
    }
    if (method === 'DELETE') {
      return this.invitations.delete(Number(id)) ? { status: 204 } : problem(404, 'not-found');
    }
    const { email } = request.postDataJSON() as Body<'InvitationRequest'>;
    if (typeof email === 'string' && !email.includes('@')) {
      return wrongField('email');
    }
    const number = Math.max(0, ...this.invitations.keys()) + 1;
    this.invitations.set(number, email ?? undefined);
    this.invitedBy.set(number, {
      created_by: ALICE.login,
      actor: `user:${String(this.#id(ALICE.login))}/session`,
    });
    return {
      status: 201,
      body: {
        ...view([number, email ?? undefined]),
        token: INVITATION,
        link: `${this.#origin}/register#invitation=${INVITATION}`,
      },
    };
  }

  /** The list of the own sessions, and the end of one, which needs a fresh session (ADR 0075). */
  #ownSessions(operation: string): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (operation === 'GET /account/sessions') {
      return {
        status: 200,
        body: { sessions: [...this.sessions] } satisfies Body<'SessionList'>,
      };
    }
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    const ended = this.sessions.find(({ id }) => operation === `DELETE /account/sessions/${id}`);
    if (ended === undefined) {
      return problem(404, 'not-found');
    }
    this.sessions = this.sessions.filter((one) => one !== ended);
    return ended.current ? this.#leave({ status: 204 }) : { status: 204 };
  }

  /** Signs a person out everywhere, with the tokens and the edit links when the request says so. */
  #signOutPerson(login: string, query: URLSearchParams): Answer {
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (login === ALICE.login) {
      return problem(409, 'own-account');
    }
    const stored = this.people.find((one) => one.login === login);
    if (stored === undefined) {
      return problem(404, 'not-found');
    }
    this.people = this.people.map((one) => (one === stored ? { ...one, sessions: 0 } : one));
    const tokens = query.get('revoke_tokens') === 'true';
    const revoked = tokens ? this.tokens.filter(({ owner }) => owner === login).length : 0;
    if (tokens) {
      this.tokens = this.tokens.filter(({ owner }) => owner !== login);
    }
    return {
      status: 200,
      body: {
        ended: stored.sessions,
        revoked_tokens: revoked,
        ended_edit_links: query.get('end_edit_links') === 'true' ? 1 : 0,
      } satisfies Body<'EndedSessions'>,
    };
  }

  /** The whole time for a second factor again (ADR 0080). */
  #release(login: string): Answer {
    const stored = this.people.find((one) => one.login === login);
    if (stored === undefined) {
      return problem(404, 'not-found');
    }
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    const released: MockPerson = {
      ...stored,
      factorUntil: '2099-01-21T12:00:00Z',
      factorOverdue: false,
    };
    this.people = this.people.map((one) => (one === stored ? released : one));
    return {
      status: 200,
      body: {
        result: 'updated',
        dry_run: false,
        ended_sessions: 0,
        resource: this.#account(released),
      },
    };
  }

  /** Whether a person can sign in through the provider only (ADR 0081); `bob` is linked with it, nobody else. */
  #signInOf(method: string, login: string, request: Request): Answer {
    const stored = this.people.find((one) => one.login === login);
    if (stored === undefined) {
      return problem(404, 'not-found');
    }
    const document = (
      { providerUntil }: MockPerson,
      version: number,
    ): Body<'AccountSignInDocument'> => ({
      provider_only: providerUntil !== undefined,
      meta: {
        etag: `"v${String(version)}"`,
        login,
        ...(providerUntil === undefined ? {} : { access_until: providerUntil }),
      },
    });
    if (method === 'GET') {
      return { status: 200, body: document(stored, stored.version) };
    }
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (!this.#basedOn(request, stored.version)) {
      return problem(412, 'precondition-failed');
    }
    const { provider_only: restrict } = request.postDataJSON() as Body<'AccountSignIn'>;
    if (restrict && login !== 'bob') {
      return problem(409, 'no-linked-provider');
    }
    const dry = new URL(request.url()).searchParams.get('dry_run') === 'true';
    const written: MockPerson = {
      ...stored,
      sessions: 0,
      version: stored.version + 1,
      providerUntil: restrict ? '2099-01-06T12:00:00Z' : undefined,
    };
    const revoked = restrict ? {} : this.#affected(login, dry);
    if (!dry) {
      this.people = this.people.map((one) => (one === stored ? written : one));
    }
    return {
      status: 200,
      body: {
        result: 'updated',
        dry_run: dry,
        diff: [],
        removed: {
          password: restrict,
          authenticator: false,
          recovery_codes: 0,
          passkeys: restrict ? 2 : 0,
          reset_link: false,
        },
        ended_sessions: stored.sessions,
        waiting_tokens: 0,
        continuing_tokens: 0,
        second_factor_left_to_provider: restrict,
        ...revoked,
        resource: document(written, written.version),
      } satisfies Body<'AccountSignInWritten'>,
    };
  }

  /** The accounts of people (ADR 0033): pages of `peoplePerPage`, and the rules of a change. */
  #person(method: string, login: string, request: Request): Answer {
    const { searchParams: query } = new URL(request.url());
    if (login === '') {
      const [search, role, state, after] = ['search', 'role', 'state', 'after'].map(
        (name) => query.get(name) ?? '',
      );
      const found = this.people
        .filter(
          (one) =>
            (one.login.includes(search ?? '') || (one.email ?? '').includes(search ?? '')) &&
            (role === '' || one.role === role) &&
            (state === '' || one.state === state) &&
            one.login > (after ?? ''),
        )
        .toSorted((a, b) => (a.login < b.login ? -1 : 1));
      const page = found.slice(0, this.peoplePerPage);
      return {
        status: 200,
        body: {
          users: page.map((one) => this.#account(one)),
          ...(found.length > page.length ? { next: page.at(-1)?.login } : {}),
        },
      };
    }
    const stored = this.people.find((one) => one.login === login);
    if (stored === undefined) {
      return problem(404, 'not-found');
    }
    if (method === 'GET') {
      return { status: 200, body: this.#account(stored) };
    }
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (!this.#basedOn(request, stored.version)) {
      return problem(412, 'precondition-failed');
    }
    const usable = this.people.filter((one) => one.role === 'admin' && one.state === 'active');
    if (method === 'DELETE') {
      if (usable.length === 1 && usable[0] === stored) {
        return problem(409, 'last-admin');
      }
      if (this.filesOf.includes(login)) {
        return problem(409, 'site-files-remain');
      }
      const only = query.get('dry_run') === 'true';
      if (!only) {
        this.people = this.people.filter((one) => one !== stored);
      }
      return { status: 200, body: this.#gone(login, stored.email, stored.sessions, only) };
    }
    const wanted = request.postDataJSON() as Body<'AdminAccountSpec'>;
    const leaving =
      stored.role === 'admin' && (wanted.role !== 'admin' || wanted.state !== 'active');
    if (leaving && usable.length === 1 && usable[0] === stored) {
      return problem(409, 'last-admin');
    }
    if (login === ALICE.login) {
      return problem(409, 'own-account');
    }
    const demoted = stored.role === 'admin' && wanted.role !== 'admin';
    const written = {
      ...stored,
      ...wanted,
      sessions: 0,
      version: stored.version + 1,
      former: stored.former === true || demoted,
    };
    const dry = query.get('dry_run') === 'true';
    if (!dry) {
      this.people = this.people.map((one) => (one === stored ? written : one));
    }
    const toCheck = [...this.services].filter(([, { role }]) => role !== 'user');
    return {
      status: 200,
      body: {
        result: 'updated',
        dry_run: dry,
        diff: [],
        ended: { sessions: stored.sessions, tokens: 0, invitations: 0, reset_links: 0 },
        ...this.#affected(login, dry),
        resource: this.#account(written),
        ...(leaving && toCheck.length > 0
          ? { service_accounts_to_check: toCheck.map(([name]) => name) }
          : {}),
      },
    };
  }

  #account({
    login,
    email,
    role,
    state,
    version,
    former,
    factorUntil,
    factorOverdue,
    providerUntil,
  }: MockPerson): object {
    return {
      role,
      state,
      meta: {
        id: this.#id(login),
        login,
        etag: `"v${String(version)}"`,
        ...(email === undefined ? {} : { email }),
        created_at: '2026-12-20T12:00:00Z',
        updated_at: '2026-12-20T12:00:00Z',
        has_password: providerUntil === undefined,
        second_factor: false,
        ...(factorUntil === undefined ? {} : { second_factor_until: factorUntil }),
        second_factor_overdue: factorOverdue === true,
        ...(providerUntil === undefined
          ? {}
          : {
              provider_only_since: '2026-12-21T12:00:00Z',
              provider_access_until: providerUntil,
            }),
        ...(former === true ? { admin_until: '2026-12-21T12:00:00Z' } : {}),
      },
    };
  }

  /** `bob` is the one other person; links for admins and service accounts are refused. */
  #resetLink(login: string): Answer {
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (login === ALICE.login || this.services.has(login)) {
      return problem(403, 'forbidden');
    }
    return login === 'bob'
      ? {
          status: 201,
          body: {
            token: RESET_LINK,
            link: `${this.#origin}/password-reset#token=${RESET_LINK}`,
            expires_at: '2026-12-22T13:00:00Z',
          },
        }
      : problem(404, 'not-found');
  }

  /** Whether a write is based on `version` (`undefined`: on nothing being there). */
  #basedOn(request: Request, version: number | undefined): boolean {
    const headers = request.headers();
    const [match, noneMatch] = [headers['if-match'], headers['if-none-match']];
    if ((match === undefined) === (noneMatch === undefined)) {
      throw new Error('a write names the version it is based on, one way');
    }
    return match === undefined ? version === undefined : match === `"v${String(version)}"`;
  }

  #service(method: string, login: string, request: Request): Answer {
    const view = (one: string): object => ({
      role: this.services.get(one)?.role,
      meta: {
        id: this.#id(one),
        login: one,
        etag: `"v${String(this.services.get(one)?.version)}"`,
        created_at: '2026-12-20T12:00:00Z',
      },
    });
    if (method === 'GET' && login !== '') {
      return this.services.has(login)
        ? { status: 200, body: view(login) }
        : problem(404, 'not-found');
    }
    if (method === 'GET') {
      return { status: 200, body: { service_accounts: [...this.services.keys()].map(view) } };
    }
    const stored = this.services.get(login);
    // A higher role wakes tokens (ADR 0046); taking an account away needs no confirmation.
    if (method === 'PUT' && !this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (method === 'PUT' && (login === ALICE.login || login === 'bob')) {
      return problem(409, 'conflict');
    }
    if (!this.#basedOn(request, stored?.version)) {
      return problem(412, 'precondition-failed');
    }
    const dry = new URL(request.url()).searchParams.get('dry_run') === 'true';
    if (method === 'DELETE') {
      const own = this.sites.filter(({ owner }) => owner === login);
      const stranded = this.#inTheWay(
        own.map((site) => ({
          address: `${site.name}.${site.zone}`,
          ...site,
          reason: 'account_deleted' satisfies Body<'StrandingReason'>,
        })),
      );
      if (stranded !== undefined) {
        return stranded;
      }
      if (!dry) {
        this.services.delete(login);
        this.tokens = this.tokens.filter(({ owner }) => owner !== login);
      }
      return { status: 200, body: { result: 'deleted', dry_run: dry, diff: [] } };
    }
    const { role } = request.postDataJSON() as Body<'ServiceAccountSpec'>;
    const affected =
      stored !== undefined && role !== 'admin' && role !== stored.role
        ? this.#affected(login, dry)
        : {};
    const woken =
      stored !== undefined && stored.role !== 'admin' && role === 'admin'
        ? this.tokens.filter(
            ({ owner, scopes }) =>
              owner === login && scopes.some((scope) => scope.startsWith('admin:')),
          )
        : [];
    if (woken.length > 0) {
      Object.assign(affected, { woken_tokens: woken.map((one) => this.#token(one)) });
    }
    if (dry) {
      return {
        status: 200,
        body: { result: 'updated', dry_run: true, diff: [], resource: view(login), ...affected },
      };
    }
    this.services.set(login, { role, version: (stored?.version ?? 0) + 1 });
    return {
      status: stored === undefined ? 201 : 200,
      body: {
        result: stored === undefined ? 'created' : 'updated',
        dry_run: false,
        diff: [],
        resource: view(login),
        ...affected,
      },
    };
  }

  #token({ owner, name, scopes, expires, prefix, version = 1, created }: MockToken): object {
    return {
      scopes,
      expires_at: expires,
      meta: {
        id: 11,
        owner,
        name,
        prefix: prefix ?? API_SECRET.slice(0, 12),
        etag: `"v${String(version)}"`,
        created_at: created ?? '2026-12-20T12:00:00Z',
        updated_at: '2026-12-20T12:00:00Z',
        last_used_at: null,
      },
    };
  }

  #changeToken(
    method: string,
    owner: string,
    name: string,
    rotate: boolean,
    request: Request,
  ): Answer {
    const dry = new URL(request.url()).searchParams.get('dry_run') === 'true';
    if (method !== 'DELETE' && !this.fresh) {
      return problem(403, 'step-up-required');
    }
    const stored = this.tokens.find((one) => one.owner === owner && one.name === name);
    if (stored === undefined && method !== 'PUT') {
      return problem(404, 'not-found');
    }
    if (!this.#basedOn(request, stored === undefined ? undefined : (stored.version ?? 1))) {
      return problem(412, 'precondition-failed');
    }
    if (method === 'PUT') {
      const { scopes, expires_at: expires } = request.postDataJSON() as Body<'TokenSpec'>;
      const role = owner === ALICE.login ? this.role : this.services.get(owner)?.role;
      const allowed = role === 'admin';
      const beyond = scopes.findIndex((scope) => scope.startsWith('admin:') && !allowed);
      if (beyond >= 0) {
        return wrongField(`scopes/${String(beyond)}`);
      }
      if (stored !== undefined) {
        const narrowed = this.tokens.filter(
          (one) =>
            one.owner === owner &&
            one.madeBy === name &&
            one.scopes.some((scope) => !scopes.includes(scope)),
        );
        const changed: MockToken = {
          ...stored,
          scopes,
          expires: expires ?? null,
          version: (stored.version ?? 1) + 1,
        };
        if (!dry) {
          this.tokens = this.tokens
            .filter((one) => !narrowed.includes(one))
            .map((one) => (one === stored ? changed : one));
        }
        return {
          status: 200,
          body: {
            result: 'updated',
            dry_run: dry,
            diff: [],
            resource: this.#token(changed),
            ...(narrowed.length === 0 ? {} : { cascaded: narrowed.map((one) => this.#token(one)) }),
          },
        };
      }
      const made: MockToken = { owner, name, scopes, expires: expires ?? null };
      this.tokens = [...this.tokens, made];
      return {
        status: 201,
        body: {
          result: 'created',
          dry_run: false,
          diff: [],
          resource: this.#token(made),
          secret: API_SECRET,
        },
      };
    }
    if (stored === undefined) {
      return problem(404, 'not-found');
    }
    const children = this.tokens.filter((one) => one.owner === owner && one.madeBy === name);
    const cascaded = children.map((token) => this.#token(token));
    const rotated: MockToken = {
      ...stored,
      prefix: NEXT_API_SECRET.slice(0, 12),
    };
    if (!dry) {
      this.tokens = this.tokens
        .filter((one) => !children.includes(one) && (rotate || one !== stored))
        .map((one) => (one === stored ? rotated : one));
    }
    const more = cascaded.length === 0 ? {} : { cascaded };
    return {
      status: 200,
      body: rotate
        ? {
            dry_run: dry,
            resource: this.#token(rotated),
            ...(dry ? {} : { secret: NEXT_API_SECRET }),
            ...more,
          }
        : { result: 'deleted', dry_run: dry, diff: [], ...more },
    };
  }

  /** Why the stored SMTP password does not open; `undefined` when it does. */
  #reason(): string | undefined {
    if (this.keys.length === 0) {
      return 'key_not_configured';
    }
    if (!this.keys.includes(this.smtpKey)) {
      return 'key_missing';
    }
    return this.smtpMoved ? 'cannot_decrypt' : undefined;
  }

  /** The stored secrets (#152): the state of the keys, and encrypting again with the active one. */
  #secrets(request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (this.role !== 'admin') {
      return problem(403, 'forbidden');
    }
    const [active] = this.keys;
    const stored = isStored(this.setting('smtp')?.['password']);
    const reason = this.#reason();
    const usable = reason === undefined;
    if (request.method() === 'GET') {
      const ids = new Set([...this.keys, ...(stored ? [this.smtpKey] : [])]);
      return {
        status: 200,
        body: {
          writable: active !== undefined,
          active_key: active ?? null,
          reason: active === undefined ? 'key_not_configured' : null,
          keys: [...ids].map((id) => ({
            id,
            configured: this.keys.includes(id),
            secrets: stored && id === this.smtpKey ? 1 : 0,
          })),
          unavailable:
            stored && !usable ? [{ kind: 'settings', key: 'smtp', field: 'password', reason }] : [],
        },
      };
    }
    if (active === undefined) {
      return problem(409, 'secrets-not-configured');
    }
    const dry = new URL(request.url()).searchParams.get('dry_run') === 'true';
    const rewrapped = stored && usable && this.smtpKey !== active ? 1 : 0;
    if (!dry && rewrapped === 1) {
      this.smtpKey = active;
    }
    return {
      status: 200,
      body: { dry_run: dry, active_key: active, rewrapped, failed: stored && !usable ? 1 : 0 },
    };
  }

  /** A settings group (SPEC 10.2): conditional writes, dry runs and what they answer. */
  #setting(method: string, group: Group, request: Request): Answer {
    const stored = this.#settings.get(group);
    const { name: secretName, binding } = secretField(group);
    const answer = (value: Stored): Record<string, unknown> => ({
      ...value.value,
      meta: {
        ...(isStored(value.value[secretName])
          ? {
              secrets: {
                [secretName]: {
                  state: this.#reason() === undefined ? 'available' : 'unavailable',
                  set_at: '2026-12-18T10:00:00Z',
                  key_id: this.smtpKey,
                  ...(this.#reason() === undefined ? {} : { reason: this.#reason() }),
                },
              },
            }
          : {}),
        ...(this.managed.has(group) ? { managed: true } : {}),
        id: 'e'.repeat(8),
        etag: `"v${String(value.version)}"`,
        created_at: '2026-12-01T08:00:00Z',
        updated_at: '2026-12-20T08:00:00Z',
      },
    });
    if ((group === 'smtp' || group === 'oidc') && (!this.signedIn || this.role !== 'admin')) {
      return this.signedIn ? problem(403, 'forbidden') : problem(401, 'unauthenticated');
    }
    if (method === 'GET') {
      return stored === undefined
        ? problem(404, 'not-found')
        : { status: 200, body: answer(stored) };
    }
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (this.role !== 'admin') {
      return problem(403, 'forbidden');
    }
    if (STEP_UP_GROUPS.has(group) && !this.fresh) {
      return problem(403, 'step-up-required');
    }
    const headers = request.headers();
    const current = stored === undefined ? undefined : `"v${String(stored.version)}"`;
    const [match, noneMatch] = [headers['if-match'], headers['if-none-match']];
    if ((match === undefined) === (noneMatch === undefined)) {
      throw new Error(`${group}: a write names the version it is based on, one way`);
    }
    if (match === undefined ? stored !== undefined : match !== current) {
      return problem(412, 'precondition-failed');
    }
    const dry = new URL(request.url()).searchParams.get('dry_run') === 'true';
    const lost = (issuer: unknown): object =>
      group === 'oidc' && this.lostLogins !== undefined && stored?.value['issuer'] !== issuer
        ? { lost_logins: this.lostLogins }
        : {};
    if (method === 'DELETE') {
      const diff = this.managed.has(group) ? [{ pointer: '/meta/managed', before: true }] : [];
      if (!dry) {
        this.managed.delete(group);
        this.write(group, undefined);
      }
      return { status: 200, body: { result: 'deleted', dry_run: dry, diff, ...lost(undefined) } };
    }
    let value = request.postDataJSON() as Readonly<Record<string, unknown>>;
    const secret = value[secretName];
    const moved = binding.some((name) => stored?.value[name] !== value[name]);
    if (isStored(secret) && stored !== undefined && moved) {
      return problem(409, 'secret-needs-reentry');
    }
    const typed = typeof secret === 'object' && secret !== null && 'value' in secret;
    if (typed) {
      if (this.keys[0] === undefined) {
        return problem(409, 'secrets-not-configured');
      }
      // The value goes in and never comes out.
      value = { ...value, [secretName]: { stored: true } };
      if (!dry) {
        this.smtpKey = this.keys[0];
        this.smtpMoved = false;
      }
    }
    const names = value['names'];
    const bad = Array.isArray(names)
      ? names.findIndex((name) => !/^[a-z0-9-]{3,63}$/.test(String(name)))
      : -1;
    if (bad >= 0) {
      return wrongField(`names/${String(bad)}`);
    }
    if (!typed && stored !== undefined && JSON.stringify(stored.value) === JSON.stringify(value)) {
      return {
        status: 200,
        body: { result: 'unchanged', dry_run: dry, diff: [], resource: answer(stored) },
      };
    }
    const result = stored === undefined ? 'created' : 'updated';
    const demanded = group === 'second-factor' && value['required_for'] !== 'nobody';
    if (demanded && !this.secondFactor && this.passkeys.length === 0) {
      return problem(409, 'own-second-factor-missing');
    }
    if (!dry) {
      this.write(group, value);
    }
    const written = dry
      ? { value, version: this.#versions + 1 }
      : (this.#settings.get(group) ?? { value, version: 0 });
    return {
      status: result === 'created' && !dry ? 201 : 200,
      body: {
        result,
        dry_run: dry,
        diff: [],
        ...lost(value['issuer']),
        ...(demanded ? { factor_demand: { to_set_up: 2, without_password: 1, locked: 0 } } : {}),
        resource: answer(written),
      },
    };
  }

  #login({ login, password }: components['schemas']['LoginRequest']): Answer {
    if (login === BOB.login && password === BOB.password) {
      this.who = BOB;
      return this.#enter({});
    }
    if (login !== ALICE.login || password !== this.password) {
      return problem(401, 'invalid-credentials');
    }
    this.who = ALICE;
    if (this.secondFactor || this.passkeys.length > 0) {
      return {
        status: 202,
        body: {
          second_factor_required: true,
          challenge: CHALLENGE,
          expires_at: '2026-12-22T12:05:00Z',
          methods: [
            ...(this.secondFactor ? ['totp'] : []),
            ...(this.passkeys.length > 0 ? ['passkey'] : []),
            'recovery_code',
          ],
        } satisfies components['schemas']['SecondFactorChallenge'],
      };
    }
    if (this.outOfTime && this.#needsFactor) {
      return problem(403, 'second-factor-overdue');
    }
    return this.#enter({});
  }

  /** The way to the provider, which has answered at once: the address is the way back. */
  #toProvider(): Answer {
    this.providerOpen = true;
    const query = new URLSearchParams({
      state: PROVIDER_STATE,
      code: PROVIDER_CODE,
      iss: 'https://id.example.com/',
    });
    return {
      status: 200,
      body: {
        authorization_url: `${this.#origin}/login/oidc?${query.toString()}`,
        expires_at: '2026-12-22T12:10:00Z',
      } satisfies Body<'ProviderRedirect'>,
    };
  }

  /** Whether this is the answer of the provider to the one open trip, which it uses up. */
  #fromProvider(request: Request): boolean {
    const { state, code } = request.postDataJSON() as Body<'ProviderAnswer'>;
    const open = this.providerOpen;
    this.providerOpen = false;
    return open && state === PROVIDER_STATE && code === PROVIDER_CODE;
  }

  /** The link with an account at the provider, and the confirmation through it. */
  #identities(operation: string, request: Request): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (operation === 'GET /account/identities') {
      return {
        status: 200,
        body: { identities: this.linked ? [IDENTITY] : [] } satisfies Body<'IdentityList'>,
      };
    }
    const confirming = operation.startsWith('POST /auth/');
    if (!confirming && operation !== 'POST /account/identities' && !this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (operation.startsWith('DELETE ')) {
      if (!this.linked) {
        return problem(404, 'not-found');
      }
      if (!this.hasPassword && this.passkeys.length === 0) {
        return problem(409, 'last-login-method');
      }
      this.linked = false;
      this.#generation += 1;
      return {
        status: 200,
        body: {
          result: 'deleted',
          dry_run: false,
          csrf_token: this.token,
        } satisfies Body<'IdentityRemoved'>,
      };
    }
    if (this.provider === undefined) {
      return problem(409, 'oidc-not-configured');
    }
    if (this.linked !== confirming) {
      return problem(409, 'conflict');
    }
    if (operation.endsWith('/options')) {
      return this.#toProvider();
    }
    if (!this.#fromProvider(request)) {
      return wrongField('code');
    }
    this.#generation += 1;
    if (confirming) {
      this.fresh = true;
      return {
        status: 200,
        body: {
          expires_at: '2026-12-22T12:05:00Z',
          csrf_token: this.token,
        } satisfies Body<'StepUpState'>,
      };
    }
    this.linked = true;
    return {
      status: 201,
      body: {
        identity: IDENTITY,
        account_name: PROVIDER_NAME,
        csrf_token: this.token,
      } satisfies Body<'IdentityLinked'>,
    };
  }

  /** The sign-in through a provider (ADR 0043). The address it names is the way back, as if the provider had answered at once. */
  #throughProvider(operation: string, request: Request): Answer {
    if (this.provider === undefined) {
      return problem(409, 'oidc-not-configured');
    }
    if (operation === 'POST /auth/oidc/options') {
      return this.#toProvider();
    }
    if (operation === 'POST /auth/oidc/account') {
      const { ticket, login } = request.postDataJSON() as Body<'ProviderAccountRequest'>;
      if (ticket !== NAME_TICKET || this.#nameTries === 0) {
        return problem(401, 'invalid-credentials');
      }
      if (!/^[a-z0-9][a-z0-9._-]{1,30}[a-z0-9]$/.test(login)) {
        return wrongField('login');
      }
      this.#nameTries -= 1;
      return login === ALICE.login ? wrongField('login', 'taken') : this.#enter({});
    }
    if (!this.#fromProvider(request)) {
      return problem(401, 'invalid-credentials');
    }
    if (!this.newcomer) {
      return this.#enter({});
    }
    this.#nameTries = 5;
    return {
      status: 202,
      body: {
        ticket: NAME_TICKET,
        taken: ALICE.login,
        expires_at: '2026-12-22T12:10:00Z',
      } satisfies Body<'NameRequired'>,
    };
  }

  #profile(): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    return {
      status: 200,
      body: {
        login: this.who.login,
        email: this.who.email,
        role: this.role,
        kind: 'person',
        created_at: '2026-01-05T12:00:00Z',
        has_password: this.hasPassword,
        provider_only: this.providerUntil !== undefined,
        ...(this.providerUntil === undefined ? {} : { provider_access_until: this.providerUntil }),
      } satisfies Body<'AccountProfile'>,
    };
  }

  /** Whether a secret of a link works; it does once. */
  #redeem(secret: string | null | undefined, expected: string): boolean {
    return secret === expected && !this.#spent.has(expected);
  }

  #register({ login, password, invitation }: Body<'RegisterRequest'>): Answer {
    const invited = this.#redeem(invitation, INVITATION);
    if (this.signup === 'oidc-only' || (this.signup !== 'open' && (invitation ?? '') === '')) {
      return problem(403, 'signup-closed');
    }
    if ((invitation ?? '') !== '' && !invited) {
      return wrongField('invitation');
    }
    if (login !== ALICE.login) {
      return wrongField('login', 'taken');
    }
    if (password.length < 12) {
      return wrongField('password');
    }
    this.#spent.add(INVITATION);
    this.password = password;
    return { ...this.#enter({}), status: 201 };
  }

  /** Signs out everywhere, and ends the edit links when the request says so. */
  #leaveEverywhere(request: Request): Answer {
    const all = new URL(request.url()).searchParams.get('end_edit_links') === 'true';
    const ended = this.signedIn && all ? this.texts.endLinks() : 0;
    return this.#leave({
      status: 200,
      body: { ended: 3, revoked_tokens: 0, ended_edit_links: ended },
    });
  }

  #reset({ token, password, end_edit_links }: ResetBody): Answer {
    if (!this.#redeem(token, RESET_LINK)) {
      return wrongField('token');
    }
    if (password.length < 12) {
      return wrongField('password');
    }
    this.#spent.add(RESET_LINK);
    this.password = password;
    this.signedIn = false;
    if (end_edit_links === true) {
      this.texts.endLinks();
    }
    return { status: 204 };
  }

  #stepUp({ password, code }: { password: string; code?: string }): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (password !== this.password) {
      return wrongField('password');
    }
    const right =
      code === ALICE.recoveryCode.replaceAll('-', '') || (this.secondFactor && code === ALICE.code);
    if ((this.secondFactor || this.passkeys.length > 0) && !right) {
      return wrongField('code', code === undefined ? 'missing_field' : 'invalid_value');
    }
    this.fresh = true;
    this.#generation += 1;
    return {
      status: 200,
      body: { expires_at: '2026-12-22T12:05:00Z', csrf_token: this.token },
    };
  }

  /** The second factor of the account (ADR 0020). */
  #manage(operation: string, request: Request): Answer {
    if (operation === 'GET /account/second-factor') {
      return {
        status: 200,
        body: {
          totp: this.secondFactor ? 'active' : this.enrolling ? 'pending' : 'off',
          enabled_at: this.secondFactor ? '2026-12-20T12:00:00Z' : null,
          recovery_codes_remaining:
            this.secondFactor || this.passkeys.length > 0 ? this.codesLeft : 0,
          failed_attempts: this.failedAttempts,
          passkeys: this.passkeys.length,
          required: this.#needsFactor,
          ...(this.#needsFactor ? { set_up_until: '2099-01-21T12:00:00Z' } : {}),
        } satisfies Body<'SecondFactorState'>,
      };
    }
    if (operation === 'POST /account/totp/confirm') {
      if (!this.enrolling) {
        return problem(409, 'conflict');
      }
      if ((request.postDataJSON() as { code: string }).code !== ALICE.code) {
        return wrongField('code');
      }
      this.enrolling = false;
      this.secondFactor = true;
      this.codesLeft = RECOVERY_CODES.length;
      this.#generation += 1;
      return {
        status: 200,
        body: {
          codes: [...RECOVERY_CODES],
          csrf_token: this.token,
          generated_at: '2026-12-22T12:00:00Z',
        },
      };
    }
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (operation === 'POST /account/totp') {
      if (this.secondFactor) {
        return problem(409, 'conflict');
      }
      this.enrolling = true;
      return {
        status: 201,
        body: {
          secret: TOTP_SECRET,
          uri: `otpauth://totp/stuff.example:alice?secret=${TOTP_SECRET}&issuer=stuff.example&algorithm=SHA1&digits=6&period=30`,
          issuer: 'stuff.example',
          algorithm: 'SHA1',
          digits: 6,
          period: 30,
          expires_at: '2026-12-22T12:15:00Z',
        },
      };
    }
    if (
      !this.secondFactor &&
      (operation === 'DELETE /account/totp' || this.passkeys.length === 0)
    ) {
      return problem(operation === 'DELETE /account/totp' ? 404 : 409, 'conflict');
    }
    if (operation === 'POST /account/recovery-codes') {
      this.codesLeft = RECOVERY_CODES.length;
      return {
        status: 200,
        body: { codes: [...RECOVERY_CODES], generated_at: '2026-12-22T12:00:00Z' },
      };
    }
    this.secondFactor = false;
    this.#generation += 1;
    return { status: 200, body: { csrf_token: this.token } };
  }

  /** The passkeys of the account and their ceremonies (ADR 0031). No signature is checked. */
  #passkey(operation: string, request: Request): Answer {
    const signIn = operation.startsWith('POST /auth/passkey');
    if (!signIn && !this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (operation === 'GET /account/passkeys') {
      return { status: 200, body: { passkeys: this.passkeys.map((one) => one.document) } };
    }
    if (operation.endsWith('/options')) {
      return this.#startCeremony(operation);
    }
    if (operation === 'POST /account/passkeys') {
      return this.#addPasskey(request.postDataJSON() as NewPasskey);
    }
    if (!operation.startsWith('POST ')) {
      return this.#editPasskey(operation, request);
    }
    const { ceremony, credential } = request.postDataJSON() as Body<'PasskeyAssertionRequest'>;
    const open = this.#finishes(ceremony, 'webauthn.get', credential.response.clientDataJSON);
    const known = open && this.passkeys.some((one) => one.credential === credential.id);
    if (signIn) {
      return known ? this.#enter({}) : problem(401, 'invalid-credentials');
    }
    return known ? this.#confirmed() : wrongField('credential');
  }

  #startCeremony(operation: string): Answer {
    if (!this.passkeysOffered) {
      return problem(409, 'passkeys-unavailable');
    }
    if (operation.startsWith('POST /account') && !this.fresh) {
      return problem(403, 'step-up-required');
    }
    const rpId = new URL(this.#origin).hostname;
    const ceremony = `ceremony-${String(this.#ceremonies.size + 1)}`;
    const challenge = Buffer.from(`challenge of ${ceremony}`.padEnd(32)).toString('base64url');
    this.#ceremonies.set(ceremony, challenge);
    const known = this.passkeys.map((one) => ({
      type: 'public-key',
      id: one.credential,
      transports: ['internal'],
    }));
    const options = operation.startsWith('POST /account')
      ? ({
          rp: { id: rpId, name: rpId },
          user: {
            id: Buffer.from('user-of-alice').toString('base64url'),
            name: ALICE.login,
            displayName: ALICE.login,
          },
          challenge,
          pubKeyCredParams: [
            { type: 'public-key', alg: -7 },
            { type: 'public-key', alg: -257 },
          ],
          timeout: CEREMONY_MS,
          excludeCredentials: known,
          authenticatorSelection: {
            residentKey: 'required',
            requireResidentKey: true,
            userVerification: 'required',
          },
          attestation: 'none',
        } satisfies Body<'CreationOptions'>)
      : ({
          challenge,
          timeout: CEREMONY_MS,
          rpId,
          // For a sign-in without a name the server does not say whose passkeys it would take.
          allowCredentials: operation === 'POST /auth/passkey/options' ? [] : known,
          userVerification: 'required',
        } satisfies Body<'RequestOptions'>);
    return {
      status: 200,
      body: { ceremony, expires_at: '2026-12-22T12:05:00Z', public_key: options },
    };
  }

  /** Whether the answer belongs to a ceremony that is open; it works once, a wrong answer included. */
  #finishes(ceremony: string, type: string, clientDataJSON: string): boolean {
    const challenge = this.#ceremonies.get(ceremony);
    this.#ceremonies.set(ceremony, undefined);
    return (
      challenge !== undefined &&
      answersCeremony(clientDataJSON, { type, challenge, origin: this.#origin })
    );
  }

  #confirmed(): Answer {
    this.fresh = true;
    this.#generation += 1;
    return {
      status: 200,
      body: { expires_at: '2026-12-22T12:05:00Z', csrf_token: this.token },
    };
  }

  #addPasskey({ ceremony, name, credential }: NewPasskey): Answer {
    if (!this.#finishes(ceremony, 'webauthn.create', credential.response.clientDataJSON)) {
      return wrongField('credential');
    }
    if (name.length > 64) {
      return wrongField('name');
    }
    const first = !this.secondFactor && this.passkeys.length === 0;
    const added = knownPasskey(this.passkeys.length + 1, name, credential.id);
    this.passkeys.push(added);
    this.#generation += 1;
    if (first) {
      this.codesLeft = RECOVERY_CODES.length;
    }
    return {
      status: 201,
      body: {
        passkey: added.document,
        csrf_token: this.token,
        recovery_codes: first
          ? { codes: [...RECOVERY_CODES], generated_at: '2026-12-22T12:00:00Z' }
          : null,
      },
    };
  }

  #editPasskey(operation: string, request: Request): Answer {
    const removing = operation.startsWith('DELETE ');
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    const at = this.passkeys.findIndex((one) => operation.endsWith(`/${one.document.meta.id}`));
    const found = this.passkeys[at];
    if (found === undefined) {
      return problem(404, 'not-found');
    }
    const { meta } = found.document;
    if (removing) {
      if (this.passkeys.length === 1 && !this.hasPassword) {
        return problem(409, 'last-login-method');
      }
      const others = this.passkeys.filter((one) => one !== found);
      if (
        meta.usable &&
        others.length > 0 &&
        !others.some((one) => one.document.meta.usable) &&
        !this.secondFactor &&
        this.codesLeft === 0
      ) {
        return problem(409, 'last-second-factor');
      }
      this.passkeys.splice(at, 1);
      this.#generation += 1;
      return { status: 200, body: { csrf_token: this.token } };
    }
    if (request.headers()['if-match'] !== meta.etag) {
      return problem(412, 'precondition-failed');
    }
    const { name } = request.postDataJSON() as { name: string };
    const document = { name, meta: { ...meta, etag: `${meta.etag.slice(0, -1)}+"` } };
    this.passkeys[at] = { ...found, document };
    return { status: 200, body: { result: 'updated', resource: document } };
  }

  #change(body: { current_password: string; new_password: string }): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    if (!this.fresh) {
      return problem(403, 'step-up-required');
    }
    if (body.current_password !== this.password) {
      return wrongField('current_password');
    }
    if (body.new_password.length < 12) {
      return wrongField('new_password');
    }
    this.password = body.new_password;
    return { status: 204 };
  }

  #confirm({ challenge, code }: components['schemas']['SecondFactorLoginRequest']): Answer {
    const recovery = code === ALICE.recoveryCode.replaceAll('-', '');
    if (challenge !== CHALLENGE || (code !== ALICE.code && !recovery)) {
      return problem(401, 'invalid-credentials');
    }
    if (recovery) {
      this.codesLeft -= 1;
    }
    return this.#enter(recovery ? { recovery_codes_remaining: this.codesLeft } : {});
  }

  #enter(more: Partial<SessionState>): Answer {
    this.signedIn = true;
    this.#generation += 1;
    return { status: 200, body: { ...this.#state(), ...more } };
  }

  #leave(answer: Answer): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    this.signedIn = false;
    this.#generation += 1;
    return answer;
  }

  #state(): SessionState {
    if (!this.signedIn) {
      return { authenticated: false, csrf_token: this.token };
    }
    return {
      authenticated: true,
      csrf_token: this.token,
      ...(this.held ? { second_factor_setup_required: true } : {}),
      ...(this.locked ? { second_factor_overdue: true } : {}),
      user: { login: this.who.login, role: this.role, kind: 'person' },
      session: {
        created_at: '2026-12-22T09:30:00Z',
        idle_expires_at: '2026-12-29T09:30:00Z',
        absolute_expires_at: '2027-01-21T09:30:00Z',
      },
    };
  }
}
