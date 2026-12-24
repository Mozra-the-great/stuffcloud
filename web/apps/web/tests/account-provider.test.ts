import { afterEach, describe, expect, it, vi } from 'vitest';
import { beginSignIn, chooseName, finishSignIn } from '../src/account/provider/provider.ts';
import { keepNext, takeNext, takeReturned } from '../src/account/provider/trip.ts';
import { SessionStore } from '../src/account/session.ts';
import {
  fakeServer,
  json,
  ORIGIN,
  problem,
  signedIn,
  signedOut,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';

// Signing in through a provider (#36, ADR 0043): the way there and back, and what the server answers.

const READ = 'GET /auth/session';
const BEGIN = 'POST /auth/oidc/options';
const FINISH = 'POST /auth/oidc';
const NAME = 'POST /auth/oidc/account';
const STATE = 'ab'.repeat(32);
const TICKET = 'cd'.repeat(32);
const ANSWER = { state: STATE, code: 'c0de', iss: null };

function setup(): { server: FakeServer; session: SessionStore } {
  const server = fakeServer();
  server.on(READ, signedOut(TOKENS.first));
  return { server, session: new SessionStore(ORIGIN, { fetch: server.fetch }) };
}

type Case = readonly [name: string, step: Response | 'lost', expected: object];

/** What every step can fail with. */
const FAILURES: readonly Case[] = [
  ['no single sign-on', problem(409, 'oidc-not-configured'), { kind: 'provider-off' }],
  ['a silent provider', problem(503, 'provider-unavailable'), { kind: 'provider-silent' }],
  ['another 503', problem(503, 'unavailable'), { kind: 'unreachable' }],
  ['another 409', problem(409, 'conflict'), { kind: 'refused' }],
  ['a refusal', problem(403, 'forbidden'), { kind: 'refused' }],
  [
    'a wait',
    problem(429, 'too-many-requests', { 'retry-after': '30' }),
    { kind: 'wait', seconds: 30 },
  ],
  ['a lost connection', 'lost', { kind: 'unreachable' }],
  ['something else', json({ hello: 'world' }), { kind: 'unreachable' }],
];

afterEach(() => {
  window.sessionStorage.clear();
  window.history.replaceState(null, '', '/');
  vi.restoreAllMocks();
});

describe('the page to go on to', () => {
  it('is kept for one return, in the storage of the tab', () => {
    keepNext('/account/tokens');
    expect(Object.fromEntries(Object.entries(window.sessionStorage))).toEqual({
      'stuffcloud.provider-next': '/account/tokens',
    });
    expect(window.localStorage.length).toBe(0);
    expect(takeNext()).toBe('/account/tokens');
    expect(window.sessionStorage.length).toBe(0);
    expect(takeNext()).toBe('/account');
  });

  it.each(['https://other.example/', '//other.example', '/login', '/login/oidc', 'null', ''])(
    'is checked like an address: %j',
    (path) => {
      keepNext(path);
      expect(takeNext()).toBe('/account');
    },
  );

  it('is the account page without a storage', () => {
    const win = {
      get sessionStorage(): Storage {
        throw new DOMException('no', 'SecurityError');
      },
    } as unknown as Window;
    expect(() => {
      keepNext('/tools', win);
    }).not.toThrow();
    expect(takeNext(win)).toBe('/account');
  });
});

describe('what the provider sent back', () => {
  const at = (search: string): ReturnType<typeof takeReturned> => {
    window.history.replaceState({ kept: true }, '', `/login/oidc${search}`);
    return takeReturned();
  };

  it('leaves the address and the history entry', () => {
    expect(at(`?state=${STATE}&code=c0de&iss=https%3A%2F%2Fid.example.com%2F#x`)).toEqual({
      kind: 'answer',
      answer: { state: STATE, code: 'c0de', iss: 'https://id.example.com/' },
    });
    expect(window.location.href).toMatch(/\/login\/oidc$/);
    expect(window.history.state).toEqual({ kept: true });
    // The address has it no more.
    expect(takeReturned()).toEqual({ kind: 'nothing' });
  });

  it('is taken out by replacing the entry, with nothing of it in the title', () => {
    const replaced: unknown[][] = [];
    const win = {
      location: { pathname: '/login/oidc', search: '?x=1' },
      history: { state: { kept: true }, replaceState: (...args: unknown[]) => replaced.push(args) },
    } as unknown as Window;
    expect(takeReturned(win)).toEqual({ kind: 'nothing' });
    expect(replaced).toEqual([[{ kept: true }, '', '/login/oidc']]);
  });

  it('may have no issuer', () => {
    expect(at(`?code=c0de&state=${STATE}`)).toEqual({ kind: 'answer', answer: ANSWER });
  });

  it('is an error of one of two kinds, whatever else it says', () => {
    expect(at(`?error=access_denied&state=${STATE}&code=c0de`)).toEqual({
      kind: 'provider-says-no',
      denied: true,
    });
    expect(at('?error=server_error&error_description=Call%20us')).toEqual({
      kind: 'provider-says-no',
      denied: false,
    });
    expect(at('?error=')).toEqual({ kind: 'provider-says-no', denied: false });
    expect(window.location.search).toBe('');
  });

  it.each([`?state=${STATE}`, '?code=c0de', '?x=1'])(
    'is nothing when a part is missing: %s',
    (search) => {
      expect(at(search)).toEqual({ kind: 'nothing' });
      expect(window.location.search).toBe('');
    },
  );

  it('is nothing in an address without a query, which stays as it is', () => {
    expect(at('#x')).toEqual({ kind: 'nothing' });
    expect(window.location.hash).toBe('#x');
  });
});

describe('beginning', () => {
  it.each(['https://id.example.com/authorize?x=1', 'http://localhost:9000/authorize'])(
    'gives the address to go to: %s',
    async (address) => {
      const { server, session } = setup();
      server.on(BEGIN, json({ authorization_url: address, expires_at: '2026-12-22T12:10:00Z' }));
      await expect(beginSignIn(session)).resolves.toEqual({ kind: 'leave', address });
      expect(server.operations()).toEqual([READ, BEGIN]);
      expect(server.seen[1]?.token).toBe(TOKENS.first);
    },
  );

  it.each<Case>([
    ...FAILURES,
    [
      'a script',
      json({ authorization_url: 'javascript:alert(1)//https://x' }),
      { kind: 'unreachable' },
    ],
    ['a relative address', json({ authorization_url: '/authorize' }), { kind: 'unreachable' }],
    ['no text', json({ authorization_url: 1 }), { kind: 'unreachable' }],
  ])('fails with %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(BEGIN, step);
    await expect(beginSignIn(session)).resolves.toEqual(expected);
  });
});

