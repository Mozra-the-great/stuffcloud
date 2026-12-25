import { screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { toast } from '@mozra-the-great/kern';
import { amountText } from '../src/account/amount.ts';
import { readSiteLimit } from '../src/account/offers.ts';
import { SessionStore } from '../src/account/session.ts';
import { QUOTAS } from '../src/admin/groups.ts';
import {
  draftOf,
  LIMITS as FIELDS,
  ownLimits,
  putLimits,
  readLimits,
  sameLimits,
  wrongLimits,
  type AccountLimits,
  type Limit,
  type OwnLimits,
} from '../src/admin/limits.ts';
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
import { alertText, open, press, type Opened } from './account-page.ts';
import { must } from './app-helpers.ts';

// The limits of one account (SF53, ADR 0053): the resource, the step on both pages, the own account.

const GET = 'GET /admin/users/bob/limits';
const PUT = 'PUT /admin/users/bob/limits';
const NONE: OwnLimits = {
  sites: null,
  storage_megabytes: null,
  site_megabytes: null,
  site_files: null,
  site_folders: null,
};
const NOW = {
  sites: 100,
  storage_megabytes: 5000,
  site_megabytes: 200,
  site_files: 5000,
  site_folders: 4000,
};
const EFFECT = {
  sites: 100,
  storage_bytes: 5_000_000_000,
  site_bytes: 200_000_000,
  site_files: 5000,
  site_folders: 4000,
};
const USED = { sites: 3, storage_bytes: 1_500_000 };
const LIMITS: AccountLimits = { own: NONE, now: NOW, sites: 3, bytes: 1_500_000, etag: '"l1"' };

const document_ = (own: object = {}, effect: object = {}, used: object = {}): object => ({
  ...NONE,
  ...own,
  meta: {
    login: 'bob',
    etag: '"l1"',
    in_effect: { ...EFFECT, ...effect },
    used: { ...USED, ...used },
  },
});
const written = (own: object = {}, effect: object = {}): Response =>
  json({ result: 'updated', dry_run: false, diff: [], resource: document_(own, effect) });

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
});

describe('the resource', () => {
  it.each([
    [document_(), LIMITS],
    [
      document_(
        { sites: 0, storage_megabytes: 7, site_files: 8 },
        { sites: 0, storage_bytes: 7_000_000, site_files: 8 },
        { sites: 0, storage_bytes: 0 },
      ),
      {
        ...LIMITS,
        own: { ...NONE, sites: 0, storage_megabytes: 7, site_files: 8 },
        now: { ...NOW, sites: 0, storage_megabytes: 7, site_files: 8 },
        sites: 0,
        bytes: 0,
      },
    ],
  ])('is read: %#', async (body, limits) => {
    const [session] = store((server) => {
      server.on(GET, json(body));
    });
    await expect(readLimits(session, 'bob')).resolves.toEqual({ kind: 'read', limits });
  });

  const meta = { etag: '"a"', in_effect: EFFECT, used: USED };
  it.each([
    ['no such account', problem(404, 'not-found'), 'gone'],
    ['no answer', 'lost' as const, 'unreachable'],
    ['no meta', json(NONE), 'unreachable'],
    ['a list', json([]), 'unreachable'],
    ['no version', json({ ...NONE, meta: { ...meta, etag: 1 } }), 'unreachable'],
    ['nothing in effect', json({ ...NONE, meta: { ...meta, in_effect: null } }), 'unreachable'],
    ['nothing used', json({ ...NONE, meta: { ...meta, used: null } }), 'unreachable'],
    ['no number of sites', json(document_({}, {}, { sites: '3' })), 'unreachable'],
    ['no number of bytes', json(document_({}, {}, { storage_bytes: '3' })), 'unreachable'],
    ...FIELDS.map(({ name }): [string, Response, string] => [
      `${name} that is no number`,
      json(document_({ [name]: '3' })),
      'unreachable',
    ]),
    ...Object.keys(EFFECT).map((name): [string, Response, string] => [
      `no ${name} in effect`,
      json(document_({}, { [name]: '3' })),
      'unreachable',
    ]),
  ])('is not made up from %s', async (_name, answer, kind) => {
    const [session] = store((server) => {
      server.on(GET, answer);
    });
    await expect(readLimits(session, 'bob')).resolves.toEqual({ kind });
  });

  it('is written from the version that was seen', async () => {
    const five = { ...NONE, sites: 5 };
    const [session, server] = store((fake) => {
      fake.on(
        PUT,
        written({ sites: 5 }, { sites: 5 }),
        problem(412, 'precondition-failed'),
        json([]),
      );
    });
    await expect(putLimits(session, 'bob', five, LIMITS)).resolves.toEqual({
      kind: 'read',
      limits: { ...LIMITS, own: five, now: { ...NOW, sites: 5 } },
    });
    await expect(putLimits(session, 'bob', NONE, LIMITS)).resolves.toEqual({ kind: 'changed' });
    await expect(putLimits(session, 'bob', NONE, LIMITS)).resolves.toEqual({
      kind: 'unreachable',
    });
    expect(
      server.seen
        .filter(({ operation }) => operation === PUT)
        .map(({ based, body }) => [based, JSON.parse(body) as unknown]),
    ).toEqual([
      ['"l1"', five],
      ['"l1"', NONE],
      ['"l1"', NONE],
    ]);
  });
});

