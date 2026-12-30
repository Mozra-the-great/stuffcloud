import { readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fireEvent, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import { actorText } from '../src/admin/actor.ts';
import {
  ACTION_TEXTS,
  actionText,
  categoryText,
  choices,
  ENOUGH,
  findAccount,
  isFilterText,
  KIND_TEXTS,
  kindText,
  lookFor,
  namedFilters,
  NO_AUDIT_FILTER,
  NO_TRAIL,
  objectText,
  timeIn,
  whoText,
  type AuditRow,
  type Trail,
} from '../src/admin/audit.ts';
import { filtersText } from '../src/admin/filters.ts';
import { AREAS } from '../src/account/tokens/tokens.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  json,
  later,
  ORIGIN,
  problem,
  profile,
  signedIn,
  signedOut,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';

// The audit log in the admin area (#39, ADR 0035).

const LOG = 'GET /admin/audit';
const AT = '2026-12-20T12:00:00Z';
const GONE = problem(404, 'not-found');

const entry = (id: number, more: Readonly<Record<string, unknown>> = {}): object => ({
  id,
  at: AT,
  actor: 'user:7/session',
  action: 'updated',
  kind: 'settings',
  key: 'smtp',
  category: 'resource',
  ...more,
});
const ROW: AuditRow = {
  id: 1,
  at: new Date(AT),
  actor: 'user:7/session',
  action: 'updated',
  kind: 'settings',
  key: 'smtp',
  category: 'resource',
  before: undefined,
  after: undefined,
};
const log = (entries: readonly object[], next?: number): Response =>
  json({ entries, ...(next === undefined ? {} : { next }) });
const many = (count: number, from: number): object[] =>
  Array.from({ length: count }, (_, at) => entry(from - at));

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on('GET /auth/session', signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

/** What the log was asked for so far. */
const asked = (server: FakeServer): string[] =>
  server.seen
    .filter(({ operation }) => operation === LOG)
    .map(({ url }) => decodeURIComponent(new URL(url).search));

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('looking for rows', () => {
  const look = (
    server: (fake: FakeServer) => void,
    filter = NO_AUDIT_FILTER,
    trail: Trail = NO_TRAIL,
    step: (found: Trail) => boolean = () => true,
  ): [Promise<{ trail: Trail; refusal: unknown }>, FakeServer] => {
    const [session, fake] = store(server);
    return [lookFor(session, filter, trail, step), fake];
  };

  it('takes every part of a row', async () => {
    const [found] = look((server) => {
      server.on(
        LOG,
        log([
          entry(2, { action: 'user.role_changed', before: 'user', after: 'admin' }),
          { ...entry(1), actor: null },
        ]),
      );
    });
    await expect(found).resolves.toEqual({
      trail: {
        rows: [
          { ...ROW, id: 2, action: 'user.role_changed', before: 'user', after: 'admin' },
          { ...ROW, actor: undefined },
        ],
        next: undefined,
      },
      refusal: undefined,
    });
  });

  it('has no filter to begin with', () => {
    expect(NO_AUDIT_FILTER).toStrictEqual({
      actor: '',
      action: '',
      kind: '',
      key: '',
      category: '',
      from: undefined,
      until: undefined,
    });
  });

  it('asks only for what the filter says', async () => {
    const [plain, server] = look((fake) => {
      fake.on(LOG, log([]));
    });
    await plain;
    expect(asked(server)).toEqual(['']);
    const [all, other] = look(
      (fake) => {
        fake.on(LOG, log([]));
      },
      {
        actor: 'user:7',
        action: 'updated',
        kind: 'settings',
        key: 'smtp',
        category: 'resource',
        from: new Date('2026-12-01T00:00:00.500Z'),
        until: new Date('2026-12-02T00:00:00Z'),
      },
      { rows: [], next: 9 },
    );
    await all;
    expect(asked(other)).toEqual([
      '?actor=user:7&action=updated&kind=settings&key=smtp&category=resource&from=2026-12-01T00:00:00Z&until=2026-12-02T00:00:00Z&after=9',
    ]);
  });

  it('goes on behind short and empty pages until there are enough', async () => {
    const steps: number[][] = [];
    const [found, server] = look(
      (fake) => {
        fake.on(LOG, log([], 900), log(many(ENOUGH - 1, 800), 700), log([entry(5)], 4), log([]));
      },
      NO_AUDIT_FILTER,
      { rows: [ROW], next: 1000 },
      ({ rows, next }) => {
        steps.push([rows.length, next ?? 0]);
        return true;
      },
    );
    const { trail, refusal } = await found;
    expect([trail.rows.length, trail.next, refusal]).toEqual([ENOUGH + 1, 4, undefined]);
    expect(trail.rows[0]).toBe(ROW);
    expect(asked(server)).toEqual(['?after=1000', '?after=900', '?after=700']);
    expect(steps).toEqual([
      [1, 900],
      [ENOUGH, 700],
    ]);
  });

  it('ends where the log ends, and where the visitor stops', async () => {
    const [end] = look((fake) => {
      fake.on(LOG, log([], 9), json({ entries: [entry(1)], next: null }));
    });
    await expect(end).resolves.toMatchObject({ trail: { rows: [ROW], next: undefined } });
    const [stopped, server] = look(
      (fake) => {
        fake.on(LOG, log([], 9));
      },
      NO_AUDIT_FILTER,
      NO_TRAIL,
      () => false,
    );
    await expect(stopped).resolves.toEqual({ trail: { rows: [], next: 9 }, refusal: undefined });
    expect(asked(server)).toHaveLength(1);
  });

  it('keeps what it has found when a request fails', async () => {
    const [found] = look((fake) => {
      fake.on(LOG, log([entry(1)], 1), 'lost');
    });
    await expect(found).resolves.toEqual({
      trail: { rows: [ROW], next: 1 },
      refusal: { kind: 'unreachable' },
    });
  });

  it.each([
    ['no number', entry(1, { id: '1' })],
    ['no time', entry(1, { at: 'soon' })],
    ['no action', entry(1, { action: 7 })],
    ['no kind', entry(1, { kind: null })],
    ['no key', entry(1, { key: 7 })],
    ['no category', entry(1, { category: 7 })],
  ])('does not show rows of which one has %s', async (_name, bad) => {
    const [found] = look((fake) => {
      fake.on(LOG, log([entry(2), bad]));
    });
    await expect(found).resolves.toEqual({ trail: NO_TRAIL, refusal: { kind: 'unreachable' } });
  });

  it('says why there is nothing', async () => {
    for (const [answer, kind] of [
      [problem(403, 'forbidden'), 'forbidden'],
      [problem(401, 'unauthenticated'), 'signed-out'],
      [problem(400, 'x'), 'refused'],
      [json('hello'), 'unreachable'],
    ] as const) {
      const [found] = look((fake) => {
        fake.on(LOG, answer);
      });
      await expect(found).resolves.toEqual({ trail: NO_TRAIL, refusal: { kind } });
    }
  });
});

describe('the number of an account', () => {
  const find = async (person: Response | 'lost', service: Response = GONE): Promise<unknown> => {
    const [session] = store((server) => {
      server.on('GET /admin/users/bob', person);
      server.on('GET /admin/service-accounts/bob', service);
    });
    return findAccount(session, 'bob');
  };

  it('is that of a person or of a program', async () => {
    const other = json({ meta: { id: 9 } });
    await expect(find(json({ meta: { id: 7 } }), other)).resolves.toEqual({ kind: 'found', id: 7 });
    await expect(find(GONE, other)).resolves.toEqual({ kind: 'found', id: 9 });
  });

  it('is not there, or nobody knows', async () => {
    const other = json({ meta: { id: 9 } });
    await expect(find(GONE)).resolves.toEqual({ kind: 'gone' });
    await expect(find('lost', other)).resolves.toEqual({ kind: 'unreachable' });
    await expect(find(problem(403, 'forbidden'), other)).resolves.toEqual({ kind: 'forbidden' });
    for (const bad of ['hello', {}, { meta: 7 }, { meta: { id: '7' } }]) {
      await expect(find(json(bad), other)).resolves.toEqual({ kind: 'unreachable' });
    }
  });
});

describe('the filter in words', () => {
  it('is nothing while everything is shown', () => {
    expect(filtersText(namedFilters(NO_AUDIT_FILTER, 'bob'))).toBeUndefined();
    expect(filtersText([])).toBeUndefined();
  });

  it('names each part that is set, the account as it was typed', () => {
    const at = (day: number): Date => new Date(2026, 11, day, 12, 0);
    const filter = {
      actor: 'user:9',
      action: 'login.failed',
      kind: 'settings',
      key: 'smtp',
      category: 'security',
      from: at(1),
      until: at(2),
    };
    expect(filtersText(namedFilters(filter, 'bob'))?.replaceAll('\u202f', ' ')).toBe(
      'Filtered by Who: bob, What happened: Login failed, About: Setting, Number or name: smtp, ' +
        'Area: Accounts and security, From: Dec 1, 2026, 12:00 PM, Before: Dec 2, 2026, 12:00 PM',
    );
    expect(filtersText(namedFilters({ ...NO_AUDIT_FILTER, actor: 'none' }, 'bob'))).toBe(
      'Filtered by Who: Nobody signed in',
    );
  });
});

describe('the fields of the filter', () => {
  it('take 256 bytes of text', () => {
    expect(isFilterText('')).toBe(true);
    expect(isFilterText('a'.repeat(256))).toBe(true);
    expect(isFilterText('a'.repeat(257))).toBe(false);
    expect(isFilterText('ä'.repeat(128))).toBe(true);
    expect(isFilterText('ä'.repeat(129))).toBe(false);
    expect(isFilterText('a\nb')).toBe(false);
  });

  it('take a time in the local zone', () => {
    expect(timeIn('')).toBeUndefined();
    expect(timeIn('2026-12-01T10:30')).toEqual(new Date(2026, 11, 1, 10, 30));
    expect(timeIn('12026-12-01T10:30')).toBe(false);
    expect(timeIn('2026-13-01T10:30')).toBe(false);
    expect(timeIn('x')).toBe(false);
  });

  it('offer what the page knows and what it shows, in the order of the language', () => {
    const known = { 'user.enabled': 'audit.action.userEnabled', created: 'audit.action.created' };
    expect(
      choices(known as Parameters<typeof choices>[0], ['new.thing', 'created', 'Äh'], 'en'),
    ).toEqual([
      { value: 'user.enabled', label: 'Account enabled' },
      { value: 'Äh', label: 'Äh' },
      { value: 'created', label: 'Created' },
      { value: 'new.thing', label: 'new.thing' },
    ]);
  });
});

describe('the words of a row', () => {
  it('say who acted', () => {
    expect(whoText({ ...ROW, actor: undefined })).toBe('Nobody signed in');
    expect(whoText(ROW)).toBe('Account 7, in the browser');
    for (const [actor, text] of [
      ['user:70', 'Account 70'],
      ['user:7/token:31', 'Account 7, with API token 31'],
      ['user:7/provider', 'Account 7, by a login through the provider'],
      ['user:7/provider:1', 'user:7/provider:1'],
      ['bootstrap', 'The first set-up of the server'],
      ['user:7/device:3', 'user:7/device:3'],
      ['xuser:7', 'xuser:7'],
      ['user:', 'user:'],
      ['user:7/token:', 'user:7/token:'],
      ['robot', 'robot'],
    ] as const) {
      expect(actorText(actor)).toBe(text);
    }
    expect(actorText('site:4/edit-link')).toBe('Somebody with the edit link of site 4');
    expect(actorText('site:42/edit-link')).toBe('Somebody with the edit link of site 42');
    expect(actorText('site:4/key')).toBe('Somebody with the key of site 4');
    expect(actorText('site:42/key')).toBe('Somebody with the key of site 42');
    expect(actorText('anonymous')).toBe('Somebody without an account');
    for (const other of [
      'site:4/keys',
      'xsite:4/key',
      'anonymous/key',
      'site:4',
      'site:4/edit-links',
      'xsite:4/edit-link',
      'site:/edit-link',
    ]) {
      expect(actorText(other)).toBe(other);
    }
    expect(actorText('user:7/token:3', 'alice')).toBe('alice, with API token 3');
    expect(actorText('user:7', 'alice')).toBe('alice');
  });

  it('say what it is about, and what became of it', () => {
    expect(objectText(ROW)).toBe('Setting: smtp');
    const user = { ...ROW, kind: 'user', key: '7' };
    expect(objectText({ ...user, before: 'user', after: 'admin' })).toBe(
      'Account: 7, from User to Admin',
    );
    expect(objectText({ ...user, before: 'active', after: 'disabled' })).toBe(
      'Account: 7, from Active to Disabled',
    );
    expect(objectText({ ...user, before: 'here', after: 'there' })).toBe(
      'Account: 7, from here to there',
    );
    expect(objectText({ ...user, before: 'user' })).toBe('Account: 7');
    expect(objectText({ ...user, after: 'user' })).toBe('Account: 7');
    expect(objectText({ ...ROW, kind: 'admin:users', key: 'write:insufficient_role' })).toBe(
      'Admin: accounts: write:insufficient_role',
    );
  });

  it('are the names of the log where the page knows none', () => {
    expect(actionText('user.disabled')).toBe('Account disabled');
    expect(actionText('user.teleported')).toBe('user.teleported');
    expect(actionText('toString')).toBe('toString');
    expect(kindText('planet')).toBe('planet');
    expect(categoryText('resource')).toBe('Settings and secrets');
    expect(categoryText('security')).toBe('Accounts and security');
    expect(categoryText('other')).toBe('other');
  });

  it('differ from each other in both languages', () => {
    for (const locale of ['en', 'de'] as const) {
      i18n.setLocale(locale);
      const actions = Object.keys(ACTION_TEXTS).map(actionText);
      expect(new Set(actions).size).toBe(actions.length);
      const kinds = Object.keys(KIND_TEXTS).map(kindText);
      expect(new Set(kinds).size).toBe(kinds.length);
    }
  });
});

/** The Rust sources of the server without their tests. */
function serverSources(): readonly (readonly [name: string, text: string])[] {
  return ['db', 'app'].flatMap((crate) => {
    const dir = resolve(import.meta.dirname, `../../../../crates/${crate}/src`);
    return readdirSync(dir)
      .filter((name) => name.endsWith('.rs') && !name.endsWith('tests.rs'))
      .map((name) => {
        const text = readFileSync(join(dir, name), 'utf8');
        return [
          `${crate}/${name}`,
          text.split(/^#\[cfg\(test\)\]\r?\n(?:pub )?(?:pub\(crate\) )?mod /m)[0] ?? '',
        ] as const;
      });
  });
}

describe('every action and kind the server writes', () => {
  // The server has no list of its actions: they are literals next to the write. A literal of this form that is
  // none is named here, so that a new action cannot be taken for one of these by mistake.
  const NO_ACTION: readonly string[] = [
    'account.json',
    'app.example.com',
    'example.org',
    'garden.example.org',
    'index.html',
    'localhost.invalid',
    'notes.md',
    'web.example.org',
  ];
  const sources = serverSources();
  const all = sources.map(([, text]) => text).join('\n');

  it('has a name (else add it to ACTION_TEXTS in src/admin/audit.ts, with a text in both languages)', () => {
    expect(sources.length).toBeGreaterThan(30);
    const literals = [...all.matchAll(/"([a-z_]+(?:\.(?!rs")[a-z_]+)+)"/g)].map(
      ([, name = '']) => name,
    );
    const found = [...new Set(literals)].filter((name) => !NO_ACTION.includes(name));
    expect(found.filter((name) => !Object.hasOwn(ACTION_TEXTS, name))).toEqual([]);
    expect(found.length).toBeGreaterThan(50);
    // The ones of a resource have no point in them.
    const store = sources.find(([name]) => name === 'db/store.rs')?.[1] ?? '';
    const change = /impl Change \{[\s\S]*?\n\}/.exec(store)?.[0] ?? '';
    const changes = [...change.matchAll(/=> "([a-z_]+)"/g)].map(([, name = '']) => name);
    expect(changes.toSorted()).toEqual(['created', 'deleted', 'unchanged', 'updated']);
    const direct = [...all.matchAll(/\baudit\(\s*&?\w+,\s*&?\w+,\s*"([a-z_]+)"/g)].map(
      ([, name = '']) => name,
    );
    expect(direct).toEqual(['bootstrap']);
  });

  it('is written somewhere: no name outlives its action', () => {
    expect(Object.keys(ACTION_TEXTS).filter((name) => !all.includes(`"${name}"`))).toEqual([]);
  });

  it('has a name for the kind of its object', () => {
    const kinds = [...all.matchAll(/const \w*KIND: &str = "([a-z_-]+)"/g)].map(
      ([, name = '']) => name,
    );
    // These are only part of an entity tag, never of a row.
    const tags = ['account', 'service-account', 'site-text'];
    expect(kinds.length).toBeGreaterThan(7);
    expect(
      kinds.filter((name) => !tags.includes(name) && !Object.hasOwn(KIND_TEXTS, name)),
    ).toEqual([]);
    expect(AREAS.every((area) => Object.hasOwn(KIND_TEXTS, area))).toBe(true);
  });
});

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const statuses = (): string[] =>
  [...document.querySelectorAll('main .k-status-message[role="status"]')]
    .map((one) => one.textContent.trim())
    .filter((text) => text !== '');
const rows = (): string[] =>
  screen.queryAllByRole('rowheader').map((cell) => cell.textContent.trim());
const box = (name: string): HTMLElement => screen.getByRole('textbox', { name });
const select = (name: string): HTMLElement => screen.getByRole('combobox', { name });
const button = (name: string): HTMLElement | null => screen.queryByRole('button', { name });

async function page(
  prepare: (server: FakeServer) => void,
  ...answers: (Response | Promise<Response> | 'lost')[]
): Promise<Opened> {
  const opened = open(
    'admin',
    (server) => {
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile({ role: 'admin' }));
      server.on(LOG, ...answers);
      prepare(server);
    },
    '',
    'audit',
  );
  await heading('Entries');
  return opened;
}
const nothing = (): void => undefined;

describe('the page of the audit log', () => {
  it('shows what happened, and that this is all', async () => {
    await page(nothing, log([entry(2), entry(1, { action: 'new.thing', actor: null })]));
    expect(rows()).toEqual(['Changed', 'new.thing']);
    expect(screen.getByText('Account 7, in the browser')).toBeTruthy();
    expect(screen.getByRole('cell', { name: 'Nobody signed in' })).toBeTruthy();
    expect(screen.getByText('These are all the entries there are.')).toBeTruthy();
    expect(button('Show older entries')).toBeNull();
    expect(statuses()).toEqual([]);
    // One that this page does not know can still be asked for.
    expect(screen.getByRole('option', { name: 'new.thing' })).toBeTruthy();
  });

  it('finds what the filter says', async () => {
    const opened = await page(
      (server) => {
        server.on('GET /admin/users/bob', json({ meta: { id: 9 } }));
      },
      log([]),
      log([entry(1)]),
    );
    const { user, server } = opened;
    expect(screen.getByText('No entry matches.')).toBeTruthy();
    await user.selectOptions(select('Who'), 'one');
    await user.type(box('Account'), ' bob ');
    await user.selectOptions(select('What happened'), 'updated');
    await user.selectOptions(select('About'), 'settings');
    await user.type(box('Number or name'), 'smtp');
    await user.selectOptions(select('Area'), 'resource');
    await fireEvent.input(screen.getByLabelText('From'), { target: { value: '2026-12-01T00:00' } });
    await fireEvent.input(screen.getByLabelText('Before'), {
      target: { value: '2026-12-02T00:00' },
    });
    await press(user, 'Show');
    await waitFor(() => {
      expect(statuses()).toEqual(['1 entry found.']);
    });
    const iso = (day: number): string =>
      new Date(2026, 11, day).toISOString().replace('.000Z', 'Z');
    expect(asked(server).at(-1)).toBe(
      `?actor=user:9&action=updated&kind=settings&key=smtp&category=resource&from=${iso(1)}&until=${iso(2)}`,
    );
    const finder = (): HTMLElement => screen.getByRole('button', { name: /^Find entries/ });
    await waitFor(() => {
      expect(finder().getAttribute('aria-expanded')).toBe('false');
    });
    expect(finder().textContent).toMatch(/Filtered by Who: bob, What happened: Changed, /);
    expect(document.activeElement).toBe(await heading('Entries'));
    await user.click(finder());
    await user.selectOptions(select('Who'), 'none');
    await press(user, 'Show');
    await waitFor(() => {
      expect(asked(server).at(-1)).toMatch(/^\?actor=none&/);
    });
  });

  it('says what is wrong with the filter before it asks', async () => {
    const { user, server } = await page((fake) => {
      fake.on('GET /admin/users/bob', GONE, 'lost');
      fake.on('GET /admin/service-accounts/bob', GONE);
    }, log([]));
    await user.click(screen.getByRole('button', { name: 'Find entries' }));
    await user.selectOptions(select('Who'), 'one');
    await press(user, 'Show');
    await screen.findByText('Enter a login name, or user: and the number of an account.');
    expect(document.activeElement).toBe(box('Account'));
    await user.type(box('Account'), 'bob');
    expect(screen.queryByText(/^Enter a login name, or user:/)).toBeNull();
    await press(user, 'Show');
    await screen.findByText(/^No account has this login name\./);
    expect(document.activeElement).toBe(box('Account'));
    await press(user, 'Show');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    expect(asked(server)).toHaveLength(1);
    // The form stays where something is wrong.
    expect(button('Find entries')?.getAttribute('aria-expanded')).toBe('true');
  });

  it('says what is wrong with an object or a time', async () => {
    const { user, server } = await page(nothing, log([]));
    // A number needs no question.
    await user.selectOptions(select('Who'), 'one');
    await user.type(box('Account'), 'user:7');
    await fireEvent.input(box('Number or name'), { target: { value: 'a'.repeat(257) } });
    await press(user, 'Show');
    await screen.findByText(/^This is too long/);
    await user.clear(box('Number or name'));
    await fireEvent.input(screen.getByLabelText('From'), { target: { value: '2026-12-02T00:00' } });
    const until = screen.getByLabelText<HTMLInputElement>('Before');
    await fireEvent.input(until, { target: { value: '2026-12-02T00:00' } });
    await press(user, 'Show');
    await screen.findByText('This must be later than the start.');
    expect(document.activeElement).toBe(until);
    // Half a date reads as nothing; only the browser knows that there is something.
    await fireEvent.input(until, { target: { value: '' } });
    vi.spyOn(until, 'validity', 'get').mockReturnValue({ badInput: true } as ValidityState);
    await press(user, 'Show');
    await screen.findByText('Enter a date and a time, or leave the field empty.');
    expect(asked(server)).toHaveLength(1);
    vi.restoreAllMocks();
    await press(user, 'Show');
    await waitFor(() => {
      expect(asked(server).at(-1)).toMatch(/^\?actor=user:7&from=/);
    });
  });

  it('shows older entries behind the ones that are there', async () => {
    const { user, server } = await page(
      nothing,
      log(many(50, 100), 51),
      log([entry(3)], 3),
      'lost',
      log([entry(2)]),
    );
    expect(rows()).toHaveLength(50);
    // The second page is short, and the request after it fails: what was found stays.
    await press(user, 'Show older entries');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    expect(rows()).toHaveLength(51);
    expect(statuses()).toEqual([]);
    await press(user, 'Show older entries');
    await waitFor(() => {
      expect(statuses()).toEqual(['1 more entry.']);
    });
    expect(alertText()).toBe('');
    expect(rows()).toHaveLength(52);
    expect(asked(server)).toEqual(['', '?after=51', '?after=3', '?after=3']);
    // The button has gone with the end of the log.
    expect(document.activeElement).toBe(await heading('Entries'));
  });

  it('says that it searches, and stops when it is told to', async () => {
    const [first, second] = [later(), later()];
    const { user, server } = await page(
      nothing,
      log([entry(9)], 8),
      first.answer,
      second.answer,
      log([entry(1)]),
    );
    await waitFor(() => {
      expect(statuses()).toEqual(['Searching older entries. 1 found so far.']);
    });
    first.send(log([], 7));
    await waitFor(() => {
      expect(asked(server)).toHaveLength(3);
    });
    await press(user, 'Stop searching');
    second.send(log([entry(5)], 4));
    await screen.findByText(/^The search has stopped\./);
    expect(rows()).toHaveLength(2);
    expect(asked(server)).toHaveLength(3);
    expect(document.activeElement).toBe(button('Go on searching'));
    await press(user, 'Go on searching');
    await screen.findByText('These are all the entries there are.');
    expect(rows()).toHaveLength(3);
    expect(asked(server).at(-1)).toBe('?after=4');
  });

  it('does one search at a time', async () => {
    const slow = later();
    const { user, server } = await page(nothing, log([], 8), slow.answer, log([entry(1)]));
    await user.selectOptions(select('Area'), 'security');
    await press(user, 'Show');
    expect(asked(server)).toHaveLength(2);
    slow.send(log([entry(7)], 6));
    await waitFor(() => {
      expect(statuses()).toEqual(['1 entry found.']);
    });
    expect(asked(server)).toEqual(['', '?after=8', '?category=security']);
    expect(rows()).toHaveLength(1);

    const wait = later();
    server.on(LOG, log(many(50, 100), 51), wait.answer, log([entry(1)]));
    await press(user, 'Show');
    await screen.findByRole('button', { name: 'Show older entries' });
    await press(user, 'Show older entries');
    await press(user, 'Show older entries');
    expect(asked(server)).toHaveLength(5);
    wait.send(log([]));
    await screen.findByText('These are all the entries there are.');
  });

  it('leads out when the session or the role is gone, also in the middle', async () => {
    for (const answer of [problem(403, 'forbidden')]) {
      const opened = await page(nothing, log(many(50, 100), 51), answer);
      await press(opened.user, 'Show older entries');
      await screen.findByText(/^Only an admin of this server/);
      opened.unmount();
    }
    const opened = await page(nothing, log(many(50, 100), 51), problem(401, 'unauthenticated'));
    opened.server.on('GET /auth/session', signedOut());
    await press(opened.user, 'Show older entries');
    await waitFor(() => {
      expect(opened.navigations).toEqual([['/login?next=%2Fadmin%2Faudit', { replace: true }]]);
    });
  });

  it('offers to load again when there is nothing to show', async () => {
    const { user } = open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on(LOG, problem(500, 'internal'), log([entry(1)]));
      },
      '',
      'audit',
    );
    await heading('The list is not there');
    expect(alertText()).not.toBe('');
    await press(user, 'Load again');
    await heading('Entries');
    expect(rows()).toHaveLength(1);
  });

  it('asks for nothing more when the visitor has left', async () => {
    for (const act of [
      nothing,
      async (user: Opened['user']): Promise<void> => {
        await user.selectOptions(select('Who'), 'one');
        await user.type(box('Account'), 'bob');
        await press(user, 'Show');
      },
    ]) {
      const slow = later();
      const opened = await page(
        (server) => {
          server.on('GET /admin/users/bob', slow.answer);
        },
        ...(act === nothing ? [log([], 8), slow.answer] : [log([])]),
      );
      await act(opened.user);
      const before = opened.server.seen.length;
      opened.unmount();
      slow.send(act === nothing ? log([], 7) : json({ meta: { id: 9 } }));
      await new Promise((done) => setTimeout(done, 10));
      expect(opened.server.seen).toHaveLength(before);
    }
  });

  it('speaks German', async () => {
    i18n.setLocale('de');
    open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on(LOG, log([entry(1, { action: 'login.failed', kind: 'user', key: '7' })]));
      },
      '',
      'audit',
    );
    await heading('Einträge');
    expect(rows()).toEqual(['Anmeldung fehlgeschlagen']);
    expect(screen.getByText('Konto: 7')).toBeTruthy();
    expect(screen.getByText('Konto 7, im Browser')).toBeTruthy();
  });
});
