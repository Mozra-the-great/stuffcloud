import { afterEach, describe, expect, it, vi } from 'vitest';
import { confirmingProvider, readLinks, unlink } from '../src/account/provider/links.ts';
import {
  beginLink,
  beginSignIn,
  beginStepUp,
  chooseName,
  finishLink,
  finishSignIn,
  finishStepUp,
} from '../src/account/provider/provider.ts';
import { endTrip } from '../src/account/provider/trip-mark.ts';
import { keepTrip, noteSent, takeReturned, takeTrip } from '../src/account/provider/trip.ts';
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

describe('why the visitor left', () => {
  it.each(['sign-in', 'link', 'step-up'] as const)(
    'is kept for one return, in the storage of the tab: %s',
    (purpose) => {
      const trip = { purpose, next: '/account/tokens' };
      keepTrip(trip);
      expect(Object.fromEntries(Object.entries(window.sessionStorage))).toEqual({
        'stuffcloud.provider-trip': `${purpose} /account/tokens`,
      });
      expect(window.localStorage.length).toBe(0);
      expect(takeTrip()).toEqual({ ...trip, begun: 'now' });
      // What stays says only that there was one.
      expect(Object.fromEntries(Object.entries(window.sessionStorage))).toEqual({
        'stuffcloud.provider-trip': 'over',
      });
      const over = { purpose: 'sign-in', next: '/account', begun: 'before' };
      expect(takeTrip()).toEqual(over);
      expect(takeTrip()).toEqual(over);
    },
  );

  it.each(['https://other.example/', '//other.example', '/login', '/login/oidc', 'null', ''])(
    'leads to a page of the app only: %j',
    (next) => {
      keepTrip({ purpose: 'link', next });
      expect(takeTrip()).toEqual({ purpose: 'link', next: '/account', begun: 'now' });
    },
  );

  it('is nothing this tab began when nothing was kept, and leaves nothing', () => {
    expect(takeTrip()).toEqual({ purpose: 'sign-in', next: '/account', begun: 'never' });
    expect(window.sessionStorage.length).toBe(0);
  });

  // #493: another page of the app was shown, or the answer came.
  it('is over when it is given up, and nothing begins by that', () => {
    expect(endTrip()).toBeNull();
    expect(window.sessionStorage.length).toBe(0);
    expect(keepTrip({ purpose: 'link', next: '/account/provider' })).toBe(true);
    expect(endTrip()).toBe('link /account/provider');
    expect(endTrip()).toBe('over');
    expect(takeTrip()).toEqual({ purpose: 'sign-in', next: '/account', begun: 'before' });
  });

  it.each(['link', 'step-up'] as const)(
    'is known while its answer is on the way, and never begun again by that: %s',
    (purpose) => {
      const trip = { purpose, next: '/account/provider' };
      noteSent(trip);
      expect(Object.fromEntries(Object.entries(window.sessionStorage))).toEqual({
        'stuffcloud.provider-trip': `over ${purpose} /account/provider`,
      });
      expect(takeTrip()).toEqual({ ...trip, begun: 'before' });
      expect(takeTrip()).toEqual({ purpose: 'sign-in', next: '/account', begun: 'before' });
    },
  );

  it('is not kept for a second return by a storage that is full', () => {
    let kept: string | null = 'link /account';
    const win = {
      sessionStorage: {
        getItem: () => kept,
        removeItem: () => {
          kept = null;
        },
        setItem: () => {
          throw new DOMException('full', 'QuotaExceededError');
        },
      },
    } as unknown as Window;
    expect(takeTrip(win)).toEqual({ purpose: 'link', next: '/account', begun: 'now' });
    expect(kept).toBeNull();
  });

  it.each(['delete /admin', 'link', ''])('is a sign-in when it is something else: %j', (kept) => {
    window.sessionStorage.setItem('stuffcloud.provider-trip', kept);
    const { purpose, next, begun } = takeTrip();
    expect(begun).toBe(kept === 'link' ? 'now' : 'before');
    expect(purpose).toBe(kept === 'link' ? 'link' : 'sign-in');
    expect(next).toBe(kept === 'delete /admin' ? '/admin' : '/account');
  });

  it('is a sign-in that ends at the account page without a storage', () => {
    const win = {
      get sessionStorage(): Storage {
        throw new DOMException('no', 'SecurityError');
      },
    } as unknown as Window;
    expect(keepTrip({ purpose: 'link', next: '/account' }, win)).toBe(false);
    expect(endTrip(win)).toBeNull();
    expect(takeTrip(win)).toEqual({ purpose: 'sign-in', next: '/account', begun: 'never' });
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

const BEGIN_LINK = 'POST /account/identities/options';
const LINK = 'POST /account/identities';
const BEGIN_STEP_UP = 'POST /auth/step-up/oidc/options';
const STEP_UP = 'POST /auth/step-up/oidc';
const LINKS = 'GET /account/identities';
const UNLINK = 'DELETE /account/identities/7';
const ADDRESS = 'https://id.example.com/authorize';
const renewed = (more: object = {}, status = 200): Response =>
  json({ csrf_token: TOKENS.second, ...more }, status);

describe('beginning with a session', () => {
  it.each([
    ['link', beginLink, BEGIN_LINK],
    ['confirm', beginStepUp, BEGIN_STEP_UP],
  ] as const)('gives the address to go to: %s', async (_name, begin, operation) => {
    const { server, session } = setup();
    server.on(operation, json({ authorization_url: ADDRESS, expires_at: 'x' }));
    await expect(begin(session)).resolves.toEqual({ kind: 'leave', address: ADDRESS });
    expect(server.operations()).toEqual([READ, operation]);
    expect(server.seen[1]?.token).toBe(TOKENS.first);
  });

  it.each<Case>([
    ...FAILURES.filter(([name]) => name !== 'another 409' && name !== 'a refusal'),
    ['a link that is there', problem(409, 'conflict'), { kind: 'conflict' }],
    ['a refusal', problem(403, 'forbidden'), { kind: 'forbidden' }],
    ['an old session', problem(403, 'step-up-required'), { kind: 'step-up-needed' }],
    ['no session', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
  ])('to link fails with %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(BEGIN_LINK, step);
    await expect(beginLink(session)).resolves.toEqual(expected);
  });

  it.each<Case>([
    ...FAILURES.filter(([name]) => name !== 'another 409'),
    ['no link', problem(409, 'conflict'), { kind: 'not-linked' }],
    ['no session', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
  ])('to confirm fails with %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(BEGIN_STEP_UP, step);
    await expect(beginStepUp(session)).resolves.toEqual(expected);
  });
});

describe('finishing with a session', () => {
  it.each([
    ['linked', finishLink, LINK],
    ['confirmed', finishStepUp, STEP_UP],
  ] as const)('is %s and has a new token', async (kind, finish, operation) => {
    const { server, session } = setup();
    server.on(operation, renewed());
    await expect(finish(session, ANSWER)).resolves.toEqual({ kind });
    expect(JSON.parse(server.seen[1]?.body ?? '')).toEqual(ANSWER);
    await finish(session, ANSWER);
    expect(server.seen[2]?.token).toBe(TOKENS.second);
  });

  const cases: readonly Case[] = [
    ...FAILURES.filter(([name]) => name !== 'another 409'),
    ['a link of somebody else', problem(409, 'conflict'), { kind: 'link-conflict' }],
    ['an answer not accepted', wrongFields({ code: 'invalid_value' }), { kind: 'invalid' }],
    ['no session', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
  ];

  it.each<Case>(cases)('a link fails with %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(LINK, step);
    await expect(finishLink(session, ANSWER)).resolves.toEqual(expected);
  });

  it.each<Case>(cases)('a confirmation fails with %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(STEP_UP, step);
    await expect(finishStepUp(session, ANSWER)).resolves.toEqual(expected);
  });
});

describe('the linked accounts', () => {
  const ENTRY = {
    id: '7',
    issuer: 'https://id.example.com/',
    usable: true,
    created_at: '2026-12-20T08:00:00Z',
    last_login_at: '2026-12-22T08:00:00Z',
  };
  const ITEM = {
    id: '7',
    issuer: 'https://id.example.com/',
    usable: true,
    added: new Date('2026-12-20T08:00:00Z'),
    used: new Date('2026-12-22T08:00:00Z'),
  };

  it('are read, one that was not used too', async () => {
    const { server, session } = setup();
    server.on(
      LINKS,
      json({ identities: [ENTRY, { ...ENTRY, id: '8', usable: false, last_login_at: null }] }),
    );
    await expect(readLinks(session)).resolves.toEqual({
      kind: 'read',
      items: [ITEM, { ...ITEM, id: '8', usable: false, used: undefined }],
    });
  });

  it.each([
    ['an id', { ...ENTRY, id: 7 }],
    ['an issuer', { ...ENTRY, issuer: null }],
  ])('are no answer without %s', async (_name, entry) => {
    const { server, session } = setup();
    server.on(LINKS, json({ identities: [entry] }));
    await expect(readLinks(session)).resolves.toEqual({ kind: 'unreachable' });
  });

  it.each([
    ['one that works', [{ ...ENTRY, usable: false }, ENTRY], 'Example'],
    ['none that works', [{ ...ENTRY, usable: false }], undefined],
    ['none', [], undefined],
  ])('say which provider can confirm: %s', async (_name, identities, expected) => {
    const { server, session } = setup();
    server.on(LINKS, json({ identities }));
    server.on('GET /features', json({ mail: true, oidc: 'Example' }));
    await expect(confirmingProvider(session)).resolves.toBe(expected);
    expect(server.seen).toHaveLength(expected === undefined ? 1 : 2);
  });

  it.each([
    ['the links', LINKS],
    ['the name', 'GET /features'],
  ])('say none without an answer about %s', async (_name, operation) => {
    const { server, session } = setup();
    server.on(LINKS, json({ identities: [ENTRY] }));
    server.on('GET /features', json({ mail: true, oidc: 'Example' }));
    server.on(operation, 'lost');
    await expect(confirmingProvider(session)).resolves.toBeUndefined();
  });

  it('are removed one by one, with a new token', async () => {
    const { server, session } = setup();
    server.on(UNLINK, renewed({ result: 'deleted', dry_run: false }));
    await expect(unlink(session, ITEM)).resolves.toEqual({ kind: 'unlinked' });
    expect(server.seen[1]?.token).toBe(TOKENS.first);
    await unlink(session, ITEM);
    expect(server.seen[2]?.token).toBe(TOKENS.second);
  });

  it.each<Case>([
    ['the last way in', problem(409, 'last-login-method'), { kind: 'last-way' }],
    ['an old session', problem(403, 'step-up-required'), { kind: 'step-up-needed' }],
    ['no such link', problem(404, 'not-found'), { kind: 'gone' }],
    ['a lost connection', 'lost', { kind: 'unreachable' }],
  ])('stay with %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(UNLINK, step);
    await expect(unlink(session, ITEM)).resolves.toEqual(expected);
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
