import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PasskeyTrouble } from '../src/account/ceremony.ts';
import { passkeyText, type Place } from '../src/account/passkey-text.ts';
import {
  readWays,
  signInWithPasskey,
  stepUpWithPasskey,
  UNKNOWN_WAYS,
} from '../src/account/passkey.ts';
import {
  addPasskey,
  readPasskeys,
  removePasskey,
  renamePasskey,
  startRegistration,
  stateText,
  type Passkey,
  type Registration,
} from '../src/account/passkeys/passkeys.ts';
import { SessionStore } from '../src/account/session.ts';
import type { PromptProblem } from '../src/account/webauthn.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  challenged,
  factor,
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
import { must } from './app-helpers.ts';
import {
  added,
  CREATION_OPTIONS,
  fakeWebAuthn,
  MADE,
  named,
  openPrompt,
  passkey,
  passkeys,
  SIGNED,
  startedCreation,
  startedSignature,
} from './passkey-helpers.ts';

const READ = 'GET /auth/session';
const LIST = 'GET /account/passkeys';
const STATE = 'GET /account/second-factor';
const SIGN_IN_START = 'POST /auth/passkey/options';
const SIGN_IN = 'POST /auth/passkey';
const STEP_UP_START = 'POST /auth/step-up/passkey/options';
const STEP_UP = 'POST /auth/step-up/passkey';
const ADD_START = 'POST /account/passkeys/options';
const ADD = 'POST /account/passkeys';
const ONE = '/account/passkeys/p1';
const CODES = ['AAAA-BBBB-CCCC-DDDD', 'EEEE-FFFF-GGGG-HHHH'];

const never = (): AbortSignal => new AbortController().signal;

function setup(first = signedIn(TOKENS.first)): { server: FakeServer; session: SessionStore } {
  const server = fakeServer();
  server.on(READ, first);
  return { server, session: new SessionStore(ORIGIN, { fetch: server.fetch }) };
}

const bodyOf = (server: FakeServer, operation: string): unknown =>
  JSON.parse(must(server.seen.findLast((call) => call.operation === operation)).body || 'null');
const tokenOf = (server: FakeServer, operation: string): string | null | undefined =>
  server.seen.findLast((call) => call.operation === operation)?.token;

type Case = readonly [name: string, step: Response | 'lost', expected: object];

/** What the server says to anything, and what it is here. */
const FAILURES: readonly Case[] = [
  ['nothing', 'lost' as const, { kind: 'unreachable' }],
  ['a pause', problem(429, 'rate-limited', { 'retry-after': '90' }), { kind: 'wait', seconds: 90 }],
  ['a locked app', problem(403, 'second-factor-locked'), { kind: 'locked' }],
  ['503 without the key', problem(503, 'second-factor-unavailable'), { kind: 'app-unavailable' }],
  ['a plain 403', problem(403, 'forbidden'), { kind: 'refused' }],
];

let browser: ReturnType<typeof fakeWebAuthn>;

