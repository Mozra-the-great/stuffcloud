import { toast, toasts } from '@mozra-the-great/kern';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  loginOf,
  SessionStore,
  sharedSession,
  SIGN_OUT_ATTEMPTS,
  tokenParams,
} from '../src/account/session.ts';
import {
  challenged,
  fakeServer,
  json,
  later,
  ORIGIN,
  PASSWORD,
  problem,
  signedIn,
  signedOut,
  TOKENS,
  type FakeServer,
} from './account-helpers.ts';

const READ = 'GET /auth/session';
const LOGIN = 'POST /auth/login';
const CONFIRM = 'POST /auth/login/second-factor';
const LEAVE = 'DELETE /auth/session';
const LEAVE_ALL = 'DELETE /auth/sessions';
const SET_UP = 'POST /account/totp';

const ALICE = { kind: 'signed-in', login: 'alice', since: new Date('2026-12-22T09:30:00Z') };
const CHALLENGE = { challenge: 'c'.repeat(64), methods: ['totp', 'recovery_code'] } as const;

function setup(): { server: FakeServer; session: SessionStore } {
  const server = fakeServer();
  return { server, session: new SessionStore(ORIGIN, { fetch: server.fetch }) };
}

/** A store that has read a session of alice with the token `first`. */
async function inside(): Promise<{ server: FakeServer; session: SessionStore }> {
  const made = setup();
  made.server.on(READ, signedIn(TOKENS.first));
  await made.session.read();
  made.server.seen.length = 0;
  return made;
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('reading the session', () => {
  it('asks nothing by itself', () => {
    const { server, session } = setup();
    expect(session.view).toEqual({ kind: 'unknown' });
    expect(server.seen).toEqual([]);
  });

  it('knows a visitor without a session', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut());
    await expect(session.read()).resolves.toEqual({ kind: 'signed-out' });
    expect(session.view).toEqual({ kind: 'signed-out' });
    expect(server.seen.map((call) => call.url)).toEqual([`${ORIGIN}/api/v1/auth/session`]);
  });

  it('knows who is signed in and since when', async () => {
    const { server, session } = setup();
    server.on(READ, signedIn());
    await expect(session.read()).resolves.toEqual(ALICE);
  });

  it.each([
    ['no times', { session: null }],
    ['a time that is none', { session: { created_at: 'soon' } }],
  ])('leaves the time out with %s', async (_name, more) => {
    const { server, session } = setup();
    server.on(READ, signedIn(TOKENS.first, more));
    await expect(session.read()).resolves.toEqual({ ...ALICE, since: undefined });
  });

  it.each([
    ['the network fails', 'lost' as const],
    ['a page of HTML answers (no API at this address)', new Response('<!doctype html>')],
    ['the server fails', problem(500, 'internal')],
    ['the answer is something else', json({ hello: 1 })],
  ])('has no answer when %s, and keeps what it knew', async (_name, step) => {
    const { server, session } = await inside();
    server.on(READ, step);
    await expect(session.read()).resolves.toBeUndefined();
    expect(session.view).toEqual(ALICE);
  });
});

