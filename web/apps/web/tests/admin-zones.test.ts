import { screen, waitFor, within } from '@testing-library/svelte';
import { toast } from '@mozra-the-great/kern';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import { readHeldNames, releaseName } from '../src/admin/held-names.ts';
import {
  changesOf,
  deleteZone,
  describe as inWords,
  domainOf,
  invalidTexts,
  isDomain,
  NEW_ZONE,
  putZone,
  readZones,
  toDraft,
  toSettings,
  waysOut,
  whoText,
  whyText,
  type StrandingReason,
  type Zone,
  type ZoneSettings,
} from '../src/admin/zones.ts';
import { i18n } from '../src/i18n/index.ts';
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
import { must } from './app-helpers.ts';

// The zones that sites are hosted on (#46, SPEC 5.2 and 10.3, ADR 0047).

const LIST = 'GET /zones';
const PUT = 'PUT /zones/example.org';
const DELETE = 'DELETE /zones/example.org';
const CHANGED = '2026-12-20T12:00:00Z';

type Json = Readonly<Record<string, unknown>>;

const zone = (
  settings: Partial<ZoneSettings> = {},
  meta: Json = {},
  domain = 'example.org',
): Json => ({
  ...NEW_ZONE,
  ...settings,
  meta: {
    id: 'x',
    domain,
    site_base: domain,
    derived_names: [],
    etag: '"v1"',
    created_at: CHANGED,
    updated_at: CHANGED,
    ...meta,
  },
});
const zones = (...list: readonly unknown[]): Response => json({ zones: list });
const written = (resource: Json, result = 'updated'): Response =>
  json({ result, dry_run: false, diff: [], resource });
const site = (reason: StrandingReason, name = 'garden', visibility = 'internal'): Json => ({
  address: `${name}.example.org`,
  zone: 'example.org',
  name,
  visibility,
  reason,
});
const stranded = (sites: unknown, total: unknown = 1): Response =>
  json(
    {
      type: 'https://docs.example/problems.md#stranded-sites',
      title: 'Sites in the way',
      status: 409,
      affected_sites: { total, sites },
    },
    409,
  );

const HELD = 'GET /zones/example.org/held-names';
const RELEASE = 'DELETE /zones/example.org/held-names/garden';
const held = (name: string, more: Json = {}): Json => ({
  name,
  address: `${name}.example.org`,
  owner: 'alice',
  held_until: '2027-03-20T12:00:00Z',
  ...more,
});
const heldNames = (list: unknown, next?: unknown): Response => json({ held_names: list, next });
const GARDEN = {
  name: 'garden',
  address: 'garden.example.org',
  owner: 'alice',
  until: new Date('2027-03-20T12:00:00Z'),
  formerApp: [],
};

