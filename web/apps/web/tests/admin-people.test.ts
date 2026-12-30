import { screen, waitFor, within } from '@testing-library/svelte';
import { toast } from '@mozra-the-great/kern';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import {
  changePerson,
  deletePerson,
  endedText,
  factorText,
  isDemotion,
  isSearch,
  isThere,
  NO_FILTER,
  readPeople,
  readPerson,
  releasePerson,
  signedOutText,
  signOutPerson,
  toCheckText,
  type Change,
  type Person,
} from '../src/admin/people.ts';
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
  TOKENS,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { must, settle } from './app-helpers.ts';

// The page with the accounts of people (#39, ADR 0033, ADR 0037, #399).

const LIST = 'GET /admin/users';
const BOB = 'GET /admin/users/bob';
const PUT = 'PUT /admin/users/bob';
const SIGN_OUT = 'DELETE /admin/users/bob/sessions';
const CREATED = '2026-12-20T12:00:00Z';
const STEP_UP = problem(403, 'step-up-required');
/** What goes with an account that has nothing but a password. */
const GOES = {
  password: true,
  authenticator_app: false,
  recovery_codes: 0,
  passkeys: 0,
  identities: 0,
  sessions: 0,
  tokens: 0,
  invitations: 0,
  reset_links: 0,
  sign_in_changes: 0,
  sites: 0,
  held_names: 0,
};
const signedOutAnswer = (ended = 2, tokens = 0, links = 0): Response =>
  json({ ended, revoked_tokens: tokens, ended_edit_links: links });
const NOTHING = { sessions: 0, tokens: 0, invitations: 0, reset_links: 0 };

const account = (
  login: string,
  role = 'user',
  state = 'active',
  meta: Readonly<Record<string, unknown>> = {},
): Record<string, unknown> => ({
  role,
  state,
  meta: {
    id: 7,
    login,
    etag: `"${role}-${state}"`,
    created_at: CREATED,
    second_factor: false,
    ...meta,
  },
});
const people = (list: readonly object[], next?: string): Response =>
  json({ users: list, ...(next === undefined ? {} : { next }) });
const written = (ended: object = NOTHING, toCheck?: unknown): Response =>
  json({
    result: 'updated',
    dry_run: false,
    diff: [],
    ended,
    resource: account('bob'),
    ...(toCheck === undefined ? {} : { service_accounts_to_check: toCheck }),
  });

const PERSON: Person = {
  id: 7,
  login: 'bob',
  email: undefined,
  role: 'user',
  state: 'active',
  secondFactor: false,
  factorUntil: undefined,
  factorOverdue: false,
  formerAdmin: false,
  providerOnly: false,
  accessUntil: undefined,
  etag: '"user-active"',
  created: new Date(CREATED),
};
const change = (person: Partial<Person>, to: Partial<Omit<Change, 'person'>>): Change => {
  const from = { ...PERSON, ...person };
  return { person: from, role: from.role, state: from.state, ...to };
};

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

describe('reading the accounts', () => {
  const read = async (answer: Response | 'lost'): Promise<unknown> => {
    const [session] = store((server) => {
      server.on(LIST, answer);
    });
    return readPeople(session, NO_FILTER);
  };

  it('takes everything the page shows', async () => {
    const [session] = store((server) => {
      server.on(
        LIST,
        people(
          [
            account('bob'),
            account('carol', 'moderator', 'disabled', {
              email: 'carol@example.com',
              second_factor: true,
              admin_until: CREATED,
              second_factor_until: CREATED,
              second_factor_overdue: true,
            }),
          ],
          'carol',
        ),
      );
    });
    await expect(readPeople(session, NO_FILTER)).resolves.toEqual({
      kind: 'read',
      items: [
        PERSON,
        {
          ...PERSON,
          login: 'carol',
          email: 'carol@example.com',
          role: 'moderator',
          state: 'disabled',
          secondFactor: true,
          factorUntil: new Date(CREATED),
          factorOverdue: true,
          formerAdmin: true,
          etag: '"moderator-disabled"',
        },
      ],
      next: 'carol',
    });
  });

  it('has no address and no next page where the answer has none', async () => {
    const [session] = store((server) => {
      server.on(
        LIST,
        json({ users: [account('bob', 'user', 'active', { email: 7 })], next: null }),
      );
    });
    await expect(readPeople(session, NO_FILTER)).resolves.toEqual({
      kind: 'read',
      items: [PERSON],
      next: undefined,
    });
  });

  it('asks only for what the filter says', async () => {
    expect(NO_FILTER).toEqual({ search: '', role: '', state: '' });
    const [session, server] = store((fake) => {
      fake.on(LIST, people([]));
    });
    await expect(readPeople(session, NO_FILTER)).resolves.toEqual({
      kind: 'read',
      items: [],
      next: undefined,
    });
    await readPeople(session, { search: 'a&b', role: 'admin', state: 'disabled' }, 'bob');
    expect(server.seen.map(({ url }) => new URL(url).search)).toEqual([
      '',
      '?search=a%26b&role=admin&state=disabled&after=bob',
    ]);
  });

  it.each([
    ['another role', account('bob', 'owner')],
    ['another state', account('bob', 'user', 'asleep')],
    ['no meta', { role: 'user', state: 'active' }],
    ['no number', account('bob', 'user', 'active', { id: '7' })],
    ['no login', account('bob', 'user', 'active', { login: 7 })],
    ['no version', account('bob', 'user', 'active', { etag: null })],
    ['no time', account('bob', 'user', 'active', { created_at: 'soon' })],
  ])('does not show a list with an entry of %s', async (_name, entry) => {
    await expect(read(people([account('alice'), entry]))).resolves.toEqual({ kind: 'unreachable' });
  });

  it('says why there is none', async () => {
    await expect(read(problem(403, 'forbidden'))).resolves.toEqual({ kind: 'forbidden' });
    await expect(read(problem(401, 'unauthenticated'))).resolves.toEqual({ kind: 'signed-out' });
    await expect(read('lost')).resolves.toEqual({ kind: 'unreachable' });
    await expect(read(json({ users: 'all' }))).resolves.toEqual({ kind: 'unreachable' });
  });

  it('reads one account, or nothing', async () => {
    const [session] = store((server) => {
      server.on(BOB, json(account('bob')), problem(404, 'not-found'), 'lost');
    });
    await expect(readPerson(session, 'bob')).resolves.toEqual(PERSON);
    await expect(readPerson(session, 'bob')).resolves.toBeUndefined();
    await expect(readPerson(session, 'bob')).resolves.toBeUndefined();
  });

  it('searches for at most 254 bytes', () => {
    expect(isSearch('a'.repeat(254))).toBe(true);
    expect(isSearch('a'.repeat(255))).toBe(false);
    expect(isSearch('ä'.repeat(127))).toBe(true);
    expect(isSearch('ä'.repeat(128))).toBe(false);
  });
});

