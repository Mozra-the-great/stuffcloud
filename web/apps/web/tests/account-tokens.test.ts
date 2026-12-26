import { readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { AREA_HINTS, AREA_TEXTS, areasOf, rightsText } from '../src/account/tokens/token-form.ts';
import { AREAS, ROLE_AREAS, type ApiToken } from '../src/account/tokens/tokens.ts';
import { i18n } from '../src/i18n/index.ts';
import { t } from '../src/i18n/pages/tokens.ts';
import {
  json,
  later,
  PASSWORD,
  problem,
  profile,
  signedIn,
  signedOut,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { appRoot } from './helpers.ts';

// The page of the own API tokens (#418). The desk itself, which the admin area uses too, is tested in
// admin-access.test.ts and admin-resources.test.ts; here is what is different for the own tokens.

const LIST = 'GET /tokens';
const ONE = '/tokens/nightly';
const CREATED = '2026-12-20T12:00:00Z';
const SECRET = `sct_${'a'.repeat(64)}`;
const STEP_UP = problem(403, 'step-up-required');
const OUT = problem(401, 'unauthenticated');

const token = (name: string, more: object = {}, meta: object = {}): object => ({
  scopes: ['sites:read'],
  ...more,
  meta: {
    owner: 'alice',
    name,
    prefix: 'sct_11111111',
    etag: '"v1"',
    created_at: CREATED,
    ...meta,
  },
});
const tokens = (...list: object[]): Response => json({ tokens: list });
const TOKEN: ApiToken = {
  owner: 'alice',
  name: 'nightly',
  prefix: 'sct_11111111',
  etag: '"v1"',
  scopes: ['sites:read'],
  created: new Date(CREATED),
  expires: undefined,
  used: undefined,
};

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const status = (): string =>
  document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';
const columns = (name: string): string[] =>
  within(screen.getByRole('table', { name }))
    .getAllByRole('columnheader')
    .map((cell) => cell.textContent.trim());

function mine(prepare: (server: FakeServer) => void = () => undefined, role = 'user'): Opened {
  return open('tokens', (server) => {
    server.on('GET /auth/session', signedIn());
    server.on('GET /account', profile({ role }));
    server.on(LIST, tokens(token('nightly')));
    server.on('POST /auth/step-up', json({ csrf_token: TOKENS.third }));
    prepare(server);
  });
}

async function confirm({ user }: Opened): Promise<void> {
  await user.type(await screen.findByLabelText('Current password'), PASSWORD);
  await press(user, 'Confirm');
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('what a token may do, in words', () => {
  it('names the area and whether it can change something', () => {
    expect(rightsText(['sites:write', 'admin:users:read'])).toBe(
      'Sites (read and change), Admin: accounts (read)',
    );
    expect(rightsText([])).toBe('');
  });

  it('leaves what it does not know as it is', () => {
    expect(rightsText(['sites:own', 'admin:new:read', 'sites:read'])).toBe(
      'sites:own, admin:new:read, Sites (read)',
    );
  });

  it('explains the areas whose name is not enough', () => {
    expect(AREA_HINTS).toEqual({
      sites: 'token.hint.sites',
      account: 'token.hint.account',
      tokens: 'token.hint.tokens',
      'admin:users': 'token.hint.users',
      'admin:settings': 'token.hint.settings',
      'admin:tokens': 'token.hint.allTokens',
    });
    const hints = Object.values(AREA_HINTS).map((key) => t(key));
    expect(new Set(hints).size).toBe(6);
  });
});

describe('the rights a role can give', () => {
  it('are those of the permission matrix of the server', () => {
    const matrix = readFileSync(
      resolve(appRoot, '..', '..', '..', 'docs', 'api', 'permissions.md'),
      'utf8',
    );
    const rows = [
      ...matrix.matchAll(/^\| `([a-z:]+):write` \| \w+ \| (\w+) \| (\w+) \| (\w+) \|$/gm),
    ];
    expect(rows.map(([, area]) => area).toSorted()).toEqual([...AREAS].toSorted());
    for (const [at, role] of (['user', 'moderator', 'admin'] as const).entries()) {
      const allowed = rows.filter((row) => row[at + 2] === 'yes').map(([, area]) => area);
      expect([...ROLE_AREAS[role]].map(String).toSorted(), role).toEqual(allowed.toSorted());
    }
  });

  it('are offered, and those that the token has already', () => {
    expect(areasOf('user')).toEqual(['sites', 'account', 'tokens']);
    expect(areasOf('admin')).toEqual(AREAS);
    expect(areasOf(undefined)).toEqual(AREAS);
    const former = { ...TOKEN, scopes: ['admin:users:read', 'admin:new:read'] };
    expect(areasOf('user', former)).toEqual(['sites', 'account', 'tokens', 'admin:users']);
  });
});

it('takes nothing from the admin area, whose code would come along', () => {
  const root = join(appRoot, 'src', 'account');
  const files = readdirSync(root, { recursive: true, encoding: 'utf8' }).filter((name) =>
    /\.(?:ts|svelte)$/.test(name),
  );
  expect(files.length).toBeGreaterThan(20);
  expect(
    files.filter((name) => /from '[^']*\/admin\b/.test(readFileSync(join(root, name), 'utf8'))),
  ).toEqual([]);
});

describe('the page', () => {
  it('shows the tokens with everything there is to tell one by', async () => {
    mine((server) => {
      server.on(
        LIST,
        tokens(token('nightly', { expires_at: '2027-01-20T12:00:00Z' }, { last_used_at: null })),
      );
    });
    await heading('Your tokens');
    expect(columns('API tokens')).toEqual([
      'Name',
      'Begins with',
      'What it may do',
      'Created',
      'Last used',
      'Expires',
      'Actions',
    ]);
    const row = screen.getByRole('rowheader', { name: 'nightly' }).closest('tr');
    expect(row?.textContent.replace(/\s+/g, ' ')).toMatch(
      /nightly.*sct_11111111.*Sites \(read\).*Dec 20, 2026.*Never.*Jan 20, 2027/,
    );
    expect(screen.getByText(/^Is there one that you do not know\?/)).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Back to the account' }).getAttribute('href')).toBe(
      '/account',
    );
  });

  it('has no warning about unknown tokens where there is none', async () => {
    mine((server) => {
      server.on(LIST, tokens());
    });
    await screen.findByText('There is no token.');
    expect(screen.queryByText(/^Is there one that you do not know\?/)).toBeNull();
    expect(screen.queryByRole('button', { name: 'Revoke all tokens' })).toBeNull();
  });

  it.each([
    ['user', 3],
    ['moderator', 5],
    ['admin', 10],
  ])('offers a %s only the rights of the role', async (role, count) => {
    mine(undefined, role);
    await heading('Your tokens');
    const offered = screen
      .getAllByRole('combobox')
      .map((field) => (field as HTMLSelectElement).labels[0]?.textContent.trim());
    expect(offered).toEqual(
      ROLE_AREAS[role as keyof typeof ROLE_AREAS].map((area) => t(AREA_TEXTS[area])),
    );
    expect(offered).toHaveLength(count);
  });

  it('makes one after the password, and forgets the secret', async () => {
    const opened = mine((server) => {
      server.on(`PUT ${ONE}`, STEP_UP, json({ secret: SECRET }, 201));
      server.on(LIST, tokens(), tokens(token('nightly')));
    });
    const { user, server } = opened;
    await heading('Your tokens');
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'nightly');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Sites' }), 'write');
    await press(user, 'Create the token');
    await confirm(opened);
    expect(document.activeElement).toBe(await heading('The token nightly is ready'));
    expect(screen.getByText(SECRET)).toBeTruthy();
    expect(server.seen.at(-1)).toMatchObject({ operation: `PUT ${ONE}`, based: 'new' });
    expect(JSON.parse(String(server.seen.at(-1)?.body))).toMatchObject({
      scopes: ['sites:write'],
    });
    await press(user, 'Done');
    await heading('Your tokens');
    expect(document.body.innerHTML).not.toContain(SECRET);
  });

  it('shows no row of before while it reads the list after a new secret', async () => {
    const late = later();
    const { user } = mine((server) => {
      server.on(`POST ${ONE}/rotate`, json({ dry_run: true }), json({ secret: SECRET }));
      server.on(LIST, tokens(token('nightly')), late.answer);
    });
    await heading('Your tokens');
    await press(user, 'New secret for nightly');
    await heading('Make a new secret for nightly?');
    await press(user, 'New secret');
    await heading('The token nightly is ready');
    await press(user, 'Done');
    // The row of before has an old version: a change of it would be refused.
    expect(screen.queryByRole('button', { name: 'Revoke nightly' })).toBeNull();
    expect(document.body.innerHTML).not.toContain(SECRET);
    expect(document.activeElement?.textContent).toBe('Loading the list');
    late.send(tokens(token('nightly')));
    const shown = await heading('Your tokens');
    await waitFor(() => {
      expect(document.activeElement).toBe(shown);
    });
    expect(screen.getByRole('button', { name: 'Revoke nightly' })).toBeTruthy();
  });

  it('asks before it revokes one, and names the tokens of others that go with it', async () => {
    const opened = mine((server) => {
      const cascaded = [token('child'), token('robot', {}, { owner: 'backup-bot' })];
      server.on(`DELETE ${ONE}`, json({ cascaded }), json({ cascaded }));
      server.on(LIST, tokens(token('nightly')), tokens());
    });
    const { user, server } = opened;
    await heading('Your tokens');
    await press(user, 'Revoke nightly');
    expect(document.activeElement).toBe(await heading('Revoke nightly?'));
    const gone = 'These tokens are revoked with it, because it made them';
    expect(columns(gone)).toContain('Account');
    expect(within(screen.getByRole('table', { name: gone })).getByText('backup-bot')).toBeTruthy();
    expect(server.seen.at(-1)?.url).toMatch(/\/api\/v1\/tokens\/nightly\?dry_run=true$/);
    await press(user, 'Revoke');
    await waitFor(() => {
      expect(status()).toBe('The token nightly is revoked.');
    });
    expect(server.operations().filter((name) => name === `DELETE ${ONE}`)).toHaveLength(2);
  });

  it('gives one a new secret', async () => {
    const { user } = mine((server) => {
      server.on(`POST ${ONE}/rotate`, json({ dry_run: true }), json({ secret: SECRET }));
    });
    await heading('Your tokens');
    await press(user, 'New secret for nightly');
    await heading('Make a new secret for nightly?');
    await press(user, 'New secret');
    await heading('The token nightly is ready');
    expect(screen.getByText(SECRET)).toBeTruthy();
  });

  it('changes one, and shows before and after in words', async () => {
    const { user, server } = mine((fake) => {
      fake.on(`PUT ${ONE}`, json({ result: 'updated' }));
    });
    await heading('Your tokens');
    await press(user, 'Change nightly');
    await heading('Change nightly');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Own account' }), 'read');
    await press(user, 'Continue');
    await heading('Change nightly?');
    expect(screen.getByRole('row', { name: /^What it may do/ }).textContent).toMatch(
      /Sites \(read\)\s*(?:Then)?\s*Sites \(read\), Own account \(read\)/,
    );
    await press(user, 'Change');
    await waitFor(() => {
      expect(status()).toBe('The token nightly is changed.');
    });
    expect(server.seen.findLast(({ operation }) => operation === `PUT ${ONE}`)).toMatchObject({
      based: '"v1"',
      body: '{"scopes":["sites:read","account:read"],"expires_at":null}',
    });
  });

  it('revokes all of them after a question', async () => {
    const { user, server } = mine((fake) => {
      fake.on('DELETE /tokens', json({ tokens: [token('nightly'), token('child')] }));
      fake.on(LIST, tokens(token('nightly')), tokens());
    });
    await heading('Your tokens');
    await press(user, 'Revoke all tokens');
    expect(document.activeElement).toBe(await heading('Revoke all your tokens?'));
    expect(columns('These tokens are revoked')).not.toContain('Account');
    expect(server.seen.at(-1)?.url).toMatch(/\/api\/v1\/tokens\?dry_run=true$/);
    await press(user, 'Revoke all tokens');
    await waitFor(() => {
      expect(status()).toBe('2 tokens are revoked.');
    });
  });

  it.each([
    [problem(409, 'limit-reached'), /^This account has as many tokens as it can have/],
    ['lost', /nothing has changed so far/],
    [problem(500, 'internal'), /nothing has changed so far/],
  ] as const)('says why nothing was made: %#', async (answer, text) => {
    const { user } = mine((server) => {
      server.on(`PUT ${ONE}`, answer);
      server.on(LIST, tokens());
    });
    await heading('Your tokens');
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'nightly');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Sites' }), 'read');
    await press(user, 'Create the token');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
  });

  it('says at the field which right the role does not allow', async () => {
    const { user } = mine((server) => {
      server.on(`PUT ${ONE}`, wrongFields({ 'scopes/0': 'invalid_value' }));
      server.on(LIST, tokens());
    });
    await heading('Your tokens');
    await user.type(screen.getByRole('textbox', { name: 'Name' }), 'nightly');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Sites' }), 'read');
    await press(user, 'Create the token');
    await screen.findByText('The role of the account does not allow this.');
    expect(document.activeElement).toBe(screen.getByRole('combobox', { name: 'Sites' }));
  });

  it('shows the list as it is after a change in another tab', async () => {
    const { user } = mine((server) => {
      server.on(`DELETE ${ONE}`, problem(412, 'precondition-failed'));
      server.on(LIST, tokens(token('nightly')), tokens(token('nightly'), token('weekly')));
    });
    await heading('Your tokens');
    await press(user, 'Revoke nightly');
    await screen.findByRole('rowheader', { name: 'weekly' });
    expect(alertText()).toMatch(/changed/);
  });

  it('lets a visitor without a session sign in first', async () => {
    const { navigations } = mine((server) => {
      server.on('GET /auth/session', signedOut());
    });
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Ftokens', { replace: true }]]);
    });
  });

  it('goes to the login when the session has ended meanwhile', async () => {
    const { user, server, navigations } = mine((fake) => {
      fake.on(`DELETE ${ONE}`, OUT);
    });
    await heading('Your tokens');
    server.on('GET /auth/session', signedOut());
    await press(user, 'Revoke nightly');
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Ftokens', { replace: true }]]);
    });
  });

  it('says that the server refused', async () => {
    mine((server) => {
      server.on(LIST, problem(403, 'forbidden'));
    });
    expect(
      (await screen.findByText(/^The server refused the request\./)).getAttribute('role'),
    ).toBe('alert');
  });

  it.each(['GET /auth/session', 'GET /account'])(
    'can be asked again without an answer to %s',
    async (operation) => {
      const { user, server } = mine((fake) => {
        fake.on(operation, 'lost');
      });
      const again = await screen.findByRole('button', { name: 'Try again' });
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile());
      await user.click(again);
      await heading('Your tokens');
    },
  );

  it.each(['GET /auth/session', 'GET /account'])(
    'stays quiet when the visitor leaves before the answer to %s',
    async (operation) => {
      const wait = later();
      const { server, navigations, unmount } = mine((fake) => {
        fake.on(operation, wait.answer);
      });
      await waitFor(() => {
        expect(server.seen.map((call) => call.operation)).toContain(operation);
      });
      unmount();
      wait.send(operation === 'GET /account' ? profile() : signedOut());
      await new Promise((resolve) => {
        setTimeout(resolve, 0);
      });
      expect(navigations).toEqual([]);
      expect(server.seen.map((call) => call.operation)).not.toContain(LIST);
    },
  );
});