describe('what is typed', () => {
  const empty = draftOf(LIMITS);

  it('is empty where the account has no number of its own', () => {
    expect(empty).toEqual({
      sites: '',
      storage_megabytes: '',
      site_megabytes: '',
      site_files: '',
      site_folders: '',
    });
    expect(draftOf({ ...LIMITS, own: { ...NONE, sites: 0, site_files: 7 } })).toEqual({
      ...empty,
      sites: '0',
      site_files: '7',
    });
  });

  it.each<[Limit, number, number]>([
    ['sites', 0, 100_000],
    ['storage_megabytes', 0, 100_000_000],
    ['site_megabytes', 1, 100_000],
    ['site_files', 1, 100_000],
    ['site_folders', 1, 100_000],
  ])('has a range: %s from %d to %d', (name, min, max) => {
    const wrong = (text: string): string | undefined =>
      wrongLimits({ ...empty, [name]: text })[name]?.();
    for (const good of ['', '  ', String(min), ` ${String(max)} `]) {
      expect(wrong(good), good).toBeUndefined();
      expect(Object.keys(wrongLimits({ ...empty, [name]: good }))).toEqual([]);
    }
    for (const bad of [String(min - 1), String(max + 1), '1.5', 'ten']) {
      expect(wrong(bad), bad).toBe(
        `Enter a whole number from ${String(min)} to ${i18n.number(max)}, or nothing.`,
      );
    }
  });

  it('has the largest numbers of the instance', () => {
    expect(FIELDS.map(({ max }) => max)).toEqual(QUOTAS.map(({ max }) => max));
  });

  it('becomes the limits', () => {
    expect(ownLimits(empty)).toEqual(NONE);
    expect(ownLimits({ ...empty, sites: ' 0 ', site_folders: '9', site_files: ' ' })).toEqual({
      ...NONE,
      sites: 0,
      site_folders: 9,
    });
  });

  it('is compared in every number', () => {
    expect(sameLimits(NONE, { ...NONE })).toBe(true);
    for (const { name } of FIELDS) {
      expect(sameLimits(NONE, { ...NONE, [name]: 1 }), name).toBe(false);
    }
  });
});

it.each([
  [0, '0 byte'],
  [999, '999 byte'],
  [1_000, '1 kB'],
  [999_999, '1,000 kB'],
  [1_000_000, '1 MB'],
  [1_250_000, '1.3 MB'],
  [1_000_000_000, '1 GB'],
  [5_000_000_000, '5 GB'],
  [1_000_000_000_000, '1 TB'],
])('%d bytes are %s', (bytes, text) => {
  expect(amountText(bytes)).toBe(text);
});

