import { describe, expect, it } from 'vitest';
import {
  confirmEnrolment,
  readSecondFactor,
  renewCodes,
  startEnrolment,
  turnOff,
} from '../src/account/second-factor/second-factor.ts';
import { codesFile, grouped, qrScene } from '../src/account/second-factor/show.ts';
import { SessionStore } from '../src/account/session.ts';
import { stepUp } from '../src/account/step-up.ts';
import { scanTest } from '../src/tools/qr/check.ts';
import {
  factor,
  fakeServer,
  json,
  ORIGIN,
  PASSWORD,
  problem,
  signedIn,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';

const READ = 'GET /auth/session';
const STATE = 'GET /account/second-factor';
const START = 'POST /account/totp';
const CONFIRM = 'POST /account/totp/confirm';
const CODES = 'POST /account/recovery-codes';
const OFF = 'DELETE /account/totp';
const STEP_UP = 'POST /auth/step-up';
const SECRET = 'ABCD'.repeat(8);
const URI = `otpauth://totp/stuff.example:alice?secret=${SECRET}&issuer=stuff.example&algorithm=SHA1&digits=6&period=30`;
const LIST = ['AAAA-BBBB-CCCC-DDDD', 'EEEE-FFFF-GGGG-HHHH'];

function setup(): { server: FakeServer; session: SessionStore } {
  const server = fakeServer();
  server.on(READ, signedIn(TOKENS.first));
  return { server, session: new SessionStore(ORIGIN, { fetch: server.fetch }) };
}

describe('readSecondFactor', () => {
  it('reads each state', async () => {
    const { server, session } = setup();
    server.on(STATE, factor('active', { recovery_codes_remaining: 3, failed_attempts: 2 }));
    await expect(readSecondFactor(session)).resolves.toEqual({
      status: 'active',
      enabledAt: new Date('2026-12-20T12:00:00Z'),
      codesLeft: 3,
      failedAttempts: 2,
      passkeys: 0,
      required: false,
    });
    for (const status of ['off', 'pending'] as const) {
      server.on(STATE, factor(status, { enabled_at: undefined, failed_attempts: undefined }));
      await expect(readSecondFactor(session)).resolves.toEqual({
        status,
        enabledAt: undefined,
        codesLeft: 0,
        failedAttempts: 0,
        passkeys: 0,
        required: false,
      });
    }
    server.on(STATE, factor('off', { required: true }));
    await expect(readSecondFactor(session)).resolves.toMatchObject({ required: true });
  });

  it('takes nothing else for a state', async () => {
    const { server, session } = setup();
    for (const step of [
      'lost' as const,
      json(null),
      json({ totp: 'later', recovery_codes_remaining: 1 }),
      json({ totp: 'off' }),
      problem(401, 'unauthenticated'),
    ]) {
      server.on(STATE, step);
      await expect(readSecondFactor(session)).resolves.toBeUndefined();
    }
  });
});

describe('the writes', () => {
  const enrolment = { secret: SECRET, uri: URI, issuer: 'stuff.example' };

  it('start an enrolment', async () => {
    const { server, session } = setup();
    server.on(START, json({ ...enrolment, digits: 6 }, 201));
    await expect(startEnrolment(session)).resolves.toEqual({ kind: 'started', enrolment });
    expect(server.seen.at(-1)).toMatchObject({ operation: START, token: TOKENS.first, body: '' });
  });

  it.each(['secret', 'uri', 'issuer'])('do not take an enrolment without %s', async (name) => {
    const { server, session } = setup();
    server.on(START, json({ ...enrolment, [name]: undefined }, 201));
    await expect(startEnrolment(session)).resolves.toEqual({ kind: 'unreachable' });
  });

  it('confirm it, and go on with the new token', async () => {
    const { server, session } = setup();
    server.on(CONFIRM, json({ codes: LIST, csrf_token: TOKENS.second }));
    server.on(CODES, json({ codes: LIST }));
    await expect(confirmEnrolment(session, '123456')).resolves.toEqual({
      kind: 'codes',
      codes: LIST,
    });
    expect(server.seen.at(-1)?.body).toBe('{"code":"123456"}');
    await expect(renewCodes(session)).resolves.toEqual({ kind: 'codes', codes: LIST });
    expect(server.seen.at(-1)).toMatchObject({ operation: CODES, token: TOKENS.second });
  });

  it('take the new token also when the codes are missing in the answer', async () => {
    const { server, session } = setup();
    server.on(CONFIRM, json({ codes: [], csrf_token: TOKENS.second }));
    server.on(OFF, json({ csrf_token: TOKENS.third }));
    await expect(confirmEnrolment(session, '123456')).resolves.toEqual({ kind: 'unreachable' });
    await expect(turnOff(session)).resolves.toEqual({ kind: 'off' });
    expect(server.seen.at(-1)?.token).toBe(TOKENS.second);
    await turnOff(session);
    expect(server.seen.at(-1)?.token).toBe(TOKENS.third);
  });

  it.each([
    ['a lost connection', 'lost', { kind: 'unreachable' }],
    ['a 500', problem(500, 'internal'), { kind: 'unreachable' }],
    ['a success of something else', json({ hello: 1 }), { kind: 'unreachable' }],
    ['a stale session', problem(403, 'step-up-required'), { kind: 'step-up-needed' }],
    ['another state', problem(409, 'conflict'), { kind: 'changed' }],
    ['the last factor', problem(409, 'last-second-factor'), { kind: 'last-factor' }],
    ['a restricted account', problem(409, 'provider-only'), { kind: 'provider-only' }],
    ['nothing there', problem(404, 'not-found'), { kind: 'changed' }],
    ['an ended session', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
    ['a refusal', problem(403, 'forbidden'), { kind: 'refused' }],
    [
      'a wait',
      problem(429, 'too-many-requests', { 'retry-after': '9' }),
      { kind: 'wait', seconds: 9 },
    ],
    [
      'a wrong code',
      wrongFields({ code: 'invalid_value' }),
      { kind: 'fields', fields: new Map([['code', 'invalid_value']]) },
    ],
  ] as const)('say what happened for %s', async (_name, step, expected) => {
    const { server, session } = setup();
    for (const [operation, write] of [
      [START, startEnrolment],
      [CONFIRM, (own: SessionStore) => confirmEnrolment(own, '123456')],
      [CODES, renewCodes],
      [OFF, turnOff],
    ] as const) {
      server.on(operation, step);
      await expect(write(session), operation).resolves.toEqual(expected);
    }
  });
});

describe('stepUp', () => {
  it('names a wrong password, and passes other fields on', async () => {
    const { server, session } = setup();
    server.on(
      STEP_UP,
      wrongFields({ password: 'invalid_value' }),
      wrongFields({ other: 'invalid_value' }),
      json({ csrf_token: TOKENS.second }),
    );
    await expect(stepUp(session, PASSWORD, undefined)).resolves.toEqual({ kind: 'password-wrong' });
    await expect(stepUp(session, PASSWORD, undefined)).resolves.toEqual({
      kind: 'fields',
      fields: new Map([['other', 'invalid_value']]),
    });
    await expect(stepUp(session, PASSWORD, undefined)).resolves.toEqual({
      kind: 'confirmed',
      recoveryCodesLeft: undefined,
    });
  });
});

describe('what is shown', () => {
  it('makes the code of the QR tool, which scans', () => {
    const scene = qrScene(URI);
    expect(scene === undefined ? undefined : scanTest(scene, URI)).toBe(true);
  });

  it('draws it plain, the background and the modules only: no mascot takes room from the code', () => {
    expect(qrScene(URI)?.layers).toHaveLength(2);
  });

  it('has no picture for what does not fit', () => {
    expect(qrScene('x'.repeat(4001))).toBeUndefined();
  });

  it('groups the secret by four', () => {
    expect(grouped('ABCDEFGH')).toBe('ABCD EFGH');
    expect(grouped('ABCDEFGHI')).toBe('ABCD EFGH I');
    expect(grouped('ABC')).toBe('ABC');
    expect(grouped('')).toBe('');
  });

  it('writes one code per line', () => {
    expect(codesFile('Codes of alice', LIST)).toBe(
      'Codes of alice\n\nAAAA-BBBB-CCCC-DDDD\nEEEE-FFFF-GGGG-HHHH\n',
    );
  });
});