describe('changing an account', () => {
  it('names the version, and says what ends', async () => {
    const ended = { sessions: 2, tokens: 1, invitations: 3, reset_links: 4 };
    const [session, server] = store((fake) => {
      fake.on(PUT, written(ended), written(ended, ['backup-bot']), written(ended, 'x'));
    });
    const wanted = change({}, { role: 'moderator' });
    await expect(changePerson(session, wanted, true)).resolves.toEqual({
      kind: 'done',
      ended,
      toCheck: [],
      sites: { offline: 0, online: 0 },
      hosting: {},
      tokens: [],
    });
    await expect(changePerson(session, wanted, false)).resolves.toEqual({
      kind: 'done',
      ended,
      toCheck: ['backup-bot'],
      sites: { offline: 0, online: 0 },
      hosting: {},
      tokens: [],
    });
    await expect(changePerson(session, wanted, true)).resolves.toMatchObject({ toCheck: [] });
    expect(
      server.seen
        .filter(({ operation }) => operation === PUT)
        .map(({ url, based, body }) => [new URL(url).search, based, body]),
    ).toEqual([
      ['?dry_run=true', '"user-active"', '{"role":"moderator","state":"active"}'],
      ['', '"user-active"', '{"role":"moderator","state":"active"}'],
      ['?dry_run=true', '"user-active"', '{"role":"moderator","state":"active"}'],
    ]);
  });

  it('names the tokens that go, or takes the answer for none', async () => {
    const token = {
      scopes: ['sites:read'],
      meta: {
        owner: 'carol',
        name: 'child',
        prefix: 'sct_11111111',
        etag: '"v1"',
        created_at: '2026-12-20T12:00:00Z',
      },
    };
    const answer = (affected: unknown): Response =>
      json({ result: 'updated', ended: { ...NOTHING, tokens: 1 }, affected_tokens: affected });
    const [session] = store((server) => {
      server.on(PUT, answer([token]), answer([token, {}]));
    });
    await expect(changePerson(session, change({}, {}), true)).resolves.toMatchObject({
      tokens: [{ owner: 'carol', name: 'child' }],
    });
    // Half a list would hide what is revoked.
    await expect(changePerson(session, change({}, {}), true)).resolves.toEqual({
      kind: 'unreachable',
    });
  });

  it.each([
    ['the last admin', problem(409, 'last-admin'), 'last-admin'],
    ['the own account', problem(409, 'own-account'), 'own-account'],
    ['a site that stays', problem(503, 'still-served'), 'still-served'],
    ['an old step-up', STEP_UP, 'step-up-needed'],
    ['another version', problem(412, 'precondition-failed'), 'changed'],
    ['no such account', problem(404, 'not-found'), 'gone'],
    ['no answer', 'lost' as const, 'unreachable'],
    ['an answer without what ended', json({ result: 'updated' }), 'unreachable'],
    ['no number of sessions', written({ ...NOTHING, sessions: '1' }), 'unreachable'],
    ['no number of tokens', written({ ...NOTHING, tokens: null }), 'unreachable'],
    ['no number of invitations', written({ ...NOTHING, invitations: '0' }), 'unreachable'],
    ['no number of links', written({ sessions: 0, tokens: 0, invitations: 0 }), 'unreachable'],
  ])('tells %s from the rest', async (_name, answer, kind) => {
    const [session] = store((server) => {
      server.on(PUT, answer);
    });
    await expect(changePerson(session, change({}, {}), false)).resolves.toEqual({ kind });
  });

  it.each([
    [{}, { offline: 0, online: 0 }],
    [{ sites_offline: 2 }, { offline: 2, online: 0 }],
    [{ sites_online: 1 }, { offline: 0, online: 1 }],
    [
      { sites_offline: '2', sites_online: null },
      { offline: 0, online: 0 },
    ],
  ])('counts the sites that go or come back (%#)', async (more, sites) => {
    const [session] = store((server) => {
      server.on(PUT, json({ ended: NOTHING, ...more }));
    });
    await expect(changePerson(session, change({}, {}), true)).resolves.toMatchObject({ sites });
  });

  it('says what ends in words, and nothing about nothing', () => {
    expect(endedText(NOTHING)).toBeUndefined();
    expect(endedText({ sessions: 1, tokens: 2, invitations: 3, reset_links: 1 })).toBe(
      '1 session, 2 API tokens, 3 pending invitations, and 1 password link',
    );
    expect(endedText({ ...NOTHING, tokens: 1 })).toBe('1 API token');
    i18n.setLocale('de');
    expect(endedText({ ...NOTHING, sessions: 2, invitations: 1, reset_links: 2 })).toBe(
      '2 Sitzungen, 1 offene Einladung und 2 Passwort-Links',
    );
  });

  it('names the service accounts to look at, if there are any', () => {
    expect(toCheckText([])).toBeUndefined();
    expect(toCheckText(['a-bot', 'b-bot'])).toMatch(
      /even if this person made them: a-bot and b-bot\./,
    );
  });

  it('knows a demotion', () => {
    expect(isDemotion(change({ role: 'admin' }, { role: 'user' }))).toBe(true);
    expect(isDemotion(change({ role: 'admin' }, { state: 'disabled' }))).toBe(false);
    expect(isDemotion(change({ role: 'moderator' }, { role: 'user' }))).toBe(false);
  });
});

