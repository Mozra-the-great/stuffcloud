import { describe, expect, it, vi } from 'vitest';
import { isRotation, readFields } from '../src/account/answers.ts';
import { changePassword, register, requestReset, resetPassword } from '../src/account/changes.ts';
import { failureText } from '../src/account/failure.ts';
import { takeSecret } from '../src/account/fragment.ts';
import { firstWrong, newPasswordErrors } from '../src/account/new-password.ts';
import { readFeatures, readProfile, signupMode } from '../src/account/offers.ts';
import { failureOf, SessionStore } from '../src/account/session.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  json,
  later,
  ORIGIN,
  PASSWORD,
  problem,
  profile,
  signedIn,
  signedOut,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';

const READ = 'GET /auth/session';
const REGISTER = 'POST /auth/register';
const ASK = 'POST /auth/password-reset/request';
const RESET = 'POST /auth/password-reset';
const CHANGE = 'POST /account/password';
const STEP_UP = 'POST /auth/step-up';
const SECRET = 'ab'.repeat(32);
const NEXT = 'another long phrase';

function setup(): { server: FakeServer; session: SessionStore } {
  const server = fakeServer();
  server.on(READ, signedOut(TOKENS.first));
  return { server, session: new SessionStore(ORIGIN, { fetch: server.fetch }) };
}

const done = (): Response => new Response(null, { status: 204 });
const bodies = (server: FakeServer, operation: string): unknown[] =>
  server.seen
    .filter((call) => call.operation === operation)
    .map((call): unknown => JSON.parse(call.body));

/** The answers every write fails with in the same way. */
const FAILURES: readonly (readonly [string, Response | 'lost', object])[] = [
  ['a lost connection', 'lost', { kind: 'unreachable' }],
  ['a 500', problem(500, 'internal'), { kind: 'unreachable' }],
  ['a 499', problem(499, 'odd'), { kind: 'refused' }],
  [
    'a 429',
    problem(429, 'too-many-requests', { 'retry-after': '30' }),
    { kind: 'wait', seconds: 30 },
  ],
];

describe('takeSecret', () => {
  function at(hash: string): { win: Window; replaced: unknown[][] } {
    const replaced: unknown[][] = [];
    const win = {
      location: { hash, pathname: '/register', search: '?a=1' },
      history: { state: { kept: true }, replaceState: (...args: unknown[]) => replaced.push(args) },
    } as unknown as Window;
    return { win, replaced };
  }

  it('takes the secret out of the address and keeps the rest of it', () => {
    const { win, replaced } = at(`#invitation=${SECRET}`);
    expect(takeSecret('invitation', win)).toEqual({ kind: 'secret', value: SECRET });
    expect(replaced).toEqual([[{ kept: true }, '', '/register?a=1']]);
  });

  it.each([
    '',
    SECRET.slice(1),
    `${SECRET}0`,
    SECRET.toUpperCase(),
    `${SECRET.slice(1)}g`,
    `${SECRET}&x=1`,
    `x${SECRET}`,
  ])('removes a damaged one too: %j', (value) => {
    const { win, replaced } = at(`#token=${value}`);
    expect(takeSecret('token', win)).toEqual({ kind: 'broken' });
    expect(replaced).toHaveLength(1);
  });

  it.each(['', '#', '#main', `#token=${SECRET}`, `#xinvitation=${SECRET}`, '#invitation'])(
    'leaves any other address alone: %j',
    (hash) => {
      const { win, replaced } = at(hash);
      expect(takeSecret('invitation', win)).toEqual({ kind: 'none' });
      expect(replaced).toEqual([]);
    },
  );

  it('reads the address of the page itself', () => {
    window.history.replaceState(null, '', `/register#invitation=${SECRET}`);
    expect(takeSecret('invitation')).toEqual({ kind: 'secret', value: SECRET });
    expect(window.location.href).not.toContain(SECRET);
    window.history.replaceState(null, '', '/');
  });
});

describe('readFields and isRotation', () => {
  it('maps the pointers to the kinds and skips what is malformed', () => {
    const errors = [
      { pointer: '/login', code: 'taken' },
      { pointer: '/a/b', code: 'invalid_value' },
      { pointer: '/x' },
      { code: 'taken' },
      { pointer: 1, code: 'taken' },
      { pointer: '/y', code: 2 },
      null,
      'text',
    ];
    expect([...readFields({ errors })]).toEqual([
      ['login', 'taken'],
      ['a/b', 'invalid_value'],
    ]);
    for (const other of [undefined, null, 'x', {}, { errors: 'x' }, { errors: {} }]) {
      expect(readFields(other).size).toBe(0);
    }
  });

  it('knows an answer with a new token', () => {
    expect(isRotation({ csrf_token: 'x' })).toBe(true);
    for (const other of [undefined, null, 'x', {}, { csrf_token: '' }, { csrf_token: 1 }]) {
      expect(isRotation(other)).toBe(false);
    }
  });
});

