import {
  createStuffcloudClient,
  retryingFetch,
  type components,
  type StuffcloudClient,
} from '@stuffcloud/api-client';
import { dismissToast, toast } from '@mozra-the-great/kern';
import { t } from '../i18n/pages/account.ts';
import {
  isProblem,
  isRotation,
  isSessionState,
  readChallenge,
  retryAfter,
  type Challenge,
  type SessionAnswer,
} from './answers.ts';
import { SECOND_FACTOR_PATH } from './paths.ts';

/**
 * The session of this browser, for the account pages only (#141, ADR 0028). Nothing outside them imports
 * this module, so a visitor who never opens one loads none of it and the tools never ask the server who
 * is there.
 *
 * The CSRF token is held in memory, never in a storage. A password, a code or a challenge passes through
 * and is not kept; no error carries one.
 *
 * All tabs of a browser share one session, so another tab can sign in as somebody else while a page shows an
 * account. What the visitor confirms there is meant for the account on the page: a write is never sent for
 * another one (#453). It comes back as if the session had ended, which for that account it has; every page
 * then asks anew who is signed in, and `read` says that it is somebody else.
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
    }
  /**
   * Signed in, but the server asks a second factor of this account, and it has none (ADR 0077): only its own state,
   * the set-up, signing out and deleting the account work. A page that needs more treats it as no session, and the
   * login page leads on to the set-up.
   */
  | { readonly kind: 'factor-missing'; readonly login: string }
  /**
   * The time for the set-up is over: only signing out works until an admin releases the account (ADR 0080). A session from
   * before can be in this state; no sign-in starts one.
   */
  | { readonly kind: 'factor-overdue'; readonly login: string };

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
  | { readonly kind: 'invalid' }
  /** The password is right, and the time for setting up a second factor is over (ADR 0080). */
  | { readonly kind: 'overdue' }
  | Failure;

export type SignInResult =
  | {
      readonly kind: 'signed-in';
      /** How many recovery codes are left, when this sign-in used one. */
      readonly recoveryCodesLeft: number | undefined;
    }
  | { readonly kind: 'second-step'; readonly challenge: Challenge }
  | Refusal;

export type SignOutResult =
  | {
      readonly kind: 'signed-out';
      readonly ended: number | undefined;
      /** How many edit links of texts ended with the sessions. */
      readonly editLinks?: number | undefined;
    }
  /** "Everywhere" found that this browser had no session any more: the others were not ended. */
  | { readonly kind: 'no-session' }
  /** The session is one of another account by now, which was not signed out. */
  | { readonly kind: 'replaced' }
  | { readonly kind: 'unreachable' }
  | { readonly kind: 'refused' };

/** The answer to one request to sign out. */
interface Ended {
  readonly status: number;
  readonly ended: number | undefined;
  readonly editLinks?: number | undefined;
}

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

/** Whether the account is locked, because its time for setting up a second factor is over (ADR 0080). */
export function isOverdue(reply: Reply | undefined): boolean {
  return isProblem(reply?.error, 'second-factor-overdue');
}

/** The CSRF token where the types of a login want it; the client sets the same header on every write. */
// Stryker disable next-line all: the client's middleware sets this header from the same store on every write, so nothing changes without it
export const tokenParams = (token: string) => ({ header: { 'X-CSRF-Token': token } }) as const;

/** What a write gets when the session is one of another account: the server has not done it. */
const REPLACED: Reply = { response: { status: 401, headers: new Headers() } };

/** Whose session it is, whether or not the account has to set up a second factor first. */
export function loginOf(view: SessionView): string | undefined {
  // Only a session of somebody has a login name.
  const known: { readonly kind: string; readonly login?: string } = view;
  return known.login;
}

/** Whether somebody else is signed in than before; signing in or out is no such change. */
function isAnother(before: string | undefined, now: string | undefined): boolean {
  return before !== undefined && now !== undefined && before !== now;
}