beforeEach(() => {
  browser = fakeWebAuthn();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('signInWithPasskey', () => {
  it('signs in alone, without saying who', async () => {
    const { server, session } = setup(signedOut());
    server.on(SIGN_IN_START, startedSignature());
    server.on(SIGN_IN, signedIn(TOKENS.second));
    await expect(signInWithPasskey(session, undefined, never())).resolves.toEqual({
      kind: 'signed-in',
      recoveryCodesLeft: undefined,
    });
    expect(bodyOf(server, SIGN_IN_START)).toEqual({});
    expect(bodyOf(server, SIGN_IN)).toEqual({ ceremony: 'ceremony-1', credential: SIGNED });
    expect(tokenOf(server, SIGN_IN_START)).toBe(TOKENS.first);
    expect(session.view).toMatchObject({ kind: 'signed-in', login: 'alice' });
  });

  it('completes the password step', async () => {
    const { server, session } = setup(signedOut());
    server.on(SIGN_IN_START, startedSignature());
    server.on(SIGN_IN, signedIn());
    await signInWithPasskey(session, 'c'.repeat(64), never());
    expect(bodyOf(server, SIGN_IN_START)).toEqual({ challenge: 'c'.repeat(64) });
  });

  it.each<Case>([
    ...FAILURES,
    ['401', problem(401, 'invalid-credentials'), { kind: 'sign-in-over' }],
    ['no passkeys', problem(409, 'passkeys-unavailable'), { kind: 'passkeys-off' }],
    ['another 409', problem(409, 'conflict'), { kind: 'refused' }],
    ['another answer', json({ hello: 1 }), { kind: 'unreachable' }],
    ['no ceremony', json({ public_key: { timeout: 1 } }), { kind: 'unreachable' }],
    ['no options', json({ ceremony: 'x' }), { kind: 'unreachable' }],
    ['no time', json({ ceremony: 'x', public_key: {} }), { kind: 'unreachable' }],
  ])('asks no device after %s', async (_name, step, expected) => {
    const { server, session } = setup(signedOut());
    server.on(SIGN_IN_START, step);
    await expect(signInWithPasskey(session, undefined, never())).resolves.toEqual(expected);
    expect(browser.get).not.toHaveBeenCalled();
  });

  it.each<Case>([
    ...FAILURES,
    ['401', problem(401, 'invalid-credentials'), { kind: 'passkey-refused' }],
    ['a 422', wrongFields({ credential: 'invalid_value' }), { kind: 'passkey-refused' }],
    ['a second step', challenged(), { kind: 'unreachable' }],
    ['a time that is over', problem(403, 'second-factor-overdue'), { kind: 'unreachable' }],
  ])('says what %s for the answer means', async (_name, step, expected) => {
    const { server, session } = setup(signedOut());
    server.on(SIGN_IN_START, startedSignature());
    server.on(SIGN_IN, step);
    await expect(signInWithPasskey(session, undefined, never())).resolves.toEqual(expected);
  });

  it('sends nothing without an answer of the device', async () => {
    const { server, session } = setup(signedOut());
    server.on(SIGN_IN_START, startedSignature());
    browser.get.mockRejectedValue(named('NotAllowedError'));
    await expect(signInWithPasskey(session, undefined, never())).resolves.toEqual({
      kind: 'prompt',
      problem: 'cancelled',
    });
    expect(server.operations()).not.toContain(SIGN_IN);
  });

  it('closes the prompt ten seconds before the ceremony ends, or when the page is left', async () => {
    vi.useFakeTimers();
    const { server, session } = setup(signedOut());
    server.on(SIGN_IN_START, startedSignature());
    browser.get.mockImplementation(openPrompt);
    const ended = vi.fn();
    const late = signInWithPasskey(session, undefined, never()).finally(ended);
    await vi.advanceTimersByTimeAsync(289_000);
    expect(ended).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1500);
    await expect(late).resolves.toEqual({ kind: 'prompt', problem: 'timed-out' });

    const leaving = new AbortController();
    const left = signInWithPasskey(session, undefined, leaving.signal);
    await vi.advanceTimersByTimeAsync(10);
    leaving.abort();
    await expect(left).resolves.toEqual({ kind: 'prompt', problem: 'cancelled' });
  });
});

describe('stepUpWithPasskey', () => {
  it('confirms the session and takes its new token', async () => {
    const { server, session } = setup();
    server.on(STEP_UP_START, startedSignature());
    server.on(STEP_UP, json({ csrf_token: TOKENS.third }));
    await expect(stepUpWithPasskey(session, never())).resolves.toEqual({
      kind: 'confirmed',
      recoveryCodesLeft: undefined,
    });
    expect(bodyOf(server, STEP_UP)).toEqual({ ceremony: 'ceremony-1', credential: SIGNED });
    expect(tokenOf(server, STEP_UP)).toBe(TOKENS.first);
    await session.write((client) => client.DELETE('/api/v1/auth/session'));
    expect(server.seen.at(-1)?.token).toBe(TOKENS.third);
  });

  const ANSWERS: readonly Case[] = [
    ...FAILURES,
    ['401', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
    ['no passkeys', problem(409, 'passkeys-unavailable'), { kind: 'passkeys-off' }],
    ['no passkey', problem(409, 'conflict'), { kind: 'no-passkey' }],
    ['another answer', json({ hello: 1 }), { kind: 'unreachable' }],
    ['a refusal', wrongFields({ credential: 'invalid_value' }), { kind: 'passkey-refused' }],
  ];

  it.each(ANSWERS)('asks no device after %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(STEP_UP_START, step);
    await expect(stepUpWithPasskey(session, never())).resolves.toEqual(expected);
    expect(browser.get).not.toHaveBeenCalled();
  });

  it.each(ANSWERS)('says what %s for the answer means', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(STEP_UP_START, startedSignature());
    server.on(STEP_UP, step);
    await expect(stepUpWithPasskey(session, never())).resolves.toEqual(expected);
  });

  it('sends nothing without an answer of the device', async () => {
    const { server, session } = setup();
    server.on(STEP_UP_START, startedSignature());
    browser.get.mockRejectedValue(named('SecurityError'));
    await expect(stepUpWithPasskey(session, never())).resolves.toEqual({
      kind: 'prompt',
      problem: 'wrong-address',
    });
    expect(server.operations()).not.toContain(STEP_UP);
  });
});

