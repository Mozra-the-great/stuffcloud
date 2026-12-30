import { toast } from '@mozra-the-great/kern';
import { screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import {
  changeSignIn,
  readSignIn,
  removedText,
  restrictionOf,
  signInText,
  signInWarnings,
  type SignInOutcome,
} from '../src/admin/sign-in.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  group,
  json,
  ORIGIN,
  PASSWORD,
  problem,
  profile,
  signedIn,
  TOKENS,
  written,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';

// Accounts that can sign in through the provider only (#526, ADR 0081): the list, the change with its question, and the
// page with the days.

const LIST = 'GET /admin/users';
const READ = 'GET /admin/users/bob/sign-in';
const PUT = 'PUT /admin/users/bob/sign-in';
const NOW = new Date('2026-12-30T12:00:00Z');
const LATER = '2099-01-06T12:00:00Z';
const STEP_UP = problem(403, 'step-up-required');
const NONE = {
  password: false,
  authenticator: false,
  recovery_codes: 0,
  passkeys: 0,
  reset_link: false,
};
const ALL = {
  password: true,
  authenticator: true,
  recovery_codes: 8,
  passkeys: 2,
  reset_link: true,
};
const TOKEN = {
  scopes: ['sites:read'],
  meta: {
    owner: 'bob',
    name: 'backup',
    prefix: 'sct_11111111',
    etag: '"v1"',
    created_at: '2026-12-20T12:00:00Z',
  },
};

const outcome = (more: Partial<SignInOutcome> = {}): SignInOutcome => ({
  kind: 'done',
  removed: NONE,
  sessions: 0,
  waiting: 0,
  continuing: 0,
  tokens: [],
  leftToProvider: false,
  ...more,
});
const answer = (more: Readonly<Record<string, unknown>> = {}): Response =>
  json({
    result: 'updated',
    dry_run: true,
    diff: [],
    removed: NONE,
    ended_sessions: 0,
    waiting_tokens: 0,
    continuing_tokens: 0,
    second_factor_left_to_provider: false,
    ...more,
  });
const state = (providerOnly: unknown, etag: unknown = '"s1"'): Response =>
  json({ provider_only: providerOnly, meta: { login: 'bob', etag } });

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on('GET /auth/session', signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  vi.restoreAllMocks();
});

describe('what the list says', () => {
  it('is taken from the facts of the account', () => {
    expect(restrictionOf({})).toEqual({ providerOnly: false, accessUntil: undefined });
    expect(restrictionOf({ provider_only_since: null })).toMatchObject({ providerOnly: false });
    expect(restrictionOf({ provider_only_since: LATER, provider_access_until: LATER })).toEqual({
      providerOnly: true,
      accessUntil: new Date(LATER),
    });
  });

  it('tells a restricted account and until when it has access, to the millisecond', () => {
    const at = (ms: number): Date => new Date(NOW.getTime() + ms);
    const text = (providerOnly: boolean, accessUntil?: Date): string =>
      signInText({ providerOnly, accessUntil }, NOW);
    expect(text(false)).toBe('Every way');
    expect(text(false, at(1))).toBe('Every way');
    expect(text(true, at(1))).toBe('Provider only, access until Dec 30, 2026');
    for (const over of [undefined, at(0), at(-1)]) {
      expect(text(true, over)).toBe('Provider only, new sign-in there needed');
    }
  });
});

