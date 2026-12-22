import type { BrowserContext, Request, Route } from '@playwright/test';
import type { components } from '@stuffcloud/api-client';
import { API_PREFIX, APPEARANCE_SETTING } from './network.ts';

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
} as const;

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

export class AccountApi {
  /** Whether the browser has a session. */
  signedIn = false;
  /** Whether the account has a second factor. */
  secondFactor = false;
  /** Every call so far, in order. */
  readonly calls: Call[] = [];
  /** Calls of operations the mock does not know. */
  readonly unknown: string[] = [];
  readonly #origin: string;
  readonly #planned = new Map<string, Planned[]>();
  #generation = 0;
  #codes = 8;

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
    switch (operation) {
      case 'GET /auth/session':
        return { status: 200, body: this.#state() };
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
    if (login !== ALICE.login || password !== ALICE.password) {
      return problem(401, 'invalid-credentials');
    }
    if (this.secondFactor) {
      return {
        status: 202,
        body: {
          second_factor_required: true,
          challenge: CHALLENGE,
          expires_at: '2026-12-22T12:05:00Z',
          methods: ['totp', 'recovery_code'],
        } satisfies components['schemas']['SecondFactorChallenge'],
      };
    }
    return this.#enter({});
  }

  #confirm({ challenge, code }: components['schemas']['SecondFactorLoginRequest']): Answer {
    const recovery = code === ALICE.recoveryCode.replaceAll('-', '');
    if (challenge !== CHALLENGE || (code !== ALICE.code && !recovery)) {
      return problem(401, 'invalid-credentials');
    }
    if (recovery) {
      this.#codes -= 1;
    }
    return this.#enter(recovery ? { recovery_codes_remaining: this.#codes } : {});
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