const ZONE: Zone = {
  domain: 'example.org',
  siteBase: 'example.org',
  derived: [],
  settings: NEW_ZONE,
  etag: '"v1"',
  changed: new Date(CHANGED),
  managed: false,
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

describe('reading the zones', () => {
  const read = (answer: Response | 'lost'): Promise<unknown> => {
    const [session] = store((server) => {
      server.on(LIST, answer);
    });
    return readZones(session);
  };

  it('takes everything the page shows', async () => {
    const settings: ZoneSettings = {
      sub_level: 'web',
      enabled: false,
      hosting_roles: ['admin'],
      hosting_accounts: ['alice'],
      anonymous_hosting: true,
      public_sites: true,
      reserved_names: ['vault'],
      interstitial: false,
      dns_provider: 'example-dns',
    };
    const derived = [
      { name: 'stuff', from: 'app', address: 'stuff.web.example.org' },
      { name: 'lab', from: 'zone', address: 'lab.web.example.org' },
      { name: 'old', from: 'former_app', address: 'old.web.example.org' },
    ];
    const meta = { site_base: 'web.example.org', derived_names: derived, managed: true };
    await expect(read(zones(zone(), zone(settings, meta)))).resolves.toEqual({
      kind: 'read',
      items: [ZONE, { ...ZONE, siteBase: 'web.example.org', derived, settings, managed: true }],
    });
  });

  it.each([
    ['a sub-level', zone({ sub_level: 7 as never })],
    ['the switch', zone({ enabled: 'yes' as never })],
    ['no roles', zone({ hosting_roles: null as never })],
    ['another role', zone({ hosting_roles: ['user', 'owner' as never] })],
    ['the accounts', zone({ hosting_accounts: 'alice' as never })],
    ['an account', zone({ hosting_accounts: ['alice', 7 as never] })],
    ['hosting without an account', zone({ anonymous_hosting: null as never })],
    ['public sites', zone({ public_sites: 1 as never })],
    ['the names', zone({ reserved_names: null as never })],
    ['the warning', zone({ interstitial: undefined as never })],
    ['the provider', zone({ dns_provider: undefined as never })],
    ['no meta', { ...NEW_ZONE }],
    ['the domain', zone({}, { domain: 7 })],
    ['the site base', zone({}, { site_base: null })],
    ['the version', zone({}, { etag: null })],
    ['the time', zone({}, { updated_at: 'soon' })],
    ['no derived names', zone({}, { derived_names: undefined })],
    ['a derived name', zone({}, { derived_names: [{ name: 7, from: 'app', address: 'x' }] })],
    ['its address', zone({}, { derived_names: [{ name: 'x', from: 'app', address: 7 }] })],
    ['its reason', zone({}, { derived_names: [{ name: 'x', from: 'moon', address: 'x' }] })],
  ])('does not show a list where one entry is wrong: %s', async (_name, entry) => {
    await expect(read(zones(zone(), entry))).resolves.toEqual({ kind: 'unreachable' });
  });

  it('says why there is none', async () => {
    await expect(read(problem(403, 'forbidden'))).resolves.toEqual({ kind: 'forbidden' });
    await expect(read('lost')).resolves.toEqual({ kind: 'unreachable' });
  });
});

describe('writing a zone', () => {
  it('names the version, and says what is there then', async () => {
    const [session, server] = store((fake) => {
      fake.on(PUT, written(zone(), 'created'), written(zone(), 'unchanged'));
      fake.on(DELETE, json({ result: 'deleted' }));
    });
    const put = (base?: Zone, dry = false): Promise<unknown> =>
      putZone(session, 'example.org', NEW_ZONE, base, dry);
    await expect(put()).resolves.toEqual({
      kind: 'done',
      unchanged: false,
      zone: ZONE,
      hosting: {},
    });
    await expect(put(ZONE, true)).resolves.toEqual({
      kind: 'done',
      unchanged: true,
      zone: ZONE,
      hosting: {},
    });
    await expect(deleteZone(session, ZONE, true)).resolves.toEqual({ kind: 'done' });
    await expect(deleteZone(session, ZONE, false)).resolves.toEqual({ kind: 'done' });
    const body = JSON.stringify(NEW_ZONE);
    expect(
      server.seen
        .filter(({ operation }) => operation !== 'GET /auth/session')
        .map((call) => [call.operation, new URL(call.url).search, call.based, call.body]),
    ).toEqual([
      [PUT, '', 'new', body],
      [PUT, '?dry_run=true', '"v1"', body],
      [DELETE, '?dry_run=true', '"v1"', ''],
      [DELETE, '', '"v1"', ''],
    ]);
  });

  it('says that the zone takes the name of a deleted site', async () => {
    const answer = (name: unknown): Response =>
      json({ result: 'created', dry_run: true, diff: [], resource: zone(), held_name: name });
    const [session] = store((server) => {
      server.on(PUT, answer(held('garden')), answer('garden'), answer(held('garden', { name: 7 })));
    });
    const put = async (): Promise<unknown> => {
      const found = await putZone(session, 'example.org', NEW_ZONE, undefined, true);
      return found.kind === 'done' ? found.heldName : found;
    };
    await expect(put()).resolves.toEqual(GARDEN);
    await expect(put()).resolves.toBeUndefined();
    await expect(put()).resolves.toBeUndefined();
  });

  it.each([
    ['a taken site base', problem(409, 'conflict'), { kind: 'conflict' }],
    ['another version', problem(412, 'precondition-failed'), { kind: 'changed' }],
    ['no answer', 'lost' as const, { kind: 'unreachable' }],
    ['a site that stays', problem(503, 'still-served'), { kind: 'still-served' }],
    ['another failure', problem(503, 'not-ready'), { kind: 'unreachable' }],
    ['an answer without the zone', json({ result: 'updated' }), { kind: 'unreachable' }],
    ['a zone that is none', written({}), { kind: 'unreachable' }],
    ['a bad request', problem(400, 'bad-request'), { kind: 'refused' }],
    [
      'sites in the way',
      stranded([site('sub_level'), site('public_sites', 'blog', 'public')], 7),
      {
        kind: 'stranded',
        total: 7,
        sites: [
          { address: 'garden.example.org', visibility: 'internal', reason: 'sub_level' },
          { address: 'blog.example.org', visibility: 'public', reason: 'public_sites' },
        ],
      },
    ],
    ['no number of sites', stranded([site('sub_level')], '1'), { kind: 'refused' }],
    ['no list of sites', stranded('all'), { kind: 'refused' }],
    ['another reason', stranded([site('toString' as never)]), { kind: 'refused' }],
    ['no reason', stranded([{ ...site('sub_level'), reason: 7 }]), { kind: 'refused' }],
    ['no address', stranded([{ ...site('sub_level'), address: 7 }]), { kind: 'refused' }],
    ['another visibility', stranded([site('sub_level', 'x', 'secret')]), { kind: 'refused' }],
    [
      'sites with another problem',
      json({ type: '#other', affected_sites: { total: 1, sites: [] } }, 409),
      { kind: 'refused' },
    ],
    ['no sites at all', problem(409, 'stranded-sites'), { kind: 'refused' }],
  ])('tells %s from the rest', async (_name, answer, expected) => {
    const [session] = store((server) => {
      server.on(PUT, answer);
      server.on(DELETE, answer);
    });
    await expect(putZone(session, 'example.org', NEW_ZONE, ZONE, false)).resolves.toEqual(expected);
    if (answer === 'lost' || answer.status > 399) {
      await expect(deleteZone(session, ZONE, false)).resolves.toEqual(expected);
    }
  });

  it('knows that only the domain of a new zone can be a bad request', async () => {
    const [session] = store((server) => {
      server.on(PUT, problem(400, 'bad-request'), problem(400, 'other'));
    });
    const create = (): Promise<unknown> =>
      putZone(session, 'example.org', NEW_ZONE, undefined, true);
    await expect(create()).resolves.toEqual({ kind: 'domain' });
    await expect(create()).resolves.toEqual({ kind: 'refused' });
  });
});

describe('the kept names', () => {
  it('come in pages', async () => {
    const [session, server] = store((fake) => {
      fake.on(
        HELD,
        // An account that is deleted is absent or `null`.
        heldNames(
          [
            held('garden'),
            held('pond', { owner: null }),
            held('shed', { owner: undefined, former_app: ['shed.example.org'] }),
          ],
          'shed',
        ),
        heldNames([], 7),
      );
    });
    await expect(readHeldNames(session, 'example.org')).resolves.toEqual({
      kind: 'read',
      items: [
        GARDEN,
        { ...GARDEN, name: 'pond', address: 'pond.example.org', owner: undefined },
        {
          ...GARDEN,
          name: 'shed',
          address: 'shed.example.org',
          owner: undefined,
          formerApp: ['shed.example.org'],
        },
      ],
      next: 'shed',
    });
    await expect(readHeldNames(session, 'example.org', 'shed')).resolves.toEqual({
      kind: 'read',
      items: [],
      next: undefined,
    });
    expect(
      server.seen
        .filter(({ operation }) => operation === HELD)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['', '?after=shed']);
  });

  it.each([
    ['no list', heldNames('all'), 'unreachable'],
    ['a name that is none', heldNames([held('garden', { name: 7 })]), 'unreachable'],
    ['no address', heldNames([held('garden', { address: null })]), 'unreachable'],
    ['no former addresses', heldNames([held('garden', { former_app: 'x' })]), 'unreachable'],
    ['a former address', heldNames([held('garden', { former_app: ['x', 7] })]), 'unreachable'],
    ['no end', heldNames([held('garden', { held_until: 'soon' })]), 'unreachable'],
    ['a text', json('all'), 'unreachable'],
    ['no answer', 'lost' as const, 'unreachable'],
    ['no such zone', problem(404, 'not-found'), 'gone'],
    ['no right', problem(403, 'forbidden'), 'forbidden'],
  ])('are not shown by halves: %s', async (_name, answer, kind) => {
    const [session] = store((server) => {
      server.on(HELD, answer);
    });
    await expect(readHeldNames(session, 'example.org')).resolves.toEqual({ kind });
  });

  it('are released one by one', async () => {
    const [session, server] = store((fake) => {
      fake.on(RELEASE, json({ dry_run: false }), problem(404, 'not-found'), 'lost');
    });
    const release = (formerApp: readonly string[] = []): Promise<unknown> =>
      releaseName(session, 'example.org', { ...GARDEN, formerApp });
    await expect(release()).resolves.toEqual({ kind: 'done' });
    await expect(release(['garden.example.org'])).resolves.toEqual({ kind: 'gone' });
    await expect(release()).resolves.toEqual({ kind: 'unreachable' });
    // Only a former address of the server is confirmed as one.
    expect(
      server.seen
        .filter(({ operation }) => operation === RELEASE)
        .map(({ url }) => new URL(url).search),
    ).toEqual(['', '?former_app=true', '']);
  });
});

describe('the form of a zone', () => {
  it('gives back what it was filled with', () => {
    const other: ZoneSettings = {
      sub_level: 'web',
      enabled: false,
      hosting_roles: ['user', 'admin'],
      hosting_accounts: ['alice', 'bob'],
      anonymous_hosting: true,
      public_sites: true,
      reserved_names: ['auth', 'vault'],
      interstitial: false,
      dns_provider: 'example-dns',
    };
    for (const settings of [NEW_ZONE, other, { ...other, hosting_roles: ['moderator' as const] }]) {
      expect(toSettings(toDraft(settings))).toEqual(settings);
    }
    expect(toDraft(other)).toMatchObject({
      who: 'accounts',
      hosting_accounts: 'alice\nbob',
      reserved_names: 'auth\nvault',
    });
    expect(toDraft(NEW_ZONE)).toMatchObject({
      sub_level: '',
      who: 'roles',
      hosting_accounts: '',
      dns_provider: '',
    });
  });

  it('tidies up what was typed', () => {
    const draft = {
      ...toDraft(NEW_ZONE),
      sub_level: ' Web ',
      hosting_accounts: 'Alice, bob\n',
      reserved_names: ' Vault\nauth',
      dns_provider: ' Example-DNS ',
    };
    expect(toSettings(draft)).toMatchObject({
      sub_level: 'web',
      // The list is not used while the roles decide.
      hosting_accounts: null,
      reserved_names: ['vault', 'auth'],
      // As it was typed: in small letters a credential could pass as a name.
      dns_provider: 'Example-DNS',
    });
    expect(toSettings({ ...draft, dns_provider: ' ' }).dns_provider).toBeNull();
    expect(toSettings({ ...draft, who: 'accounts' }).hosting_accounts).toEqual(['alice', 'bob']);
    expect(toSettings({ ...draft, who: 'accounts', hosting_accounts: '' })).toMatchObject({
      hosting_accounts: [],
    });
    expect(domainOf(' Example.ORG ')).toBe('example.org');
  });

  it('knows what looks like a domain', () => {
    for (const domain of ['example.org', 'a.b', 'xn--bcher-kva.example', 'web-1.example.org']) {
      expect(isDomain(domain), domain).toBe(true);
    }
    for (const text of [
      '',
      'example',
      'example.org.',
      '.example.org',
      'a..b',
      '*.example.org',
      'https://example.org',
      'example.org/x',
      'example.org:443',
      'Example.org',
      'bücher.example',
    ]) {
      expect(isDomain(text), text).toBe(false);
    }
  });
});

describe('a zone in words', () => {
  it('says who may host', () => {
    expect(whoText(NEW_ZONE)).toBe('User, Moderator, Admin');
    expect(whoText({ ...NEW_ZONE, hosting_roles: ['admin', 'user'] })).toBe('User, Admin');
    expect(whoText({ ...NEW_ZONE, hosting_roles: [] })).toBe('Nobody');
    expect(whoText({ ...NEW_ZONE, hosting_accounts: ['bob', 'alice'] })).toBe('alice, bob');
    expect(whoText({ ...NEW_ZONE, hosting_accounts: [] })).toBe('Nobody');
  });

  it('has a line for every setting', () => {
    const lines = (settings: Partial<ZoneSettings>): string[] =>
      inWords({ ...NEW_ZONE, ...settings }).map(({ text }) => text);
    expect(lines({})).toEqual([
      'None',
      'On',
      'User, Moderator, Admin',
      'No list: the roles decide',
      'Off',
      'Off',
      'On',
      'None',
      'None',
    ]);
    expect(
      lines({
        sub_level: 'web',
        enabled: false,
        hosting_roles: [],
        hosting_accounts: [],
        anonymous_hosting: true,
        public_sites: true,
        interstitial: false,
        reserved_names: ['vault', 'auth'],
        dns_provider: 'example-dns',
      }),
    ).toEqual([
      'web',
      'Off',
      'Nobody (not used, the list decides)',
      'Nobody',
      'On',
      'On',
      'Off',
      'auth, vault',
      'example-dns',
    ]);
  });

  it('knows each setting that differs, whatever the order of a list', () => {
    const labels = (to: Partial<ZoneSettings>, from: Partial<ZoneSettings> = {}): string[] =>
      changesOf({ ...NEW_ZONE, ...from }, { ...NEW_ZONE, ...to }).map(({ label }) => label);
    expect(labels({})).toEqual([]);
    expect(labels({ reserved_names: ['a', 'b'] }, { reserved_names: ['b', 'a'] })).toEqual([]);
    expect(labels({ sub_level: 'web' })).toEqual(['zones.subLevel']);
    expect(labels({ enabled: false })).toEqual(['zones.enabled']);
    expect(labels({ hosting_roles: ['admin'] })).toEqual(['zones.roles']);
    expect(labels({ hosting_accounts: [] })).toEqual(['zones.roles', 'zones.accounts']);
    expect(
      labels({ hosting_accounts: [], hosting_roles: ['admin'] }, { hosting_accounts: [] }),
    ).toEqual(['zones.roles']);
    expect(labels({ anonymous_hosting: true })).toEqual(['zones.anonymous']);
    expect(labels({ public_sites: true })).toEqual(['zones.public']);
    expect(labels({ interstitial: false })).toEqual(['zones.interstitial']);
    expect(labels({ reserved_names: ['vault'] })).toEqual(['zones.reserved']);
    expect(labels({ dns_provider: 'x' })).toEqual(['zones.dns']);
  });

  it('names the entries the server did not take', () => {
    const texts = invalidTexts({
      ...NEW_ZONE,
      hosting_accounts: ['zoe', 'alice', 'bert'],
      reserved_names: ['x', 'vault'],
    });
    const text = (field: string, ...places: number[]): string => must(texts[field])(places);
    expect(text('hosting_accounts', 1, 3)).toMatch(/on the list twice: zoe and bert\. Check/);
    expect(text('hosting_accounts')).toMatch(/^These are too many accounts/);
    expect(text('reserved_names', 1)).toMatch(/^Not possible: x\. A name has/);
    expect(text('reserved_names')).toMatch(/^These are too many names/);
    expect(text('sub_level')).toMatch(/^Not possible: a sub-level is one part/);
    expect(text('dns_provider')).toMatch(/^Enter only a name/);
    expect(Object.keys(texts)).toHaveLength(4);
    expect(must(invalidTexts(NEW_ZONE)['hosting_accounts'])([1])).toContain('undefined');
    i18n.setLocale('de');
    expect(text('hosting_accounts', 1, 3)).toContain('zoe und bert');
  });

  it('says why a site is in the way, and once what to do', () => {
    const about = (reason: StrandingReason): [string, readonly string[]] => {
      const one = { address: 'x.example.org', visibility: 'public', reason } as const;
      return [whyText(one), waysOut([one, one])];
    };
    for (const [reason, why, way] of [
      ['sub_level', 'Its address would change', /^Leave the sub-level/],
      ['public_sites', 'It is public', /^Ask the owners/],
      ['reserved_name', 'Its name would be reserved', /^Leave the names/],
      ['nested_zone', 'A zone would take its address', /^Choose another domain/],
      ['zone_deleted', 'Its zone would be gone', /Or disable the zone/],
      ['app_address', 'This server has its address', /another address\.$/],
      ['account_deleted', 'Its account would be gone', /revoke all its tokens/],
    ] as const) {
      const [text, ways] = about(reason);
      expect(text).toBe(why);
      expect(ways).toHaveLength(1);
      expect(ways[0]).toMatch(way);
    }
  });
});

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const status = (): string =>
  document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';
const texts = (): string => must(document.querySelector('main')).textContent.replace(/\s+/g, ' ');
const rows = (table?: string): string[][] =>
  within(table === undefined ? document.body : screen.getByRole('table', { name: table }))
    .queryAllByRole('rowheader')
    .map((cell) =>
      [...must(cell.closest('tr')).querySelectorAll('th, td')].map((one) => one.textContent.trim()),
    );
const field = (name: string): HTMLInputElement => screen.getByRole('textbox', { name });
const flip = ({ user }: Opened, name: string): Promise<void> =>
  user.click(screen.getByRole('switch', { name }));
const described = (element: HTMLElement): string =>
  (element.getAttribute('aria-describedby') ?? '')
    .split(' ')
    .map((id) => document.getElementById(id)?.textContent ?? '')
    .join(' ');
const wrong = async (name: string, text: RegExp): Promise<void> => {
  await waitFor(() => {
    expect(described(field(name))).toMatch(text);
  });
  expect(document.activeElement).toBe(field(name));
};
const writes = ({ server }: Opened): string[] =>
  server.seen
    .filter(({ operation }) => /^(?:PUT|DELETE)/.test(operation))
    .map(({ operation, url }) => `${operation}${new URL(url).search}`);

async function page(
  prepare: (server: FakeServer) => void,
  ...answers: (Response | 'lost' | Promise<Response>)[]
): Promise<Opened> {
  const opened = open(
    'admin',
    (server) => {
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile({ role: 'admin' }));
      server.on(LIST, ...answers);
      prepare(server);
    },
    '',
    'zones',
  );
  await heading('Zones');
  return opened;
}