describe('finishing', () => {
  it('signs in with the answer of the provider and keeps the new token', async () => {
    const { server, session } = setup();
    server.on(FINISH, signedIn(TOKENS.second));
    await expect(finishSignIn(session, ANSWER)).resolves.toEqual({ kind: 'signed-in' });
    expect(JSON.parse(server.seen[1]?.body ?? '')).toEqual(ANSWER);
    expect(session.view).toMatchObject({ kind: 'signed-in', login: 'alice' });
  });

  it('asks somebody new for a login name', async () => {
    const { server, session } = setup();
    server.on(
      FINISH,
      json({ ticket: TICKET, taken: 'alice', expires_at: '2026-12-22T12:10:00Z' }, 202),
      json({ ticket: TICKET, taken: null, expires_at: 'soon' }, 202),
      json({ ticket: 7, expires_at: '2026-12-22T12:10:00Z' }, 202),
    );
    await expect(finishSignIn(session, ANSWER)).resolves.toEqual({
      kind: 'name-needed',
      ticket: TICKET,
      taken: 'alice',
      until: new Date('2026-12-22T12:10:00Z'),
    });
    await expect(finishSignIn(session, ANSWER)).resolves.toEqual({
      kind: 'name-needed',
      ticket: TICKET,
      taken: undefined,
      until: undefined,
    });
    await expect(finishSignIn(session, ANSWER)).resolves.toEqual({ kind: 'unreachable' });
    expect(session.view).toEqual({ kind: 'signed-out' });
  });

  it.each<Case>([
    ...FAILURES,
    ['an answer that was not accepted', problem(401, 'invalid-credentials'), { kind: 'invalid' }],
    ['a state of another form', wrongFields({ state: 'invalid_value' }), { kind: 'invalid' }],
  ])('fails with %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(FINISH, step);
    await expect(finishSignIn(session, ANSWER)).resolves.toEqual(expected);
  });
});

describe('choosing a login name', () => {
  it('creates the account and signs in', async () => {
    const { server, session } = setup();
    server.on(NAME, signedIn(TOKENS.second));
    await expect(chooseName(session, TICKET, 'alice-2')).resolves.toEqual({ kind: 'signed-in' });
    expect(JSON.parse(server.seen[1]?.body ?? '')).toEqual({ ticket: TICKET, login: 'alice-2' });
    expect(session.view).toMatchObject({ kind: 'signed-in' });
  });

  it.each<Case>([
    ...FAILURES,
    ['a taken name', wrongFields({ login: 'taken' }), { kind: 'name-refused', taken: true }],
    ['no name', wrongFields({ login: 'invalid_value' }), { kind: 'name-refused', taken: false }],
    ['another field', wrongFields({ ticket: 'invalid_value' }), { kind: 'refused' }],
    ['a ticket that is over', problem(401, 'invalid-credentials'), { kind: 'over' }],
  ])('fails with %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(NAME, step);
    await expect(chooseName(session, TICKET, 'x')).resolves.toEqual(expected);
  });
});

describe('a sign-in while somebody else has signed in in another tab', () => {
  const address = 'https://id.example.com/authorize';
  it.each([
    [
      'begins',
      BEGIN,
      json({ authorization_url: address }),
      beginSignIn,
      { kind: 'leave', address },
    ],
    [
      'finishes',
      FINISH,
      signedIn(TOKENS.third),
      (session: SessionStore) => finishSignIn(session, ANSWER),
      { kind: 'signed-in' },
    ],
    [
      'takes a name',
      NAME,
      signedIn(TOKENS.third),
      (session: SessionStore) => chooseName(session, TICKET, 'alice-2'),
      { kind: 'signed-in' },
    ],
  ] as const)('%s with their session', async (_name, operation, answer, send, expected) => {
    const server = fakeServer();
    const session = new SessionStore(ORIGIN, { fetch: server.fetch });
    server.on(READ, signedIn(TOKENS.first));
    await session.read();
    server.on(
      READ,
      signedIn(TOKENS.second, { user: { login: 'bob', role: 'user', kind: 'person' } }),
    );
    server.on(
      operation,
      problem(403, 'csrf-rejected', {}, 'the CSRF token does not match'),
      answer,
    );
    await expect(send(session)).resolves.toEqual(expected);
    const sent = server.seen.filter((call) => call.operation === operation);
    expect(sent.map(({ token }) => token)).toEqual([TOKENS.first, TOKENS.second]);
  });
});