describe('readWays', () => {
  it('is preceded by the codes: the server says when one does not fit', () => {
    expect(UNKNOWN_WAYS).toEqual({ passkey: 'none', methods: ['totp', 'recovery_code'] });
  });

  const unusable = passkey({ meta: { usable: false } });
  it.each([
    [
      'both',
      passkeys(unusable, passkey()),
      factor('active'),
      'usable',
      ['totp', 'passkey', 'recovery_code'],
    ],
    ['a passkey', passkeys(passkey()), factor('off'), 'usable', ['passkey', 'recovery_code']],
    ['an app', passkeys(), factor('active'), 'none', ['totp', 'recovery_code']],
    [
      'a passkey of another address',
      passkeys(unusable),
      factor('pending'),
      'none',
      ['recovery_code'],
    ],
    ['no answer', 'lost' as const, 'lost' as const, 'none', ['totp', 'recovery_code']],
  ])('finds %s', async (_name, list, state, way, methods) => {
    const { server, session } = setup();
    server.on(LIST, list);
    server.on(STATE, state);
    await expect(readWays(session)).resolves.toEqual({ passkey: way, methods });
  });

  it('says why this browser cannot use the passkey', async () => {
    const { server, session } = setup();
    server.on(LIST, passkeys(passkey()));
    server.on(STATE, factor('off'));
    vi.stubGlobal('isSecureContext', false);
    await expect(readWays(session)).resolves.toEqual({
      passkey: 'insecure',
      methods: ['recovery_code'],
    });
  });
});

describe('stateText', () => {
  const working: Passkey = {
    id: 'p1',
    name: 'Laptop',
    etag: '"p1-1"',
    added: new Date(0),
    used: undefined,
    synced: false,
    usable: true,
    host: 'stuff.example',
  };

  it.each<[Partial<Passkey>, string]>([
    [{ synced: true }, 'passkeys.synced'],
    [{}, 'passkeys.notSynced'],
    [{ usable: false, host: 'old.example' }, 'passkeys.otherHost'],
    [{ usable: false, synced: true }, 'passkeys.oldKey'],
  ])('says of %o: %s', (part, text) => {
    expect(stateText({ ...working, ...part }, 'stuff.example')).toBe(text);
  });
});

describe('readPasskeys', () => {
  it('reads what the page shows', async () => {
    const { server, session } = setup();
    server.on(
      LIST,
      passkeys(
        passkey(),
        passkey({
          id: 'p2',
          name: 'Key',
          meta: { last_used_at: '2026-12-20T12:00:00Z', synced: true, usable: false },
        }),
      ),
    );
    await expect(readPasskeys(session)).resolves.toEqual([
      {
        id: 'p1',
        name: 'Laptop',
        etag: '"p1-1"',
        added: new Date('2026-12-01T12:00:00Z'),
        used: undefined,
        synced: false,
        usable: true,
        host: 'stuff.example',
      },
      {
        id: 'p2',
        name: 'Key',
        etag: '"p2-1"',
        added: new Date('2026-12-01T12:00:00Z'),
        used: new Date('2026-12-20T12:00:00Z'),
        synced: true,
        usable: false,
        host: 'stuff.example',
      },
    ]);
  });

  it.each([
    ['no answer', 'lost' as const],
    ['nobody signed in', problem(401, 'unauthenticated')],
    ['null', json(null)],
    ['no list', json({ passkeys: 'x' })],
    ['an entry of null', passkeys(passkey(), null as unknown as object)],
    ['an entry without a name', passkeys({ meta: { id: 'x' } })],
    ['an entry without details', passkeys({ name: 'x' })],
    ['an entry without an id', passkeys({ name: 'x', meta: {} })],
  ])('takes %s for none', async (_name, step) => {
    const { server, session } = setup();
    server.on(LIST, step);
    await expect(readPasskeys(session)).resolves.toBeUndefined();
  });
});