function viewOf(state: SessionAnswer): SessionView {
  if (!state.authenticated) {
    return { kind: 'signed-out' };
  }
  if (state.second_factor_overdue === true) {
    return { kind: 'factor-overdue', login: state.user.login };
  }
  if (state.second_factor_setup_required === true) {
    return { kind: 'factor-missing', login: state.user.login };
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
  /** Whose token each one was that this page has had: a write is meant for the account of its token. */
  readonly #owners = new Map<string, string | undefined>();
  /** A write was refused because the session is one of another account. */
  #replaced = false;
  /** The messages about the account that is signed in (`tell`). */
  readonly #told = new Set<number>();
  /** Reads sent so far; a read is known by its number. */
  #reads = 0;
  /** Answers to reads up to this number are out of date: a later answer has been taken over. */
  #outdated = 0;

  constructor(origin: string, options: { readonly fetch?: typeof fetch } = {}) {
    this.#client = createStuffcloudClient({
      baseUrl: origin,
      ...options,
      csrfToken: () => this.#csrfToken,
      refreshCsrfToken: (refused) => this.#refresh(refused),
    });
  }

  /** Takes over who is signed in; what was said about another account goes. */
  #see(view: SessionView): void {
    if (loginOf(view) !== loginOf(this.#view)) {
      // They stay in the set: to close a message that is closed does nothing, and a number is never given twice.
      this.#told.forEach(dismissToast);
    }
    this.#view = view;
  }

  /** Takes over a token, and with it the account it is for. */
  #keep(token: string, view: SessionView): void {
    this.#csrfToken = token;
    this.#see(view);
    this.#owners.set(token, loginOf(view));
    this.#replaced = false;
  }

  /** Asks the server; `latest` when nothing that is known was asked or changed later. */
  async #ask(): Promise<{ readonly state: SessionAnswer; readonly latest: boolean } | undefined> {
    this.#reads += 1;
    const read = this.#reads;
    const answer = await this.#client.GET('/api/v1/auth/session').catch(() => undefined);
    const state: unknown = answer?.data;
    if (!isSessionState(state)) {
      return undefined;
    }
    const latest = read > this.#outdated;
    if (latest) {
      this.#outdated = read;
    }
    return { state, latest };
  }

  /**
   * A token to repeat a write with that was refused with the token `refused`. None when the session is one of
   * another account than the write was for. The page still shows the old one, so nothing is taken over then:
   * its next write must not go to the new account either.
   */
  async #refresh(refused: string | undefined): Promise<string | undefined> {
    const answer = await this.#ask();
    if (answer === undefined) {
      return undefined;
    }
    const owner = this.#owners.get(String(refused));
    const { state, latest } = answer;
    const view = latest ? viewOf(state) : this.#view;
    if (isAnother(owner, loginOf(view))) {
      this.#replaced = true;
      return undefined;
    }
    if (!latest) {
      return this.#csrfToken;
    }
    // Without a session the repeated write is refused as one of nobody, and the page hears that.
    if (owner === undefined || loginOf(view) !== undefined) {
      this.#keep(state.csrf_token, view);
    }
    return state.csrf_token;
  }

  /**
   * Says something about the account that is signed in. It stays until the visitor closes it, or until this page
   * hears that the account is no longer signed in: the next person at the screen must not read it (#493).
   */
  tell(message: string): void {
    if (loginOf(this.#view) !== undefined) {
      this.#told.add(toast.ok(message, { duration: 0 }));
    }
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
   *
   * Only for a page that then shows the account of the answer: its writes go to that one from now on. When it
   * is another account than before, the visitor is told.
   */
  async read(): Promise<SessionView | undefined> {
    const answer = await this.#ask();
    if (answer === undefined) {
      return undefined;
    }
    if (answer.latest) {
      const before = loginOf(this.#view);
      const refused = this.#replaced;
      this.#keep(answer.state.csrf_token, viewOf(answer.state));
      const login = loginOf(this.#view);
      if (isAnother(before, login)) {
        const names = { login: String(login), before: String(before) };
        toast.warn(t(refused ? 'account.replacedNothing' : 'account.replaced', names), {
          duration: 0,
        });
      }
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
    this.#keep(data.csrf_token, this.#view);
    return { recoveryCodesLeft: data.recovery_codes_remaining ?? undefined };
  }

  /**
   * Ends this session, or every session of the account. A `401` says that the session of the request is
   * gone, which is not the same as being signed out: another tab may have signed in again or rotated the
   * session while the request was under way. So the server is asked, and the request repeated while there
   * is a session of the same account.
   *
   * With `endEditLinks` the edit links of the texts end with all sessions.
   */
  async signOut(scope: 'here' | 'everywhere', endEditLinks = false): Promise<SignOutResult> {
    const mine = loginOf(this.#view);
    for (let attempt = 0; attempt < SIGN_OUT_ATTEMPTS; attempt += 1) {
      let answer: Ended;
      try {
        answer = await this.#end(scope, endEditLinks);
      } catch {
        return { kind: 'unreachable' };
      }
      if (answer.status < 300) {
        this.left();
        return { kind: 'signed-out', ended: answer.ended, editLinks: answer.editLinks };
      }
      if (answer.status === 403 && this.#replaced) {
        return { kind: 'replaced' };
      }
      if (answer.status !== 401) {
        return { kind: answer.status >= 500 ? 'unreachable' : 'refused' };
      }
      const view = await this.read();
      if (view === undefined) {
        return { kind: 'unreachable' };
      }
      const now = loginOf(view);
      if (now === undefined) {
        return scope === 'here' ? { kind: 'signed-out', ended: undefined } : { kind: 'no-session' };
      }
      if (isAnother(mine, now)) {
        return { kind: 'replaced' };
      }
    }
    return { kind: 'refused' };
  }

  async #end(scope: 'here' | 'everywhere', endEditLinks: boolean): Promise<Ended> {
    if (scope === 'here') {
      const { response } = await this.#client.DELETE('/api/v1/auth/session');
      return { status: response.status, ended: undefined };
    }
    const { data, response } = await this.#client.DELETE(
      '/api/v1/auth/sessions',
      endEditLinks ? { params: { query: { end_edit_links: true } } } : {},
    );
    return { status: response.status, ended: data?.ended, editLinks: data?.ended_edit_links };
  }

  /**
   * Asks the server something that needs no CSRF token; `undefined` when no answer came.
   *
   * The demand for a second factor can begin while a page is open. Then every page says the same here, and stays as it
   * is with what was typed into it: the set-up opens in a tab of its own, and afterwards the same button works.
   */
  async ask(send: (client: StuffcloudClient) => Promise<Reply>): Promise<Reply | undefined> {
    const reply = await send(this.#client).catch(() => undefined);
    if (isProblem(reply?.error, 'second-factor-setup-required')) {
      this.#told.add(
        toast.warn(t('account.factorNow'), {
          key: 'second-factor',
          duration: 0,
          action: {
            label: t('account.manageFactor'),
            onclick: () => window.open(SECOND_FACTOR_PATH, '_blank', 'noopener'),
          },
        }),
      );
    }
    // Somebody who signs in reads it on the page of the login.
    if (isOverdue(reply) && loginOf(this.#view) !== undefined) {
      this.#told.add(toast.warn(t('account.factorOver'), { key: 'second-factor', duration: 0 }));
    }
    return reply;
  }

  /**
   * Sends a write with the CSRF token, which it fetches when there is none yet. `undefined` when no answer
   * came: then the server may or may not have done it. When the session is one of another account than the
   * page knows, nothing is done, and the answer is that of a session that has ended (`401`).
   */
  async write(
    send: (client: StuffcloudClient, token: string) => Promise<Reply>,
  ): Promise<Reply | undefined> {
    if (this.#csrfToken === undefined) {
      await this.read();
    }
    const token = this.#csrfToken;
    if (token === undefined) {
      return undefined;
    }
    const reply = await this.ask((client) => send(client, token));
    return this.#replaced && isProblem(reply?.error, 'csrf-rejected') ? REPLACED : reply;
  }

  /**
   * For a write whose body takes long: `carry` brings it to the server in place of `fetch`, which cannot say how much
   * has arrived. For the `fetch` of the request within `write`: a token that is out of date is replaced here too.
   */
  carrying(
    carry: (request: Request) => Promise<Response>,
  ): (request: Request) => Promise<Response> {
    return retryingFetch(carry, (refused) => this.#refresh(refused));
  }

  /** As `write`, for what is about no account that is signed in, such as a login: it goes with any session. */
  async writeAsAnybody(
    send: (client: StuffcloudClient, token: string) => Promise<Reply>,
  ): Promise<Reply | undefined> {
    const reply = await this.write(send);
    if (reply !== REPLACED) {
      return reply;
    }
    this.left();
    return this.write(send);
  }

  /** Takes over the session an answer has started (a login, a registration); `false` when it has none. */
  adopt(data: unknown): data is SessionAnswer {
    if (!isSessionState(data) || !data.authenticated) {
      return false;
    }
    this.#outdated = this.#reads;
    this.#keep(data.csrf_token, viewOf(data));
    return true;
  }

  /** Sends a step of the login and takes over the session it starts. */
  async #enter(
    send: (client: StuffcloudClient, token: string) => Promise<Reply>,
  ): Promise<SignInResult> {
    const reply = await this.writeAsAnybody(send);
    if (reply === undefined) {
      return { kind: 'unreachable' };
    }
    const { data, response } = reply;
    if (data === undefined) {
      if (isOverdue(reply)) {
        return { kind: 'overdue' };
      }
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

  /** Takes over that the session has ended: by a sign-out, or with its account. The next write asks anew. */
  left(): void {
    this.#outdated = this.#reads;
    // Both cookies are gone, so the token is of no use: the next write asks for a new one.
    this.#csrfToken = undefined;
    this.#see({ kind: 'signed-out' });
  }
}

let shared: SessionStore | undefined;

/** The store of this page load, shared by the account pages. */
export function sharedSession(): SessionStore {
  shared ??= new SessionStore(window.location.origin);
  return shared;
}