describe('the words before a change', () => {
  it('name what is removed, and nothing for nothing', () => {
    expect(removedText(NONE)).toBeUndefined();
    expect(removedText(ALL)).toBe(
      'the password, the authenticator app, 8 recovery codes, 2 passkeys, and the open password link',
    );
    expect(removedText({ ...NONE, recovery_codes: 1 })).toBe('1 recovery code');
    expect(removedText({ ...NONE, passkeys: 1 })).toBe('1 passkey');
    i18n.setLocale('de');
    expect(removedText({ ...NONE, password: true, reset_link: true })).toBe(
      'das Passwort und der offene Passwort-Link',
    );
  });

  const bob = { login: 'bob', role: 'user', formerAdmin: false } as const;

  it('before a restriction say what goes, what ends and what waits', () => {
    expect(signInWarnings(bob, true, outcome())).toEqual([
      'The account has no other way to sign in, so nothing is removed.',
    ]);
    expect(
      signInWarnings(
        bob,
        true,
        outcome({
          removed: { ...NONE, password: true },
          sessions: 2,
          waiting: 1,
          continuing: 1,
          leftToProvider: true,
        }),
      ),
    ).toEqual([
      'This is removed: the password.',
      'This ends: 2 sessions.',
      '1 API token waits until the person signs in at the provider.',
      'This server no longer asks a second factor of this account. Ask for it at the provider.',
    ]);
  });

  it('before its end say how many tokens go on', () => {
    const last = (continuing: number): string | undefined =>
      signInWarnings(bob, false, outcome({ continuing })).at(1);
    expect(last(0)).toBeUndefined();
    expect(last(1)).toBe(
      '1 API token goes on, and no longer needs a new sign-in at the provider. Revoke it if this person has left.',
    );
    expect(last(2)).toBe(
      '2 API tokens go on, and no longer need a new sign-in at the provider. Revoke them if this person has left.',
    );
    i18n.setLocale('de');
    expect(last(2)).toMatch(/^2 API-Tokens funktionieren weiter und brauchen keine neue Anmeldung/);
  });

  it('before its end say who can help and which tokens go', () => {
    const link =
      'If bob cannot sign in at the provider, create a reset link for a password afterwards.';
    const host =
      'If bob cannot sign in at the provider, only the operator can help, on the machine of the server: stuffcloud-app reset-link bob.';
    expect(signInWarnings(bob, false, outcome({ waiting: 1, leftToProvider: true }))).toEqual([
      link,
    ]);
    expect(signInWarnings({ ...bob, role: 'admin' }, false, outcome())).toEqual([host]);
    expect(signInWarnings({ ...bob, formerAdmin: true }, false, outcome())).toEqual([host]);
    const token = { owner: 'bob', name: 'backup' } as unknown as SignInOutcome['tokens'][number];
    expect(signInWarnings(bob, false, outcome({ sessions: 1, tokens: [token] }))).toEqual([
      link,
      'This ends: 1 session.',
      expect.stringMatching(/^API tokens that wait for a sign-in at the provider are revoked/),
    ]);
  });
});

describe('the requests', () => {
  it.each([
    ['a restricted account', state(true), { kind: 'read', providerOnly: true, etag: '"s1"' }],
    ['another one', state(false), { kind: 'read', providerOnly: false, etag: '"s1"' }],
    ['no such account', problem(404, 'not-found'), { kind: 'gone' }],
    ['no version', state(true, 1), { kind: 'unreachable' }],
    ['no state', state('true'), { kind: 'unreachable' }],
    ['no facts', json({ provider_only: true }), { kind: 'unreachable' }],
    ['no answer', 'lost' as const, { kind: 'unreachable' }],
  ])('read %s', async (_name, step, expected) => {
    const [session] = store((server) => {
      server.on(READ, step);
    });
    await expect(readSignIn(session, 'bob')).resolves.toEqual(expected);
  });

  it('send what is wanted, from the version that was read, and ask first', async () => {
    const [session, server] = store((fake) => {
      fake.on(PUT, answer());
    });
    const wanted = { providerOnly: true, etag: '"s1"' };
    await expect(changeSignIn(session, 'bob', wanted, true)).resolves.toEqual(outcome());
    await changeSignIn(session, 'bob', { ...wanted, providerOnly: false }, false);
    expect(
      server.seen
        .filter(({ operation }) => operation === PUT)
        .map(({ url, based, body }) => [new URL(url).search, based, body]),
    ).toEqual([
      ['?dry_run=true', '"s1"', '{"provider_only":true}'],
      ['', '"s1"', '{"provider_only":false}'],
    ]);
  });

  it('take over everything the server says', async () => {
    const [session] = store((server) => {
      server.on(
        PUT,
        answer({
          removed: ALL,
          ended_sessions: 3,
          waiting_tokens: 4,
          continuing_tokens: 5,
          second_factor_left_to_provider: true,
          affected_tokens: [TOKEN],
        }),
      );
    });
    await expect(
      changeSignIn(session, 'bob', { providerOnly: true, etag: '"s1"' }, true),
    ).resolves.toMatchObject({
      removed: ALL,
      sessions: 3,
      waiting: 4,
      continuing: 5,
      leftToProvider: true,
      tokens: [{ owner: 'bob', name: 'backup' }],
    });
  });

  it.each([
    ['the last admin', problem(409, 'last-admin'), 'last-admin'],
    ['the own account', problem(409, 'own-account'), 'own-account'],
    ['an account without a link', problem(409, 'no-linked-provider'), 'no-linked-provider'],
    ['an old step-up', STEP_UP, 'step-up-needed'],
    ['another version', problem(412, 'precondition-failed'), 'changed'],
    ['no such account', problem(404, 'not-found'), 'gone'],
    ['no answer', 'lost' as const, 'unreachable'],
    ['nothing about what goes', answer({ removed: undefined }), 'unreachable'],
    ['no password', answer({ removed: { ...NONE, password: 1 } }), 'unreachable'],
    ['no app', answer({ removed: { ...NONE, authenticator: null } }), 'unreachable'],
    ['no codes', answer({ removed: { ...NONE, recovery_codes: '0' } }), 'unreachable'],
    ['no passkeys', answer({ removed: { ...NONE, passkeys: null } }), 'unreachable'],
    ['no reset link', answer({ removed: { ...NONE, reset_link: 0 } }), 'unreachable'],
    ['no sessions', answer({ ended_sessions: '1' }), 'unreachable'],
    ['no waiting tokens', answer({ waiting_tokens: null }), 'unreachable'],
    ['no continuing tokens', answer({ continuing_tokens: undefined }), 'unreachable'],
    // Half a list would hide what is revoked.
    ['half a list of tokens', answer({ affected_tokens: [TOKEN, {}] }), 'unreachable'],
  ])('tell %s from the rest', async (_name, step, kind) => {
    const [session] = store((server) => {
      server.on(PUT, step);
    });
    await expect(
      changeSignIn(session, 'bob', { providerOnly: true, etag: '"s1"' }, false),
    ).resolves.toEqual({ kind });
  });
});

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const status = (): string =>
  screen
    .getAllByRole('status')
    .map(({ textContent }) => textContent.trim())
    .find((text) => text !== '') ?? '';