describe('newPasswordErrors and firstWrong', () => {
  it('catches an empty field and a slip, and leaves the rules to the server', () => {
    expect(newPasswordErrors({ password: '', repeated: '' })).toEqual({
      'new-password': 'password.newMissing',
    });
    expect(newPasswordErrors({ password: 'a', repeated: 'A' })).toEqual({
      'repeat-password': 'password.repeatWrong',
    });
    expect(newPasswordErrors({ password: ' a', repeated: ' a' })).toEqual({});
  });

  it('finds the first in the order of the form', () => {
    const errors = { b: 'password.newMissing', c: 'password.newMissing', a: undefined } as const;
    expect(firstWrong(['a', 'b', 'c'], errors)).toBe('b');
    expect(firstWrong(['a'], errors)).toBeUndefined();
  });
});

describe('failureText', () => {
  it('has a sentence for each reason', () => {
    i18n.setLocale('en');
    expect(failureText({ kind: 'wait', seconds: undefined })).toMatch(/Wait a moment/);
    expect(failureText({ kind: 'wait', seconds: 5 })).toMatch(/Wait 5 seconds/);
    expect(failureText({ kind: 'wait', seconds: 60 })).toMatch(/Wait 1 minute,/);
    expect(failureText({ kind: 'wait', seconds: 7_200 })).toMatch(/Wait 2 hours/);
    expect(failureText({ kind: 'locked' })).toMatch(/is locked/);
    expect(failureText({ kind: 'app-unavailable' })).toMatch(/cannot check codes/);
    expect(failureText({ kind: 'unreachable' })).toMatch(/does not answer/);
    expect(failureText({ kind: 'refused' })).toMatch(/refused the request/);
  });

  it('is chosen by the status and the kind of the problem', () => {
    const of = (response: Response, type = ''): unknown =>
      failureOf({ error: { type: `x#${type}` }, response });
    expect(of(problem(499, ''))).toEqual({ kind: 'refused' });
    expect(of(problem(500, ''))).toEqual({ kind: 'unreachable' });
    expect(of(problem(403, ''), 'second-factor-locked')).toEqual({ kind: 'locked' });
    expect(of(problem(503, ''), 'second-factor-unavailable')).toEqual({ kind: 'app-unavailable' });
  });
});

describe('what the instance offers', () => {
  it.each([
    ['open', json({ mode: 'open', meta: {} }), 'open'],
    ['invite-only', json({ mode: 'invite-only' }), 'invite-only'],
    ['oidc-only', json({ mode: 'oidc-only' }), 'oidc-only'],
    ['never written', problem(404, 'not-found'), 'invite-only'],
    ['a mode of the future', json({ mode: 'later' }), undefined],
    ['a 404 of something else', new Response('<html>', { status: 404 }), undefined],
    ['a page of HTML', new Response('<!doctype html>'), undefined],
    ['null', json(null), undefined],
    ['no answer', 'lost' as const, undefined],
  ])('sign-up: %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on('GET /settings/signup', step);
    await expect(signupMode(session)).resolves.toBe(expected);
    // A question without a session: no token is fetched for it.
    expect(server.seen.map((call) => call.operation)).toEqual(['GET /settings/signup']);
  });

  it.each([
    [
      'all',
      json({ mail: true, password_min_length: 8, passkeys: true, oidc: 'Example' }),
      { mail: true, passwordMinLength: 8, passkeys: true, provider: 'Example' },
    ],
    [
      'no mail',
      json({ mail: false, oidc: null }),
      { mail: false, passwordMinLength: undefined, passkeys: false },
    ],
    [
      'an odd length',
      json({ mail: true, password_min_length: '8' }),
      { mail: true, passwordMinLength: undefined, passkeys: false },
    ],
    ['something else', json({ mail: 'yes' }), undefined],
    ['null', json(null), undefined],
    ['no answer', 'lost' as const, undefined],
  ])('features: %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on('GET /features', step);
    await expect(readFeatures(session)).resolves.toEqual(expected);
  });

  it('reads the profile, and nothing that is none', async () => {
    const { server, session } = setup();
    server.on('GET /account', profile());
    await expect(readProfile(session)).resolves.toMatchObject({ login: 'alice', role: 'user' });
    for (const step of [
      'lost' as const,
      json(null),
      json({ login: 'alice' }),
      json({ role: 'user' }),
      problem(401, 'unauthenticated'),
    ]) {
      server.on('GET /account', step);
      await expect(readProfile(session)).resolves.toBeUndefined();
    }
  });
});