describe('an answer that is out of date', () => {
  it('is dropped when the question is older than the login', async () => {
    const { server, session } = setup();
    const slow = later();
    server.on(READ, signedOut(TOKENS.first), slow.answer);
    server.on(LOGIN, signedIn(TOKENS.second));
    server.on(LEAVE, new Response(null, { status: 204 }));
    await session.read();
    const old = session.read();
    await session.signIn('alice', PASSWORD);
    slow.send(signedOut(TOKENS.third));
    // The late answer neither signs the visitor out nor brings its token back.
    await expect(old).resolves.toEqual(ALICE);
    expect(session.view).toEqual(ALICE);
    await session.signOut('here');
    expect(server.seen.at(-1)).toMatchObject({ operation: LEAVE, token: TOKENS.second });
  });

  it('is dropped when the question is older than a rotation', async () => {
    const { server, session } = await inside();
    const slow = later();
    server.on(READ, slow.answer);
    server.on(LEAVE, new Response(null, { status: 204 }));
    const old = session.read();
    session.renew({ csrf_token: TOKENS.second });
    slow.send(signedIn(TOKENS.first));
    await old;
    await session.signOut('here');
    expect(server.seen.at(-1)).toMatchObject({ operation: LEAVE, token: TOKENS.second });
  });

  it('is dropped when the question is older than the sign-out', async () => {
    const { server, session } = await inside();
    const slow = later();
    server.on(READ, slow.answer);
    server.on(LEAVE, new Response(null, { status: 204 }));
    const old = session.read();
    await session.signOut('here');
    slow.send(signedIn(TOKENS.first));
    await expect(old).resolves.toEqual({ kind: 'signed-out' });
    expect(session.view).toEqual({ kind: 'signed-out' });
  });

  it('is dropped when a later question was answered first', async () => {
    const { server, session } = setup();
    const slow = later();
    server.on(READ, slow.answer, signedIn(TOKENS.second));
    server.on(LEAVE, new Response(null, { status: 204 }));
    const old = session.read();
    await expect(session.read()).resolves.toEqual(ALICE);
    slow.send(signedOut(TOKENS.first));
    await expect(old).resolves.toEqual(ALICE);
    await session.signOut('here');
    expect(server.seen.at(-1)).toMatchObject({ operation: LEAVE, token: TOKENS.second });
  });

  it('does not let one through that was asked before the latest answer', async () => {
    const { server, session } = setup();
    const [first, second] = [later(), later()];
    server.on(READ, first.answer, second.answer, signedIn(TOKENS.third));
    const old = [session.read(), session.read()];
    await expect(session.read()).resolves.toEqual(ALICE);
    // The first question is answered late and must not make the second one the latest.
    first.send(signedOut(TOKENS.first));
    await old[0];
    second.send(signedOut(TOKENS.second));
    await old[1];
    expect(session.view).toEqual(ALICE);
  });

  it('counts again once it was asked after the change', async () => {
    const { server, session } = await inside();
    session.renew({ csrf_token: TOKENS.second });
    server.on(READ, signedOut(TOKENS.third));
    await expect(session.read()).resolves.toEqual({ kind: 'signed-out' });
  });
});

