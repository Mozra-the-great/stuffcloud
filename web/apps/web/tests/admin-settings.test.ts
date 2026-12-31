import { describe, expect, it } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import {
  appearance,
  anonymousSites,
  blocklistLimits,
  archives,
  lifetimes,
  quotas,
  reservedNames,
  providerOnly,
  requiredFactor,
  signup,
  texts,
  tokenLimits,
} from '../src/admin/groups.ts';
import { oidc } from '../src/admin/oidc.ts';
import { smtp } from '../src/admin/smtp.ts';
import { readSettings, writeSettings, type Version } from '../src/admin/settings.ts';
import {
  fakeServer,
  group,
  json,
  ORIGIN,
  problem,
  signedIn,
  TOKENS,
  wrongFields,
  written,
  type FakeServer,
} from './account-helpers.ts';

const PATH = '/settings/signup';
const NEVER = { value: undefined, etag: undefined, changed: undefined, managed: false };
const OPEN = { mode: 'open' } as const;
const BASE: Version<typeof OPEN> = {
  value: { mode: 'open' },
  etag: '"v1"',
  changed: undefined,
  managed: false,
};

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on('GET /auth/session', signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

describe('readSettings', () => {
  const read = (answer: Response | 'lost'): Promise<unknown> =>
    readSettings(
      store((server) => {
        server.on(`GET ${PATH}`, answer);
      })[0],
      signup.api,
    );

  it('gives the value, its version and when it was changed', async () => {
    expect(await read(group({ mode: 'open' }))).toEqual({
      kind: 'read',
      version: {
        value: { mode: 'open' },
        etag: '"v1"',
        changed: new Date('2026-12-20T08:00:00Z'),
        managed: false,
      },
    });
    expect(await read(group({ mode: 'open' }, '"v1"', 'soon'))).toMatchObject({
      version: { etag: '"v1"', changed: undefined },
    });
  });

  it('takes a group that was never written for what it is', async () => {
    expect(await read(problem(404, 'not-found'))).toEqual({ kind: 'read', version: NEVER });
  });

  it.each([
    ['a session that ended', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
    ['another role', problem(403, 'forbidden'), { kind: 'forbidden' }],
    ['no connection', 'lost' as const, { kind: 'unreachable' }],
    ['an error', problem(500, 'internal'), { kind: 'unreachable' }],
    ['a request the server does not understand', problem(400, 'x'), { kind: 'refused' }],
    ['a 404 of something else', json({}, 404), { kind: 'refused' }],
    ['a 422, which a read never gets', wrongFields({ mode: 'x' }), { kind: 'refused' }],
    ['a value of no meaning here', group({ mode: 'secret' }), { kind: 'unreachable' }],
    ['no version', json({ mode: 'open' }), { kind: 'unreachable' }],
    [
      'a version of another type',
      json({ mode: 'open', meta: { etag: 1 } }),
      { kind: 'unreachable' },
    ],
    ['a text', json('hello'), { kind: 'unreachable' }],
  ])('%s', async (_name, answer, expected) => {
    expect(await read(answer)).toEqual(expected);
  });
});

describe('writeSettings', () => {
  it('names the version it is based on, and sends the token of the session', async () => {
    const [session, server] = store((fake) => {
      fake.on(`PUT ${PATH}`, written('updated', { mode: 'oidc-only' }));
    });
    expect(
      await writeSettings(session, signup.api, { mode: 'oidc-only' } as const, BASE, false),
    ).toEqual({
      kind: 'written',
      change: 'updated',
      version: {
        value: { mode: 'oidc-only' },
        etag: '"v2"',
        changed: new Date('2026-12-21T08:00:00Z'),
        managed: false,
      },
      marked: undefined,
    });
    expect(server.seen.at(-1)).toEqual({
      operation: `PUT ${PATH}`,
      url: `${ORIGIN}/api/v1${PATH}`,
      token: TOKENS.second,
      body: '{"mode":"oidc-only"}',
      based: '"v1"',
    });
  });

  it('says what it made of the mark "managed as code"', async () => {
    const marked = async (diff: unknown, managed?: unknown): Promise<unknown> => {
      const [session] = store((fake) => {
        fake.on(
          `PUT ${PATH}`,
          json({
            result: 'updated',
            diff,
            resource: { mode: 'open', meta: { etag: '"v1"', managed } },
          }),
        );
      });
      const found = await writeSettings(session, signup.api, OPEN, BASE, false);
      return found.kind === 'written' ? [found.marked, found.version.managed] : found.kind;
    };
    const other = { pointer: '/mode', before: 'open', after: true };
    expect(await marked([other, { pointer: '/meta/managed', after: true }], true)).toEqual([
      true,
      true,
    ]);
    expect(await marked([null, { pointer: '/meta/managed', before: true, after: false }])).toEqual([
      false,
      false,
    ]);
    expect(await marked([other], true)).toEqual([undefined, true]);
    expect(await marked('x', 'true')).toEqual([undefined, false]);
  });

  it('says who loses the sign-in through the provider', async () => {
    const lost = async (more: object): Promise<unknown> => {
      const [session] = store((fake) => {
        fake.on(`DELETE ${PATH}`, json({ result: 'deleted', diff: [], ...more }));
      });
      const found = await writeSettings(session, signup.api, undefined, BASE, true);
      return found.kind === 'written' ? found.lost : found.kind;
    };
    expect(await lost({ lost_logins: { accounts: 2, without_other_login: 0 } })).toEqual({
      accounts: 2,
      alone: 0,
    });
    for (const nobody of [
      {},
      { lost_logins: 2 },
      { lost_logins: { accounts: '2', without_other_login: 0 } },
      { lost_logins: { accounts: 2 } },
    ]) {
      expect(await lost(nobody)).toBeUndefined();
    }
  });

  it('creates a group only while there is none', async () => {
    const [session, server] = store((fake) => {
      fake.on(`PUT ${PATH}`, written('created', { mode: 'open' }));
    });
    expect(await writeSettings(session, signup.api, OPEN, NEVER, true)).toMatchObject({
      kind: 'written',
      change: 'created',
    });
    expect(server.seen.at(-1)).toMatchObject({
      based: 'new',
      url: `${ORIGIN}/api/v1${PATH}?dry_run=true`,
    });
  });

  it('resets a group, the version it has seen', async () => {
    const [session, server] = store((fake) => {
      fake.on(`DELETE ${PATH}`, written('deleted'));
    });
    expect(await writeSettings(session, signup.api, undefined, BASE, false)).toEqual({
      kind: 'written',
      change: 'deleted',
      version: NEVER,
      marked: undefined,
    });
    expect(server.seen.at(-1)).toMatchObject({
      based: '"v1"',
      body: '',
      url: `${ORIGIN}/api/v1${PATH}`,
    });
    await writeSettings(session, signup.api, undefined, BASE, true);
    expect(server.seen.at(-1)?.url).toBe(`${ORIGIN}/api/v1${PATH}?dry_run=true`);
  });

  it('asks nobody to reset what is not there', async () => {
    const [session, server] = store(() => undefined);
    expect(await writeSettings(session, signup.api, undefined, NEVER, false)).toEqual({
      kind: 'written',
      change: 'unchanged',
      version: NEVER,
      marked: undefined,
    });
    expect(server.seen).toEqual([]);
  });

  it.each([
    ['another version', problem(412, 'precondition-failed'), { kind: 'conflict' }],
    ['a group that is gone', problem(404, 'not-found'), { kind: 'conflict' }],
    ['an old step-up', problem(403, 'step-up-required'), { kind: 'step-up-needed' }],
    ['another role', problem(403, 'forbidden'), { kind: 'forbidden' }],
    ['a session that ended', problem(401, 'unauthenticated'), { kind: 'signed-out' }],
    [
      'a wrong field',
      wrongFields({ mode: 'invalid_value' }),
      { kind: 'fields', fields: new Map([['mode', 'invalid_value']]) },
    ],
    ['too many requests', problem(429, 'x', { 'retry-after': '3' }), { kind: 'wait', seconds: 3 }],
    ['an error', problem(500, 'internal'), { kind: 'unreachable' }],
    ['a request the server does not understand', problem(400, 'x'), { kind: 'refused' }],
    ['no answer', 'lost' as const, { kind: 'unreachable' }],
    ['an unknown result', json({ result: 'eaten' }), { kind: 'unreachable' }],
    ['a result without the group', json({ result: 'updated' }), { kind: 'unreachable' }],
    ['a text', json('hello'), { kind: 'unreachable' }],
  ])('%s', async (_name, answer, expected) => {
    const [session] = store((fake) => {
      fake.on(`PUT ${PATH}`, answer);
    });
    expect(await writeSettings(session, signup.api, OPEN, BASE, false)).toEqual(expected);
  });
});

describe('the requests of the groups', () => {
  it.each([
    ['reserved-names', reservedNames, { names: ['a-b'] }],
    ['tokens', tokenLimits, { admin_max_days: 5 }],
    [
      'quotas',
      quotas,
      {
        sites_per_account: 5,
        storage_megabytes: 1,
        site_megabytes: 2,
        site_files: 3,
        site_folders: 4,
      },
    ],
    ['lifetimes', lifetimes, { default_lifetime: '7d', max_days: 40, grace_days: 2 }],
    [
      'anonymous-sites',
      anonymousSites,
      {
        max_days: 1,
        site_megabytes: 2,
        site_files: 3,
        site_folders: 4,
        sites: 5,
        storage_megabytes: 6,
      },
    ],
    ['blocklist', blocklistLimits, { hashes: 5, paths: 6, texts: 7 }],
    ['archives', archives, { ratio: 50, at_once: 4, at_once_per_account: 2 }],
    ['texts', texts, { max_files: 5, file_kilobytes: 6, text_kilobytes: 7, pictures: false }],
    ['appearance', appearance, { season: 'winter' }],
    ['signup', signup, { mode: 'open' }],
    ['second-factor', requiredFactor, { required_for: 'administrators', deadline_days: 14 }],
    ['provider-only', providerOnly, { access_days: 3, new_accounts: true }],
    [
      'smtp',
      smtp,
      {
        host: 'smtp.example.com',
        port: 25,
        security: 'none',
        username: null,
        password: null,
        from: 'a@example.com',
        from_name: null,
      },
    ],
    [
      'oidc',
      oidc,
      {
        name: 'Example login',
        issuer: 'https://id.example.com/',
        client_id: 'stuffcloud',
        client_secret: null,
        scopes: ['email'],
        provisioning: 'create',
        groups_claim: 'groups',
        roles: [{ group: 'helpers', role: 'moderator' }],
      },
    ],
  ] as const)('%s', async (name, one, value) => {
    const { api } = one as { api: (typeof signup)['api'] };
    const [session, server] = store((fake) => {
      fake.on(`GET /settings/${name}`, group(value));
      fake.on(`PUT /settings/${name}`, written('updated', value));
      fake.on(`DELETE /settings/${name}`, written('deleted'));
    });
    expect(await readSettings(session, api)).toMatchObject({ version: { value } });
    expect(await writeSettings(session, api, value as never, BASE, false)).toMatchObject({
      version: { value },
    });
    expect(JSON.parse(server.seen.at(-1)?.body ?? '')).toEqual(value);
    expect(await writeSettings(session, api, undefined, BASE, false)).toMatchObject({
      change: 'deleted',
    });
    expect(server.seen.at(-1)?.based).toBe('"v1"');
  });
});