describe('register', () => {
  const ALICE = { login: 'alice', email: 'alice@example.com', password: PASSWORD };

  it('signs in with the answer and keeps its token', async () => {
    const { server, session } = setup();
    server.on(REGISTER, signedIn(TOKENS.second));
    server.on('DELETE /auth/session', done());
    await expect(register(session, { ...ALICE, invitation: undefined })).resolves.toEqual({
      kind: 'signed-in',
    });
    expect(server.operations()).toEqual([READ, REGISTER]);
    expect(server.seen[1]?.token).toBe(TOKENS.first);
    expect(bodies(server, REGISTER)).toEqual([ALICE]);
    expect(session.view).toMatchObject({ kind: 'signed-in', login: 'alice' });
    await session.signOut('here');
    expect(server.seen.at(-1)?.token).toBe(TOKENS.second);
  });

  it('drops an answer to a question from before the registration', async () => {
    const { server, session } = setup();
    await session.read();
    const slow = later();
    server.on(READ, slow.answer);
    server.on(REGISTER, signedIn(TOKENS.second));
    const old = session.read();
    await register(session, { ...ALICE, invitation: undefined });
    slow.send(signedOut(TOKENS.third));
    await expect(old).resolves.toMatchObject({ kind: 'signed-in' });
  });

  it('sends the invitation in the body and nowhere else', async () => {
    const { server, session } = setup();
    server.on(REGISTER, signedIn());
    await register(session, { ...ALICE, invitation: SECRET });
    expect(bodies(server, REGISTER)).toEqual([{ ...ALICE, invitation: SECRET }]);
    expect(server.seen.some((call) => call.url.includes(SECRET))).toBe(false);
  });

  it.each([
    ...FAILURES,
    [
      'taken fields',
      wrongFields({ login: 'taken', email: 'invalid_value' }),
      {
        kind: 'fields',
        fields: new Map([
          ['login', 'taken'],
          ['email', 'invalid_value'],
        ]),
      },
    ],
    ['a closed sign-up', problem(403, 'signup-closed'), { kind: 'closed' }],
    ['another 403', problem(403, 'csrf-rejected', {}, 'foreign origin'), { kind: 'refused' }],
    ['a success that is no session', json({ hello: 1 }), { kind: 'unreachable' }],
  ] as const)('says what happened for %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(REGISTER, step);
    await expect(register(session, { ...ALICE, invitation: undefined })).resolves.toEqual(expected);
    expect(session.view).toEqual({ kind: 'signed-out' });
  });
});

describe('requestReset', () => {
  it('is accepted alike for every name', async () => {
    const { server, session } = setup();
    server.on(ASK, new Response(null, { status: 202 }));
    await expect(requestReset(session, 'alice', 'de')).resolves.toEqual({ kind: 'accepted' });
    expect(bodies(server, ASK)).toEqual([{ login: 'alice', language: 'de' }]);
  });

  it.each([
    ...FAILURES,
    ['no mail', problem(409, 'mail-not-configured'), { kind: 'no-mail' }],
    ['another success', json({ hello: 1 }), { kind: 'refused' }],
  ] as const)('says what happened for %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(ASK, step);
    await expect(requestReset(session, 'alice', 'en')).resolves.toEqual(expected);
  });
});

describe('resetPassword', () => {
  it.each([
    [false, {}],
    [true, { end_edit_links: true }],
  ])('sends the secret in the body, with the choice about edit links: %s', async (links, more) => {
    const { server, session } = setup();
    server.on(RESET, done());
    await expect(resetPassword(session, SECRET, NEXT, links)).resolves.toEqual({ kind: 'done' });
    expect(bodies(server, RESET)).toEqual([{ token: SECRET, password: NEXT, ...more }]);
    expect(server.seen.some((call) => call.url.includes(SECRET))).toBe(false);
  });

  it.each([
    ...FAILURES,
    [
      'a used link',
      wrongFields({ token: 'invalid_value' }),
      { kind: 'fields', fields: new Map([['token', 'invalid_value']]) },
    ],
  ] as const)('says what happened for %s', async (_name, step, expected) => {
    const { server, session } = setup();
    server.on(RESET, step);
    await expect(resetPassword(session, SECRET, NEXT, false)).resolves.toEqual(expected);
  });
});

