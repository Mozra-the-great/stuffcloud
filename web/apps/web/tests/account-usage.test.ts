import { screen, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import {
  readSites,
  readWhole,
  storageOf,
  storageOfSite,
  type OwnSite,
} from '../src/account/usage/usage.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  json,
  ORIGIN,
  problem,
  signedIn,
  signedOut,
  type FakeServer,
} from './account-helpers.ts';
import { open, press, type Opened } from './account-page.ts';

// The page of what the own sites use (#50, ADR 0062).

const READ = 'GET /auth/session';
const LIMITS = 'GET /account/limits';
const HOSTING = 'GET /hosting';
const SITES = 'GET /sites';

const limits = (used: object = {}, effect: object = {}): Response =>
  json({
    in_effect: { sites: 100, storage_bytes: 5_000_000_000, ...effect },
    used: { sites: 3, storage_bytes: 1_250_000, ...used },
  });
const hosting = (more: object = {}): Response =>
  json({
    entry_bytes: 4096,
    site_limits: { bytes: 200_000_000, files: 5000, folders: 4000 },
    ...more,
  });
const usage = (bytes: number, files: number, folders: number): object => ({
  bytes,
  files,
  folders,
});
const site = (id: number, meta: object = {}): object => ({
  visibility: 'public',
  meta: {
    id,
    address: `site-${String(id)}.example.org`,
    state: 'published',
    usage: usage(1000, 2, 1),
    ...meta,
  },
});
const sites = (list: readonly unknown[], more: object = {}): Response =>
  json({ sites: list, ...more });