const said = (text: RegExp): Promise<void> =>
  waitFor(() => {
    expect(alertText()).toMatch(text);
  });
const told = (text: string): Promise<void> =>
  waitFor(() => {
    expect(status()).toBe(text);
  });

describe('the change in the list', () => {
  const RESTRICT = 'Let bob sign in through the provider only';
  const LIFT = 'Allow other ways to sign in for bob';
  const people = (restricted: boolean): Response =>
    json({
      users: [
        {
          role: 'user',
          state: 'active',
          meta: {
            id: 7,
            login: 'bob',
            etag: '"v1"',
            created_at: '2026-12-20T12:00:00Z',
            second_factor: false,
            ...(restricted ? { provider_only_since: LATER, provider_access_until: LATER } : {}),
          },
        },
      ],
    });

  async function page(
    restricted: boolean,
    prepare: (server: FakeServer) => void,
    after = !restricted,
    now = state(restricted),
  ): Promise<Opened> {
    const opened = open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on('POST /auth/step-up', json({ csrf_token: TOKENS.third }));
        server.on(LIST, people(restricted), people(after));
        server.on(READ, now);
        prepare(server);
      },
      '',
      'users',
    );
    await heading('Accounts');
    return opened;
  }
  const writes = ({ server }: Opened): string[] =>
    server.seen
      .filter(({ operation, url }) => operation === PUT && !url.includes('dry_run'))
      .map(({ body }) => body);

  it('restricts an account after saying what goes for good', async () => {
    const opened = await page(false, (fake) => {
      fake.on(PUT, answer({ removed: ALL, ended_sessions: 1 }));
    });
    expect(screen.getByText('Every way')).toBeTruthy();
    await press(opened.user, RESTRICT);
    expect(document.activeElement).toBe(
      await heading('Let bob sign in through the provider only?'),
    );
    expect(screen.getByText(/is removed for good and cannot be set up again/)).toBeTruthy();
    expect(screen.getByText(/^This is removed: the password, the authenticator app/)).toBeTruthy();
    expect(screen.queryByRole('table')).toBeNull();
    expect(writes(opened)).toEqual([]);
    await press(opened.user, 'Provider only');
    await told('bob can sign in through the provider only.');
    expect(writes(opened)).toEqual(['{"provider_only":true}']);
    expect(screen.getByText('Provider only, access until Jan 6, 2099')).toBeTruthy();
    expect(screen.getByRole('button', { name: LIFT })).toBeTruthy();
  });

  it('lifts the restriction after naming the tokens that go', async () => {
    const opened = await page(true, (fake) => {
      fake.on(PUT, answer({ affected_tokens: [TOKEN] }));
    });
    await press(opened.user, LIFT);
    await heading('Let bob sign in in other ways again?');
    expect(screen.getByText(/Nothing that was removed comes back/)).toBeTruthy();
    expect(screen.getByRole('table', { name: 'These API tokens are revoked' })).toBeTruthy();
    expect(screen.getByText('backup')).toBeTruthy();
    await press(opened.user, 'Allow other ways');
    await told('bob can set up other ways to sign in again.');
    expect(writes(opened)).toEqual(['{"provider_only":false}']);
  });

  it('can be left', async () => {
    const opened = await page(false, (fake) => {
      fake.on(PUT, answer());
    });
    await press(opened.user, RESTRICT);
    await heading('Let bob sign in through the provider only?');
    await press(opened.user, 'Cancel');
    expect(document.activeElement).toBe(await heading('Accounts'));
    expect(writes(opened)).toEqual([]);
  });

  it.each([
    ['before the question', [STEP_UP, answer(), answer()]],
    ['after it, and asks again', [answer(), STEP_UP, answer(), answer()]],
  ])('confirms the session %s', async (_name, steps) => {
    const opened = await page(false, (fake) => {
      fake.on(PUT, ...steps);
    });
    await press(opened.user, RESTRICT);
    if (steps.length === 4) {
      await heading('Let bob sign in through the provider only?');
      await press(opened.user, 'Provider only');
    }
    await opened.user.type(await screen.findByLabelText('Current password'), PASSWORD);
    await press(opened.user, 'Confirm');
    await heading('Let bob sign in through the provider only?');
    await press(opened.user, 'Provider only');
    await told('bob can sign in through the provider only.');
  });

  it.each([
    [problem(409, 'last-admin'), /no other active admin has a password/],
    [problem(409, 'own-account'), /how they sign in to their own account/],
    [problem(409, 'no-linked-provider'), /bob is not linked with the sign-in provider/],
    [problem(412, 'precondition-failed'), /changed/],
    ['lost' as const, /does not answer/],
  ])('says why it is not possible (%#)', async (step, text) => {
    const opened = await page(
      false,
      (fake) => {
        fake.on(PUT, step);
      },
      false,
    );
    await press(opened.user, RESTRICT);
    await said(text);
    expect(document.activeElement).toBe(await heading('Accounts'));
  });

  it('does not do the opposite when somebody else was faster', async () => {
    const opened = await page(false, () => undefined, true, state(true));
    await press(opened.user, RESTRICT);
    await said(/changed/);
    expect(screen.getByRole('button', { name: LIFT })).toBeTruthy();
    expect(opened.server.operations()).not.toContain(PUT);
    expect(writes(opened)).toEqual([]);
  });

  it.each([
    ['done', state(true), undefined],
    ['not done', state(false), /not/i],
    ['unknown', 'lost' as const, /not/i],
  ])('asks the account when no answer came: %s', async (_name, now, text) => {
    const opened = await page(false, (fake) => {
      fake.on(READ, state(false), now);
      fake.on(PUT, answer(), 'lost');
    });
    await press(opened.user, RESTRICT);
    await heading('Let bob sign in through the provider only?');
    await press(opened.user, 'Provider only');
    await (text === undefined ? told('bob can sign in through the provider only.') : said(text));
    await heading('Accounts');
  });
});

