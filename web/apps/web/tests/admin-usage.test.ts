import { screen, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import type { OwnLimits } from '../src/admin/limits.ts';
import {
  hasOwnLimits,
  isOver,
  readDisk,
  readUsage,
  type AccountUsage,
} from '../src/admin/usage.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  json,
  ORIGIN,
  problem,
  profile,
  signedIn,
  type FakeServer,
} from './account-helpers.ts';
import { open, press, type Opened } from './account-page.ts';

// The admin page of what the accounts use (#50, ADR 0062).

const USAGE = 'GET /admin/usage';
const DISK = 'GET /admin/usage/disk';
const LIMITS = 'GET /admin/users/alice/limits';
const PUT = 'PUT /admin/users/alice/limits';

const NONE: OwnLimits = {
  sites: null,
  storage_megabytes: null,
  site_megabytes: null,
  site_files: null,
  site_folders: null,
};
const account = (login: string, used: object = {}, own: object = {}): object => ({
  ...NONE,
  ...own,
  meta: {
    login,
    etag: '"l1"',
    in_effect: {
      sites: 100,
      storage_bytes: 5_000_000_000,
      site_bytes: 200_000_000,
      site_files: 5000,
      site_folders: 5000,
    },
    used: { sites: 3, storage_bytes: 1_250_000, ...used },
  },
});
const list = (accounts: readonly unknown[], next?: string): Response =>
  json({ accounts, ...(next === undefined ? {} : { next }) });
const disk = (more: object = {}): Response =>
  json({
    hosting: true,
    free_bytes: 80_000_000_000,
    reserve_bytes: 1_000_000_000,
    reserve_files: 61_035,
    nearly_full: false,
    ...more,
  });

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
  vi.restoreAllMocks();
});

const ALICE: AccountUsage = {
  login: 'alice',
  limits: {
    own: NONE,
    now: {
      sites: 100,
      storage_megabytes: 5000,
      site_megabytes: 200,
      site_files: 5000,
      site_folders: 5000,
    },
    sites: 3,
    bytes: 1_250_000,
    etag: '"l1"',
  },
};

describe('reading', () => {
  it('takes a page of the accounts, and goes on after one', async () => {
    const [session, server] = store((fake) => {
      fake.on(USAGE, list([account('alice')], '1250000-alice'), json({ accounts: [], next: null }));
    });
    await expect(readUsage(session)).resolves.toEqual({
      kind: 'read',
      items: [ALICE],
      next: '1250000-alice',
    });
    await expect(readUsage(session, '1250000-alice')).resolves.toEqual({
      kind: 'read',
      items: [],
      next: undefined,
    });
    expect(
      server.seen
        .filter(({ operation }) => operation === USAGE)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['', '?after=1250000-alice']);
  });

  it.each([
    ['no list', json({}), 'unreachable'],
    ['no object', json([]), 'unreachable'],
    ['an entry without limits', list([{ ...NONE, meta: { login: 'alice' } }]), 'unreachable'],
    ['an entry without facts', list([NONE]), 'unreachable'],
    ['an entry without a name', list([account(null as unknown as string)]), 'unreachable'],
    ['a refusal', problem(403, 'forbidden'), 'forbidden'],
    ['no answer', 'lost' as const, 'unreachable'],
  ])('takes no half list: %s', async (_name, answer, kind) => {
    const [session] = store((server) => {
      server.on(USAGE, answer);
    });
    await expect(readUsage(session)).resolves.toEqual({ kind });
  });

  it('knows who has limits of its own, and who is above one', () => {
    expect(hasOwnLimits(ALICE)).toBe(false);
    const { limits } = ALICE;
    expect(
      hasOwnLimits({ ...ALICE, limits: { ...limits, own: { ...NONE, site_folders: 1 } } }),
    ).toBe(true);
    const over = (more: object): boolean => isOver({ ...ALICE, limits: { ...limits, ...more } });
    expect(over({ sites: 100, bytes: 5_000_000_000 })).toBe(false);
    expect(over({ sites: 101 })).toBe(true);
    expect(over({ bytes: 5_000_000_001 })).toBe(true);
  });

  it.each([
    [
      'all of it',
      disk(),
      { hosting: true, free: 80_000_000_000, reserve: 1_000_000_000, full: false },
    ],
    [
      'no free space',
      disk({ free_bytes: null, nearly_full: true }),
      { hosting: true, free: undefined, reserve: 1_000_000_000, full: true },
    ],
    ['nothing', 'lost' as const, undefined],
    ['a list', json([]), undefined],
    ['no word on hosting', disk({ hosting: 1 }), undefined],
    ['no reserve', disk({ reserve_bytes: null }), undefined],
    ['no word on the room', disk({ nearly_full: null }), undefined],
  ])('takes the disk: %s', async (_name, answer, expected) => {
    const [session] = store((server) => {
      server.on(DISK, answer);
    });
    await expect(readDisk(session)).resolves.toEqual(expected);
  });
});