const MORE_FAILURES: readonly Case[] = [
  ...FAILURES,
  ['401', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
  ['a stale session', problem(403, 'step-up-required'), { kind: 'step-up-needed' }],
];

describe('startRegistration', () => {
  it('starts one, and remembers when', async () => {
    vi.useFakeTimers({ now: 5000 });
    const { server, session } = setup();
    server.on(ADD_START, startedCreation());
    await expect(startRegistration(session)).resolves.toEqual({
      kind: 'started',
      registration: { ceremony: 'ceremony-1', options: CREATION_OPTIONS, startedAt: 5000 },
    });
    expect(server.seen.at(-1)).toMatchObject({ token: TOKENS.first, body: '' });
  });

  it.each<Case>([
    ...MORE_FAILURES,
    ['too many', problem(409, 'limit-reached'), { kind: 'limit' }],
    ['no passkeys', problem(409, 'passkeys-unavailable'), { kind: 'passkeys-off' }],
    ['another answer', json({ hello: 1 }), { kind: 'unreachable' }],
  ])('says what %s means', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(ADD_START, step);
    await expect(startRegistration(session)).resolves.toEqual(expected);
  });
});

describe('addPasskey', () => {
  const NOW = Date.parse('2026-12-22T12:00:00Z');
  const registration = (startedAt = NOW): Registration => ({
    ceremony: 'mine',
    options: CREATION_OPTIONS as unknown as Registration['options'],
    startedAt,
  });

  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
  });

  it('makes it and adds it, and takes the new token and the codes', async () => {
    const { server, session } = setup();
    server.on(ADD, added(CODES));
    await expect(addPasskey(session, registration(), 'Phone', never())).resolves.toEqual({
      kind: 'added',
      codes: CODES,
    });
    expect(bodyOf(server, ADD)).toEqual({ ceremony: 'mine', name: 'Phone', credential: MADE });
    expect(tokenOf(server, ADD)).toBe(TOKENS.first);
    expect(server.operations()).not.toContain(ADD_START);
    await session.write((client) => client.DELETE('/api/v1/auth/session'));
    expect(server.seen.at(-1)?.token).toBe(TOKENS.third);
  });

  it.each([
    ['none', added()],
    ['no list of codes', json({ csrf_token: TOKENS.third, recovery_codes: { codes: 'x' } })],
  ])('adds one with %s', async (_name, step) => {
    const { server, session } = setup();
    server.on(ADD, step);
    await expect(addPasskey(session, registration(), 'Phone', never())).resolves.toEqual({
      kind: 'added',
      codes: [],
    });
  });

  it('starts another registration when there is none or it is too old', async () => {
    const { server, session } = setup();
    server.on(ADD_START, startedCreation('new'));
    server.on(ADD, added());
    await addPasskey(session, registration(NOW - 120_000), 'Phone', never());
    expect(bodyOf(server, ADD)).toMatchObject({ ceremony: 'mine' });
    await addPasskey(session, registration(NOW - 120_001), 'Phone', never());
    expect(bodyOf(server, ADD)).toMatchObject({ ceremony: 'new' });
    server.on(ADD_START, startedCreation('newer'));
    await addPasskey(session, undefined, 'Phone', never());
    expect(bodyOf(server, ADD)).toMatchObject({ ceremony: 'newer' });
    server.on(ADD_START, problem(403, 'step-up-required'));
    await expect(addPasskey(session, undefined, 'Phone', never())).resolves.toEqual({
      kind: 'step-up-needed',
    });
  });

  it('closes the prompt ten seconds before the registration ends', async () => {
    const { session } = setup();
    browser.create.mockImplementation(openPrompt);
    const ended = vi.fn();
    const result = addPasskey(session, registration(NOW - 100_000), 'Phone', never()).finally(
      ended,
    );
    await vi.advanceTimersByTimeAsync(189_999);
    expect(ended).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    await expect(result).resolves.toEqual({ kind: 'prompt', problem: 'timed-out' });
  });

  it.each([
    ['nothing', 'lost' as const, { kind: 'unreachable', orphan: false }],
    ['another answer', json({ hello: 1 }), { kind: 'unreachable', orphan: false }],
    ['a plain 403', problem(403, 'forbidden'), { kind: 'refused', orphan: true }],
    ['401', problem(401, 'unauthenticated'), { kind: 'signed-out', orphan: true }],
    ['a restriction', problem(409, 'provider-only'), { kind: 'provider-only', orphan: true }],
    ['too many', problem(409, 'limit-reached'), { kind: 'limit', orphan: true }],
    ['no passkeys', problem(409, 'passkeys-unavailable'), { kind: 'passkeys-off', orphan: true }],
    ['one it has', problem(409, 'conflict'), { kind: 'prompt', problem: 'exists', orphan: false }],
    ['the name', wrongFields({ name: 'invalid_value' }), { kind: 'name-refused', orphan: true }],
    [
      'the credential',
      wrongFields({ credential: 'invalid_value' }),
      { kind: 'passkey-refused', orphan: true },
    ],
  ])('says what %s for the answer means', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(ADD, step);
    await expect(addPasskey(session, registration(), 'Phone', never())).resolves.toEqual(expected);
  });
});