describe('signing in', () => {
  it('fetches a token first, sends the credentials in the body and keeps the new token', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut(TOKENS.first));
    server.on(LOGIN, signedIn(TOKENS.second));
    server.on(LEAVE, new Response(null, { status: 204 }));
    await expect(session.signIn('alice', PASSWORD)).resolves.toEqual({
      kind: 'signed-in',
      recoveryCodesLeft: undefined,
    });
    expect(session.view).toEqual(ALICE);
    expect(server.operations()).toEqual([READ, LOGIN]);
    expect(server.seen[1]).toMatchObject({
      url: `${ORIGIN}/api/v1/auth/login`,
      token: TOKENS.first,
    });
    expect(JSON.parse(server.seen[1]?.body ?? '')).toEqual({ login: 'alice', password: PASSWORD });
    await session.signOut('here');
    expect(server.seen.at(-1)?.token).toBe(TOKENS.second);
  });

  it('does not fetch a token it has', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut());
    server.on(LOGIN, signedIn());
    await session.read();
    await session.signIn('alice', PASSWORD);
    expect(server.operations()).toEqual([READ, LOGIN]);
  });

  it('repeats the login once with a fresh token when another tab has replaced it', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut(TOKENS.first), signedOut(TOKENS.third));
    server.on(
      LOGIN,
      problem(403, 'csrf-rejected', {}, 'the CSRF token does not match'),
      signedIn(TOKENS.second),
    );
    await expect(session.signIn('alice', PASSWORD)).resolves.toMatchObject({ kind: 'signed-in' });
    expect(server.operations()).toEqual([READ, LOGIN, READ, LOGIN]);
    expect(server.seen.at(-1)?.token).toBe(TOKENS.third);
  });

  it('gives up when no fresh token is to be had', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut(TOKENS.first), 'lost');
    server.on(LOGIN, problem(403, 'csrf-rejected', {}, 'the CSRF token does not match'));
    await expect(session.signIn('alice', PASSWORD)).resolves.toEqual({ kind: 'refused' });
    expect(server.operations()).toEqual([READ, LOGIN, READ]);
  });

  it('asks for the second step without a session', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut());
    server.on(LOGIN, challenged());
    await expect(session.signIn('alice', PASSWORD)).resolves.toEqual({
      kind: 'second-step',
      challenge: CHALLENGE,
    });
    expect(session.view).toEqual({ kind: 'signed-out' });
  });

  it('sends the challenge with the code, and says how many recovery codes are left', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut());
    server.on(CONFIRM, signedIn(TOKENS.second, { recovery_codes_remaining: 0 }));
    await expect(session.confirm(CHALLENGE, '123456')).resolves.toEqual({
      kind: 'signed-in',
      recoveryCodesLeft: 0,
    });
    expect(server.seen.at(-1)).toMatchObject({ operation: CONFIRM, token: TOKENS.first });
    expect(JSON.parse(server.seen.at(-1)?.body ?? '')).toEqual({
      challenge: CHALLENGE.challenge,
      code: '123456',
    });
    expect(session.view).toEqual(ALICE);
  });

  it('says nothing about recovery codes when none was used', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut());
    server.on(CONFIRM, signedIn(TOKENS.second, { recovery_codes_remaining: null }));
    await expect(session.confirm(CHALLENGE, '123456')).resolves.toEqual({
      kind: 'signed-in',
      recoveryCodesLeft: undefined,
    });
  });

  it.each([
    ['401', problem(401, 'invalid-credentials'), { kind: 'invalid' }],
    ['422', problem(422, 'validation-failed'), { kind: 'invalid' }],
    [
      '429',
      problem(429, 'too-many-requests', { 'retry-after': '30' }),
      { kind: 'wait', seconds: 30 },
    ],
    ['429 without a time', problem(429, 'too-many-requests'), { kind: 'wait', seconds: undefined }],
    ['403 locked', problem(403, 'second-factor-locked'), { kind: 'locked' }],
    ['503 without the key', problem(503, 'second-factor-unavailable'), { kind: 'app-unavailable' }],
    ['403', problem(403, 'csrf-rejected', {}, 'foreign origin'), { kind: 'refused' }],
    ['400', problem(400, 'malformed-body'), { kind: 'refused' }],
    ['499', problem(499, 'odd'), { kind: 'refused' }],
    ['500', problem(500, 'internal'), { kind: 'unreachable' }],
    ['502 of a proxy', new Response('<html>', { status: 502 }), { kind: 'unreachable' }],
    ['a page of HTML', new Response('<!doctype html>'), { kind: 'unreachable' }],
    ['a lost connection', 'lost' as const, { kind: 'unreachable' }],
    [
      'a session of nobody',
      json({ authenticated: true, csrf_token: TOKENS.third }),
      { kind: 'unreachable' },
    ],
    ['no session at all', signedOut(TOKENS.third), { kind: 'unreachable' }],
    ['no method the page knows', challenged(['later']), { kind: 'unreachable' }],
  ])('says what happened for %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(READ, signedOut());
    server.on(LOGIN, step);
    const result = await session.signIn('alice', PASSWORD);
    expect(result).toEqual(expected);
    expect(session.view).toEqual({ kind: 'signed-out' });
    expect(JSON.stringify(result)).not.toContain(PASSWORD);
  });

  it('sends no credentials when it gets no token', async () => {
    const { server, session } = setup();
    server.on(READ, 'lost');
    await expect(session.signIn('alice', PASSWORD)).resolves.toEqual({ kind: 'unreachable' });
    expect(server.operations()).toEqual([READ]);
  });
});

/** Somebody else signed in in another tab: the token of alice is refused, and the session is one of bob. */
const BOB = (token: string = TOKENS.second): Response =>
  signedIn(token, { user: { login: 'bob', role: 'user', kind: 'person' } });
const REFUSED = problem(403, 'csrf-rejected', {}, 'the CSRF token does not match');
const PASSWORD_CHANGE = 'POST /account/password';