/** Opens the form of a new zone and types its domain. */
async function create(opened: Opened, domain = 'example.org'): Promise<void> {
  await press(opened.user, 'Add a zone');
  await heading('Add a zone');
  await opened.user.type(field('Domain'), domain);
}

const nothing = (): void => undefined;

describe('the page of the zones', () => {
  it('lists them, and says when there is none', async () => {
    const opened = await page(
      nothing,
      zones(
        zone({ public_sites: true }, { site_base: 'web.example.org' }),
        zone({ enabled: false, hosting_accounts: ['alice'] }, {}, 'example.net'),
      ),
    );
    expect(rows().map((row) => row.slice(0, 5))).toEqual([
      ['example.org', 'name.web.example.org', 'Enabled', 'User, Moderator, Admin', 'On'],
      ['example.net', 'name.example.net', 'Disabled', 'alice', 'Off'],
    ]);
    expect(screen.getByRole('button', { name: 'Disable example.org' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Enable example.net' })).toBeTruthy();
    opened.unmount();
    await page(nothing, zones());
    expect(texts()).toContain('There is no zone yet, so nobody can host a site.');
  });

  it('adds one, after showing what it will be', async () => {
    const derived = [
      { name: 'stuff', from: 'app', address: 'stuff.example.org' },
      { name: 'lab', from: 'zone', address: 'lab.example.org' },
      { name: 'lab', from: 'former_app', address: 'lab.example.org' },
    ];
    const made = zone({ public_sites: true }, { derived_names: derived });
    const opened = await page(
      (server) => {
        server.on(PUT, written(made, 'created'));
      },
      zones(),
      zones(made),
    );
    await create(opened, ' Example.ORG');
    expect(texts()).not.toContain('managed as code');
    await flip(opened, 'Public sites');
    await press(opened.user, 'Continue');
    await heading('Add the zone example.org?');
    expect(texts()).toContain('Nothing is saved yet. Sites will be at name.example.org.');
    expect(texts()).toContain('anybody on the internet can open them without signing in');
    expect(rows('Settings of the zone')).toHaveLength(9);
    expect(rows('Settings of the zone')).toContainEqual(['Public sites', 'On']);
    expect(screen.getAllByRole('listitem').map((one) => one.textContent)).toEqual([
      'stuff: this server is at stuff.example.org',
      'lab: another zone has its sites below lab.example.org',
      'lab: this server was at lab.example.org until a short time ago. The name is free 90 days after that, or when you release it under Kept names.',
    ]);
    await press(opened.user, 'Add a zone');
    await heading('Zones');
    expect(status()).toBe('The zone example.org was added.');
    expect(rows()).toHaveLength(1);
    expect(writes(opened)).toEqual([`${PUT}?dry_run=true`, PUT]);
    // The form is empty for the next one.
    await press(opened.user, 'Add a zone');
    expect(field('Domain').value).toBe('');
    expect(status()).toBe('');
  });

  it('keeps what was typed on the way back from the question', async () => {
    const opened = await page((server) => {
      server.on(PUT, written(zone(), 'created'));
    }, zones());
    await create(opened);
    await press(opened.user, 'Continue');
    await heading('Add the zone example.org?');
    expect(texts()).not.toContain('anybody on the internet');
    await press(opened.user, 'Cancel');
    await heading('Add a zone');
    expect(field('Domain').value).toBe('example.org');
    await press(opened.user, 'Cancel');
    await heading('Zones');
    expect(writes(opened)).toEqual([`${PUT}?dry_run=true`]);
  });

  it('says at the domain what is wrong with it', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, problem(400, 'bad-request'), problem(412, 'precondition-failed'));
      },
      zones(),
      zones(zone()),
    );
    await create(opened, 'example');
    await press(opened.user, 'Continue');
    await wrong('Domain', /Enter a domain such as example\.com/);
    expect(writes(opened)).toEqual([]);
    await opened.user.type(field('Domain'), '.org');
    expect(described(field('Domain'))).not.toMatch(/Enter a domain/);
    await press(opened.user, 'Continue');
    await wrong('Domain', /Enter a domain such as example\.com/);
    await press(opened.user, 'Continue');
    await wrong('Domain', /There is already a zone with this domain/);
  });

  it('says at the sub-level that another zone has the same addresses', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, problem(409, 'conflict'));
      },
      zones(zone({}, { site_base: 'web.example.org' }, 'web.example.org')),
    );
    await create(opened);
    await press(opened.user, 'Continue');
    await wrong('Sub-level', /same addresses\. Choose/);
    await opened.user.type(field('Sub-level'), 'web');
    expect(described(field('Sub-level'))).not.toMatch(/same addresses/);
    await press(opened.user, 'Continue');
    await wrong('Sub-level', /same addresses: web\.example\.org\. Choose/);
  });

  it('says at the field what the server does not take', async () => {
    const opened = await page((server) => {
      server.on(
        PUT,
        wrongFields({ 'hosting_accounts/1': 'invalid_value' }),
        wrongFields({ sub_level: 'invalid_value' }),
        wrongFields({ 'reserved_names/0': 'invalid_value' }),
        wrongFields({ dns_provider: 'invalid_value' }),
        wrongFields({ other: 'invalid_value' }),
      );
    }, zones());
    await create(opened);
    expect(screen.getAllByRole('checkbox')).toHaveLength(3);
    await opened.user.click(screen.getByRole('radio', { name: 'Only the accounts on a list' }));
    expect(screen.queryAllByRole('checkbox')).toHaveLength(0);
    await opened.user.type(field('Accounts that may host'), 'alice zoe');
    await opened.user.type(field('Reserved names'), 'x');
    await opened.user.type(field('DNS provider'), '_');
    await press(opened.user, 'Continue');
    await wrong('Accounts that may host', /No account has this login name.*: zoe\./);
    await opened.user.type(field('Accounts that may host'), '{Backspace}');
    expect(described(field('Accounts that may host'))).not.toMatch(/No account/);
    await press(opened.user, 'Continue');
    await wrong('Sub-level', /a sub-level is one part/);
    await press(opened.user, 'Continue');
    await wrong('Reserved names', /Not possible: x\./);
    await opened.user.type(field('Reserved names'), 'yz');
    expect(described(field('Reserved names'))).not.toMatch(/Not possible/);
    await press(opened.user, 'Continue');
    await wrong('DNS provider', /Enter only a name/);
    await opened.user.type(field('DNS provider'), '{Backspace}');
    expect(described(field('DNS provider'))).not.toMatch(/Enter only a name/);
    await press(opened.user, 'Continue');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    await heading('Add a zone');
  });

  it('changes one, and shows only what differs', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, written(zone(), 'unchanged'), written(zone()));
      },
      zones(zone({}, { managed: true, derived_names: [] })),
    );
    await press(opened.user, 'Change example.org');
    await heading('Change example.org');
    expect(texts()).toContain('This setting is managed as code.');
    expect(screen.queryByRole('textbox', { name: 'Domain' })).toBeNull();
    await press(opened.user, 'Continue');
    await waitFor(() => {
      expect(status()).toBe('Saving would change nothing.');
    });
    await opened.user.click(screen.getByRole('checkbox', { name: 'User' }));
    await flip(opened, 'Enabled');
    await flip(opened, 'Hosting without an account');
    await flip(opened, 'Warning before public sites');
    await press(opened.user, 'Continue');
    await heading('Change the zone example.org?');
    expect(rows('What would change')).toEqual([
      ['Enabled', 'On', 'Off'],
      ['Roles that may host', 'User, Moderator, Admin', 'Moderator, Admin'],
      ['Hosting without an account', 'Off', 'On'],
      ['Warning before public sites', 'On', 'Off'],
    ]);
    expect(texts()).toContain('This setting is managed as code.');
    await press(opened.user, 'Save');
    await heading('Zones');
    expect(status()).toBe('The zone example.org was changed.');
  });

  it('does not repeat what public sites mean when they were allowed already', async () => {
    const opened = await page(
      (server) => {
        server.on(PUT, written(zone({ public_sites: true })));
      },
      zones(zone({ public_sites: true })),
    );
    await press(opened.user, 'Change example.org');
    await opened.user.type(field('Reserved names'), 'vault');
    await press(opened.user, 'Continue');
    await heading('Change the zone example.org?');
    expect(texts()).not.toContain('anybody on the internet');
  });

  it('disables and enables from the list', async () => {
    const off = zone({ enabled: false }, { etag: '"v2"' });
    const opened = await page(
      (server) => {
        server.on(PUT, written(off), written(zone()));
      },
      zones(zone()),
      zones(off),
      zones(zone()),
    );
    await press(opened.user, 'Disable example.org');
    await heading('Disable the zone example.org?');
    expect(texts()).toContain('None of its sites can be opened any more');
    await press(opened.user, 'Cancel');
    await heading('Zones');
    await press(opened.user, 'Disable example.org');
    await press(opened.user, 'Disable');
    await heading('Zones');
    expect(status()).toBe('The zone example.org was changed.');
    expect(rows()[0]?.[2]).toBe('Disabled');
    await press(opened.user, 'Enable example.org');
    await heading('Enable the zone example.org?');
    expect(texts()).toContain('Its sites can be opened again');
    await press(opened.user, 'Enable');
    await waitFor(() => {
      expect(rows()[0]?.[2]).toBe('Enabled');
    });
    expect(
      opened.server.seen
        .filter(({ operation }) => operation === PUT)
        .map(({ based, body }) => [based, (JSON.parse(body) as ZoneSettings).enabled]),
    ).toEqual([
      ['"v1"', false],
      ['"v2"', true],
    ]);
  });

  it('deletes one, when no site is in the way', async () => {
    const opened = await page(
      (server) => {
        server.on(DELETE, json({ result: 'deleted' }));
      },
      zones(zone()),
      zones(),
    );
    await press(opened.user, 'Delete example.org');
    await heading('Delete the zone example.org?');
    await press(opened.user, 'Cancel');
    await press(opened.user, 'Delete example.org');
    await heading('Delete the zone example.org?');
    await press(opened.user, 'Delete');
    await heading('Zones');
    expect(status()).toBe('The zone example.org was deleted.');
    expect(rows()).toEqual([]);
    expect(writes(opened)).toEqual([`${DELETE}?dry_run=true`, `${DELETE}?dry_run=true`, DELETE]);
  });
});