describe('deleting an account', () => {
  it('names the version, and asks first', async () => {
    const [session, server] = store((fake) => {
      fake.on('DELETE /admin/users/bob', problem(409, 'last-admin'));
    });
    await expect(deletePerson(session, PERSON, true)).resolves.toEqual({ kind: 'last-admin' });
    await expect(deletePerson(session, PERSON, false)).resolves.toEqual({ kind: 'last-admin' });
    expect(
      server.seen
        .filter(({ operation }) => operation === 'DELETE /admin/users/bob')
        .map(({ url, based }) => [new URL(url).search, based]),
    ).toEqual([
      ['?dry_run=true', '"user-active"'],
      ['', '"user-active"'],
    ]);
  });

  it('says when the sites of a deleted account may stay', async () => {
    const [session] = store((fake) => {
      fake.on('DELETE /admin/users/bob', problem(503, 'still-served'), problem(503, 'not-ready'));
    });
    const remove = (): Promise<unknown> => deletePerson(session, PERSON, false);
    await expect(remove()).resolves.toEqual({ kind: 'still-served' });
    await expect(remove()).resolves.toEqual({ kind: 'unreachable' });
  });

  it.each([
    ['the same account', json(account('bob')), true],
    ['another account with the name', json(account('bob', 'user', 'active', { id: 8 })), false],
    ['no account', problem(404, 'not-found'), false],
    ['a refusal', problem(403, 'forbidden'), undefined],
    ['no answer', 'lost' as const, undefined],
  ])('knows from %s whether it is still there', async (_name, answer, expected) => {
    const [session] = store((server) => {
      server.on(BOB, answer);
    });
    await expect(isThere(session, PERSON)).resolves.toBe(expected);
  });
});

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const status = (): string =>
  document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';
const rows = (): string[][] =>
  screen
    .queryAllByRole('rowheader')
    .map((cell) =>
      [...must(cell.closest('tr')).querySelectorAll('th, td')].map((one) => one.textContent.trim()),
    );
const said = (text: string | RegExp): Promise<void> =>
  waitFor(() => {
    expect(alertText()).toMatch(text);
  });

async function page(
  prepare: (server: FakeServer) => void,
  ...answers: Response[]
): Promise<Opened> {
  const opened = open(
    'admin',
    (server) => {
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile({ role: 'admin' }));
      server.on('POST /auth/step-up', json({ csrf_token: TOKENS.third }));
      server.on(LIST, ...answers);
      prepare(server);
    },
    '',
    'users',
  );
  await heading('Accounts');
  return opened;
}

async function confirm({ user }: Opened): Promise<void> {
  await user.type(await screen.findByLabelText('Current password'), PASSWORD);
  await press(user, 'Confirm');
}

/** The searches of the list so far. */
const asked = ({ server }: Opened): string[] =>
  server.seen
    .filter(({ operation }) => operation === LIST)
    .map(({ url }) => decodeURIComponent(new URL(url).search));

