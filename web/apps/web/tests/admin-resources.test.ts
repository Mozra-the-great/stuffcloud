import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { stopOf } from '../src/account/desk/lists.ts';
import { SessionStore } from '../src/account/session.ts';
import {
  createInvitation,
  createResetLink,
  readInvitations,
  withdrawInvitation,
} from '../src/admin/links.ts';
import { isLogin, isLower } from '../src/admin/resources.ts';
import { accountTokens } from '../src/admin/tokens.ts';
import {
  deleteServiceAccount,
  putServiceAccount,
  readServiceAccounts,
  type ServiceAccount,
} from '../src/admin/service-accounts.ts';
import {
  AREA_TEXTS,
  changeOf,
  checkForm,
  emptyFields,
  endText,
  fieldsOf,
  formErrors,
  scopesOf,
} from '../src/account/tokens/token-form.ts';
import {
  AREAS,
  changeToken,
  createToken,
  expiryOf,
  isAs,
  isTokenName,
  ownTokens,
  readTokens,
  revokeAllTokens,
  sameScopes,
  timestamp,
  updateToken,
  type ApiToken,
} from '../src/account/tokens/tokens.ts';
import { i18n } from '../src/i18n/index.ts';
import { t } from '../src/i18n/pages/admin.ts';
import {
  fakeServer,
  json,
  ORIGIN,
  problem,
  signedIn,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';

const CREATED = '2026-12-20T12:00:00Z';
const EXPIRES = '2027-01-20T12:00:00Z';
const LINK = `https://stuff.example/register#invitation=${'a'.repeat(64)}`;

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on('GET /auth/session', signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

/** What `call` makes of `answer`, and the request it sent. */
async function sent(
  operation: string,
  answer: Response | 'lost',
  call: (session: SessionStore) => Promise<unknown>,
): Promise<[result: unknown, request: FakeServer['seen'][number] | undefined]> {
  const [session, server] = store((fake) => {
    fake.on(operation, answer);
  });
  const result = await call(session);
  return [result, server.seen.find((seen) => seen.operation === operation)];
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  vi.restoreAllMocks();
});

/** Every reason for which a write changes nothing, as each of the writes reports it. */
const STOPS: readonly (readonly [string, () => Response | 'lost', object])[] = [
  ['another version', () => problem(412, 'precondition-failed'), { kind: 'changed' }],
  ['no such entry', () => problem(404, 'not-found'), { kind: 'gone' }],
  ['a name that is taken', () => problem(409, 'conflict'), { kind: 'conflict' }],
  ['too many of them', () => problem(409, 'limit-reached'), { kind: 'limit' }],
  ['an old step-up', () => problem(403, 'step-up-required'), { kind: 'step-up-needed' }],
  ['another role', () => problem(403, 'forbidden'), { kind: 'forbidden' }],
  ['a session that ended', () => problem(401, 'unauthenticated'), { kind: 'signed-out' }],
  ['a 404 of something else', () => json({}, 404), { kind: 'refused' }],
  ['an error', () => problem(500, 'internal'), { kind: 'unreachable' }],
  ['no answer', () => 'lost', { kind: 'unreachable' }],
  ['a page instead of an answer', () => json('hello'), { kind: 'unreachable' }],
  [
    'a wrong field',
    () => wrongFields({ x: 'y' }),
    { kind: 'fields', fields: new Map([['x', 'y']]) },
  ],
];

const ACCOUNT: ServiceAccount = {
  id: 7,
  login: 'backup-bot',
  role: 'user',
  etag: '"v1"',
  created: new Date(CREATED),
};
const TOKEN: ApiToken = {
  owner: 'backup-bot',
  name: 'nightly',
  prefix: 'sct_aaaaaaaa',
  etag: '"v1"',
  scopes: ['sites:read'],
  created: new Date(CREATED),
  expires: undefined,
  used: undefined,
};
const TOKEN_PATH = '/admin/users/backup-bot/tokens/nightly';
const OF_ALL = accountTokens();

const WRITES: readonly (readonly [string, (session: SessionStore) => Promise<unknown>])[] = [
  ['POST /admin/invitations', (session) => createInvitation(session, '', 1)],
  ['DELETE /admin/invitations/4', (session) => withdrawInvitation(session, 4)],
  ['POST /admin/users/bob/password-reset', (session) => createResetLink(session, 'bob')],
  [
    'PUT /admin/service-accounts/backup-bot',
    (session) => putServiceAccount(session, 'backup-bot', 'user'),
  ],
  [
    'DELETE /admin/service-accounts/backup-bot',
    (session) => deleteServiceAccount(session, ACCOUNT, false),
  ],
  [
    `PUT ${TOKEN_PATH}`,
    (session) =>
      createToken(session, OF_ALL, 'backup-bot', {
        name: 'nightly',
        scopes: [],
        expires: undefined,
      }),
  ],
  [
    `PUT ${TOKEN_PATH}`,
    (session) => updateToken(session, OF_ALL, TOKEN, { scopes: [], expires: undefined }, false),
  ],
  [
    'DELETE /admin/users/backup-bot/tokens',
    (session) => revokeAllTokens(session, OF_ALL, 'backup-bot', false),
  ],
  [`DELETE ${TOKEN_PATH}`, (session) => changeToken(session, OF_ALL, 'revoke', TOKEN, false)],
  [`POST ${TOKEN_PATH}/rotate`, (session) => changeToken(session, OF_ALL, 'rotate', TOKEN, false)],
  [
    'PUT /tokens/nightly',
    (session) =>
      createToken(session, ownTokens, 'alice', {
        name: 'nightly',
        scopes: [],
        expires: undefined,
      }),
  ],
  [
    'PUT /tokens/nightly',
    (session) => updateToken(session, ownTokens, TOKEN, { scopes: [], expires: undefined }, false),
  ],
  ['DELETE /tokens', (session) => revokeAllTokens(session, ownTokens, 'alice', false)],
  ['DELETE /tokens/nightly', (session) => changeToken(session, ownTokens, 'revoke', TOKEN, false)],
  [
    'POST /tokens/nightly/rotate',
    (session) => changeToken(session, ownTokens, 'rotate', TOKEN, false),
  ],
];

describe.each(WRITES)('%s', (operation, write) => {
  it.each(STOPS)('says why nothing was changed: %s', async (_name, answer, expected) => {
    expect((await sent(operation, answer(), write))[0]).toEqual(expected);
  });

  it('carries the CSRF token', async () => {
    expect((await sent(operation, 'lost', write))[1]?.token).toBe(TOKENS.second);
  });
});

it('takes no reply at all for no answer', () => {
  expect(stopOf(undefined)).toEqual({ kind: 'unreachable' });
});

describe('the lists', () => {
  const invitation = { id: 4, created_at: CREATED, expires_at: EXPIRES };
  const account = {
    role: 'user',
    meta: { id: 7, login: 'backup-bot', etag: '"v1"', created_at: CREATED },
  };
  const meta = {
    owner: 'backup-bot',
    name: 'nightly',
    prefix: 'sct_aaaaaaaa',
    etag: '"v1"',
    created_at: CREATED,
  };
  const token = { scopes: ['sites:read'], meta };
  const readAll = (session: SessionStore): Promise<unknown> => readTokens(session, OF_ALL);
  const readOwn = (session: SessionStore): Promise<unknown> => readTokens(session, ownTokens);
  const LISTS = [
    ['GET /admin/invitations', 'invitations', readInvitations, invitation],
    ['GET /admin/service-accounts', 'service_accounts', readServiceAccounts, account],
    ['GET /admin/tokens', 'tokens', readAll, token],
    ['GET /tokens', 'tokens', readOwn, token],
  ] as const;

  it.each(LISTS)('%s: none, and what it is not', async (operation, name, read, entry) => {
    const result = async (answer: Response | 'lost'): Promise<unknown> =>
      (await sent(operation, answer, read))[0];
    expect(await result(json({ [name]: [] }))).toEqual({ kind: 'read', items: [] });
    expect(await result(json({ [name]: [entry] }))).toMatchObject({ items: [{}] });
    // Half a list would mislead.
    for (const bad of [
      { [name]: [entry, 'x'] },
      { [name]: [entry, {}] },
      { [name]: 'x' },
      {},
      'x',
    ]) {
      expect(await result(json(bad))).toEqual({ kind: 'unreachable' });
    }
    expect(await result(problem(403, 'forbidden'))).toEqual({ kind: 'forbidden' });
    expect(await result(problem(401, 'unauthenticated'))).toEqual({ kind: 'signed-out' });
    expect(await result('lost')).toEqual({ kind: 'unreachable' });
  });

  async function only(
    [operation, name, read]: (typeof LISTS)[number],
    entry: object,
  ): Promise<unknown> {
    const [found] = await sent(operation, json({ [name]: [entry] }), read);
    return (found as { items?: readonly unknown[] }).items?.[0];
  }

  it('has invitations with and without an address', async () => {
    const [list] = LISTS;
    const dates = {
      created: new Date(CREATED),
      expires: new Date(EXPIRES),
      by: undefined,
      actor: undefined,
    };
    expect(await only(list, invitation)).toEqual({ id: 4, email: undefined, ...dates });
    expect(await only(list, { ...invitation, email: 7 })).toEqual({
      id: 4,
      email: undefined,
      ...dates,
    });
    expect(await only(list, { ...invitation, email: 'bob@example.com' })).toEqual({
      id: 4,
      email: 'bob@example.com',
      ...dates,
    });
    expect(
      await only(list, { ...invitation, created_by: 'alice', actor: 'user:1/token:7' }),
    ).toMatchObject({ by: 'alice', actor: 'user:1/token:7' });
    expect(await only(list, { ...invitation, created_by: 1, actor: 1 })).toMatchObject(dates);
    for (const bad of [{ id: '4' }, { created_at: 'soon' }, { expires_at: 'soon' }]) {
      expect(await only(list, { ...invitation, ...bad })).toBeUndefined();
    }
  });

  it('has service accounts with a role this page knows', async () => {
    const [, list] = LISTS;
    expect(await only(list, account)).toEqual(ACCOUNT);
    expect(await only(list, { ...account, role: 'moderator' })).toMatchObject({
      role: 'moderator',
    });
    expect(await only(list, { ...account, role: 'owner' })).toBeUndefined();
    expect(await only(list, { role: 'user' })).toBeUndefined();
    for (const bad of [{ id: '7' }, { login: 1 }, { etag: 1 }, { created_at: 'soon' }]) {
      expect(await only(list, { ...account, meta: { ...account.meta, ...bad } })).toBeUndefined();
    }
  });

  it('has tokens that end or not, used or not', async () => {
    const [, , list] = LISTS;
    expect(await only(list, token)).toEqual(TOKEN);
    expect(
      await only(list, { ...token, expires_at: null, meta: { ...meta, last_used_at: null } }),
    ).toEqual(TOKEN);
    expect(
      await only(list, { ...token, expires_at: EXPIRES, meta: { ...meta, last_used_at: CREATED } }),
    ).toEqual({ ...TOKEN, expires: new Date(EXPIRES), used: new Date(CREATED) });
    // A date that is none must not read as "never".
    expect(await only(list, { ...token, expires_at: 'soon' })).toBeUndefined();
    expect(await only(list, { ...token, scopes: 'x' })).toBeUndefined();
    expect(await only(list, { scopes: [] })).toBeUndefined();
    for (const bad of [
      { owner: 1 },
      { name: 1 },
      { prefix: 1 },
      { etag: 1 },
      { last_used_at: 'x' },
      { created_at: undefined },
      { created_at: 'soon' },
    ]) {
      expect(await only(list, { ...token, meta: { ...meta, ...bad } })).toBeUndefined();
    }
  });

  it('has the tokens of one account', async () => {
    const [found] = await sent(
      'GET /admin/users/backup-bot/tokens',
      json({ tokens: [token] }),
      (session) => readTokens(session, accountTokens('backup-bot')),
    );
    expect(found).toEqual({ kind: 'read', items: [TOKEN] });
  });
});

it('knows a lower role', () => {
  expect(isLower('admin', 'moderator')).toBe(true);
  expect(isLower('moderator', 'user')).toBe(true);
  expect(isLower('user', 'user')).toBe(false);
  expect(isLower('user', 'admin')).toBe(false);
});

describe('links', () => {
  const answer = (more: object = {}): Response =>
    json({ token: 'a'.repeat(64), link: LINK, expires_at: EXPIRES, ...more }, 201);

  it('asks for an invitation for everybody or for one address', async () => {
    const [found, request] = await sent('POST /admin/invitations', answer(), (session) =>
      createInvitation(session, '', 24),
    );
    expect(found).toEqual({ kind: 'link', link: LINK, expires: new Date(EXPIRES) });
    expect(JSON.parse(String(request?.body))).toEqual({ expires_in_hours: 24 });
    const [, other] = await sent('POST /admin/invitations', answer(), (session) =>
      createInvitation(session, 'bob@example.com', 1),
    );
    expect(JSON.parse(String(other?.body))).toEqual({
      email: 'bob@example.com',
      expires_in_hours: 1,
    });
  });

  it('withdraws an invitation', async () => {
    const [found] = await sent(
      'DELETE /admin/invitations/4',
      new Response(null, { status: 204 }),
      (session) => withdrawInvitation(session, 4),
    );
    expect(found).toEqual({ kind: 'done' });
  });

  it.each([{ link: 1 }, { expires_at: 'soon' }])('takes no half a link: %j', async (bad) => {
    const [found] = await sent('POST /admin/users/bob/password-reset', answer(bad), (session) =>
      createResetLink(session, 'bob'),
    );
    expect(found).toEqual({ kind: 'unreachable' });
  });

  it('gives a reset link', async () => {
    const [found] = await sent('POST /admin/users/bob/password-reset', answer(), (session) =>
      createResetLink(session, 'bob'),
    );
    expect(found).toEqual({ kind: 'link', link: LINK, expires: new Date(EXPIRES) });
  });
});

describe('service accounts', () => {
  const path = '/admin/service-accounts/backup-bot';

  it('creates one only when there is none, and changes the version it has seen', async () => {
    const [found, request] = await sent(`PUT ${path}`, json({ result: 'created' }), (session) =>
      putServiceAccount(session, 'backup-bot', 'admin'),
    );
    expect(found).toEqual({ kind: 'done', tokens: [], woken: [], hosting: {} });
    expect(request).toMatchObject({ based: 'new', body: '{"role":"admin"}' });
    expect(request?.url).not.toContain('?');
    const [, change] = await sent(`PUT ${path}`, json({ result: 'updated' }), (session) =>
      putServiceAccount(session, 'backup-bot', 'user', ACCOUNT),
    );
    expect(change).toMatchObject({ based: '"v1"', body: '{"role":"user"}' });
    expect(change?.url).not.toContain('?');
  });

  it('asks which tokens a new role would revoke or wake up', async () => {
    const child = {
      scopes: ['sites:read'],
      meta: {
        owner: 'backup-bot',
        name: 'nightly',
        prefix: 'sct_aaaaaaaa',
        etag: '"v1"',
        created_at: CREATED,
      },
    };
    const ask = (answer: object): Promise<[unknown, FakeServer['seen'][number] | undefined]> =>
      sent(`PUT ${path}`, json(answer), (session) =>
        putServiceAccount(session, 'backup-bot', 'user', ACCOUNT, true),
      );
    const [found, request] = await ask({ affected_tokens: [child] });
    expect(found).toEqual({ kind: 'done', tokens: [TOKEN], woken: [], hosting: {} });
    expect((await ask({ woken_tokens: [child] }))[0]).toEqual({
      kind: 'done',
      tokens: [],
      woken: [TOKEN],
      hosting: {},
    });
    expect((await ask({ woken_tokens: [{}] }))[0]).toEqual({ kind: 'unreachable' });
    expect(request?.url).toMatch(/\/backup-bot\?dry_run=true$/);
    expect((await ask({ affected_tokens: [{}] }))[0]).toEqual({ kind: 'unreachable' });
  });

  it('deletes the version it has seen', async () => {
    const [found, request] = await sent(`DELETE ${path}`, json({ result: 'deleted' }), (session) =>
      deleteServiceAccount(session, ACCOUNT, false),
    );
    expect(found).toEqual({ kind: 'done' });
    expect(request?.based).toBe('"v1"');
  });
});

describe('tokens', () => {
  const secret = `sct_${'a'.repeat(64)}`;
  const child = {
    scopes: ['sites:read'],
    meta: {
      owner: 'backup-bot',
      name: 'child',
      prefix: 'sct_aaaaaaaa',
      etag: '"v1"',
      created_at: CREATED,
    },
  };

  it('creates one and never changes one that is there', async () => {
    const create = (expires: Date | undefined) => (session: SessionStore) =>
      createToken(session, OF_ALL, 'backup-bot', {
        name: 'nightly',
        scopes: ['sites:read'],
        expires,
      });
    const [found, request] = await sent(
      `PUT ${TOKEN_PATH}`,
      json({ result: 'created', secret }, 201),
      create(new Date('2027-01-20T12:00:00.789Z')),
    );
    expect(found).toEqual({ kind: 'done', secret, cascaded: [] });
    expect(request?.based).toBe('new');
    expect(JSON.parse(String(request?.body))).toEqual({
      scopes: ['sites:read'],
      expires_at: EXPIRES,
    });
    const [, never] = await sent(`PUT ${TOKEN_PATH}`, json({ secret }, 201), create(undefined));
    expect(JSON.parse(String(never?.body))).toEqual({ scopes: ['sites:read'], expires_at: null });
  });

  it.each([
    ['revoke', `DELETE ${TOKEN_PATH}`],
    ['rotate', `POST ${TOKEN_PATH}/rotate`],
  ] as const)('%s: asks first, then does it', async (action, operation) => {
    const [asked, dry] = await sent(
      operation,
      json({ dry_run: true, secret: null, cascaded: [child] }),
      (session) => changeToken(session, OF_ALL, action, TOKEN, true),
    );
    expect(asked).toEqual({
      kind: 'done',
      secret: undefined,
      cascaded: [{ ...TOKEN, name: 'child' }],
    });
    expect(dry?.url).toBe(`${ORIGIN}/api/v1${operation.split(' ')[1] ?? ''}?dry_run=true`);
    expect(dry?.based).toBe('"v1"');
    const [done, real] = await sent(operation, json({ secret }), (session) =>
      changeToken(session, OF_ALL, action, TOKEN, false),
    );
    expect(done).toEqual({ kind: 'done', secret, cascaded: [] });
    expect(real?.url).not.toContain('?');
    expect(real?.based).toBe('"v1"');
  });

  it('does not hide other tokens it cannot read', async () => {
    const [found] = await sent(`DELETE ${TOKEN_PATH}`, json({ cascaded: [{}] }), (session) =>
      changeToken(session, OF_ALL, 'revoke', TOKEN, true),
    );
    expect(found).toEqual({ kind: 'unreachable' });
  });

  it('changes what one may do and when it ends, from the version it has seen', async () => {
    const update = (expires: Date | undefined, dryRun: boolean) => (session: SessionStore) =>
      updateToken(session, OF_ALL, TOKEN, { scopes: ['sites:write'], expires }, dryRun);
    const [asked, dry] = await sent(
      `PUT ${TOKEN_PATH}`,
      json({ result: 'updated', cascaded: [child] }),
      update(new Date(EXPIRES), true),
    );
    expect(asked).toEqual({
      kind: 'done',
      secret: undefined,
      cascaded: [{ ...TOKEN, name: 'child' }],
    });
    expect(dry?.url).toBe(`${ORIGIN}/api/v1${TOKEN_PATH}?dry_run=true`);
    expect(dry?.based).toBe('"v1"');
    expect(JSON.parse(String(dry?.body))).toEqual({ scopes: ['sites:write'], expires_at: EXPIRES });
    const [, real] = await sent(
      `PUT ${TOKEN_PATH}`,
      json({ result: 'updated' }),
      update(undefined, false),
    );
    expect(real?.url).not.toContain('?');
    expect(real?.based).toBe('"v1"');
    expect(JSON.parse(String(real?.body))).toEqual({ scopes: ['sites:write'], expires_at: null });
  });

  it('revokes all of an account, also those they made for others', async () => {
    const all = '/admin/users/backup-bot/tokens';
    const run = (answer: object, dryRun: boolean): Promise<[unknown, unknown]> =>
      sent(`DELETE ${all}`, json(answer), (session) =>
        revokeAllTokens(session, OF_ALL, 'backup-bot', dryRun),
      );
    const [asked, dry] = await run({ dry_run: true, revoked: 1, tokens: [child] }, true);
    expect(asked).toEqual({ kind: 'done', tokens: [{ ...TOKEN, name: 'child' }] });
    expect(dry).toMatchObject({ url: `${ORIGIN}/api/v1${all}?dry_run=true` });
    const [done, real] = await run({ tokens: [] }, false);
    expect(done).toEqual({ kind: 'done', tokens: [] });
    expect(real).toMatchObject({ url: `${ORIGIN}/api/v1${all}` });
    // An answer that does not name them must not read as "none".
    for (const bad of [{ revoked: 1 }, { tokens: [{}] }]) {
      expect((await run(bad, true))[0]).toEqual({ kind: 'unreachable' });
    }
  });

  it('knows the same rights in another order, and the same end', () => {
    expect(sameScopes(['a', 'b'], ['b', 'a'])).toBe(true);
    expect(sameScopes(['b', 'a'], ['a', 'b'])).toBe(true);
    expect(sameScopes(['a'], ['a', 'b'])).toBe(false);
    const ends = { ...TOKEN, expires: new Date(EXPIRES) };
    const { scopes } = TOKEN;
    expect(isAs(TOKEN, { scopes, expires: undefined })).toBe(true);
    expect(isAs(ends, { scopes, expires: new Date('2027-01-20T12:00:00.789Z') })).toBe(true);
    expect(isAs(ends, { scopes, expires: undefined })).toBe(false);
    expect(isAs(ends, { scopes, expires: new Date(CREATED) })).toBe(false);
    expect(isAs(TOKEN, { scopes: ['sites:write'], expires: undefined })).toBe(false);
  });

  it('writes a time in whole seconds', () => {
    expect(timestamp(new Date(0))).toBe('1970-01-01T00:00:00Z');
  });
});

describe('what is checked before anything is sent', () => {
  it.each([
    ['abc', true],
    ['a.b', true],
    ['a_-b', true],
    ['0a9', true],
    ['a'.repeat(32), true],
    ['a'.repeat(33), false],
    ['ab', false],
    ['', false],
    ['.ab', false],
    ['ab-', false],
    ['aBc', false],
    ['a/c', false],
    ['...', false],
    ['abc\nx', false],
  ])('a login name: %j', (text, valid) => {
    expect(isLogin(text)).toBe(valid);
  });

  it.each([
    ['a', true],
    ['0', true],
    ['a.b_c-', true],
    ['a'.repeat(64), true],
    ['a'.repeat(65), false],
    ['', false],
    ['.', false],
    ['-a', false],
    ['A', false],
    ['a b', false],
    ['x/y', false],
  ])('the name of a token: %j', (text, valid) => {
    expect(isTokenName(text)).toBe(valid);
  });

  it.each([
    ['', undefined],
    ['  ', undefined],
    ['1', '1970-01-02T00:00:00Z'],
    [' 3650 ', '1979-12-30T00:00:00Z'],
    ['0', false],
    ['3651', false],
    ['x1', false],
    ['1x', false],
    ['1.5', false],
    ['-1', false],
  ])('the days of a token: %j', (text, expected) => {
    const found = expiryOf(text, new Date(0));
    expect(found instanceof Date ? timestamp(found) : found).toBe(expected);
  });
});

describe('the form of a token', () => {
  it('has a name for every area', () => {
    expect(AREAS.map((area) => t(AREA_TEXTS[area]))).toEqual([
      'Sites',
      'Own account',
      'Own API tokens',
      'Admin: domains',
      'Admin: accounts',
      'Admin: settings',
      'Admin: blocklist',
      'Admin: API tokens of all accounts',
      'Admin: audit log',
      'Moderation',
    ]);
  });

  const filled = (): ReturnType<typeof emptyFields> => {
    const fields = emptyFields();
    fields.name = 'nightly';
    fields.levels.sites = 'write';
    fields.levels['admin:users'] = 'read';
    return fields;
  };
  const texts = (errors: ReturnType<typeof formErrors>): unknown =>
    errors === undefined
      ? undefined
      : Object.fromEntries(Object.entries(errors).map(([name, text]) => [name, text?.()]));

  it('starts empty, with an expiry', () => {
    const { name, days, levels } = emptyFields();
    expect([name, days]).toEqual(['', '90']);
    expect(levels).toEqual(Object.fromEntries(AREAS.map((area) => [area, ''])));
    expect(new Set(Object.values(AREA_TEXTS)).size).toBe(AREAS.length);
  });

  const changed = (scopes: readonly string[], expires?: Date): ApiToken => ({
    ...TOKEN,
    scopes,
    expires,
  });

  it('is filled with a token that is there, and keeps the rights it does not know', () => {
    const scopes = ['sites:write', 'admin:users:read', 'admin:new:write', 'sites:own'];
    const fields = fieldsOf(changed(scopes));
    expect(fields).toEqual({
      ...emptyFields(),
      name: 'nightly',
      expiry: 'keep',
      levels: { ...emptyFields().levels, sites: 'write', 'admin:users': 'read' },
      unknown: ['admin:new:write', 'sites:own'],
    });
    expect(scopesOf(fields)).toEqual(scopes);
    expect(emptyFields()).toMatchObject({ expiry: 'new', unknown: [] });
  });

  it('makes a change of it', () => {
    const token = changed(['sites:read'], new Date(EXPIRES));
    const fields = fieldsOf(token);
    const now = new Date(0);
    fields.days = '1';
    expect(changeOf(fields, token, now)).toEqual({
      scopes: ['sites:read'],
      expires: new Date(EXPIRES),
    });
    fields.expiry = 'new';
    expect(changeOf(fields, token, now).expires).toEqual(new Date(86_400_000));
    fields.days = '';
    expect(changeOf(fields, token, now).expires).toBeUndefined();
    fields.days = 'x';
    expect(changeOf(fields, token, now).expires).toBeUndefined();
  });

  it('says that a token is like this already, or has no right left', () => {
    const token = changed(['sites:read']);
    const fields = fieldsOf(token);
    const same = 'This is what the token has already. Change a right or when it ends.';
    expect(texts(checkForm(fields, token))).toEqual({ sites: same });
    expect(checkForm(fields)).toEqual({});
    // The days count only when the end changes.
    fields.days = '0';
    fields.levels.sites = 'write';
    expect(checkForm(fields, token)).toEqual({});
    fields.expiry = 'new';
    expect(Object.keys(checkForm(fields, token))).toEqual(['expires_at']);
    fields.days = '1';
    fields.levels.sites = 'read';
    expect(checkForm(fields, token)).toEqual({});
    fields.levels.sites = '';
    expect(texts(checkForm(fields, token))).toEqual({ sites: 'Choose at least one right.' });
    const other = changed(['admin:new:read', 'sites:read']);
    const kept = fieldsOf(other);
    kept.levels.sites = '';
    expect(checkForm(kept, other)).toEqual({});
  });

  it('says when a token ends', () => {
    expect(endText(undefined)).toBe('Never');
    expect(endText(new Date(2027, 0, 20, 12, 0))).toMatch(/^Jan 20, 2027, 12:00\sPM$/);
  });

  it('turns into scopes', () => {
    expect(scopesOf(emptyFields())).toEqual([]);
    expect(scopesOf(filled())).toEqual(['sites:write', 'admin:users:read']);
  });

  it('says what is missing, in the order of the fields', () => {
    expect(checkForm(filled())).toEqual({});
    const errors = checkForm({ ...emptyFields(), days: '0' });
    expect(Object.keys(errors)).toEqual(['name', 'expires_at', 'sites']);
    expect(texts(errors)).toEqual({
      name: expect.stringMatching(/^Enter a name:/) as string,
      expires_at: 'Enter a whole number from 1 to 3650, or leave the field empty.',
      sites: 'Choose at least one right.',
    });
  });

  it('finds the field of a scope the server does not take', () => {
    const role = 'The role of the account does not allow this.';
    const wrong = (...names: string[]): unknown =>
      texts(formErrors(filled(), new Map(names.map((name) => [name, 'x']))));
    expect(wrong('scopes/1')).toEqual({ 'admin:users': role });
    expect(wrong('scopes/0', 'scopes/1')).toEqual({ sites: role, 'admin:users': role });
    expect(wrong('scopes')).toEqual({ sites: role });
    expect(wrong('expires_at')).toEqual({
      expires_at: expect.stringMatching(/^The server does not take this expiry\./) as string,
    });
    expect(wrong('scopes/2')).toBeUndefined();
    expect(wrong('expires_at', 'owner')).toBeUndefined();
    expect(wrong('owner/1')).toBeUndefined();
    expect(wrong()).toBeUndefined();
  });
});