describe('public sites of a zone that was off', () => {
  const AGAIN = 'can then be reached from the internet again';

  it.each([
    ['with public sites', { public_sites: true }, true],
    ['without', {}, false],
  ])('%s', async (_name, settings, told) => {
    const off = zone({ ...settings, enabled: false });
    const opened = await page((server) => {
      server.on(PUT, written(zone(settings)));
    }, zones(off));
    await press(opened.user, 'Enable example.org');
    await heading('Enable the zone example.org?');
    expect(texts().includes(AGAIN)).toBe(told);
    await press(opened.user, 'Cancel');
    await press(opened.user, 'Change example.org');
    await flip(opened, 'Enabled');
    await press(opened.user, 'Continue');
    await heading('Change the zone example.org?');
    expect(texts().includes(AGAIN)).toBe(told);
    await press(opened.user, 'Cancel');
    await flip(opened, 'Enabled');
    await opened.user.type(field('Reserved names'), 'vault');
    await press(opened.user, 'Continue');
    await heading('Change the zone example.org?');
    expect(texts()).not.toContain(AGAIN);
  });

  it('are no matter when it is switched off', async () => {
    const opened = await page(nothing, zones(zone({ public_sites: true })));
    await press(opened.user, 'Disable example.org');
    await heading('Disable the zone example.org?');
    expect(texts()).not.toContain(AGAIN);
  });
});