describe('signing a person out everywhere', () => {
  it.each([
    [false, false, ''],
    [true, false, '?revoke_tokens=true'],
    [false, true, '?end_edit_links=true'],
    [true, true, '?revoke_tokens=true&end_edit_links=true'],
  ])('sends what goes along: tokens %s, links %s', async (tokens, links, query) => {
    const [session, server] = store((fake) => {
      fake.on(SIGN_OUT, signedOutAnswer(2, 3, 4));
    });
    expect(await signOutPerson(session, 'bob', { tokens, links })).toEqual({
      kind: 'signed-out-person',
      sessions: 2,
      tokens: 3,
      links: 4,
    });
    const sent = server.seen.at(-1);
    expect(new URL(sent?.url ?? '').search).toBe(query);
    expect(sent?.token).toBe(TOKENS.second);
  });

  it.each([
    ['own-account', problem(409, 'own-account'), { kind: 'own-account' }],
    ['another conflict', problem(409, 'conflict'), { kind: 'conflict' }],
    ['a missing account', problem(404, 'not-found'), { kind: 'gone' }],
    ['an old session', STEP_UP, { kind: 'step-up-needed' }],
    ['no answer', 'lost' as const, { kind: 'unreachable' }],
  ])('tells %s apart', async (_name, answer, result) => {
    const [session] = store((server) => {
      server.on(SIGN_OUT, answer);
    });
    expect(await signOutPerson(session, 'bob', { tokens: false, links: false })).toMatchObject(
      result,
    );
  });

  it('does not take an answer without a number for a success', async () => {
    const [session] = store((server) => {
      server.on(SIGN_OUT, json({ ended: 'two' }));
    });
    const result = await signOutPerson(session, 'bob', { tokens: false, links: false });
    expect(result.kind).not.toBe('signed-out-person');
  });

  it.each([
    [1, 0, 0, 'bob is signed out: 1 session has ended.'],
    [0, 1, 0, 'bob is signed out: 0 sessions have ended. 1 API token is revoked.'],
    [2, 0, 3, 'bob is signed out: 2 sessions have ended. 3 edit links have ended.'],
    [
      2,
      2,
      1,
      'bob is signed out: 2 sessions have ended. 2 API tokens are revoked. 1 edit link has ended.',
    ],
  ])('says what has ended: %i, %i, %i', (sessions, tokens, links, text) => {
    expect(signedOutText('bob', { kind: 'signed-out-person', sessions, tokens, links })).toBe(text);
  });

  const choose = (name: RegExp): HTMLInputElement =>
    screen.getByRole<HTMLInputElement>('checkbox', { name });

  it('asks first, keeps the choice over the confirmation, and starts anew the next time', async () => {
    const opened = await page(
      (server) => {
        server.on(SIGN_OUT, STEP_UP, signedOutAnswer(2, 1));
      },
      people([account('bob')]),
    );
    const { user, server } = opened;
    await press(user, 'Sign out bob everywhere');
    expect(document.activeElement).toBe(await heading('Sign out bob everywhere?'));
    expect(screen.getByText(/The account stays as it is/)).toBeTruthy();
    expect(choose(/edit links/).checked).toBe(false);
    await user.click(choose(/API tokens/));
    expect(server.operations()).not.toContain(SIGN_OUT);
    await press(user, 'Sign out');
    await confirm(opened);
    await waitFor(() => {
      expect(status()).toBe('bob is signed out: 2 sessions have ended. 1 API token is revoked.');
    });
    expect(document.activeElement).toBe(await heading('Accounts'));
    expect(
      server.seen
        .filter(({ operation }) => operation === SIGN_OUT)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['?revoke_tokens=true', '?revoke_tokens=true']);
    await press(user, 'Sign out bob everywhere');
    await heading('Sign out bob everywhere?');
    expect(choose(/API tokens/).checked).toBe(false);
    await press(user, 'Cancel');
    await heading('Accounts');
  });

  it.each([
    [problem(409, 'own-account'), /own account/],
    ['lost' as const, /not certain whether bob is signed out\. Do it again/],
    [problem(404, 'not-found'), /./],
  ])('says why it is not done (%#)', async (answer, text) => {
    const { user } = await page(
      (server) => {
        server.on(SIGN_OUT, answer);
      },
      people([account('bob')]),
    );
    await press(user, 'Sign out bob everywhere');
    await heading('Sign out bob everywhere?');
    await press(user, 'Sign out');
    await said(text);
    await heading('Accounts');
  });

  it('stays quiet when the visitor has left', async () => {
    const answer = later();
    const { user, unmount } = await page(
      (server) => {
        server.on(SIGN_OUT, answer.answer);
      },
      people([account('bob')]),
    );
    await press(user, 'Sign out bob everywhere');
    await heading('Sign out bob everywhere?');
    await press(user, 'Sign out');
    unmount();
    answer.send(signedOutAnswer());
    await settle();
    expect(document.querySelector('main')).toBeNull();
  });
});