describe('the page', () => {
  function start(prepare: (server: FakeServer) => void): Opened {
    return open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        prepare(server);
      },
      '',
      'usage',
    );
  }
  const cells = (login: string): string[] =>
    within(screen.getByRole('row', { name: new RegExp(login) }))
      .getAllByRole('cell')
      .map((cell) => cell.textContent.trim());

  it('says who uses how much', async () => {
    start((server) => {
      server.on(
        USAGE,
        list([
          account('alice'),
          account('deploy', { sites: 101, storage_bytes: 0 }, { site_files: 7 }),
        ]),
      );
      server.on(DISK, disk());
    });
    await screen.findByRole('heading', { level: 2, name: 'Accounts by storage' });
    expect(cells('alice')).toEqual(['1.3 MB of 5 GB', '3 of 100', 'As every account', 'Limits']);
    expect(cells('deploy')).toEqual([
      '0 byte of 5 GB',
      '101 of 100',
      'Its own, above a limit',
      'Limits',
    ]);
    expect(
      screen.getByText('80 GB are free on the disk with the sites. Uploads leave 1 GB of it free.'),
    ).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Next page' })).toBeNull();
  });

  it.each([
    [disk({ hosting: false }), 'This instance hosts no sites.'],
    [disk({ free_bytes: null }), 'The server cannot say how much room the disk has.'],
    ['lost' as const, 'The server cannot say how much room the disk has.'],
    [
      disk({ reserve_bytes: 0 }),
      '80 GB are free on the disk with the sites. Uploads can fill it, because no reserve is set.',
    ],
    [
      disk({ free_bytes: 5_000_000, nearly_full: true }),
      '5 MB are free on the disk with the sites. That is too little: uploads are refused until the reserve of 1 GB is free again. Publishing and deleting still work.',
    ],
  ])('says what the disk has: %#', async (answer, text) => {
    start((server) => {
      server.on(USAGE, list([]));
      server.on(DISK, answer);
    });
    expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.getByText('There are no accounts.')).toBeTruthy();
  });

  it('turns the pages', async () => {
    const { user } = start((server) => {
      server.on(USAGE, list([account('alice')], '1-alice'), list([account('bob')]), list([]));
      server.on(DISK, disk(), disk(), disk());
    });
    await screen.findByRole('row', { name: /alice/ });
    const button = (name: string): HTMLButtonElement => screen.getByRole('button', { name });
    expect(button('Previous page').disabled).toBe(true);
    await press(user, 'Next page');
    await screen.findByRole('row', { name: /bob/ });
    const heading = screen.getByRole('heading', { level: 2, name: 'Accounts by storage, page 2' });
    expect(document.activeElement).toBe(heading);
    expect(button('Next page').disabled).toBe(true);
    await press(user, 'Previous page');
    expect(await screen.findByText('There are no accounts.')).toBeTruthy();
  });

  it('changes the limits of an account, and shows the numbers after it', async () => {
    const { user, server } = start((fake) => {
      fake.on(
        USAGE,
        list([account('alice')]),
        list([account('alice', {}, { storage_megabytes: 9 })]),
      );
      fake.on(DISK, disk(), disk());
      fake.on(LIMITS, json(account('alice')));
      fake.on(
        PUT,
        json({
          result: 'updated',
          dry_run: false,
          diff: [],
          resource: account('alice', {}, { storage_megabytes: 9 }),
        }),
      );
    });
    await screen.findByRole('row', { name: /alice/ });
    await press(user, 'Limits of alice');
    const field = await screen.findByLabelText('Storage in megabytes');
    await user.type(field, '9');
    await press(user, 'Save limits');
    const heading = await screen.findByRole('heading', { level: 2, name: 'Accounts by storage' });
    await vi.waitFor(() => {
      expect(document.activeElement).toBe(heading);
    });
    expect(cells('alice')[2]).toBe('Its own');
    expect(screen.getByText('The limits of alice are saved.')).toBeTruthy();
    const body = server.seen.find(({ operation }) => operation === PUT)?.body ?? '';
    expect(JSON.parse(body)).toEqual({ ...NONE, storage_megabytes: 9 });
  });

  it('says when an account has gone meanwhile', async () => {
    const { user } = start((server) => {
      server.on(USAGE, list([account('alice')]), list([]));
      server.on(DISK, disk(), disk());
      server.on(LIMITS, problem(404, 'not-found'));
    });
    await screen.findByRole('row', { name: /alice/ });
    await press(user, 'Limits of alice');
    expect(await screen.findByText('There are no accounts.')).toBeTruthy();
  });
});