describe('what the owner sees', () => {
  it.each([
    [
      { in_effect: { sites: 5 }, used: { sites: 7 } },
      { used: 7, most: 5 },
    ],
    [{ in_effect: { sites: 5 }, used: { sites: '7' } }, undefined],
    [{ in_effect: { sites: null }, used: { sites: 7 } }, undefined],
    [{ in_effect: { sites: 5 } }, undefined],
    [{ used: { sites: 5 } }, undefined],
    [[], undefined],
  ])('%j', async (body, expected) => {
    const [session] = store((server) => {
      server.on('GET /account/limits', json(body));
    });
    await expect(readSiteLimit(session)).resolves.toEqual(expected);
  });

  it('is on the account page', async () => {
    open('account', (server) => {
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile());
      server.on('GET /account/limits', json({ in_effect: { sites: 1200 }, used: { sites: 7 } }));
    });
    const term = await screen.findByText('Sites');
    expect(must(term.nextElementSibling).textContent.trim()).toBe('7 of 1,200');
  });

  it('is left out when the server does not say it', async () => {
    open('account', (server) => {
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile());
    });
    await screen.findByText('Account created');
    expect(screen.queryByText('Sites')).toBeNull();
  });
});

const PEOPLE = json({
  users: ['alice', 'bob'].map((login, id) => ({
    role: 'admin',
    state: 'active',
    meta: { id, login, etag: '"v1"', created_at: '2026-12-20T12:00:00Z', second_factor: false },
  })),
});
const PROGRAMS = json({
  service_accounts: [
    {
      role: 'user',
      meta: { id: 7, login: 'bob', etag: '"v1"', created_at: '2026-12-20T12:00:00Z' },
    },
  ],
});