describe('the page of the accounts', () => {
  it('shows each one, and offers nothing for the own account', async () => {
    await page(
      () => undefined,
      people([
        account('alice', 'admin', 'active', { email: 'alice@example.com', second_factor: true }),
        account('bob', 'user', 'disabled', { admin_until: CREATED }),
      ]),
    );
    expect(rows().map((row) => row.slice(0, 5))).toEqual([
      ['alice', 'alice@example.com', 'Admin', 'Active', 'Yes'],
      ['bob', 'None', 'User, was an admin', 'Disabled', 'No'],
    ]);
    expect(rows()[0]?.at(-1)).toMatch(/^Your account\. Another admin can change it\.\s+Limits$/);
    expect(screen.queryByRole('button', { name: 'Change role of alice' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Enable bob' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Next page' })).toBeNull();
  });

  it('finds accounts by text, role and state', async () => {
    const opened = await page(
      () => undefined,
      people([account('alice', 'admin')]),
      people([account('bob', 'moderator', 'disabled')]),
      people([]),
    );
    const { user } = opened;
    const finder = (): HTMLElement => screen.getByRole('button', { name: /^Find accounts/ });
    expect(finder().getAttribute('aria-expanded')).toBe('false');
    expect(finder().textContent.trim()).toBe('Find accounts');
    await user.click(finder());
    expect(finder().getAttribute('aria-expanded')).toBe('true');
    const search = screen.getByRole('searchbox', { name: 'Login name or e-mail address contains' });
    await user.type(search, ' example.com ');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Role' }), 'Moderator');
    await user.selectOptions(screen.getByRole('combobox', { name: 'State' }), 'Disabled');
    await press(user, 'Show');
    await waitFor(() => {
      expect(status()).toBe('1 account on this page.');
    });
    expect(rows().map(([login]) => login)).toEqual(['bob']);
    // The list is what comes next: the form is closed, and says what it was.
    expect(finder().getAttribute('aria-expanded')).toBe('false');
    expect(finder().textContent.replace(/\s+/g, ' ').trim()).toBe(
      'Find accounts Filtered by Text: example.com, Role: Moderator, State: Disabled',
    );
    expect(document.activeElement).toBe(
      screen.getByRole('heading', { level: 2, name: 'Accounts' }),
    );
    await press(user, 'Show');
    await waitFor(() => {
      expect(status()).toBe('0 accounts on this page.');
    });
    expect(screen.getByText('No account matches.')).toBeTruthy();
    const query = '?search=example.com&role=moderator&state=disabled';
    expect(asked(opened)).toEqual(['', query, query]);
  });

  it('does not send a text that is too long', async () => {
    const opened = await page(() => undefined, people([]));
    const search = screen.getByRole<HTMLInputElement>('searchbox');
    await opened.user.click(search);
    await opened.user.paste('a'.repeat(255));
    await press(opened.user, 'Show');
    expect(screen.getByText('This is too long to search for.')).toBeTruthy();
    expect(document.activeElement).toBe(search);
    await opened.user.keyboard('{Backspace}');
    expect(screen.queryByText('This is too long to search for.')).toBeNull();
    expect(asked(opened)).toEqual(['']);
  });

  it('turns the pages and keeps the filter; a new search starts at the first', async () => {
    const opened = await page(
      () => undefined,
      people([account('alice')], 'alice'),
      people([account('bob')], 'bob'),
      people([account('carol')]),
      people([account('bob')], 'bob'),
      people([account('alice')], 'alice'),
    );
    const { user } = opened;
    const button = (name: string): HTMLButtonElement => screen.getByRole('button', { name });
    expect(button('Previous page').disabled).toBe(true);
    await press(user, 'Next page');
    expect(document.activeElement).toBe(await heading('Accounts, page 2'));
    await press(user, 'Next page');
    await heading('Accounts, page 3');
    expect(button('Next page').disabled).toBe(true);
    await press(user, 'Previous page');
    await heading('Accounts, page 2');
    await press(user, 'Show');
    await heading('Accounts');
    expect(asked(opened)).toEqual(['', '?after=alice', '?after=bob', '?after=alice', '']);
  });

  it('offers to load a list again that did not arrive', async () => {
    const opened = await page(
      () => undefined,
      people([account('bob')]),
      problem(500, 'internal'),
      people([account('bob')]),
    );
    await press(opened.user, 'Show');
    expect(document.activeElement).toBe(await heading('The list is not there'));
    expect(status()).toBe('');
    await press(opened.user, 'Load again');
    await heading('Accounts');
  });
});