const SITE: OwnSite = {
  id: 1,
  address: 'site-1.example.org',
  state: 'published',
  blocked: false,
  files: { bytes: 1000, files: 2, folders: 1 },
  version: undefined,
};

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on(READ, signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('what counts', () => {
  it('is the content, and something for each file and folder', () => {
    expect(storageOf({ bytes: 0, files: 0, folders: 0 }, 4096)).toBe(0);
    expect(storageOf({ bytes: 5, files: 2, folders: 3 }, 10)).toBe(55);
    expect(storageOfSite(SITE, 10)).toBe(1030);
    const version = { bytes: 7, files: 1, folders: 0 };
    expect(storageOfSite({ ...SITE, version }, 10)).toBe(1047);
  });
});

describe('reading the whole', () => {
  const read = async (limit: Response | 'lost', options: Response | 'lost'): Promise<unknown> => {
    const [session] = store((server) => {
      server.on(LIMITS, limit);
      server.on(HOSTING, options);
    });
    return readWhole(session);
  };

  it('takes everything the page shows', async () => {
    await expect(read(limits(), hosting())).resolves.toEqual({
      sites: 3,
      mostSites: 100,
      bytes: 1_250_000,
      mostBytes: 5_000_000_000,
      site: { bytes: 200_000_000, files: 5000, folders: 4000 },
      entryBytes: 4096,
    });
  });

  it.each([
    ['no limits', 'lost' as const, hosting()],
    ['no options', limits(), 'lost' as const],
    ['limits without what applies', json({ used: {} }), hosting()],
    ['limits without what is used', json({ in_effect: {} }), hosting()],
    ['no number of sites', limits({ sites: '3' }), hosting()],
    ['no storage used', limits({ storage_bytes: null }), hosting()],
    ['no limit of sites', limits({}, { sites: '3' }), hosting()],
    ['no limit of the storage', limits({}, { storage_bytes: null }), hosting()],
    ['no size of an entry', limits(), hosting({ entry_bytes: '1' })],
    ['no limits of a site', limits(), hosting({ site_limits: undefined })],
    ['no bytes of a site', limits(), hosting({ site_limits: { files: 1, folders: 1 } })],
    ['no files of a site', limits(), hosting({ site_limits: { bytes: 1, folders: 1 } })],
    ['no folders of a site', limits(), hosting({ site_limits: { bytes: 1, files: 1 } })],
  ])('makes nothing up: %s', async (_name, limit, options) => {
    await expect(read(limit, options)).resolves.toBeUndefined();
  });
});

describe('reading the sites', () => {
  it('takes what the page shows, and goes on after a site', async () => {
    const [session, server] = store((fake) => {
      fake.on(
        SITES,
        sites([site(1), site(2, { state: 'draft', version: { usage: usage(7, 1, 0) } })], {
          next: 2,
          unreadable: [8, 9],
        }),
        sites([site(3, { version: null })], { next: null }),
      );
    });
    await expect(readSites(session)).resolves.toEqual({
      kind: 'read',
      items: [
        SITE,
        {
          ...SITE,
          id: 2,
          address: 'site-2.example.org',
          state: 'draft',
          blocked: false,
          version: { bytes: 7, files: 1, folders: 0 },
        },
      ],
      next: 2,
      unreadable: 2,
    });
    await expect(readSites(session, 2)).resolves.toEqual({
      kind: 'read',
      items: [{ ...SITE, id: 3, address: 'site-3.example.org' }],
      next: undefined,
      unreadable: 0,
    });
    expect(
      server.seen
        .filter(({ operation }) => operation === SITES)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['', '?after=2']);
  });

  it.each(['draft', 'published', 'expired', 'unpublished'] as const)(
    'knows a site that is %s',
    async (state) => {
      const [session] = store((server) => {
        server.on(SITES, sites([site(1, { state })]));
      });
      await expect(readSites(session)).resolves.toMatchObject({ items: [{ ...SITE, state }] });
    },
  );

  it.each([
    ['no list', json({})],
    ['no object', json([])],
    ['a site without facts', sites([{ visibility: 'public' }])],
    ['no number', sites([site(1, { id: '1' })])],
    ['no address', sites([site(1, { address: 1 })])],
    ['an unknown state', sites([site(1, { state: 'lost' })])],
    ['no usage', sites([site(1, { usage: null })])],
    ['a new version without usage', sites([site(1, { version: {} })])],
  ])('does not take half a list: %s', async (_name, answer) => {
    const [session] = store((server) => {
      server.on(SITES, answer);
    });
    await expect(readSites(session)).resolves.toEqual({ kind: 'unreachable' });
  });
});

describe('the page', () => {
  function start(prepare: (server: FakeServer) => void): Opened {
    return open('usage', (server) => {
      server.on(READ, signedIn());
      prepare(server);
    });
  }
  const value = (name: string): string | undefined =>
    screen.getByText(name, { selector: 'dt' }).nextElementSibling?.textContent.trim();
  const cells = (name: string): (string | null)[] =>
    within(screen.getByRole('row', { name: new RegExp(name) }))
      .getAllByRole('cell')
      .map((cell) => cell.textContent.trim());

  it('says what the account and each site use', async () => {
    start((server) => {
      server.on(LIMITS, limits());
      server.on(HOSTING, hosting());
      server.on(
        SITES,
        sites([
          site(1),
          site(2, { state: 'draft', usage: usage(0, 0, 0), version: { usage: usage(4, 1, 0) } }),
        ]),
      );
    });
    await screen.findByRole('heading', { level: 2, name: 'Your sites' });
    expect(value('Storage')).toBe('1.3 MB of 5 GB');
    expect(value('Sites')).toBe('3 of 100');
    expect(value('Each site')).toBe('Up to 200 MB, 5,000 files and 4,000 folders');
    expect(screen.getByText(/^Each file and each folder counts 4,096 bytes/)).toBeTruthy();
    expect(screen.queryByText(/more than your limits allow/)).toBeNull();
    expect(screen.queryByText(/cannot read/)).toBeNull();
    expect(screen.queryByText(/moderator/)).toBeNull();
    expect(cells('site-1')).toEqual(['Online', '1 kB, 2 files', 'None', '13.3 kB']);
    expect(cells('site-2')).toEqual(['Not published yet', 'None', '4 byte, 1 file', '4.1 kB']);
    expect(screen.queryByRole('button', { name: 'Next page' })).toBeNull();
    expect(screen.getByRole('link', { name: 'Back to your account' }).getAttribute('href')).toBe(
      '/account',
    );
  });

  it('says which site a moderator took down', async () => {
    start((server) => {
      server.on(LIMITS, limits());
      server.on(HOSTING, hosting());
      server.on(SITES, sites([site(1), site(2, { blocked_since: '2026-12-28T10:00:00Z' })]));
    });
    await screen.findByRole('heading', { level: 2, name: 'Your sites' });
    expect(cells('site-1')[0]).toBe('Online');
    expect(cells('site-2')[0]).toBe('Blocked');
    expect(
      screen.getByText(/^A moderator of this server took a site of yours down\./),
    ).toBeTruthy();
  });

  it.each([
    [{ sites: 101 }, true],
    [{ storage_bytes: 5_000_000_001 }, true],
    [{ sites: 100, storage_bytes: 5_000_000_000 }, false],
  ])('says when the account is above a limit: %j', async (used, over) => {
    start((server) => {
      server.on(LIMITS, limits(used));
      server.on(HOSTING, hosting());
      server.on(SITES, sites([], { unreadable: [4] }));
    });
    expect(await screen.findByText('You have no sites.')).toBeTruthy();
    expect(screen.getByText(/cannot read 1 site on this page/)).toBeTruthy();
    expect(screen.queryByText(/more than your limits allow/) !== null).toBe(over);
  });

  it('turns the pages', async () => {
    const { user, server } = start((fake) => {
      fake.on(LIMITS, limits(), limits(), limits());
      fake.on(HOSTING, hosting(), hosting(), hosting());
      fake.on(
        SITES,
        sites([site(1)], { next: 1 }),
        sites([site(2)]),
        sites([site(1)], { next: 1 }),
      );
    });
    await screen.findByText('site-1.example.org');
    const button = (name: string): HTMLButtonElement => screen.getByRole('button', { name });
    expect(button('Previous page').disabled).toBe(true);
    await press(user, 'Next page');
    await screen.findByText('site-2.example.org');
    const heading = screen.getByRole('heading', { level: 2, name: 'Your sites, page 2' });
    expect(document.activeElement).toBe(heading);
    expect(button('Next page').disabled).toBe(true);
    await press(user, 'Previous page');
    await screen.findByText('site-1.example.org');
    expect(screen.getByRole('heading', { level: 2, name: 'Your sites' })).toBeTruthy();
    expect(
      server.seen
        .filter(({ operation }) => operation === SITES)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['', '?after=1', '']);
  });

  it('asks for a sign-in', async () => {
    const { navigations } = open('usage', (server) => {
      server.on(READ, signedOut());
    });
    await vi.waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Fusage', { replace: true }]]);
    });
  });

  it.each([
    ['the session', undefined, limits(), sites([])],
    ['the limits', signedIn(), 'lost' as const, sites([])],
    ['the sites', signedIn(), limits(), 'lost' as const],
  ])('can be tried again without %s', async (_name, session, limit, list) => {
    const { user } = open('usage', (server) => {
      server.on(READ, session ?? 'lost', signedIn());
      server.on(LIMITS, ...(session === undefined ? [] : [limit]), limits());
      server.on(HOSTING, hosting(), hosting());
      server.on(SITES, ...(session === undefined ? [] : [list]), sites([]));
    });
    await screen.findByRole('button', { name: 'Load again' });
    await press(user, 'Load again');
    expect(await screen.findByText('You have no sites.')).toBeTruthy();
  });

  it('says when the account may not see it', async () => {
    start((server) => {
      server.on(LIMITS, limits());
      server.on(HOSTING, hosting());
      server.on(SITES, problem(403, 'forbidden'));
    });
    expect(
      (await screen.findByText(/^The server refused the request\./)).getAttribute('role'),
    ).toBe('alert');
    expect(screen.queryByRole('table')).toBeNull();
  });
});