describe('the names that are kept in a zone', () => {
  const NAMES = 'Kept names of example.org';
  const kept = async (
    prepare: (server: FakeServer) => void,
    ...answers: (Response | 'lost')[]
  ): Promise<Opened> => {
    const opened = await page((server) => {
      server.on(HELD, ...answers);
      prepare(server);
    }, zones(zone()));
    await press(opened.user, NAMES);
    return opened;
  };

  it('are mentioned before a zone takes one', async () => {
    const opened = await page((server) => {
      server.on(
        PUT,
        json({ result: 'created', diff: [], resource: zone(), held_name: held('garden') }),
        written(zone()),
      );
    }, zones());
    const hint = 'There was a site at garden.example.org until a short time ago';
    await create(opened);
    await press(opened.user, 'Continue');
    await heading('Add the zone example.org?');
    expect(texts()).toContain(hint);
    await press(opened.user, 'Cancel');
    await press(opened.user, 'Continue');
    await heading('Add the zone example.org?');
    expect(texts()).not.toContain(hint);
  });

  it('come with the sites whose owners may not host there any more', async () => {
    const until = '2027-03-20T12:00:00Z';
    const lost = { sites: 2, accounts: 1, first_until: until, last_until: until };
    const opened = await page((server) => {
      server.on(
        PUT,
        json({ result: 'created', diff: [], resource: zone(), hosting_lost: lost }),
        written(zone()),
      );
    }, zones());
    const hint = '2 published sites of 1 account may no longer be hosted';
    await create(opened);
    await press(opened.user, 'Continue');
    await heading('Add the zone example.org?');
    expect(texts()).toContain(hint);
    await press(opened.user, 'Cancel');
    await press(opened.user, 'Continue');
    await heading('Add the zone example.org?');
    expect(texts()).not.toContain(hint);
  });

  it('are listed page by page, and released after a question', async () => {
    const opened = await kept(
      (server) => {
        server.on(RELEASE, json({ dry_run: false }));
      },
      heldNames([held('garden'), held('shed', { owner: undefined })], 'shed'),
      heldNames([held('tools')]),
    );
    expect(document.activeElement).toBe(await heading(NAMES));
    expect(rows().map((row) => row.slice(0, 3))).toEqual([
      ['garden.example.org', 'alice', 'Mar 20, 2027'],
      [
        'shed.example.org',
        'Nobody: the account is deleted, or the site was blocked or reported',
        'Mar 20, 2027',
      ],
    ]);
    await press(opened.user, 'Show more names');
    await waitFor(() => {
      expect(status()).toBe('1 more name is shown.');
    });
    expect(rows().map(([address]) => address)).toEqual([
      'garden.example.org',
      'shed.example.org',
      'tools.example.org',
    ]);
    expect(screen.queryByRole('button', { name: 'Show more names' })).toBeNull();
    expect(document.activeElement).toBe(await heading(NAMES));

    await press(opened.user, 'Release garden.example.org');
    await heading('Release garden.example.org?');
    expect(status()).toBe('');
    expect(texts()).toContain('This cannot be undone.');
    await press(opened.user, 'Cancel');
    await heading(NAMES);
    expect(writes(opened)).toEqual([]);
    await press(opened.user, 'Release garden.example.org');
    await press(opened.user, 'Release');
    expect(document.activeElement).toBe(await heading(NAMES));
    expect(status()).toBe('The name garden.example.org was released.');
    expect(rows()).toHaveLength(2);
    expect(writes(opened)).toEqual([RELEASE]);
    await press(opened.user, 'Back to the list');
    await heading('Zones');
    expect(status()).toBe('');
  });

  it('have a question of their own for a former address of the server', async () => {
    const opened = await kept(
      (server) => {
        server.on(RELEASE, json({ dry_run: false }));
      },
      heldNames([
        held('garden', { former_app: ['garden.example.org', 'a.garden.example.org'] }),
        held('shed', { owner: undefined, former_app: ['shed.example.org'] }),
      ]),
    );
    await heading(NAMES);
    expect(rows().map(([, owner]) => owner)).toEqual([
      'Nobody, this server was at garden.example.org and a.garden.example.org',
      'Nobody, this server was at shed.example.org',
    ]);
    await press(opened.user, 'Release garden.example.org');
    expect(document.activeElement).toBe(
      await heading('Release garden.example.org, a former address of this server?'),
    );
    expect(texts()).toContain('This server was at garden.example.org and a.garden.example.org');
    expect(texts()).toContain('browsers may fill in the passwords they saved for this server');
    expect(screen.queryByRole('button', { name: 'Release' })).toBeNull();
    await press(opened.user, 'Cancel');
    expect(writes(opened)).toEqual([]);
    await press(opened.user, 'Release garden.example.org');
    await press(opened.user, 'Release the former address');
    await heading(NAMES);
    expect(status()).toBe('The name garden.example.org was released.');
    expect(opened.server.seen.at(-1)?.url).toMatch(/\/garden\?former_app=true$/);
    expect(rows()).toHaveLength(1);
  });

  it('say what became of a release that did not work', async () => {
    const opened = await kept(
      (server) => {
        server.on(RELEASE, 'lost', problem(404, 'not-found'));
      },
      heldNames([held('garden')]),
    );
    await heading(NAMES);
    await press(opened.user, 'Release garden.example.org');
    await press(opened.user, 'Release');
    await waitFor(() => {
      expect(alertText()).toMatch(/it is not certain that the name was released/);
    });
    await heading('Release garden.example.org?');
    await press(opened.user, 'Release');
    await heading(NAMES);
    expect(status()).toBe('The name garden.example.org was no longer kept.');
    expect(texts()).toContain('No name is kept in this zone.');
  });

  it('say why there is no list, or no more of it', async () => {
    const gone = await kept(nothing, problem(404, 'not-found'));
    await waitFor(() => {
      expect(alertText()).toMatch(/^It is not there any more/);
    });
    await heading('Zones');
    gone.unmount();
    const opened = await kept(nothing, heldNames([held('garden')], 'garden'), 'lost');
    await press(opened.user, 'Show more names');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    expect(rows()).toHaveLength(1);
  });

  it('do nothing any more when the visitor has left', async () => {
    for (const work of ['list', 'more', 'release'] as const) {
      const wait = later();
      const opened = await page((server) => {
        server.on(
          HELD,
          ...(work === 'list' ? [] : [heldNames([held('garden')], 'garden')]),
          wait.answer,
        );
        server.on(RELEASE, wait.answer);
      }, zones(zone()));
      await press(opened.user, NAMES);
      if (work === 'more') {
        await press(opened.user, 'Show more names');
      } else if (work === 'release') {
        await press(opened.user, 'Release garden.example.org');
        await press(opened.user, 'Release');
      }
      const before = opened.server.seen.length;
      opened.unmount();
      wait.send(heldNames([]));
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(opened.server.seen, work).toHaveLength(before);
    }
  });
});