describe('changing an account on the page', () => {
  const texts = (): string =>
    within(screen.getByRole('main'))
      .getAllByText(/./, { selector: 'p' })
      .map((one) => one.textContent.trim())
      .join('\n');

  it('gives a role: says after the password what ends, then does it', async () => {
    const opened = await page(
      (server) => {
        server.on(
          PUT,
          STEP_UP,
          written({ sessions: 2, tokens: 0, invitations: 0, reset_links: 0 }),
          written({ sessions: 2, tokens: 0, invitations: 0, reset_links: 0 }),
        );
      },
      people([account('bob')]),
      people([account('bob', 'moderator')]),
    );
    const { user, server } = opened;
    await press(user, 'Change role of bob');
    expect(document.activeElement).toBe(await heading('Change role of bob'));
    await press(user, 'Continue');
    expect(screen.getByText('This is the role the account has.')).toBeTruthy();
    const box = screen.getByRole('combobox', { name: 'New role' });
    expect(document.activeElement).toBe(box);
    await user.selectOptions(box, 'Moderator');
    expect(screen.queryByText('This is the role the account has.')).toBeNull();
    await press(user, 'Continue');
    await confirm(opened);
    expect(document.activeElement).toBe(await heading('Give bob the role Moderator?'));
    expect(texts()).toContain('This ends: 2 sessions.');
    expect(texts()).toContain('A new role signs the account out everywhere.');
    expect(texts()).not.toContain('stuffcloud-app');
    expect(texts()).not.toContain('service accounts');
    expect(texts()).not.toContain('count too');
    await press(user, 'Change role');
    await waitFor(() => {
      expect(status()).toBe('bob has the role Moderator now. Ended: 2 sessions.');
    });
    expect(document.activeElement).toBe(await heading('Accounts'));
    expect(rows()[0]?.[2]).toBe('Moderator');
    expect(
      server.seen
        .filter(({ operation }) => operation === PUT)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['?dry_run=true', '?dry_run=true', '']);
  });

  it('names the tokens that go with a role', async () => {
    const child = {
      scopes: ['sites:read'],
      meta: {
        owner: 'carol',
        name: 'child',
        prefix: 'sct_11111111',
        etag: '"v1"',
        created_at: '2026-12-20T12:00:00Z',
      },
    };
    const { user } = await page(
      (server) => {
        server.on(
          PUT,
          json({
            result: 'updated',
            ended: { ...NOTHING, tokens: 1 },
            affected_tokens: [child],
          }),
        );
      },
      people([account('bob', 'moderator')]),
    );
    await press(user, 'Change role of bob');
    await user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), 'user');
    await press(user, 'Continue');
    await heading('Give bob the role User?');
    const table = screen.getByRole('table', { name: 'These API tokens are revoked' });
    expect(within(table).getByRole('rowheader').textContent).toContain('child');
    expect(within(table).getByText('carol')).toBeTruthy();
  });

  it('says what a demotion leaves and what only the operator can do then', async () => {
    const opened = await page(
      (server) => {
        server.on(
          PUT,
          written({ sessions: 0, tokens: 2, invitations: 1, reset_links: 0 }, ['backup-bot']),
        );
      },
      people([account('bob', 'admin')]),
    );
    await press(opened.user, 'Change role of bob');
    await opened.user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), 'User');
    await press(opened.user, 'Continue');
    await heading('Give bob the role User?');
    expect(texts()).toContain('This ends: 2 API tokens and 1 pending invitation.');
    expect(texts()).toContain('count too, also those of other accounts');
    expect(texts()).toContain('stuffcloud-app reset-link bob');
    expect(texts()).toContain('stuffcloud-app user allow-reset-links bob');
    expect(texts()).toContain('even if this person made them: backup-bot.');
    expect(screen.getByRole('link', { name: 'To the service accounts' }).getAttribute('href')).toBe(
      '/admin/service-accounts',
    );
    await press(opened.user, 'Cancel');
    await heading('Accounts');
    expect(opened.server.operations().filter((one) => one === PUT)).toHaveLength(1);
    await press(opened.user, 'Disable bob');
    await heading('Disable bob?');
    await press(opened.user, 'Disable');
    await waitFor(() => {
      expect(status()).toMatch(
        /^bob is disabled\. Ended: .+ These service accounts .+ backup-bot\./,
      );
    });
  });

  it('says what an admin can do before making one', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, written());
      },
      people([account('bob')]),
    );
    await press(opened.user, 'Change role of bob');
    await opened.user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), 'Admin');
    await press(opened.user, 'Continue');
    await heading('Give bob the role Admin?');
    expect(texts()).toContain('An admin can do everything here');
    expect(texts()).toContain('No session, API token, invitation or password link ends with it.');
  });

  it('disables and enables', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, written());
      },
      people([account('bob')]),
      people([account('bob', 'user', 'disabled')]),
      people([account('bob')]),
    );
    const { user, server } = opened;
    await press(user, 'Disable bob');
    expect(document.activeElement).toBe(await heading('Disable bob?'));
    expect(texts()).toContain('Then nobody can sign in with this account.');
    await press(user, 'Disable');
    await waitFor(() => {
      expect(status()).toBe('bob is disabled.');
    });
    await press(user, 'Enable bob');
    await heading('Enable bob?');
    expect(texts()).toContain('do not come back');
    await press(user, 'Enable');
    await waitFor(() => {
      expect(status()).toBe('bob is enabled.');
    });
    expect(server.seen.filter(({ operation }) => operation === PUT).at(-1)?.body).toBe(
      '{"role":"user","state":"active"}',
    );
  });

  it.each([
    ['last-admin', /^Not possible: bob is the last admin/],
    ['own-account', /^Nobody can change the role or the state of their own account/],
    ['conflict', /refused/],
  ])('explains the refusal %s', async (marker, text) => {
    const opened = await page(
      (server) => {
        server.on(PUT, problem(409, marker));
      },
      people([account('bob', 'admin')]),
    );
    await press(opened.user, 'Disable bob');
    await said(text);
    expect(document.activeElement).toBe(await heading('Accounts'));
  });

  it('reads the list again when somebody else was faster', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, written(), problem(412, 'precondition-failed'));
      },
      people([account('bob')]),
      people([account('bob', 'moderator')]),
    );
    await press(opened.user, 'Disable bob');
    await heading('Disable bob?');
    await press(opened.user, 'Disable');
    await said(/changed in the meantime, so nothing was done/);
    expect(rows()[0]?.[2]).toBe('Moderator');
  });

  it('asks for the password again when the confirmation has run out, and shows anew what ends', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, written(), STEP_UP, written({ ...NOTHING, sessions: 1 }));
      },
      people([account('bob')]),
    );
    await press(opened.user, 'Disable bob');
    await heading('Disable bob?');
    await press(opened.user, 'Disable');
    await confirm(opened);
    await heading('Disable bob?');
    expect(texts()).toContain('This ends: 1 session.');
  });

  it('goes back to the list when the password is not given', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, STEP_UP);
      },
      people([account('bob')]),
    );
    await press(opened.user, 'Disable bob');
    await screen.findByLabelText('Current password');
    await press(opened.user, 'Cancel');
    expect(document.activeElement).toBe(await heading('Accounts'));
  });

  it.each([
    ['was done', json(account('bob', 'user', 'disabled')), /^$/, 'bob is disabled.'],
    ['was not done', json(account('bob')), /nothing has changed so far/, ''],
    ['is not known', 'lost' as const, /not certain that it was done/, ''],
  ])('looks at the account when a lost change %s', async (_name, answer, text, result) => {
    const opened = await page(
      (server) => {
        server.on(PUT, written(), 'lost');
        server.on(BOB, answer);
      },
      people([account('bob')]),
    );
    await press(opened.user, 'Disable bob');
    await heading('Disable bob?');
    await press(opened.user, 'Disable');
    await waitFor(() => {
      expect(status()).toBe(result);
      expect(opened.server.operations().at(-1)).toBe(LIST);
    });
    await said(text);
    expect(document.activeElement).toBe(await heading('Accounts'));
  });

  it('says before the change what happens to the sites', async () => {
    const off = json({ ended: NOTHING, sites_offline: 2 });
    const on = json({ ended: NOTHING, sites_online: 1 });
    for (const [state, action, answer, text] of [
      ['active', 'Disable bob', off, '2 sites of this account go offline. They come back when'],
      ['disabled', 'Enable bob', on, '1 site of this account comes back online.'],
      ['active', 'Disable bob', written(), undefined],
    ] as const) {
      const opened = await page(
        (server) => {
          server.on(PUT, answer);
        },
        people([account('bob', 'user', state)]),
      );
      await press(opened.user, action);
      await heading(`${action}?`);
      if (text === undefined) {
        expect(texts()).not.toMatch(/sites? of this account/);
      } else {
        expect(texts()).toContain(text);
      }
      opened.unmount();
    }
  });

  it('says before a new role which sites lose the right, and not that enabling brings them back', async () => {
    const until = '2027-03-20T12:00:00Z';
    const { user } = await page(
      (server) => {
        server.on(
          PUT,
          json({
            ended: NOTHING,
            sites_offline: 1,
            hosting_lost: { sites: 2, accounts: 1, first_until: until, last_until: until },
          }),
        );
      },
      people([account('bob', 'moderator')]),
    );
    await press(user, 'Change role of bob');
    await user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), 'user');
    await press(user, 'Continue');
    await heading('Give bob the role User?');
    expect(texts()).toContain('2 published sites of 1 account may no longer be hosted');
    expect(texts()).not.toContain('when the account is enabled again');
  });

  it('does not call an account disabled while one of its sites stays', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, written(), problem(503, 'still-served'));
      },
      people([account('bob')]),
      people([account('bob', 'user', 'disabled')]),
    );
    await press(opened.user, 'Disable bob');
    await heading('Disable bob?');
    await press(opened.user, 'Disable');
    await said(/^The change is saved, but the server could not take every site/);
    expect(status()).toBe('');
    expect(document.activeElement).toBe(await heading('Accounts'));
    expect(screen.getByRole('button', { name: 'Enable bob' })).toBeTruthy();
  });

  it('does not call a deletion done while a site of the account stays', async () => {
    const deleted = { ...GOES, sites: 1 };
    const opened = await page(
      (server) => {
        server.on(
          'DELETE /admin/users/bob',
          json({ dry_run: true, login: 'bob', deleted }),
          problem(503, 'still-served'),
        );
      },
      people([account('bob')]),
      people([]),
    );
    await press(opened.user, 'Delete bob');
    await opened.user.type(await screen.findByLabelText(/enter the login name bob/), 'bob');
    await press(opened.user, 'Delete the account for good');
    await said(/^The change is saved, but the server could not take every site/);
    expect(status()).toBe('');
    expect(document.activeElement).toBe(await heading('Accounts'));
    expect(screen.queryByText('bob')).toBeNull();
  });

  it('says that files are in the way of a deletion, before the question and after it', async () => {
    const files = (): Response => problem(409, 'site-files-remain');
    const deleted = { ...GOES, sites: 1 };
    const opened = await page(
      (server) => {
        // The second time hosting is switched off while the question is open.
        server.on(
          'DELETE /admin/users/bob',
          files(),
          json({ dry_run: true, login: 'bob', deleted }),
          files(),
        );
      },
      people([account('bob')]),
    );
    const why = /^bob was not deleted: files of its sites are still on this server/;
    await press(opened.user, 'Delete bob');
    await said(why);
    expect(document.activeElement).toBe(await heading('Accounts'));
    await press(opened.user, 'Delete bob');
    await opened.user.type(await screen.findByLabelText(/enter the login name bob/), 'bob');
    await press(opened.user, 'Delete the account for good');
    await said(why);
    expect(document.activeElement).toBe(await heading('Accounts'));
    expect(rows()).toHaveLength(1);
    i18n.setLocale('de');
    await said(/^bob wurde nicht gelöscht: Dateien seiner Seiten liegen noch auf diesem Server/);
  });

  it.each([
    ['the question', []],
    ['the change', [written()]],
  ])('leaves it at that when the visitor leaves during %s', async (_name, before) => {
    const { answer, send } = later();
    const opened = await page(
      (server) => {
        server.on(PUT, ...before, answer);
      },
      people([account('bob')]),
    );
    await press(opened.user, 'Disable bob');
    if (before.length > 0) {
      await heading('Disable bob?');
      await press(opened.user, 'Disable');
    }
    const calls = opened.server.seen.length;
    opened.unmount();
    send(written());
    await Promise.resolve();
    expect(opened.server.seen).toHaveLength(calls);
  });
});

