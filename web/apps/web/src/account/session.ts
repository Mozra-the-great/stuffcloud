import {
  createStuffcloudClient,
  type components,
  type StuffcloudClient,
} from '@stuffcloud/api-client';
import {
  isProblem,
  isRotation,
  isSessionState,
  readChallenge,
  retryAfter,
  type Challenge,
  type SessionAnswer,
} from './answers.ts';

/**
 * The session of this browser, for the account pages only (#141, ADR 0028). Nothing outside them imports
 * this module, so a visitor who never opens one loads none of it and the tools never ask the server who
 * is there.
 *
 * The CSRF token is held in memory, never in a storage. A password, a code or a challenge passes through
 * and is not kept; no error carries one.
 */

/** Who is signed in, as far as the server has said. */
export type SessionView =
  | { readonly kind: 'unknown' }
  | { readonly kind: 'signed-out' }
  | {
      readonly kind: 'signed-in';
      readonly login: string;
      /** When the session started. */
      readonly since: Date | undefined;
    };

/** Why a request did not work, whatever it asked for. */
export type Failure =
  /** Too many failed attempts; `seconds` until the next one is checked, when the server says so. */
  | { readonly kind: 'wait'; readonly seconds: number | undefined }
  /** The authenticator app is locked; a recovery code still works. */
  | { readonly kind: 'locked' }
  /** The server cannot check codes of authenticator apps; a recovery code still works. */
  | { readonly kind: 'app-unavailable' }
  /** No usable answer: no network, no API at this address, an error of the server. */
  | { readonly kind: 'unreachable' }
  /** The server refused the request itself (not the credentials). */
  | { readonly kind: 'refused' };

/** Why a sign-in did not work. */
export type Refusal =
  /** Wrong name, password or code, or the second step has ended: the server does not say which. */
  { readonly kind: 'invalid' } | Failure;

export type SignInResult =
  | {
      readonly kind: 'signed-in';
      /** How many recovery codes are left, when this sign-in used one. */
      readonly recoveryCodesLeft: number | undefined;
    }
  | { readonly kind: 'second-step'; readonly challenge: Challenge }
  | Refusal;

export type SignOutResult =
  | { readonly kind: 'signed-out'; readonly ended: number | undefined }
  /** "Everywhere" found that this browser had no session any more: the others were not ended. */
  | { readonly kind: 'no-session' }
  | { readonly kind: 'unreachable' }
  | { readonly kind: 'refused' };

/** How often a sign-out is sent while the server keeps saying that there is a session. */
export const SIGN_OUT_ATTEMPTS = 5;

/** What the API client returns for a request, as far as the account pages look at it. */
export interface Reply {
  readonly data?: unknown;
  readonly error?: unknown;
  readonly response: Pick<Response, 'status' | 'headers'>;
}

/** The failure behind an answer that is no success and no complaint about the fields. */
export function failureOf({ error, response }: Reply): Failure {
  if (response.status === 429) {
    return { kind: 'wait', seconds: retryAfter(response.headers) };
  }
  if (isProblem(error, 'second-factor-locked')) {
    return { kind: 'locked' };
  }
  if (isProblem(error, 'second-factor-unavailable')) {
    return { kind: 'app-unavailable' };
  }
  return { kind: response.status >= 500 ? 'unreachable' : 'refused' };
}

/** The CSRF token where the types of a login want it; the client sets the same header on every write. */
// Stryker disable next-line all: the client's middleware sets this header from the same store on every write, so nothing changes without it
export const tokenParams = (token: string) => ({ header: { 'X-CSRF-Token': token } }) as const;

function viewOf(state: SessionAnswer): SessionView {
  if (!state.authenticated) {
    return { kind: 'signed-out' };
  }
  const since = new Date(String(state.session?.created_at));
  return {
    kind: 'signed-in',
    login: state.user.login,
    since: Number.isNaN(since.getTime()) ? undefined : since,
  };
}

export class SessionStore {
  readonly #client: StuffcloudClient;
  #view: SessionView = { kind: 'unknown' };
  #csrfToken: string | undefined;
  /** Reads sent so far; a read is known by its number. */
  #reads = 0;
  /** Answers to reads up to this number are out of date: a later answer has been taken over. */
  #outdated = 0;