describe('a passkey of the list', () => {
  const ITEM = { id: 'p1', etag: '"p1-1"' } as Passkey;

  it('gets another name', async () => {
    const { server, session } = setup();
    const headers: (string | null)[] = [];
    const watched = new SessionStore(ORIGIN, {
      fetch: (input: RequestInfo | URL, init?: RequestInit) => {
        const request = new Request(input, init);
        headers.push(request.headers.get('if-match'));
        return server.fetch(request);
      },
    });
    server.on(`PUT ${ONE}`, json({ result: 'updated', resource: passkey({ name: 'Phone' }) }));
    await expect(renamePasskey(watched, ITEM, 'Phone')).resolves.toEqual({ kind: 'renamed' });
    expect(headers.at(-1)).toBe('"p1-1"');
    expect(server.seen.at(-1)).toMatchObject({ body: '{"name":"Phone"}', token: TOKENS.first });
    expect(session.view.kind).not.toBe('signed-in');
  });

  it.each<Case>([
    ...MORE_FAILURES,
    ['another version', problem(412, 'precondition-failed'), { kind: 'changed' }],
    ['404', problem(404, 'not-found'), { kind: 'changed' }],
    ['the name', wrongFields({ name: 'invalid_value' }), { kind: 'name-refused' }],
    [
      'another field',
      wrongFields({ other: 'invalid_value' }),
      { kind: 'fields', fields: new Map([['other', 'invalid_value']]) },
    ],
    ['another answer', json({ hello: 1 }), { kind: 'unreachable' }],
  ])('keeps its name after %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(`PUT ${ONE}`, step);
    await expect(renamePasskey(session, ITEM, 'Phone')).resolves.toEqual(expected);
  });

  it('is removed', async () => {
    const { server, session } = setup();
    server.on(`DELETE ${ONE}`, json({ csrf_token: TOKENS.third }));
    await expect(removePasskey(session, ITEM)).resolves.toEqual({ kind: 'removed' });
    expect(server.seen.at(-1)?.token).toBe(TOKENS.first);
  });

  it.each<Case>([
    ...MORE_FAILURES,
    ['404', problem(404, 'not-found'), { kind: 'changed' }],
    ['the last way in', problem(409, 'last-login-method'), { kind: 'last-way' }],
    ['another answer', json({ hello: 1 }), { kind: 'unreachable' }],
  ])('stays after %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(`DELETE ${ONE}`, step);
    await expect(removePasskey(session, ITEM)).resolves.toEqual(expected);
  });
});

describe('passkeyText', () => {
  const prompt = (what: PromptProblem): PasskeyTrouble => ({ kind: 'prompt', problem: what });

  beforeEach(() => {
    i18n.setLocale('en');
  });

  it.each<[PasskeyTrouble, RegExp, boolean]>([
    [prompt('insecure'), /need a secure connection/, false],
    [prompt('unsupported'), /This browser cannot use passkeys/, false],
    [prompt('cancelled'), /the prompt was closed, or there is no passkey/, true],
    [prompt('timed-out'), /waited too long/, true],
    [prompt('exists'), /has a passkey for your account already/, false],
    [prompt('wrong-address'), /do not work at this address/, false],
    [prompt('unable'), /could not do it/, false],
    [{ kind: 'passkey-refused' }, /did not accept the passkey/, true],
    [{ kind: 'no-passkey' }, /no passkey that works here/, false],
    [{ kind: 'passkeys-off' }, /do not work on this server/, false],
  ])('says what %j is and what to do now', (trouble, what, again) => {
    const NEXT: Readonly<Record<Place, readonly [string, string]>> = {
      login: ['Try again, or sign in with your password.', 'Sign in with your password.'],
      'second-step': [
        'Try again, or confirm another way.',
        'Confirm another way, for example with a recovery code.',
      ],
      confirm: ['Try again, or enter your password.', 'Enter your password.'],
      add: ['Try again.', 'Use another device or browser.'],
    };
    for (const [place, next] of Object.entries(NEXT)) {
      const text = passkeyText(trouble, place as Place);
      expect(text).toMatch(what);
      expect(text.endsWith(` ${next[again ? 0 : 1]}`), text).toBe(true);
      expect(text.includes('Try again')).toBe(again);
    }
  });
});