describe('more time for a second factor (#566, ADR 0080)', () => {
  const RELEASE = 'POST /admin/users/bob/second-factor/release';
  const released = (): Response =>
    json({ result: 'updated', dry_run: false, resource: account('bob') });
  const heading = (name: string): Promise<HTMLElement> =>
    screen.findByRole('heading', { level: 2, name });
  const said = (): string =>
    screen
      .getAllByRole('status')
      .map(({ textContent }) => textContent.trim())
      .find((text) => text !== '') ?? '';

  it.each([
    [{}, 'No'],
    [{ secondFactor: true }, 'Yes'],
    [{ factorUntil: new Date(CREATED), factorOverdue: true }, 'Missing, account locked'],
    [{ factorUntil: new Date(CREATED) }, 'Missing, its time is over'],
  ])('says what the account has (%#)', (more, text) => {
    expect(factorText({ ...PERSON, ...more }, new Date(CREATED))).toBe(text);
  });

  it('says until when, up to that moment', () => {
    const before = new Date(new Date(CREATED).getTime() - 1);
    expect(factorText({ ...PERSON, factorUntil: new Date(CREATED) }, before)).toBe(
      'Missing, time until Dec 20, 2026',
    );
  });

  it.each([
    [released(), { kind: 'released' }],
    [json({ result: 'updated' }), { kind: 'unreachable' }],
    [problem(409, 'own-account'), { kind: 'own-account' }],
    [STEP_UP, { kind: 'step-up-needed' }],
    ['lost' as const, { kind: 'unreachable' }],
  ])('knows every answer (%#)', async (answer, result) => {
    const [session] = store((server) => {
      server.on(RELEASE, answer);
    });
    expect(await releasePerson(session, 'bob')).toMatchObject(result);
  });

  async function page(prepare: (server: FakeServer) => void): Promise<Opened> {
    const opened = open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on(
          LIST,
          people([
            account('bob', 'user', 'active', {
              second_factor_until: CREATED,
              second_factor_overdue: true,
            }),
            account('carol'),
          ]),
        );
        prepare(server);
      },
      '',
      'users',
    );
    await screen.findByText('Missing, account locked');
    return opened;
  }

  it('is offered only where the factor is missing, and asked about', async () => {
    const { user, server } = await page((fake) => {
      fake.on(RELEASE, released());
    });
    expect(screen.getAllByRole('button', { name: /more time/ })).toHaveLength(1);
    await press(user, 'Give more time to bob for the second factor');
    expect(document.activeElement).toBe(await heading('Give bob the whole time again?'));
    expect(
      screen.getByText(/wait until the new password is set: the old one works until then\./),
    ).toBeTruthy();
    expect(server.operations()).not.toContain(RELEASE);
    server.on(LIST, people([account('bob')]));
    await press(user, 'Give more time');
    await waitFor(() => {
      expect(said()).toBe('bob has the whole time again to set up a second factor.');
    });
    expect(screen.queryByText('Missing, account locked')).toBeNull();
  });

  it('goes on after the session is confirmed', async () => {
    const { user, server } = await page((fake) => {
      fake.on(RELEASE, STEP_UP, released());
      fake.on('POST /auth/step-up', json({ csrf_token: TOKENS.third, expires_at: CREATED }));
    });
    await press(user, 'Give more time to bob for the second factor');
    await heading('Give bob the whole time again?');
    await press(user, 'Give more time');
    await user.type(await screen.findByLabelText('Current password'), `${PASSWORD}{Enter}`);
    await waitFor(() => {
      expect(said()).toBe('bob has the whole time again to set up a second factor.');
    });
    expect(server.operations().filter((name) => name === RELEASE)).toHaveLength(2);
  });

  it.each([
    ['lost' as const, /not certain whether bob has more time\. Do it again/],
    [problem(409, 'own-account'), /own account/],
  ])('says why it did not work (%#)', async (answer, text) => {
    const { user } = await page((fake) => {
      fake.on(RELEASE, answer);
    });
    await press(user, 'Give more time to bob for the second factor');
    await heading('Give bob the whole time again?');
    await press(user, 'Give more time');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
  });

  it('can be left', async () => {
    const { user, server } = await page(() => undefined);
    await press(user, 'Give more time to bob for the second factor');
    await heading('Give bob the whole time again?');
    await press(user, 'Cancel');
    await heading('Accounts');
    expect(server.operations()).not.toContain(RELEASE);
  });
});