  constructor(origin: string, options: { readonly fetch?: typeof fetch } = {}) {
    this.#client = createStuffcloudClient({
      baseUrl: origin,
      ...options,
      csrfToken: () => this.#csrfToken,
      refreshCsrfToken: async () =>
        (await this.read()) === undefined ? undefined : this.#csrfToken,
    });
  }

  /** What is known right now, without asking. */
  get view(): SessionView {
    return this.#view;
  }

  /**
   * Asks the server (`GET /auth/session`) and returns what is known then; `undefined` when there is no
   * usable answer. An answer to a question that was sent before the latest login, rotation or sign-out
   * came back is thrown away: it describes the session before, and its CSRF token no longer works. So
   * is one that a later question has overtaken.
   */
  async read(): Promise<SessionView | undefined> {
    this.#reads += 1;
    const read = this.#reads;
    const answer = await this.#client.GET('/api/v1/auth/session').catch(() => undefined);
    const state: unknown = answer?.data;
    if (!isSessionState(state)) {
      return undefined;
    }
    if (read > this.#outdated) {
      this.#outdated = read;
      this.#csrfToken = state.csrf_token;
      this.#view = viewOf(state);
    }
    return this.#view;
  }

  /** The password step. */
  signIn(login: string, password: string): Promise<SignInResult> {
    return this.#enter((client, token) =>
      client.POST('/api/v1/auth/login', {
        params: tokenParams(token),
        body: { login, password },
      }),
    );
  }

  /** The second step: a code of the authenticator app or a recovery code. */
  confirm(challenge: Challenge, code: string): Promise<SignInResult> {
    return this.#enter((client, token) =>
      client.POST('/api/v1/auth/login/second-factor', {
        params: tokenParams(token),
        body: { challenge: challenge.challenge, code },
      }),
    );
  }

  /** The answer of a passkey: the whole login, or its second step. */
  enterWithPasskey(body: components['schemas']['PasskeyAssertionRequest']): Promise<SignInResult> {
    return this.#enter((client, token) =>
      client.POST('/api/v1/auth/passkey', { params: tokenParams(token), body }),
    );
  }

  /**
   * Takes over the CSRF token of an answer that gave the session new tokens (a step-up, a change of the
   * second factor): the old one no longer works. `undefined` when the answer has none.
   */
  renew(data: unknown): { readonly recoveryCodesLeft: number | undefined } | undefined {
    if (!isRotation(data)) {
      return undefined;
    }
    this.#outdated = this.#reads;
    this.#csrfToken = data.csrf_token;
    return { recoveryCodesLeft: data.recovery_codes_remaining ?? undefined };
  }

  /**
   * Ends this session, or every session of the account. A `401` says that the session of the request is
   * gone, which is not the same as being signed out: another tab may have signed in again or rotated the
   * session while the request was under way. So the server is asked, and the request repeated while there
   * is a session.
   */
  async signOut(scope: 'here' | 'everywhere'): Promise<SignOutResult> {
    for (let attempt = 0; attempt < SIGN_OUT_ATTEMPTS; attempt += 1) {
      let answer: { readonly status: number; readonly ended: number | undefined };
      try {
        answer = await this.#end(scope);
      } catch {
        return { kind: 'unreachable' };
      }
      if (answer.status < 300) {
        this.left();
        return { kind: 'signed-out', ended: answer.ended };
      }
      if (answer.status !== 401) {
        return { kind: answer.status >= 500 ? 'unreachable' : 'refused' };
      }
      const view = await this.read();
      if (view === undefined) {
        return { kind: 'unreachable' };
      }
      if (view.kind !== 'signed-in') {
        return scope === 'here' ? { kind: 'signed-out', ended: undefined } : { kind: 'no-session' };
      }
    }
    return { kind: 'refused' };
  }

  async #end(
    scope: 'here' | 'everywhere',
  ): Promise<{ readonly status: number; readonly ended: number | undefined }> {
    if (scope === 'here') {
      const { response } = await this.#client.DELETE('/api/v1/auth/session');
      return { status: response.status, ended: undefined };
    }
    const { data, response } = await this.#client.DELETE('/api/v1/auth/sessions');
    return { status: response.status, ended: data?.ended };
  }

  /** Asks the server something that needs no CSRF token; `undefined` when no answer came. */
  async ask(send: (client: StuffcloudClient) => Promise<Reply>): Promise<Reply | undefined> {
    return send(this.#client).catch(() => undefined);
  }

  /**
   * Sends a write with the CSRF token, which it fetches when there is none yet. `undefined` when no answer
   * came: then the server may or may not have done it.
   */
  async write(
    send: (client: StuffcloudClient, token: string) => Promise<Reply>,
  ): Promise<Reply | undefined> {
    if (this.#csrfToken === undefined) {
      await this.read();
    }
    const token = this.#csrfToken;
    return token === undefined ? undefined : this.ask((client) => send(client, token));
  }

  /** Takes over the session an answer has started (a login, a registration); `false` when it has none. */
  adopt(data: unknown): data is SessionAnswer {
    if (!isSessionState(data) || !data.authenticated) {
      return false;
    }
    this.#outdated = this.#reads;
    this.#csrfToken = data.csrf_token;
    this.#view = viewOf(data);
    return true;
  }

  /** Sends a step of the login and takes over the session it starts. */
  async #enter(
    send: (client: StuffcloudClient, token: string) => Promise<Reply>,
  ): Promise<SignInResult> {
    const reply = await this.write(send);
    if (reply === undefined) {
      return { kind: 'unreachable' };
    }
    const { data, response } = reply;
    if (data === undefined) {
      // 422: a field of an impossible length or form is a wrong one; the page has checked for empty ones.
      return response.status === 401 || response.status === 422
        ? { kind: 'invalid' }
        : failureOf(reply);
    }
    if (this.adopt(data)) {
      return {
        kind: 'signed-in',
        recoveryCodesLeft: data.recovery_codes_remaining ?? undefined,
      };
    }
    const challenge = readChallenge(data);
    return challenge === undefined ? { kind: 'unreachable' } : { kind: 'second-step', challenge };
  }

  /** Takes over that the session has ended: by a sign-out, or with its account. */
  left(): void {
    this.#outdated = this.#reads;
    // Both cookies are gone, so the token is of no use: the next write asks for a new one.
    this.#csrfToken = undefined;
    this.#view = { kind: 'signed-out' };
  }
}

let shared: SessionStore | undefined;

/** The store of this page load, shared by the account pages. */
export function sharedSession(): SessionStore {
  shared ??= new SessionStore(window.location.origin);
  return shared;
}