describe('a session that is one of another account now', () => {
  const change = (session: SessionStore): ReturnType<SessionStore['write']> =>
    session.write((client, token) =>
      client.POST('/api/v1/account/password', {
        params: { header: { 'X-CSRF-Token': token } },
        body: { current_password: PASSWORD, new_password: PASSWORD },
      }),
    );
  const sent = (server: FakeServer): (string | null)[] =>
    server.seen.filter(({ operation }) => operation === PASSWORD_CHANGE).map(({ token }) => token);

  it('gets no write that was meant for the account before, however often it is tried', async () => {
    const warned = vi.spyOn(toast, 'warn');
    const { server, session } = await inside();
    server.on(READ, BOB());
    server.on(PASSWORD_CHANGE, REFUSED);
    for (let tries = 1; tries <= 2; tries += 1) {
      const reply = await change(session);
      expect(reply?.response.status).toBe(401);
      expect(reply?.error).toBeUndefined();
      expect(sent(server)).toEqual(Array.from({ length: tries }, () => TOKENS.first));
      // The page still shows alice.
      expect(session.view).toEqual(ALICE);
    }
    expect(warned).not.toHaveBeenCalled();

    await expect(session.read()).resolves.toMatchObject({ login: 'bob' });
    expect(warned.mock.calls).toEqual([
      [
        'Nothing was changed: somebody signed in as bob in another tab. This browser is signed in as bob now, no longer as alice.',
        { duration: 0 },
      ],
    ]);
    // A page that has asked anew shows bob, and writes for him.
    server.on(PASSWORD_CHANGE, new Response(null, { status: 204 }));
    expect((await change(session))?.response.status).toBe(204);
    expect(sent(server).at(-1)).toBe(TOKENS.second);
  });

  it('is said when a page asks, and not for the same account, a sign-in or a sign-out', async () => {
    const warned = vi.spyOn(toast, 'warn');
    const { server, session } = setup();
    server.on(
      READ,
      signedOut(),
      signedIn(),
      signedIn(TOKENS.third),
      signedOut(),
      signedIn(),
      BOB(),
    );
    for (let read = 0; read < 5; read += 1) {
      await session.read();
    }
    expect(warned).not.toHaveBeenCalled();
    await session.read();
    expect(warned.mock.calls.map(([text]) => text)).toEqual([
      'Somebody signed in as bob in another tab. This browser is signed in as bob now, no longer as alice.',
    ]);
  });

  it('is told from a session of the same account, whose token is new', async () => {
    const { server, session } = await inside();
    server.on(READ, signedIn(TOKENS.second));
    server.on(PASSWORD_CHANGE, REFUSED, new Response(null, { status: 204 }));
    expect((await change(session))?.response.status).toBe(204);
    expect(sent(server)).toEqual([TOKENS.first, TOKENS.second]);
    await change(session);
    expect(sent(server).at(-1)).toBe(TOKENS.second);
  });

  it('is found after a rotation too', async () => {
    const { server, session } = await inside();
    session.renew({ csrf_token: TOKENS.third });
    server.on(READ, BOB());
    server.on(PASSWORD_CHANGE, REFUSED);
    expect((await change(session))?.response.status).toBe(401);
    expect(sent(server)).toEqual([TOKENS.third]);
  });

  it('gets no write either when a page asked while the write was on its way', async () => {
    const { server, session } = await inside();
    const slow = later();
    server.on(PASSWORD_CHANGE, slow.answer);
    server.on(READ, BOB());
    const changing = change(session);
    await session.read();
    slow.send(REFUSED);
    expect((await changing)?.response.status).toBe(401);
    expect(sent(server)).toEqual([TOKENS.first]);
  });

  it('is looked for in what is known when a late answer to the question comes back', async () => {
    const { server, session } = await inside();
    const slow = later();
    server.on(PASSWORD_CHANGE, REFUSED, new Response(null, { status: 204 }));
    server.on(READ, slow.answer);
    const changing = change(session);
    await vi.waitFor(() => {
      expect(server.operations().at(-1)).toBe(READ);
    });
    // Meanwhile a step-up gave the session of alice a new token.
    session.renew({ csrf_token: TOKENS.third });
    slow.send(BOB());
    expect((await changing)?.response.status).toBe(204);
    expect(sent(server)).toEqual([TOKENS.first, TOKENS.third]);
    expect(session.view).toEqual(ALICE);
  });

  it('comes after one that has ended: the write is one of nobody, and the page is not taken over', async () => {
    const { server, session } = await inside();
    server.on(READ, signedOut(TOKENS.second), BOB(TOKENS.third));
    server.on(PASSWORD_CHANGE, REFUSED, problem(401, 'unauthenticated'), REFUSED);
    expect((await change(session))?.response.status).toBe(401);
    expect(sent(server)).toEqual([TOKENS.first, TOKENS.second]);
    expect(session.view).toEqual(ALICE);
    // Bob signs in only now. The page still shows alice.
    expect((await change(session))?.response.status).toBe(401);
    expect(sent(server)).toEqual([TOKENS.first, TOKENS.second, TOKENS.first]);
  });

  it('leaves other refusals as they are', async () => {
    const { server, session } = await inside();
    server.on(READ, BOB());
    server.on(PASSWORD_CHANGE, REFUSED, problem(500, 'internal'));
    await change(session);
    expect((await change(session))?.response.status).toBe(500);
    server.on(PASSWORD_CHANGE, 'lost');
    await expect(change(session)).resolves.toBeUndefined();
  });

  it('does not keep anybody from signing in', async () => {
    const warned = vi.spyOn(toast, 'warn');
    const { server, session } = await inside();
    server.on(READ, BOB(TOKENS.second));
    server.on(LOGIN, REFUSED, signedIn(TOKENS.third));
    await expect(session.signIn('alice', PASSWORD)).resolves.toMatchObject({ kind: 'signed-in' });
    expect(server.operations()).toEqual([LOGIN, READ, READ, LOGIN]);
    expect(server.seen.at(-1)?.token).toBe(TOKENS.second);
    expect(session.view).toEqual(ALICE);
    expect(warned).not.toHaveBeenCalled();
  });

  it('does not keep anybody from signing in on a page that showed nobody', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut(TOKENS.first), BOB(TOKENS.second));
    server.on(LOGIN, REFUSED, signedIn(TOKENS.third));
    await expect(session.signIn('alice', PASSWORD)).resolves.toMatchObject({ kind: 'signed-in' });
    expect(server.operations()).toEqual([READ, LOGIN, READ, LOGIN]);
  });

  it('is not confused with a server that fails later', async () => {
    const { server, session } = await inside();
    server.on(READ, BOB());
    server.on(PASSWORD_CHANGE, REFUSED);
    await change(session);
    server.on(LEAVE, problem(500, 'internal'));
    await expect(session.signOut('here')).resolves.toEqual({ kind: 'unreachable' });
  });

  it('does not matter to a page of nobody: its next write has the token of the last answer', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut(TOKENS.first), signedOut(TOKENS.second));
    server.on(LOGIN, REFUSED, problem(401, 'invalid-credentials'));
    await session.signIn('alice', PASSWORD);
    await session.signIn('alice', PASSWORD);
    expect(server.operations()).toEqual([READ, LOGIN, READ, LOGIN, LOGIN]);
    expect(server.seen.at(-1)?.token).toBe(TOKENS.second);
  });

  it.each([
    ['here', LEAVE],
    ['everywhere', LEAVE_ALL],
  ] as const)('is not signed out: %s', async (scope, operation) => {
    for (const refusal of [REFUSED, problem(401, 'unauthenticated')]) {
      const { server, session } = await inside();
      server.on(READ, BOB());
      server.on(operation, refusal);
      await expect(session.signOut(scope)).resolves.toEqual({ kind: 'replaced' });
      expect(server.operations()).toEqual([operation, READ]);
    }
  });
});