describe('sites in the way', () => {
  it('are listed with what to do, and the form is still filled', async () => {
    const opened = await page(
      (server) => {
        server.on(
          PUT,
          stranded([site('public_sites', 'blog', 'public'), site('reserved_name')], 5),
        );
      },
      zones(zone({ public_sites: true })),
    );
    await press(opened.user, 'Change example.org');
    await flip(opened, 'Public sites');
    await press(opened.user, 'Continue');
    await heading('Sites are in the way');
    expect(texts()).toContain('This change to example.org would cut off 5 sites');
    expect(rows('Sites in the way')).toEqual([
      ['blog.example.org', 'The internet', 'It is public'],
      ['garden.example.org', 'Only your own network', 'Its name would be reserved'],
    ]);
    expect(texts()).toContain('And 3 more.');
    expect(texts()).toContain('Ask the owners to make their sites internal first');
    expect(texts()).toContain('Leave the names of these sites off the list');
    expect(screen.queryByRole('button', { name: 'Disable the zone instead' })).toBeNull();
    await press(opened.user, 'Back to the form');
    await heading('Change example.org');
    expect(screen.getByRole('switch', { name: 'Public sites' })).toHaveProperty('checked', false);
  });

  it('offer to disable the zone instead of deleting it', async () => {
    const opened = await page((server) => {
      server.on(DELETE, stranded([site('zone_deleted')]));
    }, zones(zone()));
    await press(opened.user, 'Delete example.org');
    await heading('Sites are in the way');
    expect(texts()).not.toContain('more.');
    await press(opened.user, 'Back to the list');
    await heading('Zones');
    await press(opened.user, 'Delete example.org');
    await heading('Sites are in the way');
    await press(opened.user, 'Disable the zone instead');
    await heading('Disable the zone example.org?');
    opened.unmount();

    const disabled = await page(
      (server) => {
        server.on(DELETE, stranded([site('zone_deleted')]));
      },
      zones(zone({ enabled: false })),
    );
    await press(disabled.user, 'Delete example.org');
    await heading('Sites are in the way');
    expect(screen.queryByRole('button', { name: 'Disable the zone instead' })).toBeNull();
  });
});

