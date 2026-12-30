import { fireEvent, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import { ADMIN_PAGES, pagesFor } from '../src/admin/pages.ts';
import {
  caseOf,
  handleCase,
  REASONS,
  readBlocked,
  readCase,
  readCases,
  releaseSite,
  siteOf,
  wholeCaseOf,
  type Case,
  type ReportedSite,
} from '../src/admin/reports.ts';
import {
  outcomeText,
  reasonsText,
  STATE_TEXTS,
  whenText,
  whoText,
} from '../src/admin/reports/texts.ts';
import { i18n } from '../src/i18n/index.ts';
import { t } from '../src/i18n/pages/reports.ts';
import {
  fakeServer,
  json,
  later,
  ORIGIN,
  problem,
  profile,
  signedIn,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { must, settle } from './app-helpers.ts';

// What visitors reported about sites, and the sites that a moderator took down (#55, ADR 0082).

const SESSION = 'GET /auth/session';
const LIST = 'GET /admin/reports';
const ONE = 'GET /admin/reports/12';
const HANDLE = 'POST /admin/reports/12/handle';
const BLOCKS = 'GET /admin/site-blocks';
const RELEASE = 'DELETE /admin/site-blocks/7';

const FIRST = '2026-12-20T08:00:00Z';
const LAST = '2026-12-21T09:00:00Z';
const LATER = '2026-12-22T10:00:00Z';

const site = (more: object = {}): object => ({
  id: 7,
  address: 'garden.example.org',
  owner: 'bob',
  visibility: 'public',
  has_password: false,
  state: 'published',
  etag: '"s1"',
  ...more,
});
const summary = (more: object = {}): object => ({
  id: 12,
  address: 'garden.example.org',
  count: 23,
  reasons: [
    { reason: 'phishing', count: 3 },
    { reason: 'other', count: 20 },
  ],
  first_reported_at: FIRST,
  last_reported_at: LAST,
  site: site(),
  etag: '"c1"',
  ...more,
});
const HANDLING = { handled_at: LATER, taken_down: true, note: 'a copy of a bank' };
const whole = (more: object = {}): object => ({
  ...summary(),
  reports: [
    { reason: 'phishing', note: 'asks for\nmy <b>card</b>', reported_at: FIRST },
    { reason: 'other', note: '', reported_at: LAST },
  ],
  not_kept: 21,
  ...more,
});
const list = (cases: readonly unknown[], more: object = {}): Response =>
  json({ intake: 'on', cases, ...more });
const blocked = (sites: readonly unknown[], more: object = {}): Response =>
  json({ sites, ...more });
const handled = (): Response => json({ dry_run: false, case: whole({ handling: HANDLING }) });

const SITE: ReportedSite = {
  id: 7,
  address: 'garden.example.org',
  owner: 'bob',
  visibility: 'public',
  hasPassword: false,
  state: 'published',
  blockedSince: undefined,
  etag: '"s1"',
};
const CASE: Case = {
  id: 12,
  address: 'garden.example.org',
  count: 23,
  reasons: [
    { reason: 'phishing', count: 3 },
    { reason: 'other', count: 20 },
  ],
  first: new Date(FIRST),
  last: new Date(LAST),
  site: SITE,
  handling: undefined,
  etag: '"c1"',
};

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on(SESSION, signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  vi.restoreAllMocks();
});

type Entry = Readonly<Record<string, unknown>>;

describe('what the server says', () => {
  it('is taken as it is', () => {
    expect(siteOf(site() as Entry)).toEqual(SITE);
    expect(
      siteOf(
        site({
          owner: null,
          visibility: 'internal',
          has_password: true,
          state: 'draft',
          blocked_since: LAST,
        }) as Entry,
      ),
    ).toEqual({
      ...SITE,
      owner: undefined,
      visibility: 'internal',
      hasPassword: true,
      state: 'draft',
      blockedSince: new Date(LAST),
    });
    expect(caseOf(summary() as Entry)).toEqual(CASE);
    expect(caseOf(summary({ site: null, handling: HANDLING }) as Entry)).toEqual({
      ...CASE,
      site: undefined,
      handling: { at: new Date(LATER), takenDown: true, note: 'a copy of a bank' },
    });
    expect(wholeCaseOf(whole())).toEqual({
      ...CASE,
      reports: [
        { reason: 'phishing', note: 'asks for\nmy <b>card</b>', at: new Date(FIRST) },
        { reason: 'other', note: '', at: new Date(LAST) },
      ],
      notKept: 21,
    });
  });

  it.each([
    { id: '7' },
    { address: 7 },
    { visibility: 'secret' },
    { has_password: null },
    { state: 'lost' },
    { etag: undefined },
    { blocked_since: 'yesterday' },
    { blocked_since: 5 },
  ])('is no site with %j', (more) => {
    expect(siteOf(site(more) as Entry)).toBeUndefined();
  });

  it.each([
    { id: '12' },
    { address: null },
    { count: '1' },
    { reasons: undefined },
    { reasons: ['phishing'] },
    { reasons: [{ reason: 'spam', count: 1 }] },
    { reasons: [{ reason: 'phishing', count: '1' }] },
    { first_reported_at: 'x' },
    { last_reported_at: 'x' },
    { site: {} },
    { handling: { ...HANDLING, taken_down: 1 } },
    { handling: { ...HANDLING, note: null } },
    { handling: { ...HANDLING, handled_at: 'x' } },
    { etag: 1 },
  ])('is no case with %j', (more) => {
    expect(caseOf(summary(more) as Entry)).toBeUndefined();
    expect(wholeCaseOf(whole(more))).toBeUndefined();
  });

  it.each([
    { reports: undefined },
    { reports: [{ reason: 'spam', note: '', reported_at: FIRST }] },
    { reports: [{ reason: 'other', reported_at: FIRST }] },
    { reports: [{ reason: 'other', note: '', reported_at: 'x' }] },
    { not_kept: null },
  ])('is no whole case with %j', (more) => {
    expect(wholeCaseOf(whole(more))).toBeUndefined();
  });

  it('is nothing without a document', () => {
    expect(wholeCaseOf(undefined)).toBeUndefined();
    expect(wholeCaseOf([])).toBeUndefined();
  });
});

describe('the requests', () => {
  it('read a page of the cases', async () => {
    const [session, server] = store((fake) => {
      fake.on(LIST, list([summary()], { next: 12 }), list([], { intake: 'off', next: null }));
    });
    await expect(readCases(session, 'open', undefined)).resolves.toEqual({
      kind: 'read',
      items: [CASE],
      next: 12,
      intake: 'on',
    });
    await expect(readCases(session, 'handled', 12)).resolves.toEqual({
      kind: 'read',
      items: [],
      next: undefined,
      intake: 'off',
    });
    expect(
      server.seen
        .filter(({ operation }) => operation === LIST)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['?state=open', '?state=handled&after=12']);
  });

  it.each([
    ['no list', json({ intake: 'on' }), 'unreachable'],
    ['no word on the intake', json({ cases: [] }), 'unreachable'],
    ['an unknown word on it', list([], { intake: 'maybe' }), 'unreachable'],
    ['half a case', list([summary(), {}]), 'unreachable'],
    ['a refusal', problem(403, 'forbidden'), 'forbidden'],
    ['no answer', 'lost' as const, 'unreachable'],
  ])('take no half list: %s', async (_name, answer, kind) => {
    const [session] = store((server) => {
      server.on(LIST, answer);
    });
    await expect(readCases(session, 'open', undefined)).resolves.toEqual({ kind });
  });

  it('say when no answer arrives', async () => {
    const [session] = store((server) => {
      server.on(ONE, 'lost');
      server.on(BLOCKS, 'lost');
      server.on(RELEASE, 'lost');
    });
    await expect(readCase(session, 12)).resolves.toEqual({ kind: 'unreachable' });
    await expect(readBlocked(session, undefined)).resolves.toEqual({ kind: 'unreachable' });
    await expect(releaseSite(session, SITE)).resolves.toEqual({ kind: 'unreachable' });
  });

  it('read one case', async () => {
    const [session] = store((server) => {
      server.on(ONE, json(whole()), problem(404, 'not-found'), json({}));
    });
    await expect(readCase(session, 12)).resolves.toMatchObject({
      kind: 'read',
      found: { id: 12, notKept: 21 },
    });
    await expect(readCase(session, 12)).resolves.toEqual({ kind: 'gone' });
    await expect(readCase(session, 12)).resolves.toEqual({ kind: 'unreachable' });
  });

  it('name the version that was read only when the site stays', async () => {
    const [session, server] = store((fake) => {
      fake.on(HANDLE, handled());
    });
    await expect(handleCase(session, CASE, false, 'fine')).resolves.toEqual({ kind: 'done' });
    await expect(handleCase(session, CASE, true, '')).resolves.toEqual({ kind: 'done' });
    const calls = server.seen.filter(({ operation }) => operation === HANDLE);
    expect(calls.map(({ based }) => based)).toEqual(['"c1"', undefined]);
    expect(calls.map(({ body }) => JSON.parse(body) as unknown)).toEqual([
      { take_down: false, note: 'fine' },
      { take_down: true, note: '' },
    ]);
  });

  it.each([
    ['still-served', problem(503, 'still-served')],
    ['changed', problem(412, 'precondition-failed')],
    ['conflict', problem(409, 'conflict')],
    ['gone', problem(404, 'not-found')],
    ['forbidden', problem(403, 'forbidden')],
    ['unreachable', 'lost' as const],
  ])('say why a case is not closed: %s', async (kind, answer) => {
    const [session] = store((server) => {
      server.on(HANDLE, answer);
    });
    await expect(handleCase(session, CASE, true, '')).resolves.toMatchObject({ kind });
  });

  it('read the blocked sites and release one', async () => {
    const [session, server] = store((fake) => {
      fake.on(
        BLOCKS,
        blocked([site()], { next: 7, unreadable: [8, 9] }),
        blocked([]),
        blocked([{}]),
        json({}),
        problem(403, 'forbidden'),
      );
      fake.on(RELEASE, json({ dry_run: false, site: site() }), problem(404, 'not-found'));
    });
    await expect(readBlocked(session, undefined)).resolves.toEqual({
      kind: 'read',
      items: [SITE],
      next: 7,
      unreadable: 2,
    });
    await expect(readBlocked(session, 7)).resolves.toEqual({
      kind: 'read',
      items: [],
      next: undefined,
      unreadable: 0,
    });
    await expect(readBlocked(session, 7)).resolves.toEqual({ kind: 'unreachable' });
    await expect(readBlocked(session, 7)).resolves.toEqual({ kind: 'unreachable' });
    await expect(readBlocked(session, 7)).resolves.toEqual({ kind: 'forbidden' });
    const searches = server.seen
      .filter(({ operation }) => operation === BLOCKS)
      .map(({ url }) => new URL(url).search);
    expect(searches.slice(0, 2)).toEqual(['', '?after=7']);
    await expect(releaseSite(session, SITE)).resolves.toEqual({ kind: 'done' });
    await expect(releaseSite(session, SITE)).resolves.toEqual({ kind: 'gone' });
    expect(server.seen.find(({ operation }) => operation === RELEASE)?.based).toBe('"s1"');
  });
});

describe('the words', () => {
  it('name what came of a case and the state of a site', () => {
    expect(outcomeText(undefined)).toBe('');
    const handling = { at: new Date(LATER), takenDown: false, note: '' };
    expect(outcomeText(handling)).toBe('Closed, site left as it was');
    expect(outcomeText({ ...handling, takenDown: true })).toBe('Site taken down');
    expect(Object.entries(STATE_TEXTS).map(([state, key]) => [state, t(key)])).toEqual([
      ['draft', 'Not published yet'],
      ['published', 'Online'],
      ['expired', 'Expired'],
      ['unpublished', 'Taken offline by its owner or an admin'],
    ]);
  });

  it('name reasons, times and visitors', () => {
    expect(reasonsText(REASONS.map((reason, index) => ({ reason, count: index * 1000 + 1 })))).toBe(
      'Phishing or fraud (1), Malware (1,001), Illegal content (2,001), Violation of rights (3,001), Something else (4,001)',
    );
    expect(reasonsText([])).toBe('');
    expect(whenText(undefined)).toBe('');
    expect(whenText(new Date(FIRST))).toBe(
      i18n.date(new Date(FIRST), { dateStyle: 'medium', timeStyle: 'short' }),
    );
    expect(whoText(SITE)).toBe('Everybody on the internet');
    expect(whoText({ ...SITE, visibility: 'internal', hasPassword: true })).toBe(
      'Only the own network, with the password',
    );
  });
});

describe('the page', () => {
  function start(prepare: (server: FakeServer) => void, role = 'moderator'): Opened {
    return open(
      'admin',
      (server) => {
        server.on(SESSION, signedIn());
        server.on('GET /account', profile({ role }));
        prepare(server);
      },
      '',
      'reports',
    );
  }
  const heading = (name: string): Promise<HTMLElement> =>
    screen.findByRole('heading', { level: 2, name });
  const arrived = async (name: string): Promise<void> => {
    const found = await heading(name);
    await waitFor(() => {
      expect(document.activeElement).toBe(found);
    });
  };
  const status = (): string =>
    document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';
  const rowOf = (name: string): HTMLElement =>
    must(screen.getByRole('rowheader', { name }).closest('tr'));
  const cells = (): string[] =>
    within(rowOf('garden.example.org'))
      .getAllByRole('cell')
      .map((cell) => cell.textContent.trim());
  const facts = (): string[] =>
    [...document.querySelectorAll('main dl > *')].map((one) => one.textContent.trim());
  const note = (): HTMLTextAreaElement => screen.getByRole('textbox', { name: 'Note' });
  const button = (name: string): HTMLElement | null => screen.queryByRole('button', { name });
  const when = (time: string): string => whenText(new Date(time));
  const bodies = (server: FakeServer): unknown[] =>
    server.seen
      .filter(({ operation }) => operation === HANDLE)
      .map(({ body }) => JSON.parse(body) as unknown);
  /** The page with one open case, opened. */
  async function opened(
    prepare: (server: FakeServer) => void = () => undefined,
    found: object = whole(),
  ): Promise<Opened> {
    const page = start((server) => {
      server.on(LIST, list([summary()]), list([]));
      server.on(ONE, json(found));
      prepare(server);
    });
    await heading('Open reports');
    await press(page.user, 'View the reports about garden.example.org');
    await arrived('Reports about garden.example.org');
    return page;
  }

  it('is for moderators and admins, and the only page for the first', async () => {
    expect(pagesFor('admin')).toEqual(ADMIN_PAGES);
    expect(pagesFor('moderator').map(({ id }) => id)).toEqual(['reports']);
    expect(pagesFor('user')).toEqual([]);
    open(
      'admin',
      (server) => {
        server.on(SESSION, signedIn());
        server.on('GET /account', profile({ role: 'moderator' }));
      },
      '',
    );
    await screen.findByRole('link', { name: 'Reports' });
    expect(screen.getAllByRole('link').map((one) => one.getAttribute('href'))).toEqual([
      '/admin/reports',
      '/account',
    ]);
  });

  it('is linked on the account page of a moderator', async () => {
    open('account', (server) => {
      server.on(SESSION, signedIn());
      server.on('GET /account', profile({ role: 'moderator' }));
      server.on('GET /account/second-factor', problem(500, 'internal'));
    });
    expect((await screen.findByRole('link', { name: 'Admin area' })).getAttribute('href')).toBe(
      '/admin',
    );
  });

  it('is not for a user', async () => {
    const { server } = start(() => undefined, 'user');
    await screen.findByText(/^Only an admin of this server can use this area\./);
    expect(server.operations()).toEqual([SESSION]);
  });

  it('lists what waits, for an admin too', async () => {
    start((server) => {
      server.on(LIST, list([summary()]));
    }, 'admin');
    await heading('Open reports');
    expect(cells()).toEqual([
      'Phishing or fraud (3), Something else (20)',
      '23',
      when(FIRST),
      'View',
    ]);
    expect(screen.getByText(/^What visitors reported about sites, and/)).toBeTruthy();
    expect(screen.getByText(/^One line for each reported site/)).toBeTruthy();
    expect(screen.queryByText(/at the moment/)).toBeNull();
    expect(button('Next page')).toBeNull();
    expect(
      ['Open reports', 'Handled reports', 'Blocked sites'].map((name) =>
        button(name)?.getAttribute('aria-pressed'),
      ),
    ).toEqual(['true', 'false', 'false']);
    expect(screen.getByRole('group', { name: 'What to show' })).toBeTruthy();
  });

  it.each([
    ['off', /^Nobody can report a site at the moment/],
    ['failing', /^New reports do not arrive at the moment/],
  ])('says when no report arrives: %s', async (intake, text) => {
    start((server) => {
      server.on(LIST, list([], { intake }));
    });
    expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.getByText('No report waits.')).toBeTruthy();
  });

  it('turns the pages', async () => {
    const { user, server } = start((fake) => {
      fake.on(LIST, list([summary()], { next: 12 }), list([]), list([summary()], { next: 12 }));
    });
    await heading('Open reports');
    expect(button('Previous page')).toHaveProperty('disabled', true);
    await press(user, 'Next page');
    await arrived('Open reports, page 2');
    expect(button('Next page')).toHaveProperty('disabled', true);
    await press(user, 'Previous page');
    await arrived('Open reports');
    expect(
      server.seen
        .filter(({ operation }) => operation === LIST)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['?state=open', '?state=open&after=12', '?state=open']);
  });

  it('shows a case, the notes as text', async () => {
    await opened();
    expect(facts()).toEqual([
      'Owner',
      'bob',
      'Who can open it',
      'Everybody on the internet',
      'State',
      'Online',
    ]);
    const items = within(screen.getAllByRole('list').at(-1) ?? document.body).getAllByRole(
      'listitem',
    );
    expect(items.map((one) => one.querySelector('strong')?.textContent.trim())).toEqual([
      `Phishing or fraud, ${when(FIRST)}`,
      `Something else, ${when(LAST)}`,
    ]);
    const quote = document.querySelector('main blockquote');
    expect(quote?.textContent).toBe('asks for\nmy <b>card</b>');
    expect(quote?.children.length).toBe(0);
    expect(quote?.getAttribute('dir')).toBe('auto');
    expect(within(items[1] ?? document.body).getByText('Without a note')).toBeTruthy();
    expect(
      screen.getByText(
        '21 more reports were only counted. All reasons: Phishing or fraud (3), Something else (20).',
      ),
    ).toBeTruthy();
    expect(screen.getByText(/^If you want to look at the site/)).toBeTruthy();
    expect(screen.queryByRole('link', { name: /garden/ })).toBeNull();
  });

  it('shows a site that has moved and belongs to nobody', async () => {
    await opened(
      undefined,
      whole({ not_kept: 0, site: site({ address: 'new.example.org', owner: null }) }),
    );
    expect(facts().slice(0, 4)).toEqual(['Address now', 'new.example.org', 'Owner', 'Nobody']);
    expect(screen.queryByText(/only counted/)).toBeNull();
  });

  it('takes the site down after a question, whatever came later', async () => {
    const { user, server } = await opened((fake) => {
      fake.on(HANDLE, handled());
    });
    await user.type(note(), 'copy');
    await press(user, 'Take the site down');
    await arrived('Take garden.example.org down?');
    expect(bodies(server)).toEqual([]);
    await press(user, 'Cancel');
    await arrived('Reports about garden.example.org');
    expect(note().value).toBe('copy');
    await press(user, 'Take the site down');
    await press(user, 'Take the site down');
    await arrived('Open reports');
    expect(status()).toBe('garden.example.org is taken down.');
    expect(screen.getByText('No report waits.')).toBeTruthy();
    expect(bodies(server)).toEqual([{ take_down: true, note: 'copy' }]);
  });

  it('closes a case without a measure', async () => {
    const { user, server } = await opened((fake) => {
      fake.on(HANDLE, handled());
    });
    await press(user, 'Close without a measure');
    await arrived('Open reports');
    expect(status()).toBe('The reports about garden.example.org are closed.');
    expect(bodies(server)).toEqual([{ take_down: false, note: '' }]);
  });

  it.each([
    ['deleted', whole({ site: null }), (): string => 'The site is deleted.'],
    [
      'blocked already',
      whole({ site: site({ blocked_since: LAST }) }),
      (): string => `Blocked since ${when(LAST)}`,
    ],
  ])('offers no block for a site that is %s', async (_name, found, text) => {
    await opened(undefined, found);
    expect(screen.getByText(text())).toBeTruthy();
    expect(button('Take the site down')).toBeNull();
    expect(button('Close without a measure')).toBeTruthy();
  });

  it('counts the characters of a note as the server does', async () => {
    const { user, server } = await opened((fake) => {
      fake.on(HANDLE, handled());
    });
    const long = 'This is too long: at most 1,000 characters.';
    const write = (count: number): Promise<boolean> =>
      fireEvent.input(note(), { target: { value: '\u{1f345}'.repeat(count) } });
    await write(1001);
    await press(user, 'Take the site down');
    expect(await screen.findByText(long)).toBeTruthy();
    await waitFor(() => {
      expect(document.activeElement).toBe(note());
    });
    await write(1001);
    await waitFor(() => {
      expect(screen.queryByText(long)).toBeNull();
    });
    await press(user, 'Close without a measure');
    expect(await screen.findByText(long)).toBeTruthy();
    expect(bodies(server)).toEqual([]);
    await write(1000);
    await press(user, 'Close without a measure');
    await arrived('Open reports');
  });

  it('says what the server does not take as a note', async () => {
    const { user } = await opened((server) => {
      server.on(HANDLE, wrongFields({ note: 'invalid-value' }));
    });
    await press(user, 'Take the site down');
    await press(user, 'Take the site down');
    expect(await screen.findByText(/^This has characters that do not show/)).toBeTruthy();
    await heading('Reports about garden.example.org');
    await waitFor(() => {
      expect(document.activeElement).toBe(note());
    });
  });

  it.each([
    ['newer reports', problem(412, 'precondition-failed'), /^There are new reports about/],
    ['somebody else', problem(409, 'conflict'), /^Nothing was changed: somebody has dealt/],
  ])('shows the case as it is now: %s', async (_name, answer, text) => {
    const { user } = await opened((server) => {
      server.on(HANDLE, answer);
      server.on(ONE, json(whole()), json(whole({ not_kept: 22 })));
    });
    await user.type(note(), 'mine');
    await press(user, 'Close without a measure');
    expect(await screen.findByText(/^22 more reports were only counted\./)).toBeTruthy();
    expect(alertText()).toMatch(text);
    expect(note().value).toBe('mine');
  });

  it('goes back to the list when the case has gone meanwhile', async () => {
    const { user } = await opened((server) => {
      server.on(HANDLE, problem(412, 'precondition-failed'));
      server.on(ONE, json(whole()), problem(404, 'not-found'));
    });
    await press(user, 'Close without a measure');
    await arrived('Open reports');
    expect(alertText()).toMatch(/^It is not there any more/);
  });

  it.each([
    [problem(404, 'not-found'), 'Open reports', /^It is not there any more/],
    [
      problem(503, 'still-served'),
      'Open reports',
      /^The change is saved, but the server could not/,
    ],
    [
      'lost' as const,
      'Reports about garden.example.org',
      /^The server did not answer, so it is not/,
    ],
  ])('says what became of it: %#', async (answer, where, text) => {
    const { user } = await opened((server) => {
      server.on(HANDLE, answer);
    });
    await press(user, 'Close without a measure');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    await heading(where);
  });

  it('says that a case of the list has gone', async () => {
    const { user } = start((server) => {
      server.on(LIST, list([summary()]), list([]));
      server.on(ONE, problem(404, 'not-found'));
    });
    await heading('Open reports');
    await press(user, 'View the reports about garden.example.org');
    expect(await screen.findByText('No report waits.')).toBeTruthy();
    expect(alertText()).toMatch(/^It is not there any more/);
  });

  it('shows what came of a handled one', async () => {
    const { user, server } = start((fake) => {
      fake.on(LIST, list([]), list([summary({ handling: HANDLING })]));
      fake.on(ONE, json(whole({ handling: HANDLING })));
    });
    await heading('Open reports');
    await press(user, 'Handled reports');
    await heading('Handled reports');
    await screen.findByRole('row', { name: /garden/ });
    expect(cells()).toEqual([
      'Phishing or fraud (3), Something else (20)',
      '23',
      when(FIRST),
      'Site taken down',
      'View',
    ]);
    expect(screen.getByText(/^The latest first\./)).toBeTruthy();
    await press(user, 'View the reports about garden.example.org');
    await arrived('Reports about garden.example.org');
    expect(screen.getByText(`Site taken down on ${when(LATER)}.`)).toBeTruthy();
    expect(screen.getByText('Note: a copy of a bank')).toBeTruthy();
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(button('Close without a measure')).toBeNull();
    await press(user, 'Back to the list');
    await arrived('Handled reports');
    expect(
      server.seen
        .filter(({ operation }) => operation === LIST)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['?state=open', '?state=handled', '?state=handled']);
  });

  it('shows one that was closed without a word', async () => {
    const quiet = { ...HANDLING, taken_down: false, note: '' };
    await opened(undefined, whole({ handling: quiet }));
    expect(screen.getByText(`Closed, site left as it was on ${when(LATER)}.`)).toBeTruthy();
    expect(screen.queryByText(/^Note:/)).toBeNull();
  });

  it('says that nothing was handled', async () => {
    const { user } = start((server) => {
      server.on(LIST, list([]));
    });
    await heading('Open reports');
    await press(user, 'Handled reports');
    expect(await screen.findByText('There are no handled reports.')).toBeTruthy();
  });

  it('does nothing after the visitor has left', async () => {
    const { answer, send } = later();
    const { user, unmount, server } = await opened((fake) => {
      fake.on(HANDLE, answer);
    });
    await press(user, 'Close without a measure');
    await waitFor(() => {
      expect(bodies(server)).toHaveLength(1);
    });
    const before = server.seen.length;
    unmount();
    send(handled());
    await settle();
    expect(server.seen).toHaveLength(before);
  });

  it('lists the blocked sites and releases one', async () => {
    const { user, server } = start((fake) => {
      fake.on(LIST, list([]));
      fake.on(
        BLOCKS,
        blocked(
          [site({ blocked_since: LAST }), site({ id: 8, address: 'b.example.org', owner: null })],
          {
            unreadable: [9],
          },
        ),
        blocked([]),
      );
      fake.on(RELEASE, json({ dry_run: false, site: site() }));
    });
    await heading('Open reports');
    await press(user, 'Blocked sites');
    await heading('Blocked sites');
    await screen.findByRole('row', { name: /garden/ });
    expect(cells()).toEqual(['bob', 'Online', when(LAST), 'Release']);
    expect(rowOf('b.example.org').textContent).toContain('Nobody');
    expect(screen.getByText(/^A moderator took these sites down/)).toBeTruthy();
    expect(screen.getByText('The server cannot read 1 more site of this page.')).toBeTruthy();
    await press(user, 'Release garden.example.org');
    await arrived('Release garden.example.org?');
    await press(user, 'Cancel');
    await arrived('Blocked sites');
    await press(user, 'Release garden.example.org');
    await press(user, 'Release');
    await arrived('Blocked sites');
    expect(status()).toBe('garden.example.org is released.');
    expect(screen.getByText('No site is blocked.')).toBeTruthy();
    expect(screen.queryByText(/cannot read/)).toBeNull();
    expect(server.seen.filter(({ operation }) => operation === RELEASE)).toHaveLength(1);
  });

  it.each([
    [problem(404, 'not-found'), 'Blocked sites', /^It is not there any more/],
    [problem(412, 'precondition-failed'), 'Blocked sites', /changed/],
    ['lost' as const, 'Release garden.example.org?', /^The server did not answer, so it is not/],
  ])('says why a site was not released: %#', async (answer, where, text) => {
    const { user } = start((server) => {
      server.on(LIST, list([]));
      server.on(BLOCKS, blocked([site()]));
      server.on(RELEASE, answer);
    });
    await heading('Open reports');
    await press(user, 'Blocked sites');
    await screen.findByRole('row', { name: /garden/ });
    await press(user, 'Release garden.example.org');
    await press(user, 'Release');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    await heading(where);
  });

  it('turns the pages of the blocked sites', async () => {
    const { user, server } = start((fake) => {
      fake.on(LIST, list([]));
      fake.on(BLOCKS, blocked([site()], { next: 7 }), blocked([]));
    });
    await heading('Open reports');
    await press(user, 'Blocked sites');
    await screen.findByRole('row', { name: /garden/ });
    await press(user, 'Next page');
    await arrived('Blocked sites, page 2');
    expect(server.seen.at(-1)?.url).toMatch(/\?after=7$/);
  });

  it('leaves the area when the server says so', async () => {
    const { user } = await opened((server) => {
      server.on(HANDLE, problem(403, 'forbidden'));
    });
    await press(user, 'Close without a measure');
    await screen.findByText(/^Only an admin of this server can use this area\./);
  });
});