describe('signing out', () => {
  it('says nothing about another account when it knows of none', async () => {
    const { server, session } = setup();
    server.on(LEAVE, problem(403, 'csrf-rejected', {}, 'the CSRF token is missing'));
    server.on(READ, 'lost');
    await expect(session.signOut('here')).resolves.toEqual({ kind: 'refused' });
    expect(server.operations()).toEqual([LEAVE, READ]);
  });

  it('ends this session and forgets the token', async () => {
    const { server, session } = await inside();
    server.on(LEAVE, new Response(null, { status: 204 }));
    await expect(session.signOut('here')).resolves.toEqual({
      kind: 'signed-out',
      ended: undefined,
    });
    expect(server.seen).toHaveLength(1);
    expect(server.seen[0]).toMatchObject({ operation: LEAVE, token: TOKENS.first });
    expect(session.view).toEqual({ kind: 'signed-out' });

    server.on(READ, signedOut(TOKENS.third));
    server.on(LOGIN, signedIn());
    await session.signIn('alice', PASSWORD);
    expect(server.seen.at(-1)).toMatchObject({ operation: LOGIN, token: TOKENS.third });
  });

  it('ends every session, leaves the API tokens alone and says how many there were', async () => {
    const { server, session } = await inside();
    server.on(LEAVE_ALL, json({ ended: 3, revoked_tokens: 0 }));
    await expect(session.signOut('everywhere')).resolves.toEqual({ kind: 'signed-out', ended: 3 });
    expect(server.seen.map((call) => call.url)).toEqual([`${ORIGIN}/api/v1/auth/sessions`]);
    expect(session.view).toEqual({ kind: 'signed-out' });
  });

  it('ends the edit links too when it is asked to, also when it has to repeat the request', async () => {
    const { server, session } = await inside();
    server.on(READ, signedIn(TOKENS.second));
    server.on(
      LEAVE_ALL,
      problem(401, 'unauthenticated'),
      json({ ended: 3, revoked_tokens: 0, ended_edit_links: 2 }),
    );
    await expect(session.signOut('everywhere', true)).resolves.toEqual({
      kind: 'signed-out',
      ended: 3,
      editLinks: 2,
    });
    const url = `${ORIGIN}/api/v1/auth/sessions?end_edit_links=true`;
    expect(
      server.seen.filter(({ operation }) => operation === LEAVE_ALL).map((call) => call.url),
    ).toEqual([url, url]);
  });

  it.each([
    ['here', LEAVE, new Response(null, { status: 204 }), undefined],
    ['everywhere', LEAVE_ALL, json({ ended: 2, revoked_tokens: 0 }), 2],
  ] as const)(
    '%s: a 401 while there is a session is repeated with its new token',
    async (scope, operation, done, ended) => {
      const { server, session } = await inside();
      const gone = problem(401, 'unauthenticated');
      server.on(READ, signedIn(TOKENS.second), signedIn(TOKENS.third));
      server.on(operation, gone, gone, done);
      await expect(session.signOut(scope)).resolves.toEqual({ kind: 'signed-out', ended });
      expect(server.operations()).toEqual([operation, READ, operation, READ, operation]);
      expect(
        server.seen.filter((call) => call.operation === operation).map((c) => c.token),
      ).toEqual([TOKENS.first, TOKENS.second, TOKENS.third]);
      expect(session.view).toEqual({ kind: 'signed-out' });
    },
  );

  it('here: a 401 without a session is a sign-out', async () => {
    const { server, session } = await inside();
    server.on(LEAVE, problem(401, 'unauthenticated'));
    server.on(READ, signedOut());
    await expect(session.signOut('here')).resolves.toEqual({
      kind: 'signed-out',
      ended: undefined,
    });
    expect(server.operations()).toEqual([LEAVE, READ]);
  });

  it('everywhere: a 401 without a session says that the others were not ended', async () => {
    const { server, session } = await inside();
    server.on(LEAVE_ALL, problem(401, 'unauthenticated'));
    server.on(READ, signedOut());
    await expect(session.signOut('everywhere')).resolves.toEqual({ kind: 'no-session' });
    expect(session.view).toEqual({ kind: 'signed-out' });
  });

  it('stops after a few attempts and does not claim success', async () => {
    const { server, session } = await inside();
    server.on(LEAVE, problem(401, 'unauthenticated'));
    server.on(READ, signedIn());
    await expect(session.signOut('here')).resolves.toEqual({ kind: 'refused' });
    expect(SIGN_OUT_ATTEMPTS).toBe(5);
    expect(server.operations().filter((name) => name === LEAVE)).toHaveLength(5);
    expect(session.view.kind).toBe('signed-in');
  });

  it.each([
    ['a lost connection', 'lost' as const, 'unreachable'],
    ['an error of the server', problem(500, 'internal'), 'unreachable'],
    ['a refusal', problem(499, 'odd'), 'refused'],
    ['an answer that is no success', new Response(null, { status: 300 }), 'refused'],
    ['a redirect', new Response(null, { status: 304 }), 'refused'],
  ])('does not claim success after %s', async (_name, step, kind) => {
    const { server, session } = await inside();
    server.on(LEAVE, step);
    await expect(session.signOut('here')).resolves.toEqual({ kind });
    expect(session.view).toEqual(ALICE);
  });

  it('does not claim success when the question after a 401 has no answer', async () => {
    const { server, session } = await inside();
    server.on(LEAVE, problem(401, 'unauthenticated'));
    server.on(READ, 'lost');
    await expect(session.signOut('here')).resolves.toEqual({ kind: 'unreachable' });
  });
});