describe.each([
  ['users', 'GET /admin/users', PEOPLE, 'Accounts'],
  ['service-accounts', 'GET /admin/service-accounts', PROGRAMS, 'Service accounts'],
])('the step on the page %s', (page, list, entries, title) => {
  async function start(prepare: (server: FakeServer) => void): Promise<Opened> {
    const opened = open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on(list, entries);
        prepare(server);
      },
      '',
      page,
    );
    await screen.findByRole('button', { name: 'Limits of bob' });
    return opened;
  }
  const said = (): string =>
    must(document.querySelector('main .k-status-message[role="status"]')).textContent.trim();
  const backAtTheList = (): Promise<void> =>
    waitFor(() => {
      expect(screen.getByRole('heading', { level: 2, name: title })).toBe(document.activeElement);
    });
  const bodies = ({ server }: Opened): string[] =>
    server.seen.filter(({ operation }) => operation === PUT).map(({ body }) => body);

  it('gives numbers of its own, and takes them away again', async () => {
    const opened = await start((server) => {
      server.on(
        GET,
        json(document_()),
        json(document_({ sites: 5 }, { sites: 5 }, { sites: 7, storage_bytes: 6_000_000_000 })),
      );
      server.on(PUT, written({ sites: 5 }, { sites: 5 }), written());
    });
    const { user } = opened;
    await press(user, 'Limits of bob');
    const heading = await screen.findByRole('heading', { level: 2, name: 'Limits of bob' });
    expect(document.activeElement).toBe(heading);
    expect(screen.getByText(/uses 3 of 100 sites\..* take 1\.5 MB of 5 GB\./)).toBeTruthy();
    const field = screen.getByLabelText<HTMLInputElement>('Number of sites');
    expect(field.value).toBe('');
    expect(
      screen.getByText('From 0 to 100,000. Empty: as for every account, now 100.'),
    ).toBeTruthy();
    expect(
      screen.getByText('From 1 to 100,000. Empty: as for every account, now 4,000.'),
    ).toBeTruthy();
    await user.type(field, '5');
    const folders = screen.getByLabelText('Folders per site');
    await user.type(folders, '0');
    await press(user, 'Save limits');
    const wrong = 'Enter a whole number from 1 to 100,000, or nothing.';
    expect(screen.getByText(wrong)).toBeTruthy();
    expect(document.activeElement).toBe(folders);
    expect(bodies(opened)).toEqual([]);
    await user.clear(folders);
    expect(screen.queryByText(wrong)).toBeNull();
    await press(user, 'Save limits');
    await backAtTheList();
    expect(said()).toBe('The limits of bob are saved.');

    await press(user, 'Limits of bob');
    expect(await screen.findByText(/uses 7 of 5 sites\..* take 6 GB of 5 GB\./)).toBeTruthy();
    const again = screen.getByLabelText<HTMLInputElement>('Number of sites');
    expect(again.value).toBe('5');
    expect(screen.getByText('From 0 to 100,000. Empty: as for every account.')).toBeTruthy();
    await user.clear(again);
    await press(user, 'Save limits');
    await backAtTheList();
    expect(bodies(opened).map((body) => JSON.parse(body) as unknown)).toEqual([
      { ...NONE, sites: 5 },
      NONE,
    ]);
  });

  it('has a field with its label for each number, in the order of the form', async () => {
    const opened = await start((server) => {
      server.on(GET, json(document_()));
      server.on(PUT, written());
    });
    const { user } = opened;
    await press(user, 'Limits of bob');
    await screen.findByRole('heading', { level: 2, name: 'Limits of bob' });
    const labels = [
      'Number of sites',
      'Storage in megabytes',
      'Size of a site in megabytes',
      'Files per site',
      'Folders per site',
    ];
    const fields = labels.map((name) => screen.getByRole<HTMLInputElement>('textbox', { name }));
    expect(screen.getAllByRole('textbox')).toEqual(fields);
    for (const [index, field] of fields.entries()) {
      await user.type(field, String(index + 1));
    }
    await press(user, 'Save limits');
    await backAtTheList();
    expect(bodies(opened).map((body) => JSON.parse(body) as unknown)).toEqual([
      { sites: 1, storage_megabytes: 2, site_megabytes: 3, site_files: 4, site_folders: 5 },
    ]);
  });

  it('can be left without a change', async () => {
    const opened = await start((server) => {
      server.on(GET, json(document_()));
    });
    await press(opened.user, 'Limits of bob');
    await screen.findByRole('heading', { level: 2, name: 'Limits of bob' });
    await press(opened.user, 'Cancel');
    await backAtTheList();
    expect([said(), alertText(), bodies(opened).length]).toEqual(['', '', 0]);
  });

  it('says why there is nothing to change', async () => {
    const { user } = await start((server) => {
      server.on(GET, problem(404, 'not-found'));
    });
    await press(user, 'Limits of bob');
    await waitFor(() => {
      expect(alertText()).toBe('It is not there any more. The list is up to date again.');
    });
  });

  it('says that somebody else was faster', async () => {
    const { user } = await start((server) => {
      server.on(GET, json(document_()));
      server.on(PUT, problem(412, 'precondition-failed'));
    });
    await press(user, 'Limits of bob');
    await press(user, 'Save limits');
    await backAtTheList();
    expect(alertText()).not.toBe('');
    expect(said()).toBe('');
  });

  it.each([
    ['done', json(document_({ sites: 5 }, { sites: 5 })), 'The limits of bob are saved.', ''],
    [
      'not done',
      json(document_()),
      '',
      'The server did not answer, and nothing has changed so far. Try again.',
    ],
    ['unknown', 'lost' as const, '', undefined],
  ])('asks again when the answer is lost: %s', async (_name, now, result, notice) => {
    const { user } = await start((server) => {
      server.on(GET, json(document_()), now);
      server.on(PUT, 'lost');
    });
    await press(user, 'Limits of bob');
    const field = await screen.findByLabelText('Number of sites');
    await user.type(field, '5');
    await press(user, 'Save limits');
    await backAtTheList();
    expect(said()).toBe(result);
    if (notice === undefined) {
      expect(alertText()).not.toBe('');
    } else {
      expect(alertText()).toBe(notice);
    }
  });
});

it('an admin finds the own limits too', async () => {
  open(
    'admin',
    (server) => {
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile({ role: 'admin' }));
      server.on('GET /admin/users', PEOPLE);
    },
    '',
    'users',
  );
  const own = must((await screen.findByText(/^Your account\./)).closest('tr'));
  expect(
    within(own)
      .getAllByRole('button')
      .map((one) => one.textContent.trim()),
  ).toEqual(['Limits']);
});
