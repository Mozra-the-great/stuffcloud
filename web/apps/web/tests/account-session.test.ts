import { afterEach, describe, expect, it, vi } from 'vitest';
import { SessionStore, sharedSession, SIGN_OUT_ATTEMPTS } from '../src/account/session.ts';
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
    ['no method the page knows', challenged(['passkey']), { kind: 'unreachable' }],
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

describe('signing out', () => {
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