describe('what is said about the account that is signed in (#493)', () => {
  const shown = (): string[] => toasts.map(({ message }) => message);

  beforeEach(() => {
    toast.clear();
  });

  afterEach(() => {
    toast.clear();
  });

  it('stays as long as that account is signed in, and nobody else reads it', async () => {
    const { server, session } = await inside();
    toast.ok('of somebody else', { duration: 0 });
    session.tell('linked with alice-there');
    session.tell('confirmed');
    expect(toasts.map(({ duration }) => duration)).toEqual([0, 0, 0]);
    server.on(READ, signedIn(TOKENS.second));
    await session.read();
    expect(shown()).toEqual(['of somebody else', 'linked with alice-there', 'confirmed']);
    server.on(LEAVE, new Response(null, { status: 204 }));
    await session.signOut('here');
    expect(shown()).toEqual(['of somebody else']);
  });

  it.each([
    ['the session is found to have ended', signedOut()],
    ['somebody else is signed in', signedIn(TOKENS.second, { user: { login: 'bob' } })],
  ])('goes when %s', async (_name, answer) => {
    const { server, session } = await inside();
    session.tell('linked with alice-there');
    server.on(READ, answer);
    await session.read();
    expect(shown()).not.toContain('linked with alice-there');
  });

  it('is not said when nobody is signed in any more', async () => {
    const { session } = await inside();
    session.left();
    session.tell('linked with alice-there');
    expect(shown()).toEqual([]);
  });
});

