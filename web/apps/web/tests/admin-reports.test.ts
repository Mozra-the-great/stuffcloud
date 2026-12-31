import { fireEvent, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import { ADMIN_PAGES, pagesFor } from '../src/admin/pages.ts';
import {
  banOwner,
  blockOf,
  caseOf,
  handleCase,
  REASONS,
  readBlock,
  readBlocked,
  readCase,
  readCases,
  releaseSite,
  siteOf,
  wholeCaseOf,
  writeBlock,
  type Block,
  type Case,
  type Choice,
  type ReportedSite,
} from '../src/admin/reports.ts';
import {
  addEntry,
  entryOf,
  readBlocklist,
  removeEntry,
  type Entry as BlockedEntry,
} from '../src/admin/reports/blocklist.ts';
import { firstOf, refusedTexts, tooLong } from '../src/admin/reports/fields.ts';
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

// What visitors reported about sites, and the sites that a moderator took down (#55, ADR 0082 and 0084).

const SESSION = 'GET /auth/session';
const LIST = 'GET /admin/reports';
const ONE = 'GET /admin/reports/12';
const HANDLE = 'POST /admin/reports/12/handle';
const BLOCKS = 'GET /admin/site-blocks';
const RELEASE = 'DELETE /admin/site-blocks/7';
const BLOCK = 'GET /admin/site-blocks/7';
const CHANGE = 'PUT /admin/site-blocks/7';
const BAN = 'POST /admin/reports/12/ban-owner';
const LISTED = 'GET /admin/blocklist';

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
  ...more,
});
/** The same site, taken down. */
const down = (more: object = {}): object =>
  site({ blocked_since: LAST, block_etag: '"b1"', ...more });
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
  appealedAt: undefined,
  blockEtag: undefined,
};
const DOWN: ReportedSite = { ...SITE, blockedSince: new Date(LAST), blockEtag: '"b1"' };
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
  ban: undefined,
  appeal: undefined,
  etag: '"c1"',
};
const CLOSE: Choice = {
  takeDown: false,
  note: '',
  blockContent: true,
  message: '',
  deleteSite: false,
};
const APPEAL = { sent_at: LATER, text: 'It is <b>mine</b>.' };
const BANNED = { banned_at: LATER, reason: 'the third one' };
const blockDocument = (more: object = {}, meta: object = {}): object => ({
  note: 'a copy of a bank',
  message: 'It asks for passwords.',
  appeal_note: '',
  block_content: true,
  ...more,
  meta: { etag: '"b1"', blocked_since: LAST, site: down(), ...meta },
});
const BLOCKED: Block = {
  note: 'a copy of a bank',
  message: 'It asks for passwords.',
  appealNote: '',
  blockContent: true,
  site: DOWN,
  appeal: undefined,
  etag: '"b1"',
};
const HASH = 'ab'.repeat(32);
const listedEntry = (entry: string, more: object = {}): object => ({
  entry,
  reason: 'a kit',
  site: null,
  meta: { etag: '"e1"' },
  ...more,
});
const COUNTS = [
  { kind: 'sha256', count: 1200, most: 10_000 },
  { kind: 'path', count: 1, most: 100 },
  { kind: 'text', count: 0, most: 50 },
];
const listed = (entries: readonly unknown[], more: object = {}): Response =>
  json({ entries, counts: COUNTS, ...more });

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
    expect(siteOf(site({ blocked_since: null, block_etag: null }) as Entry)).toEqual(SITE);
    expect(
      siteOf(
        site({
          owner: null,
          visibility: 'internal',
          has_password: true,
          state: 'draft',
          blocked_since: LAST,
          block_etag: '"b1"',
          appealed_at: LATER,
        }) as Entry,
      ),
    ).toEqual({
      ...SITE,
      owner: undefined,
      visibility: 'internal',
      hasPassword: true,
      state: 'draft',
      blockedSince: new Date(LAST),
      blockEtag: '"b1"',
      appealedAt: new Date(LATER),
    });
    expect(caseOf(summary() as Entry)).toEqual(CASE);
    expect(caseOf(summary({ site: null, handling: HANDLING }) as Entry)).toEqual({
      ...CASE,
      site: undefined,
      handling: { at: new Date(LATER), takenDown: true, note: 'a copy of a bank' },
    });
    expect(caseOf(summary({ ban: BANNED, appeal: APPEAL }) as Entry)).toEqual({
      ...CASE,
      ban: { at: new Date(LATER), reason: 'the third one' },
      appeal: { at: new Date(LATER), text: 'It is <b>mine</b>.' },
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
    { blocked_since: 'yesterday', block_etag: '"b1"' },
    { blocked_since: 5 },
    { blocked_since: LAST },
    { block_etag: '"b1"' },
    { appealed_at: 'yesterday' },
    { blocked_since: 'yesterday' },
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
    { ban: { ...BANNED, reason: 1 } },
    { ban: { ...BANNED, banned_at: 'x' } },
    { appeal: { ...APPEAL, text: null } },
    { appeal: { ...APPEAL, sent_at: 'x' } },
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

  it('is what is said about a block', () => {
    expect(blockOf(blockDocument())).toEqual(BLOCKED);
    expect(
      blockOf(blockDocument({ appeal_note: 'no', block_content: false }, { appeal: APPEAL })),
    ).toEqual({
      ...BLOCKED,
      appealNote: 'no',
      blockContent: false,
      appeal: { at: new Date(LATER), text: 'It is <b>mine</b>.' },
    });
    for (const wrong of [
      undefined,
      {},
      { ...blockDocument(), meta: undefined },
      blockDocument({ note: 1 }),
      blockDocument({ message: null }),
      blockDocument({ appeal_note: undefined }),
      blockDocument({ block_content: 'yes' }),
      blockDocument({}, { etag: 1 }),
      blockDocument({}, { site: null }),
      blockDocument({}, { site: {} }),
      blockDocument({}, { appeal: {} }),
    ]) {
      expect(blockOf(wrong)).toBeUndefined();
    }
  });

  it('is an entry of the blocklist', () => {
    const entry: BlockedEntry = {
      entry: 'path:*/a.html',
      reason: 'a kit',
      site: undefined,
      etag: '"e1"',
    };
    expect(entryOf(listedEntry('path:*/a.html') as Entry)).toEqual(entry);
    expect(entryOf(listedEntry('path:*/a.html', { site: 7 }) as Entry)).toEqual({
      ...entry,
      site: 7,
    });
    for (const wrong of [{ entry: 1 }, { reason: null }, { meta: undefined }, { meta: {} }]) {
      expect(entryOf(listedEntry('x', wrong) as Entry)).toBeUndefined();
    }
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
    await expect(readBlocked(session, undefined, false)).resolves.toEqual({ kind: 'unreachable' });
    await expect(releaseSite(session, DOWN)).resolves.toEqual({ kind: 'unreachable' });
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
    await expect(handleCase(session, CASE, { ...CLOSE, note: 'fine' })).resolves.toEqual({
      kind: 'done',
    });
    const measure = { ...CLOSE, takeDown: true, message: 'why', blockContent: false };
    await expect(handleCase(session, CASE, measure)).resolves.toEqual({ kind: 'done' });
    const calls = server.seen.filter(({ operation }) => operation === HANDLE);
    expect(calls.map(({ based }) => based)).toEqual(['"c1"', undefined]);
    expect(calls.map(({ body }) => JSON.parse(body) as unknown)).toEqual([
      { take_down: false, note: 'fine' },
      {
        take_down: true,
        note: '',
        block_content: false,
        owner_message: 'why',
        delete_site: false,
      },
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
    await expect(handleCase(session, CASE, { ...CLOSE, takeDown: true })).resolves.toMatchObject({
      kind,
    });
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
    await expect(readBlocked(session, undefined, false)).resolves.toEqual({
      kind: 'read',
      items: [SITE],
      next: 7,
      unreadable: 2,
    });
    await expect(readBlocked(session, 7, true)).resolves.toEqual({
      kind: 'read',
      items: [],
      next: undefined,
      unreadable: 0,
    });
    await expect(readBlocked(session, 7, false)).resolves.toEqual({ kind: 'unreachable' });
    await expect(readBlocked(session, 7, false)).resolves.toEqual({ kind: 'unreachable' });
    await expect(readBlocked(session, 7, false)).resolves.toEqual({ kind: 'forbidden' });
    const searches = server.seen
      .filter(({ operation }) => operation === BLOCKS)
      .map(({ url }) => new URL(url).search);
    expect(searches.slice(0, 2)).toEqual(['', '?after=7&appealed=true']);
    await expect(releaseSite(session, DOWN)).resolves.toEqual({ kind: 'done' });
    await expect(releaseSite(session, SITE)).resolves.toEqual({ kind: 'gone' });
    expect(server.seen.find(({ operation }) => operation === RELEASE)?.based).toBe('"b1"');
  });

  it('read and write what is said about a block', async () => {
    const [session, server] = store((fake) => {
      fake.on(BLOCK, json(blockDocument()), problem(404, 'not-found'), json({}), 'lost');
      fake.on(CHANGE, json({}), problem(503, 'still-served'), problem(412, 'precondition-failed'));
      fake.on('PUT /admin/site-blocks/garden.example.org', json({}));
    });
    await expect(readBlock(session, 7)).resolves.toEqual({ kind: 'read', block: BLOCKED });
    await expect(readBlock(session, 7)).resolves.toEqual({ kind: 'gone' });
    await expect(readBlock(session, 7)).resolves.toEqual({ kind: 'unreachable' });
    await expect(readBlock(session, 7)).resolves.toEqual({ kind: 'unreachable' });
    const text = { note: 'a', message: 'b', appealNote: 'c', blockContent: false };
    await expect(writeBlock(session, '7', '"b1"', text)).resolves.toEqual({ kind: 'done' });
    await expect(writeBlock(session, '7', '"b1"', text)).resolves.toEqual({ kind: 'still-served' });
    await expect(writeBlock(session, '7', '"b1"', text)).resolves.toEqual({ kind: 'changed' });
    const address = 'garden.example.org';
    await expect(writeBlock(session, address, undefined, text)).resolves.toEqual({ kind: 'done' });
    const writes = server.seen.filter(({ operation }) => operation.startsWith('PUT'));
    expect(writes.map(({ based }) => based)).toEqual(['"b1"', '"b1"', '"b1"', 'new']);
    expect(JSON.parse(must(writes[0]).body)).toEqual({
      note: 'a',
      message: 'b',
      appeal_note: 'c',
      block_content: false,
    });
  });

  it.each([
    ['done', json({ dry_run: false })],
    ['not-banned', problem(403, 'forbidden')],
    ['not-banned', problem(409, 'own-account')],
    ['not-banned', problem(409, 'last-admin')],
    ['not-banned', problem(409, 'conflict')],
    ['still-served', problem(503, 'still-served')],
    ['step-up-needed', problem(403, 'step-up-required')],
    ['gone', problem(404, 'not-found')],
    ['unreachable', 'lost' as const],
  ])('disable the account of the owner: %s', async (kind, answer) => {
    const [session, server] = store((fake) => {
      fake.on(BAN, answer);
    });
    await expect(banOwner(session, CASE, 'why')).resolves.toEqual({ kind });
    const sent = must(server.seen.find(({ operation }) => operation === BAN));
    expect(JSON.parse(sent.body)).toEqual({ reason: 'why' });
  });

  it('read and change the blocklist', async () => {
    const item = listedEntry('text:evil.example');
    const entry = must(entryOf(item as Entry));
    const [session, server] = store((fake) => {
      fake.on(
        LISTED,
        listed([item], { next: 3 }),
        listed([], { next: null }),
        listed([{}]),
        listed([], { counts: [{ kind: 'other', count: 1, most: 1 }] }),
        listed([], { counts: [{ kind: 'path', count: '1', most: 1 }] }),
        listed([], { counts: [{ kind: 'path', count: 1 }] }),
        'lost',
        problem(403, 'forbidden'),
      );
      fake.on('PUT /admin/blocklist/text%3Aevil.example', json({}), problem(400, 'bad-request'));
      fake.on('PUT /admin/blocklist/x', problem(409, 'limit-reached'));
      fake.on('DELETE /admin/blocklist/text%3Aevil.example', json({}), problem(404, 'not-found'));
    });
    await expect(readBlocklist(session, undefined, undefined)).resolves.toEqual({
      kind: 'read',
      items: [entry],
      counts: COUNTS,
      next: 3,
    });
    await expect(readBlocklist(session, 3, 'text')).resolves.toEqual({
      kind: 'read',
      items: [],
      counts: COUNTS,
      next: undefined,
    });
    for (const kind of [
      'unreachable',
      'unreachable',
      'unreachable',
      'unreachable',
      'unreachable',
      'forbidden',
    ] as const) {
      await expect(readBlocklist(session, undefined, undefined)).resolves.toEqual({ kind });
    }
    const searches = server.seen
      .filter(({ operation }) => operation === LISTED)
      .map(({ url }) => new URL(url).search);
    expect(searches.slice(0, 2)).toEqual(['', '?after=3&kind=text']);
    await expect(addEntry(session, entry.entry, 'why')).resolves.toEqual({ kind: 'done' });
    await expect(addEntry(session, entry.entry, 'why')).resolves.toEqual({ kind: 'no-entry' });
    await expect(addEntry(session, 'x', 'why')).resolves.toEqual({ kind: 'limit' });
    const put = must(server.seen.find(({ operation }) => operation.startsWith('PUT')));
    expect(JSON.parse(put.body)).toEqual({ reason: 'why', site: null });
    expect(put.based).toBe('new');
    await expect(removeEntry(session, entry)).resolves.toEqual({ kind: 'done' });
    await expect(removeEntry(session, entry)).resolves.toEqual({ kind: 'gone' });
    expect(server.seen.at(-1)?.based).toBe('"e1"');
  });
});

describe('the free texts of a moderator', () => {
  it('have a length each', () => {
    expect(tooLong({})).toEqual({});
    const longest = {
      note: 'x'.repeat(1000),
      owner_message: 'x'.repeat(500),
      message: '\u{1f600}'.repeat(500),
      appeal_note: 'x'.repeat(1000),
      reason: 'x'.repeat(1000),
    };
    expect(tooLong(longest)).toEqual({});
    const longer = Object.fromEntries(
      Object.entries(longest).map(([name, text]) => [name, `${text}x`]),
    );
    const errors = Object.entries(tooLong(longer)).map(([name, say]) => [name, say?.()]);
    const say = (most: string): string => `This is too long: at most ${most} characters.`;
    expect(errors).toEqual([
      ['note', say('1,000')],
      ['owner_message', say('500')],
      ['message', say('500')],
      ['appeal_note', say('1,000')],
      ['reason', say('1,000')],
    ]);
  });

  it('are named when the server refuses one', () => {
    const names = ['note', 'owner_message', 'message', 'appeal_note', 'reason'];
    for (const name of names) {
      const errors = must(refusedTexts(new Map([[name, 'invalid-value']])));
      expect(Object.keys(errors)).toEqual([name]);
      expect(errors[name]?.()).toBe(t('reports.noteWrong'));
      expect(firstOf(errors)).toBe(name);
    }
    expect(refusedTexts(new Map([['take_down', 'invalid-value']]))).toBeUndefined();
    const last = { reason: () => 'b', message: () => 'a' };
    expect(firstOf(last)).toBe('message');
    expect(firstOf({})).toBeUndefined();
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
      ['Open reports', 'Handled reports', 'Blocked sites', 'Blocked content'].map((name) =>
        button(name)?.getAttribute('aria-pressed'),
      ),
    ).toEqual(['true', 'false', 'false', 'false']);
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
    expect(bodies(server)).toEqual([
      {
        take_down: true,
        note: 'copy',
        block_content: true,
        owner_message: '',
        delete_site: false,
      },
    ]);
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
    ['blocked already', whole({ site: down() }), (): string => `Blocked since ${when(LAST)}`],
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
          [down({ appealed_at: LATER }), down({ id: 8, address: 'b.example.org', owner: null })],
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
    expect(cells()).toEqual(['bob', 'Online', when(LAST), when(LATER), 'Details   Release']);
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
      server.on(BLOCKS, blocked([down()]));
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
      fake.on(BLOCKS, blocked([down()], { next: 7 }), blocked([]));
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

  const wrote = (server: FakeServer, operation: string): unknown[] =>
    server.seen
      .filter((one) => one.operation === operation)
      .map(({ body }) => JSON.parse(body) as unknown);
  const box = (name: string): HTMLTextAreaElement => screen.getByRole('textbox', { name });
  /** One of the other lists. */
  async function view(name: string, prepare: (server: FakeServer) => void): Promise<Opened> {
    const page = start((server) => {
      server.on(LIST, list([]));
      prepare(server);
    });
    await heading('Open reports');
    await press(page.user, name);
    await heading(name);
    return page;
  }

  it('says something to the owner and leaves the content alone', async () => {
    const { user, server } = await opened((fake) => {
      fake.on(HANDLE, handled());
    });
    await fireEvent.input(box('Message to the owner'), { target: { value: 'x'.repeat(501) } });
    await press(user, 'Take the site down');
    expect(await screen.findByText('This is too long: at most 500 characters.')).toBeTruthy();
    await waitFor(() => {
      expect(document.activeElement).toBe(box('Message to the owner'));
    });
    await user.clear(box('Message to the owner'));
    await waitFor(() => {
      expect(screen.queryByText(/^This is too long/)).toBeNull();
    });
    await user.type(box('Message to the owner'), 'write to us');
    await user.click(screen.getByRole('checkbox', { name: /^Nobody can publish/ }));
    await press(user, 'Take the site down');
    await press(user, 'Take the site down');
    await arrived('Open reports');
    expect(bodies(server)).toEqual([
      {
        take_down: true,
        note: '',
        block_content: false,
        owner_message: 'write to us',
        delete_site: false,
      },
    ]);
  });

  it('deletes a site only with a note, and sends no message then', async () => {
    const { user, server } = await opened((fake) => {
      fake.on(HANDLE, handled());
    });
    await fireEvent.input(box('Message to the owner'), { target: { value: 'x'.repeat(501) } });
    await user.type(note(), ' ');
    await press(user, 'Delete the site');
    expect(await screen.findByText('Say why: a deletion needs a note.')).toBeTruthy();
    await user.type(note(), 'a kit');
    await press(user, 'Delete the site');
    await arrived('Delete garden.example.org?');
    expect(screen.getByText(/^All its files are gone at once/)).toBeTruthy();
    await press(user, 'Delete the site');
    await arrived('Open reports');
    expect(status()).toBe('garden.example.org is deleted.');
    expect(bodies(server)).toEqual([
      {
        take_down: true,
        note: ' a kit',
        block_content: true,
        owner_message: '',
        delete_site: true,
      },
    ]);
  });

  it('shows an appeal and a ban, as text', async () => {
    await opened(undefined, whole({ site: down(), appeal: APPEAL, ban: BANNED }));
    expect(screen.getByRole('heading', { level: 3, name: 'Appeal of the owner' })).toBeTruthy();
    expect(screen.getByText(`Sent on ${when(LATER)}`)).toBeTruthy();
    const quote = [...document.querySelectorAll('main blockquote')].at(-1);
    expect(quote?.textContent).toBe('It is <b>mine</b>.');
    expect(quote?.children.length).toBe(0);
    expect(
      screen.getByText(`The account of the owner was disabled on ${when(LATER)}: the third one`),
    ).toBeTruthy();
    expect(button('Disable the account')).toBeNull();
    // A blocked site can still be deleted.
    expect(button('Delete the site')).toBeTruthy();
    expect(screen.queryByRole('textbox', { name: 'Message to the owner' })).toBeNull();
  });

  it('disables the account of the owner after a new proof', async () => {
    const { user, server } = await opened((fake) => {
      fake.on(BAN, problem(403, 'step-up-required'), json({ dry_run: false }));
      fake.on('POST /auth/step-up', json({ stepped_up_at: LATER }));
    });
    await press(user, 'Disable the account');
    await arrived('Disable the account of bob?');
    await press(user, 'Disable the account');
    expect(await screen.findByText('Enter a reason.')).toBeTruthy();
    await user.type(box('Reason'), 'the third one');
    expect(screen.queryByText('Enter a reason.')).toBeNull();
    await press(user, 'Disable the account');
    await heading('Enter your password again');
    expect(wrote(server, BAN)).toEqual([{ reason: 'the third one' }]);
    await press(user, 'Cancel');
    await arrived('Disable the account of bob?');
    expect(box('Reason').value).toBe('the third one');
    await press(user, 'Disable the account');
    await arrived('Open reports');
    expect(status()).toBe('The account of bob is disabled.');
  });

  it('goes back from the question about the account', async () => {
    const { user } = await opened();
    await press(user, 'Disable the account');
    await arrived('Disable the account of bob?');
    await press(user, 'Cancel');
    await arrived('Reports about garden.example.org');
  });

  it.each([
    [problem(409, 'own-account'), 'Disable the account of bob?', /^This account cannot be/],
    [problem(503, 'still-served'), 'Open reports', /^The change is saved, but/],
    [problem(404, 'not-found'), 'Open reports', /^It is not there any more/],
    ['lost' as const, 'Disable the account of bob?', /^The server did not answer, so/],
  ])('says why the account is not disabled: %#', async (answer, where, text) => {
    const { user } = await opened((server) => {
      server.on(BAN, answer);
    });
    await press(user, 'Disable the account');
    await arrived('Disable the account of bob?');
    await user.type(box('Reason'), 'x');
    await press(user, 'Disable the account');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    await heading(where);
  });

  it('names a reason that the server or the page does not take', async () => {
    const { user } = await opened((server) => {
      server.on(BAN, wrongFields({ reason: 'invalid-value' }));
    });
    await press(user, 'Disable the account');
    await arrived('Disable the account of bob?');
    await fireEvent.input(box('Reason'), { target: { value: 'x'.repeat(1001) } });
    await press(user, 'Disable the account');
    expect(await screen.findByText('This is too long: at most 1,000 characters.')).toBeTruthy();
    await fireEvent.input(box('Reason'), { target: { value: 'x'.repeat(1000) } });
    await press(user, 'Disable the account');
    expect(await screen.findByText(/^This has characters that do not show/)).toBeTruthy();
    await waitFor(() => {
      expect(document.activeElement).toBe(box('Reason'));
    });
  });

  it('changes what is said about a block', async () => {
    const { user, server } = await view('Blocked sites', (fake) => {
      fake.on(BLOCKS, blocked([down()]), blocked([down()]));
      fake.on(BLOCK, json(blockDocument({}, { appeal: APPEAL })));
      fake.on(CHANGE, wrongFields({ message: 'invalid-value' }), json({}));
    });
    await press(user, 'Details of the block of garden.example.org');
    await arrived('Block of garden.example.org');
    expect(document.querySelector('main blockquote')?.textContent).toBe('It is <b>mine</b>.');
    expect(note().value).toBe('a copy of a bank');
    expect(box('Message to the owner').value).toBe('It asks for passwords.');
    await user.type(box('Note on an appeal'), 'it stays');
    await press(user, 'Save');
    expect(await screen.findByText(/^This has characters that do not show/)).toBeTruthy();
    await user.type(box('Message to the owner'), '!');
    await press(user, 'Save');
    await arrived('Blocked sites');
    expect(status()).toBe('The block of garden.example.org is changed.');
    expect(wrote(server, CHANGE).at(-1)).toEqual({
      note: 'a copy of a bank',
      message: 'It asks for passwords.!',
      appeal_note: 'it stays',
      block_content: true,
    });
  });

  it.each([
    [problem(412, 'precondition-failed'), 'Blocked sites', /changed/],
    [problem(404, 'not-found'), 'Blocked sites', /^It is not there any more/],
    [problem(503, 'still-served'), 'Blocked sites', /^The change is saved, but/],
    ['lost' as const, 'Block of garden.example.org', /^The server did not answer, so/],
  ])('says what became of a change of a block: %#', async (answer, where, text) => {
    const { user } = await view('Blocked sites', (server) => {
      server.on(BLOCKS, blocked([down()]));
      server.on(BLOCK, json(blockDocument()));
      server.on(CHANGE, answer);
    });
    await press(user, 'Details of the block of garden.example.org');
    await arrived('Block of garden.example.org');
    await press(user, 'Save');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    await heading(where);
  });

  it('says that a block has gone, and goes back from one', async () => {
    const { user } = await view('Blocked sites', (server) => {
      server.on(BLOCKS, blocked([down()]));
      server.on(BLOCK, problem(404, 'not-found'), json(blockDocument()));
    });
    await press(user, 'Details of the block of garden.example.org');
    await waitFor(() => {
      expect(alertText()).toMatch(/^It is not there any more/);
    });
    await press(user, 'Details of the block of garden.example.org');
    await arrived('Block of garden.example.org');
    expect(screen.queryByText('Appeal of the owner')).toBeNull();
    await press(user, 'Back to the list');
    await arrived('Blocked sites');
  });

  it('blocks a site by its address', async () => {
    const PUT = 'PUT /admin/site-blocks/shed.example.org';
    const { user, server } = await view('Blocked sites', (fake) => {
      fake.on(BLOCKS, blocked([]), blocked([down({ address: 'shed.example.org' })]));
      fake.on(PUT, problem(404, 'not-found'), problem(412, 'precondition-failed'), json({}));
    });
    await press(user, 'Block a site');
    await arrived('Block a site');
    expect(screen.queryByRole('textbox', { name: 'Note on an appeal' })).toBeNull();
    await press(user, 'Take the site down');
    expect(await screen.findByText('Enter the address of the site.')).toBeTruthy();
    await user.type(box('Address of the site'), '7');
    await press(user, 'Take the site down');
    expect(await screen.findByText('There is no site with this address.')).toBeTruthy();
    expect(wrote(server, PUT)).toEqual([]);
    await user.clear(box('Address of the site'));
    await user.type(box('Address of the site'), ' shed.example.org ');
    expect(screen.queryByText('There is no site with this address.')).toBeNull();
    await press(user, 'Take the site down');
    expect(await screen.findByText('There is no site with this address.')).toBeTruthy();
    await press(user, 'Take the site down');
    expect(await screen.findByText('This site is blocked already.')).toBeTruthy();
    await user.type(note(), 'seen it');
    await press(user, 'Take the site down');
    await arrived('Blocked sites');
    expect(status()).toBe('shed.example.org is blocked.');
    expect(wrote(server, PUT).at(-1)).toEqual({
      note: 'seen it',
      message: '',
      appeal_note: '',
      block_content: true,
    });
  });

  it('shows only the sites with an appeal', async () => {
    const { user, server } = await view('Blocked sites', (fake) => {
      fake.on(BLOCKS, blocked([down()]), blocked([]));
    });
    await user.click(screen.getByRole('checkbox', { name: 'Only sites with an appeal' }));
    expect(await screen.findByText('There is no appeal.')).toBeTruthy();
    expect(server.seen.at(-1)?.url).toMatch(/\?appealed=true$/);
  });

  it('shows the blocklist, one kind at a time', async () => {
    const { user, server } = await view('Blocked content', (fake) => {
      fake.on(
        LISTED,
        listed(
          [
            listedEntry(`sha256:${HASH}`, { site: 7 }),
            listedEntry('path:*/a.html'),
            listedEntry('odd'),
          ],
          { next: 3 },
        ),
        listed([]),
        listed([listedEntry('text:evil.example')]),
      );
    });
    await screen.findByRole('rowheader', { name: HASH });
    expect(
      screen.getByText('1,200 of 10,000 files, 1 of 100 file names, 0 of 50 texts.'),
    ).toBeTruthy();
    const said = (name: string): string[] =>
      within(rowOf(name))
        .getAllByRole('cell')
        .map((cell) => cell.textContent.trim());
    expect(said(HASH)).toEqual(['File (SHA-256)', 'a kit', 'Block of site 7', 'Remove']);
    expect(said('*/a.html')).toEqual(['File name', 'a kit', 'A moderator', 'Remove']);
    expect(said('odd')[0]).toBe('');
    await press(user, 'Next page');
    await arrived('Blocked content, page 2');
    expect(screen.getByText('Nothing is on the list.')).toBeTruthy();
    await user.selectOptions(screen.getByRole('combobox', { name: 'Show' }), 'text');
    await screen.findByRole('rowheader', { name: 'evil.example' });
    await heading('Blocked content');
    expect(
      server.seen
        .filter(({ operation }) => operation === LISTED)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['', '?after=3', '?kind=text']);
  });

  it('puts something on the blocklist', async () => {
    const PUT = 'PUT /admin/blocklist/path%3A*%2Fa.html';
    const { user, server } = await view('Blocked content', (fake) => {
      fake.on(LISTED, listed([]), listed([listedEntry('path:*/a.html')]));
      fake.on(
        PUT,
        problem(400, 'bad-request'),
        problem(412, 'precondition-failed'),
        wrongFields({ reason: 'invalid-value' }),
        problem(409, 'limit-reached'),
        'lost',
        json({}),
      );
    });
    await press(user, 'Block');
    expect(await screen.findByText('Enter what is blocked.')).toBeTruthy();
    await user.selectOptions(screen.getByRole('combobox', { name: 'Kind' }), 'path');
    await user.type(box('What is blocked'), ' */a.html ');
    expect(screen.queryByText('Enter what is blocked.')).toBeNull();
    const reason = /^Enter a reason of at most 1,000 characters/;
    await press(user, 'Block');
    expect(await screen.findByText(reason)).toBeTruthy();
    await fireEvent.input(box('Reason'), { target: { value: 'x'.repeat(1001) } });
    expect(screen.queryByText(reason)).toBeNull();
    await press(user, 'Block');
    expect(await screen.findByText(reason)).toBeTruthy();
    expect(wrote(server, PUT)).toEqual([]);
    await fireEvent.input(box('Reason'), { target: { value: 'x'.repeat(1000) } });
    await press(user, 'Block');
    expect(await screen.findByText(/^The server cannot use this\./)).toBeTruthy();
    await press(user, 'Block');
    expect(await screen.findByText('This is on the list already.')).toBeTruthy();
    await press(user, 'Block');
    expect(await screen.findByText(reason)).toBeTruthy();
    await press(user, 'Block');
    await waitFor(() => {
      expect(alertText()).toMatch(/^The list has as many entries of this kind/);
    });
    await press(user, 'Block');
    await waitFor(() => {
      expect(alertText()).toMatch(/^The server did not answer, so/);
    });
    await press(user, 'Block');
    await screen.findByRole('rowheader', { name: '*/a.html' });
    expect(status()).toBe('path:*/a.html is on the list.');
    expect(box('What is blocked').value).toBe('');
    expect(box('Reason').value).toBe('');
  });

  it.each([
    [json({}), '', 'text:evil.example is off the list.'],
    [problem(412, 'precondition-failed'), 'changed', ''],
    ['lost' as const, 'The server did not answer, so', ''],
  ])('takes something off the blocklist: %#', async (answer, alert, done) => {
    const { user } = await view('Blocked content', (server) => {
      server.on(LISTED, listed([listedEntry('text:evil.example')]));
      server.on('DELETE /admin/blocklist/text%3Aevil.example', answer);
    });
    await screen.findByRole('rowheader', { name: 'evil.example' });
    await press(user, 'Remove text:evil.example');
    await arrived('Take text:evil.example off the list?');
    await press(user, 'Cancel');
    await arrived('Blocked content');
    await press(user, 'Remove text:evil.example');
    await press(user, 'Remove');
    await arrived('Blocked content');
    expect(status()).toBe(done);
    expect(alertText()).toContain(alert);
  });
});