describe('a write that did not go as planned', () => {
  const theirs = (settings: Partial<ZoneSettings>): Json => zone(settings, { etag: '"v2"' });

  /** Changes the zone in the form up to the question; the dry run is fine, `answer` comes after it. */
  async function change(
    answer: Response | 'lost',
    ...lists: (Response | 'lost')[]
  ): Promise<Opened> {
    const opened = await page(
      (server) => {
        server.on(PUT, written(zone()), answer, written(zone()));
      },
      zones(zone()),
      ...lists,
    );
    await press(opened.user, 'Change example.org');
    await opened.user.type(field('Sub-level'), 'web');
    await press(opened.user, 'Continue');
    await heading('Change the zone example.org?');
    await press(opened.user, 'Save');
    return opened;
  }

  it('shows both versions, and goes on with the own one', async () => {
    const opened = await change(
      problem(412, 'precondition-failed'),
      zones(theirs({ enabled: false })),
    );
    await heading('This setting was changed in the meantime');
    expect(texts()).toContain('Nothing of yours was saved.');
    expect(rows('Both versions')).toEqual([
      ['Sub-level', 'None', 'web'],
      ['Enabled', 'Off', 'On'],
    ]);
    await press(opened.user, 'Go on with mine');
    await heading('Change example.org');
    expect(alertText()).toMatch(/^Nothing is saved yet\. Your version replaces/);
    expect(field('Sub-level').value).toBe('web');
    await press(opened.user, 'Continue');
    await heading('Change the zone example.org?');
    expect(opened.server.seen.at(-1)?.based).toBe('"v2"');
  });

  it('or with the one of the server', async () => {
    const opened = await change('lost', zones(theirs({ sub_level: 'lab' })));
    await heading('This setting was changed in the meantime');
    expect(texts()).toContain('The server did not answer, and the setting is another one now.');
    await press(opened.user, 'Take the version of the server');
    await heading('Change example.org');
    expect(field('Sub-level').value).toBe('lab');
    expect(alertText()).toBe('');
  });

  it('finds out what became of a write without an answer', async () => {
    const done = await change('lost', zones(theirs({ sub_level: 'web' })));
    await heading('Zones');
    expect(status()).toBe('The zone example.org was changed.');
    done.unmount();

    const not = await change('lost', zones(zone()));
    await waitFor(() => {
      expect(alertText()).toMatch(/nothing has changed so far/);
    });
    await heading('Change the zone example.org?');
    not.unmount();

    const gone = await change('lost', zones());
    await heading('Zones');
    expect(alertText()).toMatch(/^It is not there any more/);
    gone.unmount();

    const silent = await change('lost', 'lost', zones(zone()));
    await heading('The list is not there');
    expect(alertText()).toMatch(/^The server did not answer, so it is not certain/);
    await press(silent.user, 'Load again');
    // What was asked is still there.
    await heading('Change the zone example.org?');
  });

  it('does not call a change done while a site stays', async () => {
    const text = /^The change is saved, but the server could not take every site/;
    const changed = await change(problem(503, 'still-served'), zones(theirs({ sub_level: 'web' })));
    await heading('Zones');
    expect(alertText()).toMatch(text);
    expect(status()).toBe('');
    changed.unmount();

    const opened = await page(
      (server) => {
        server.on(DELETE, json({ result: 'deleted' }), problem(503, 'still-served'));
      },
      zones(zone()),
      zones(),
    );
    await press(opened.user, 'Delete example.org');
    await press(opened.user, 'Delete');
    await heading('Zones');
    expect(alertText()).toMatch(text);
    expect(status()).toBe('');
  });

  it('says of a new zone that it was made, or that it was not', async () => {
    for (const [list, name, text] of [
      [zones(zone()), 'Zones', 'The zone example.org was added.'],
      [zones(), 'Add the zone example.org?', ''],
    ] as const) {
      const opened = await page(
        (server) => {
          server.on(PUT, written(zone(), 'created'), 'lost');
        },
        zones(),
        list,
      );
      await create(opened);
      await press(opened.user, 'Continue');
      await heading('Add the zone example.org?');
      await press(opened.user, 'Add a zone');
      await waitFor(() => {
        expect(status() + alertText()).not.toBe('');
      });
      await heading(name);
      expect(status()).toBe(text);
      opened.unmount();
    }
  });

  it('says when a new zone met one that is gone again', async () => {
    const opened = await page((server) => {
      server.on(PUT, problem(412, 'precondition-failed'));
    }, zones());
    await create(opened);
    await press(opened.user, 'Continue');
    await waitFor(() => {
      expect(alertText()).toMatch(/^It was changed in the meantime/);
    });
  });

  it('goes back to the form when the server takes a field no more', async () => {
    const opened = await change(wrongFields({ sub_level: 'invalid_value' }));
    await heading('Change example.org');
    await wrong('Sub-level', /a sub-level is one part/);
    opened.unmount();
    await change(stranded([site('sub_level')]));
    await heading('Sites are in the way');
    expect(screen.getByRole('button', { name: 'Back to the form' })).toBeTruthy();
  });

  it('says it in the form when a dry run has no answer', async () => {
    const opened = await page((server) => {
      server.on(PUT, 'lost');
    }, zones());
    await create(opened);
    await press(opened.user, 'Continue');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    await heading('Add a zone');
    // Nothing was written, so there is nothing to find out.
    expect(opened.server.operations().filter((one) => one === LIST)).toHaveLength(1);
  });

  it('finds out what became of a delete', async () => {
    for (const [list, text] of [
      [zones(), 'The zone example.org was deleted.'],
      [zones(zone()), 'The server did not answer, and nothing has changed so far. Try again.'],
    ] as const) {
      const opened = await page(
        (server) => {
          server.on(DELETE, json({ result: 'deleted' }), 'lost');
        },
        zones(zone()),
        list,
      );
      await press(opened.user, 'Delete example.org');
      await press(opened.user, 'Delete');
      await heading('Zones');
      expect(alertText()).toBe(text);
      opened.unmount();
    }
    const other = await page((server) => {
      server.on(DELETE, problem(412, 'precondition-failed'), 'lost');
    }, zones(zone()));
    await press(other.user, 'Delete example.org');
    await waitFor(() => {
      expect(alertText()).toMatch(/^It was changed in the meantime/);
    });
  });

  it('leaves the page when the account may do it no more', async () => {
    const opened = await page((server) => {
      server.on(PUT, problem(403, 'forbidden'));
    }, zones(zone()));
    await press(opened.user, 'Disable example.org');
    await press(opened.user, 'Disable');
    await screen.findByText(/^Only an admin of this server/);
  });

  it('does nothing any more when the visitor has left', async () => {
    for (const work of ['dry', 'write', 'load', 'settle', 'delete'] as const) {
      const wait = later();
      const waits = work === 'load' || work === 'settle';
      const opened = await page(
        (server) => {
          server.on(
            PUT,
            ...(work === 'dry' ? [wait.answer] : [written(zone())]),
            ...(work === 'write' ? [wait.answer] : work === 'settle' ? ['lost' as const] : []),
            written(zone()),
          );
          server.on(DELETE, wait.answer);
        },
        zones(zone()),
        ...(waits ? [wait.answer] : []),
      );
      if (work === 'delete') {
        await press(opened.user, 'Delete example.org');
      } else {
        await press(opened.user, 'Change example.org');
        await opened.user.type(field('Sub-level'), 'web');
        await press(opened.user, 'Continue');
        if (work !== 'dry') {
          await heading('Change the zone example.org?');
          await press(opened.user, 'Save');
        }
      }
      const before = opened.server.seen.length;
      opened.unmount();
      wait.send(waits ? zones(zone()) : written(zone()));
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(opened.server.seen, work).toHaveLength(before);
    }
  });
});