describe('a session that needs a second factor first (ADR 0077)', () => {
  const held = (token: string = TOKENS.second): Response =>
    signedIn(token, { second_factor_setup_required: true });
  const HELD = { kind: 'factor-missing', login: 'alice' };
  const demand = (): Response => problem(403, 'second-factor-setup-required');
  const SAID = 'Nothing was changed: this server now asks for a second factor';

  beforeEach(() => {
    toast.clear();
  });

  afterEach(() => {
    toast.clear();
  });

  it('is one of its own, only when the server says so', async () => {
    const { server, session } = setup();
    server.on(READ, held());
    await expect(session.read()).resolves.toEqual(HELD);
    expect(session.view).toEqual(HELD);
    server.on(READ, signedIn(TOKENS.first, { second_factor_setup_required: false }));
    await expect(session.read()).resolves.toEqual(ALICE);
    expect([loginOf({ kind: 'factor-missing', login: 'x' }), loginOf(session.view)]).toEqual([
      'x',
      'alice',
    ]);
    expect(loginOf({ kind: 'signed-out' })).toBeUndefined();
  });

  it('is what a login ends in', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut());
    server.on(LOGIN, held());
    await expect(session.signIn('alice', PASSWORD)).resolves.toEqual({ kind: 'signed-in' });
    expect(session.view).toEqual(HELD);
  });

  it('repeats a write with the new token, and signs out', async () => {
    const { server, session } = setup();
    server.on(READ, held(TOKENS.first), held(TOKENS.second));
    await session.read();
    server.on(LEAVE, problem(401, 'unauthenticated'), new Response(null, { status: 204 }));
    await expect(session.signOut('here')).resolves.toEqual({
      kind: 'signed-out',
      ended: undefined,
    });
    expect(
      server.seen.filter(({ operation }) => operation === LEAVE).map(({ token }) => token),
    ).toEqual([TOKENS.first, TOKENS.second]);
  });

  it('keeps the account it is of when it renews a token', async () => {
    const { server, session } = await inside();
    server.on(READ, held(TOKENS.second));
    server.on(SET_UP, REFUSED, json({}));
    const reply = await session.write((client, token) =>
      client.POST('/api/v1/account/totp', { params: tokenParams(token) }),
    );
    expect(reply?.response.status).toBe(200);
    expect(session.view).toEqual(HELD);
  });

  it('says once that the demand began, and opens the set-up in a tab of its own', async () => {
    const { server, session } = await inside();
    const opened = vi.spyOn(window, 'open').mockReturnValue(null);
    server.on('GET /account', demand());
    const ask = (): Promise<unknown> => session.ask((client) => client.GET('/api/v1/account'));
    expect(await ask()).toMatchObject({ response: { status: 403 } });
    await ask();
    expect(toasts).toHaveLength(1);
    expect(toasts[0]?.message).toContain(SAID);
    expect(toasts[0]?.duration).toBe(0);
    expect(toasts[0]?.key).toBe('second-factor');
    expect(toasts[0]?.action?.label).toBe('Manage the second factor');
    toasts[0]?.action?.onclick();
    expect(opened.mock.calls).toEqual([['/account/second-factor', '_blank', 'noopener']]);
    // It is about this account.
    session.left();
    expect(toasts).toHaveLength(0);
  });

  it('says it for a write too, and for no other refusal', async () => {
    const { server, session } = await inside();
    server.on(SET_UP, problem(403, 'step-up-required'), demand());
    const write = (): Promise<unknown> =>
      session.write((client, token) =>
        client.POST('/api/v1/account/totp', { params: tokenParams(token) }),
      );
    await write();
    expect(toasts).toHaveLength(0);
    await write();
    expect(toasts.map(({ message }) => message.startsWith(SAID))).toEqual([true]);
  });
});