describe('changePassword', () => {
  const change = { current: PASSWORD, next: NEXT, code: undefined };
  const stale = (): Response => problem(403, 'step-up-required');
  const renewed = (more: object = {}): Response =>
    json({ expires_at: '2026-12-22T09:35:00Z', csrf_token: TOKENS.second, ...more });

  it('is one request for a fresh session', async () => {
    const { server, session } = setup();
    server.on(CHANGE, done());
    await expect(changePassword(session, change)).resolves.toEqual({ kind: 'done' });
    expect(server.operations()).toEqual([READ, CHANGE]);
    expect(bodies(server, CHANGE)).toEqual([{ current_password: PASSWORD, new_password: NEXT }]);
  });

  it('confirms an older session with the password it has, and goes on with the new token', async () => {
    const { server, session } = setup();
    server.on(CHANGE, stale(), done());
    server.on(STEP_UP, renewed());
    await expect(changePassword(session, change)).resolves.toEqual({
      kind: 'done',
      recoveryCodesLeft: undefined,
    });
    expect(server.operations()).toEqual([READ, CHANGE, STEP_UP, CHANGE]);
    expect(bodies(server, STEP_UP)).toEqual([{ password: PASSWORD }]);
    expect(server.seen.map((call) => call.token)).toEqual([
      null,
      TOKENS.first,
      TOKENS.first,
      TOKENS.second,
    ]);
  });

  it('asks for a code when the account has a second factor, and sends it with the step-up', async () => {
    const { server, session } = setup();
    server.on(CHANGE, stale(), done());
    server.on(
      STEP_UP,
      wrongFields({ code: 'missing_field' }),
      wrongFields({ code: 'invalid_value' }),
      renewed({ recovery_codes_remaining: 4 }),
    );
    await expect(changePassword(session, change)).resolves.toEqual({ kind: 'code-needed' });
    const withCode = { ...change, code: '123456' };
    await expect(changePassword(session, withCode)).resolves.toEqual({ kind: 'code-wrong' });
    await expect(changePassword(session, withCode)).resolves.toEqual({
      kind: 'done',
      recoveryCodesLeft: 4,
    });
    expect(bodies(server, STEP_UP).at(-1)).toEqual({ password: PASSWORD, code: '123456' });
    // With a code the change is not tried before the step-up.
    expect(server.operations()).toEqual([READ, CHANGE, STEP_UP, STEP_UP, STEP_UP, CHANGE]);
  });

  it('says what is left of the recovery codes also when the new password is refused', async () => {
    const { server, session } = setup();
    server.on(CHANGE, wrongFields({ new_password: 'invalid_value' }));
    server.on(STEP_UP, renewed({ recovery_codes_remaining: 0 }));
    await expect(changePassword(session, { ...change, code: 'x' })).resolves.toEqual({
      kind: 'fields',
      fields: new Map([['new_password', 'invalid_value']]),
      recoveryCodesLeft: 0,
    });
  });

  it('calls a wrong password of the step-up the current one', async () => {
    const { server, session } = setup();
    server.on(CHANGE, stale());
    server.on(STEP_UP, wrongFields({ password: 'invalid_value' }));
    await expect(changePassword(session, change)).resolves.toEqual({
      kind: 'fields',
      fields: new Map([['current_password', 'invalid_value']]),
    });
    server.on(STEP_UP, wrongFields({ other: 'invalid_value' }));
    await expect(changePassword(session, change)).resolves.toEqual({
      kind: 'fields',
      fields: new Map([['other', 'invalid_value']]),
    });
  });

  it.each([
    ...FAILURES,
    ['an ended session', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
  ] as const)('says what happened for %s, at each request', async (_name, step, expected) => {
    const first = setup();
    first.server.on(CHANGE, step);
    await expect(changePassword(first.session, change)).resolves.toEqual(expected);
    expect(first.server.operations()).toEqual([READ, CHANGE]);

    const second = setup();
    second.server.on(CHANGE, stale());
    second.server.on(STEP_UP, step);
    await expect(changePassword(second.session, change)).resolves.toEqual(expected);

    const third = setup();
    third.server.on(CHANGE, stale(), step);
    third.server.on(STEP_UP, renewed());
    await expect(changePassword(third.session, change)).resolves.toEqual({
      ...expected,
      recoveryCodesLeft: undefined,
    });
  });

  it('knows a locked app, and a success that is not one of this API', async () => {
    const { server, session } = setup();
    server.on(CHANGE, stale());
    server.on(STEP_UP, problem(403, 'second-factor-locked'), json({ hello: 1 }));
    const withCode = { ...change, code: '123456' };
    await expect(changePassword(session, withCode)).resolves.toEqual({ kind: 'locked' });
    await expect(changePassword(session, withCode)).resolves.toEqual({ kind: 'unreachable' });
  });

  it('logs nothing', async () => {
    const spies = (['log', 'warn', 'error', 'info', 'debug'] as const).map((name) =>
      vi.spyOn(console, name),
    );
    const { server, session } = setup();
    server.on(CHANGE, 'lost');
    await changePassword(session, change);
    for (const spy of spies) {
      expect(spy).not.toHaveBeenCalled();
      spy.mockRestore();
    }
  });
});
