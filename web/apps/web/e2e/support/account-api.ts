import type { BrowserContext, Request, Route } from '@playwright/test';
import type { components } from '@stuffcloud/api-client';
import { API_PREFIX, APPEARANCE_SETTING } from './network.ts';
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

/** The secrets of an invitation and of a reset link, once each. */
export const INVITATION = 'ab'.repeat(32);
export const RESET_LINK = 'cd'.repeat(32);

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

type Body<Name extends keyof components['schemas']> = components['schemas'][Name];

interface NewPasskey {
  readonly ceremony: string;
  readonly name: string;
  readonly credential: Body<'NewCredential'>;
}

export class AccountApi {
  /** Whether the browser has a session. */
  signedIn = false;
  /** Whether the account has a second factor. */
  secondFactor = false;
  /** Whether a set-up of one was started and not finished. */
  enrolling = false;
  /** Wrong codes in a row since the last right one. */
  failedAttempts = 0;
  /** Who may register; `undefined` while no admin has written the setting (then `invite-only` holds). */
  signup: Body<'SignupMode'> | undefined;
  /** Whether the instance sends mail. */
  mail = true;
  /** Whether the session has confirmed its password or a passkey lately; a password change needs that. */
  fresh = false;
  /** The password that works right now. */
  password: string = ALICE.password;
  /** The passkeys of the account: each is a second factor too (ADR 0031). */
  readonly passkeys: KnownPasskey[] = [];
  /** Whether the instance has passkeys at its address. */
  passkeysOffered = true;
  /** Whether the account can sign in without its passkeys. */
  hasPassword = true;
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
    if (pathname === APPEARANCE_SETTING) {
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
    });
  }

  #answer(operation: string, request: Request, token: string | undefined): Answer {
    if (request.method() !== 'GET' && token !== this.token) {
      return problem(403, 'csrf-rejected', 'the CSRF token does not match');
    }
    if (operation.includes('/passkey')) {
      return this.#passkey(operation, request);
    }
    switch (operation) {
      case 'GET /auth/session':
        return { status: 200, body: this.#state() };
      case 'GET /settings/signup':
        return this.signup === undefined
          ? problem(404, 'not-found')
          : { status: 200, body: { mode: this.signup } };
      case 'GET /features':
        return {
          status: 200,
          body: {
            mail: this.mail,
            password_min_length: 12,
            passkeys: this.passkeysOffered,
          } satisfies Body<'Features'>,
        };
      case 'GET /account':
        return this.#profile();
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
        return this.#reset(request.postDataJSON() as { token: string; password: string });
      case 'POST /auth/step-up':
        return this.#stepUp(request.postDataJSON() as { password: string; code?: string });
      case 'POST /account/password':
        return this.#change(
          request.postDataJSON() as { current_password: string; new_password: string },
        );
      case 'POST /auth/login':
        return this.#login(request.postDataJSON() as components['schemas']['LoginRequest']);
      case 'POST /auth/login/second-factor':
        return this.#confirm(
          request.postDataJSON() as components['schemas']['SecondFactorLoginRequest'],
        );
      case 'DELETE /auth/session':
        return this.#leave({ status: 204 });
      case 'DELETE /auth/sessions':
        return this.#leave({ status: 200, body: { ended: 3, revoked_tokens: 0 } });
      default:
        this.unknown.push(operation);
        return problem(404, 'not-found');
    }
  }

  #login({ login, password }: components['schemas']['LoginRequest']): Answer {
    if (login !== ALICE.login || password !== this.password) {
      return problem(401, 'invalid-credentials');
    }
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
    return this.#enter({});
  }

  #profile(): Answer {
    if (!this.signedIn) {
      return problem(401, 'unauthenticated');
    }
    return {
      status: 200,
      body: {
        login: ALICE.login,
        email: ALICE.email,
        role: 'user',
        kind: 'person',
        created_at: '2026-01-05T12:00:00Z',
        has_password: this.hasPassword,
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

  #reset({ token, password }: { token: string; password: string }): Answer {
    if (!this.#redeem(token, RESET_LINK)) {
      return wrongField('token');
    }
    if (password.length < 12) {
      return wrongField('password');
    }
    this.#spent.add(RESET_LINK);
    this.password = password;
    this.signedIn = false;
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
    if (removing && !this.fresh) {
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
      user: { login: ALICE.login, role: 'user', kind: 'person' },
      session: {
        created_at: '2026-12-22T09:30:00Z',
        idle_expires_at: '2026-12-29T09:30:00Z',
        absolute_expires_at: '2027-01-21T09:30:00Z',
      },
    };
  }
}