describe('sharedSession', () => {
  it('is one store for the page, on the origin of the page, and keeps nothing in a storage', async () => {
    const seen: string[] = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
      seen.push(new Request(input).url);
      return Promise.resolve(signedIn());
    });
    expect(sharedSession()).toBe(sharedSession());
    await sharedSession().read();
    expect(seen).toEqual([`${window.location.origin}/api/v1/auth/session`]);
    expect(window.localStorage.length + window.sessionStorage.length).toBe(0);
  });
});

describe('a session that is out of time for a second factor (ADR 0080)', () => {
  const overdue = (): Response => problem(403, 'second-factor-overdue');
  const locked = (): Response =>
    signedIn(TOKENS.second, {
      second_factor_setup_required: true,
      second_factor_overdue: true,
    });
  const SAID = 'Nothing was changed: the time for setting up a second factor is over';

  beforeEach(() => {
    toast.clear();
  });

  afterEach(() => {
    toast.clear();
  });

  it('is one of its own', async () => {
    const { server, session } = setup();
    server.on(READ, locked());
    await expect(session.read()).resolves.toEqual({ kind: 'factor-overdue', login: 'alice' });
  });

  it('is never started: the login says why, and once', async () => {
    const { server, session } = setup();
    server.on(READ, signedOut());
    server.on(LOGIN, overdue());
    await expect(session.signIn('alice', PASSWORD)).resolves.toEqual({ kind: 'overdue' });
    expect(session.view).toEqual({ kind: 'signed-out' });
    expect(toasts).toHaveLength(0);
  });

  it('is what a page hears that is open', async () => {
    const { server, session } = setup();
    server.on(READ, signedIn());
    server.on('GET /account', overdue(), overdue());
    await session.read();
    await session.ask((client) => client.GET('/api/v1/account'));
    await session.ask((client) => client.GET('/api/v1/account'));
    // Once, however often it is heard, and until it is closed.
    expect(toasts).toHaveLength(1);
    expect(toasts[0]?.message).toContain(SAID);
    expect(toasts[0]?.duration).toBe(0);
    expect(toasts[0]?.key).toBe('second-factor');
  });
});