describe('the page with the days', () => {
  const PATH = '/settings/provider-only';

  it('shows the default and saves another one', async () => {
    const { user, server } = open(
      'admin',
      (fake) => {
        fake.on('GET /auth/session', signedIn());
        fake.on('GET /account', profile({ role: 'admin' }));
        fake.on(`GET ${PATH}`, group({ access_days: 7, new_accounts: false }));
        fake.on(`PUT ${PATH}`, written('updated', { access_days: 14, new_accounts: true }));
      },
      '',
      'provider-only',
    );
    await heading('Setting');
    expect(screen.getByRole('link', { name: 'To the accounts' }).getAttribute('href')).toBe(
      '/admin/users',
    );
    const days = screen.getByRole('textbox', { name: 'Days after a sign-in at the provider' });
    expect(days).toHaveProperty('value', '7');
    await user.clear(days);
    await user.type(days, '91');
    await press(user, 'Save');
    expect(await screen.findByText('Enter a whole number from 1 to 90.')).toBeTruthy();
    await user.clear(days);
    await user.type(days, '14');
    expect(screen.queryByText('Enter a whole number from 1 to 90.')).toBeNull();
    await user.click(screen.getByRole('checkbox', { name: /^Restrict new accounts/ }));
    await press(user, 'Save');
    await told('Saved.');
    expect(server.seen.filter(({ operation }) => operation === `PUT ${PATH}`).at(-1)?.body).toBe(
      '{"access_days":14,"new_accounts":true}',
    );
  });
});
