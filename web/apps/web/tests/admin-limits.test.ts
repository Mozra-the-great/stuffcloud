import { screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { toast } from '@mozra-the-great/kern';
import { readSiteLimit } from '../src/account/offers.ts';
import { SessionStore } from '../src/account/session.ts';
import { putLimits, readLimits, sitesTyped, type AccountLimits } from '../src/admin/limits.ts';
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

// The limits of one account (SF53, ADR 0047 addendum): the resource, the step on both pages, the own account.

const GET = 'GET /admin/users/bob/limits';
const PUT = 'PUT /admin/users/bob/limits';
const LIMITS: AccountLimits = { sites: null, most: 100, used: 3, etag: '"l1"' };

const document_ = (sites: unknown = null, most: unknown = 100, used: unknown = 3): object => ({
  sites,
  meta: { login: 'bob', etag: '"l1"', in_effect: { sites: most }, used: { sites: used } },
});
const written = (sites: number | null): Response =>
  json({ result: 'updated', dry_run: false, diff: [], resource: document_(sites, sites ?? 100) });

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
    [document_(0, 0), { ...LIMITS, sites: 0, most: 0 }],
  ])('is read: %j', async (body, limits) => {
    const [session] = store((server) => {
      server.on(GET, json(body));
    });
    await expect(readLimits(session, 'bob')).resolves.toEqual({ kind: 'read', limits });
  });

  it.each([
    ['no such account', problem(404, 'not-found'), 'gone'],
    ['no answer', 'lost' as const, 'unreachable'],
    ['no meta', json({ sites: 3 }), 'unreachable'],
    ['a list', json([]), 'unreachable'],
    ['a limit that is no number', json(document_('3')), 'unreachable'],
    ['no limit in effect', json(document_(3, '3')), 'unreachable'],
    ['no used number', json(document_(3, 3, null)), 'unreachable'],
    [
      'no version',
      json({ sites: null, meta: { in_effect: { sites: 1 }, used: { sites: 1 } } }),
      'unreachable',
    ],
    [
      'nothing in effect',
      json({ sites: 1, meta: { etag: '"a"', used: { sites: 1 } } }),
      'unreachable',
    ],
    [
      'nothing used',
      json({ sites: 1, meta: { etag: '"a"', in_effect: { sites: 1 } } }),
      'unreachable',
    ],
  ])('is not made up from %s', async (_name, answer, kind) => {
    const [session] = store((server) => {
      server.on(GET, answer);
    });
    await expect(readLimits(session, 'bob')).resolves.toEqual({ kind });
  });

  it('is written from the version that was seen', async () => {
    const [session, server] = store((fake) => {
      fake.on(PUT, written(5), problem(412, 'precondition-failed'), json([]));
    });
    await expect(putLimits(session, 'bob', 5, LIMITS)).resolves.toEqual({
      kind: 'read',
      limits: { ...LIMITS, sites: 5, most: 5 },
    });
    await expect(putLimits(session, 'bob', null, LIMITS)).resolves.toEqual({ kind: 'changed' });
    await expect(putLimits(session, 'bob', 1, LIMITS)).resolves.toEqual({ kind: 'unreachable' });
    expect(
      server.seen
        .filter(({ operation }) => operation === PUT)
        .map(({ based, body }) => [based, body]),
    ).toEqual([
      ['"l1"', '{"sites":5}'],
      ['"l1"', '{"sites":null}'],
      ['"l1"', '{"sites":1}'],
    ]);
  });

  it('takes 0 to 100000', () => {
    expect(['0', ' 7 ', '100000'].map(sitesTyped)).toEqual([0, 7, 100_000]);
    expect(['', '-1', '1.5', '100001', 'ten'].map(sitesTyped)).toEqual(
      Array.from({ length: 5 }, () => undefined),
    );
  });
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

  it('gives a number of its own, and takes it away again', async () => {
    const opened = await start((server) => {
      server.on(GET, json(document_()), json(document_(5, 5, 7)));
      server.on(PUT, written(5), written(null));
    });
    const { user } = opened;
    await press(user, 'Limits of bob');
    const heading = await screen.findByRole('heading', { level: 2, name: 'Limits of bob' });
    expect(document.activeElement).toBe(heading);
    expect(screen.getByText(/uses 3 of 100 sites\./)).toBeTruthy();
    expect(screen.queryByLabelText('Number of sites')).toBeNull();
    await user.click(screen.getByRole('radio', { name: /A number of its own/ }));
    const field = screen.getByLabelText<HTMLInputElement>('Number of sites');
    expect(field.value).toBe('100');
    await user.clear(field);
    await user.type(field, '100001');
    await press(user, 'Save limits');
    expect(screen.getByText('Enter a whole number from 0 to 100,000.')).toBeTruthy();
    expect(document.activeElement).toBe(field);
    expect(bodies(opened)).toEqual([]);
    await user.clear(field);
    expect(screen.queryByText('Enter a whole number from 0 to 100,000.')).toBeNull();
    await user.type(field, '5');
    await press(user, 'Save limits');
    await backAtTheList();
    expect(said()).toBe('bob can have 5 sites.');

    await press(user, 'Limits of bob');
    expect(await screen.findByText(/uses 7 of 5 sites\./)).toBeTruthy();
    expect(screen.getByLabelText<HTMLInputElement>('Number of sites').value).toBe('5');
    await user.click(screen.getByRole('radio', { name: /As many as every account/ }));
    await press(user, 'Save limits');
    await backAtTheList();
    expect(said()).toBe('bob can have as many sites as every account.');
    expect(bodies(opened)).toEqual(['{"sites":5}', '{"sites":null}']);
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
    ['done', json(document_(5, 5)), 'bob can have 5 sites.', ''],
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
    await user.click(await screen.findByRole('radio', { name: /A number of its own/ }));
    const field = screen.getByLabelText('Number of sites');
    await user.clear(field);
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
