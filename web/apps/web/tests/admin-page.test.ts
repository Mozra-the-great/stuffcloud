import { screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toast } from '@mozra-the-great/kern';
import { i18n } from '../src/i18n/index.ts';
import {
  group,
  json,
  later,
  PASSWORD,
  problem,
  profile,
  signedIn,
  signedOut,
  TOKENS,
  wrongFields,
  written,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { settle } from './app-helpers.ts';

const SESSION = 'GET /auth/session';
const ACCOUNT = 'GET /account';
const DAYS = '/settings/tokens';
const NAMES = '/settings/reserved-names';
const SIGNUP = '/settings/signup';
const NOTHING = problem(404, 'not-found');
const CONFLICT = problem(412, 'precondition-failed');

const heading = (name: string, level = 2): Promise<HTMLElement> =>
  screen.findByRole('heading', { level, name });
const field = (name: string): HTMLInputElement => screen.getByRole('textbox', { name });
const days = (): HTMLInputElement => field('Longest life in days');
const status = (): string =>
  document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';
const table = (name: string): string[] =>
  within(screen.getByRole('table', { name }))
    .getAllByRole('row')
    .slice(1)
    .map((row) =>
      [...row.querySelectorAll('th, td')].map((cell) => cell.textContent.trim()).join(' | '),
    );

function admin(page: string | undefined, prepare: (server: FakeServer) => void): Opened {
  return open(
    'admin',
    (server) => {
      server.on(SESSION, signedIn());
      server.on(ACCOUNT, profile({ role: 'admin' }));
      prepare(server);
    },
    '',
    page,
  );
}

/** The page of the token limits, loaded. */
async function limits(
  answer: Response,
  prepare: (server: FakeServer) => void = () => undefined,
): Promise<Opened> {
  const opened = admin('token-limits', (server) => {
    server.on(`GET ${DAYS}`, answer);
    prepare(server);
  });
  await heading('Setting');
  return opened;
}

async function type({ user }: Opened, value: string): Promise<void> {
  await user.clear(days());
  await user.type(days(), value);
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  vi.restoreAllMocks();
});

describe('who gets into the admin area', () => {
  it('shows an admin the pages', async () => {
    admin(undefined, () => undefined);
    const link = await screen.findByRole('link', { name: 'Registration' });
    expect(link.getAttribute('href')).toBe('/admin/sign-up');
    expect(screen.getAllByRole('link').map((one) => one.getAttribute('href'))).toEqual([
      '/admin/users',
      '/admin/sign-up',
      '/admin/second-factor',
      '/admin/single-sign-on',
      '/admin/provider-only',
      '/admin/invitations',
      '/admin/reset-link',
      '/admin/mail',
      '/admin/secrets',
      '/admin/reserved-names',
      '/admin/zones',
      '/admin/quotas',
      '/admin/usage',
      '/admin/reports',
      '/admin/blocklist',
      '/admin/lifetimes',
      '/admin/texts',
      '/admin/archives',
      '/admin/anonymous-sites',
      '/admin/service-accounts',
      '/admin/tokens',
      '/admin/token-limits',
      '/admin/tools',
      '/admin/legal',
      '/admin/audit',
      '/admin/season',
      '/account',
    ]);
    expect(screen.getByRole('heading', { level: 1 }).textContent.trim()).toBe('Admin area');
  });

  it.each(['user', 'moderator'])(
    'explains it to the role %s, without asking for a setting',
    async (role) => {
      const { server } = admin('token-limits', (fake) => {
        fake.on(ACCOUNT, profile({ role }));
      });
      await screen.findByText(/^Only an admin of this server can use this area\./);
      expect(screen.getByRole('link', { name: 'Back to the account' })).toBeTruthy();
      expect(screen.queryByRole('textbox')).toBeNull();
      expect(server.operations()).toEqual([SESSION]);
    },
  );

  it('sends a visitor without a session to the login page and back', async () => {
    const { navigations } = admin('season', (server) => {
      server.on(SESSION, signedOut());
    });
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Fadmin%2Fseason', { replace: true }]]);
    });
  });

  it('says that an address is none of the admin area, without asking the server', async () => {
    const { server } = admin('nothing', () => undefined);
    await heading('There is no such admin page', 1);
    expect(screen.getByRole('link', { name: 'Back to the admin area' }).getAttribute('href')).toBe(
      '/admin',
    );
    await settle();
    expect(server.seen).toEqual([]);
  });

  it.each([
    ['the session', SESSION],
    ['the profile', ACCOUNT],
  ])('offers to try again when %s does not arrive', async (_name, operation) => {
    const { user } = admin(undefined, (server) => {
      server.on(operation, 'lost', operation === SESSION ? signedIn() : profile({ role: 'admin' }));
    });
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    await screen.findByRole('link', { name: 'Registration' });
  });

  it.each([SESSION, ACCOUNT])('does nothing after the visitor has left (%s)', async (operation) => {
    const { answer, send } = later();
    const { unmount, navigations, server } = admin('season', (fake) => {
      fake.on(operation, answer);
    });
    await waitFor(() => {
      expect(server.seen.map((call) => call.operation)).toContain(operation);
    });
    unmount();
    send(operation === SESSION ? signedOut() : profile({ role: 'admin' }));
    await settle();
    expect(navigations).toEqual([]);
    expect(server.seen.map((call) => call.operation)).not.toContain('GET /settings/appearance');
  });

  it('links the area on the account page of an admin only', async () => {
    const show = (role: string): void => {
      open('account', (server) => {
        server.on(SESSION, signedIn());
        server.on(ACCOUNT, profile({ role }));
        server.on('GET /account/second-factor', problem(500, 'internal'));
      });
    };
    show('admin');
    expect((await screen.findByRole('link', { name: 'Admin area' })).getAttribute('href')).toBe(
      '/admin',
    );
    document.body.replaceChildren();
    show('user');
    await screen.findByText('alice@example.com');
    expect(screen.queryByRole('link', { name: 'Admin area' })).toBeNull();
  });
});

describe('a settings form', () => {
  it('shows the default of a group that was never written, and creates it', async () => {
    const opened = await limits(NOTHING, (server) => {
      server.on(`PUT ${DAYS}`, written('created', { admin_max_days: 30 }));
    });
    expect(days().value).toBe('90');
    expect(screen.getByText('Never changed: the default applies.')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Reset to the default' })).toBeNull();
    await type(opened, '30');
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(opened.server.seen.at(-1)).toMatchObject({
      based: 'new',
      body: '{"admin_max_days":30}',
    });
    expect(screen.getByText(/^Last changed on Dec 21, 2026/)).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Reset to the default' })).toBeTruthy();
  });

  it('bases the next write on the version of the last one', async () => {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(
        `PUT ${DAYS}`,
        written('updated', { admin_max_days: 31 }, '"v2"'),
        written('unchanged', { admin_max_days: 31 }, '"v2"'),
      );
    });
    await type(opened, '31');
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toMatch(/^It was already set like this/);
    });
    expect(opened.server.seen.slice(-2).map((call) => call.based)).toEqual(['"v1"', '"v2"']);
  });

  it('previews what would change without saving it', async () => {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(
        `PUT ${DAYS}`,
        written('updated', { admin_max_days: 1 }),
        written('unchanged', { admin_max_days: 30 }, '"v1"'),
      );
    });
    await type(opened, '1');
    await press(opened.user, 'Preview');
    await waitFor(() => {
      expect(status()).toBe('Saving would change 1 setting. Nothing is saved yet.');
    });
    expect(table('What would change')).toEqual(['Longest life in days | 30 days | 1 day']);
    expect(opened.server.seen.at(-1)?.url).toMatch(/\?dry_run=true$/);
    expect(days().value).toBe('1');
    // What is typed next is something else than what the preview was about.
    await type(opened, '30');
    expect(screen.queryByRole('table')).toBeNull();
    expect(status()).toBe('');
    await press(opened.user, 'Preview');
    await waitFor(() => {
      expect(status()).toBe('Saving would change nothing.');
    });
    // Enter saves, whatever button was pressed before.
    opened.server.on(`PUT ${DAYS}`, written('updated', { admin_max_days: 30 }));
    await opened.user.type(days(), '{Enter}');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(opened.server.seen.at(-1)?.url).not.toContain('dry_run');
  });

  it('says what is wrong with a field before asking, and leads there', async () => {
    const opened = await limits(group({ admin_max_days: 30 }));
    await type(opened, '400');
    await press(opened.user, 'Save');
    await screen.findByText('Enter a whole number from 1 to 365.');
    expect(document.activeElement).toBe(days());
    expect(opened.server.operations().filter((one) => one.startsWith('PUT'))).toEqual([]);
    await opened.user.type(days(), '1');
    expect(screen.queryByText('Enter a whole number from 1 to 365.')).toBeNull();
  });

  it('says what the server does not take', async () => {
    const opened = admin('reserved-names', (server) => {
      server.on(`GET ${NAMES}`, group({ names: ['shop'] }));
      server.on(
        `PUT ${NAMES}`,
        wrongFields({ 'names/1': 'invalid_value' }),
        wrongFields({ x: 'y' }),
      );
    });
    await heading('Setting');
    await opened.user.type(field('Reserved names'), '\nX');
    await press(opened.user, 'Save');
    await screen.findByText(/^Not possible: name number 2\./);
    expect(document.activeElement).toBe(field('Reserved names'));
    expect(opened.server.seen.at(-1)?.body).toBe('{"names":["shop","x"]}');
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
  });

  it('resets to the default after a question', async () => {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`DELETE ${DAYS}`, problem(500, 'internal'), written('deleted'));
    });
    await press(opened.user, 'Reset to the default');
    const question = await heading('Reset this setting?');
    expect(document.activeElement).toBe(question);
    expect(screen.getByText('Then a token with admin rights lives at most 90 days.')).toBeTruthy();
    await press(opened.user, 'Cancel');
    expect(document.activeElement).toBe(await heading('Setting'));
    expect(opened.server.operations().filter((one) => one.startsWith('DELETE'))).toEqual([]);

    await press(opened.user, 'Reset to the default');
    await press(opened.user, 'Reset');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    await heading('Reset this setting?');
    await press(opened.user, 'Reset');
    await heading('Setting');
    expect(status()).toBe('The default applies again.');
    expect(alertText()).toBe('');
    expect(days().value).toBe('90');
    expect(opened.server.seen.at(-1)).toMatchObject({ based: '"v1"', body: '' });
  });

  it('warns when the setting is managed as code, and says what became of that', async () => {
    const mark = (after: boolean): Response =>
      json({
        result: 'updated',
        diff: [{ pointer: '/meta/managed', before: !after, after }],
        resource: { admin_max_days: 30, meta: { etag: '"v2"', managed: after } },
      });
    const hint = /^This setting is managed as code\./;
    const opened = await limits(
      json({ admin_max_days: 30, meta: { etag: '"v1"', managed: true } }),
      (server) => {
        server.on(`PUT ${DAYS}`, mark(false), mark(true));
        server.on(
          `DELETE ${DAYS}`,
          json({ result: 'deleted', diff: [{ pointer: '/meta/managed', before: true }] }),
        );
      },
    );
    expect(screen.getByText(hint)).toBeTruthy();
    // It is a hint and no lock.
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved. It is no longer managed as code.');
    });
    expect(screen.queryByText(hint)).toBeNull();
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved. It is managed as code from now on.');
    });
    await press(opened.user, 'Reset to the default');
    await heading('Reset this setting?');
    expect(screen.getByText(/^It also loses the mark "managed as code"/)).toBeTruthy();
    await press(opened.user, 'Reset');
    await heading('Setting');
    expect(status()).toBe('The default applies again. It is no longer managed as code.');
  });

  it('asks for the password where the server wants it, and goes on', async () => {
    const stale = problem(403, 'step-up-required');
    const opened = admin('sign-up', (server) => {
      server.on(`GET ${SIGNUP}`, group({ mode: 'invite-only' }));
      server.on(`PUT ${SIGNUP}`, stale, written('updated', { mode: 'open' }));
      server.on('POST /auth/step-up', json({ csrf_token: TOKENS.third }));
    });
    await heading('Setting');
    await opened.user.click(screen.getByRole('radio', { name: /^Everybody/ }));
    await press(opened.user, 'Save');
    await heading('Enter your password again');
    await opened.user.type(screen.getByLabelText('Current password'), PASSWORD);
    await opened.user.keyboard('{Enter}');
    expect(document.activeElement).toBe(await heading('Setting'));
    expect(status()).toBe('Saved.');
    expect(opened.server.seen.at(-1)).toMatchObject({
      token: TOKENS.third,
      body: '{"mode":"open"}',
      based: '"v1"',
    });
  });

  it('goes back to the question when the reset fails after the password', async () => {
    const stale = problem(403, 'step-up-required');
    const opened = admin('sign-up', (server) => {
      server.on(`GET ${SIGNUP}`, group({ mode: 'open' }));
      server.on(`DELETE ${SIGNUP}`, stale);
      server.on('POST /auth/step-up', json({ csrf_token: TOKENS.third }));
    });
    await heading('Setting');
    await press(opened.user, 'Reset to the default');
    await press(opened.user, 'Reset');
    await heading('Enter your password again');
    await press(opened.user, 'Cancel');
    await heading('Setting');
    opened.server.on(`DELETE ${SIGNUP}`, stale, problem(500, 'internal'));
    await press(opened.user, 'Reset to the default');
    await press(opened.user, 'Reset');
    await heading('Enter your password again');
    await opened.user.type(screen.getByLabelText('Current password'), PASSWORD);
    await opened.user.keyboard('{Enter}');
    // The password is confirmed; the reset itself failed and can be tried again.
    expect(document.activeElement).toBe(await heading('Reset this setting?'));
    expect(alertText()).not.toBe('');
  });

  it('goes back to the login page when the session has ended, and explains a lost role', async () => {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`PUT ${DAYS}`, problem(401, 'unauthenticated'));
      server.on(SESSION, signedIn(), signedOut());
    });
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(opened.navigations).toEqual([
        ['/login?next=%2Fadmin%2Ftoken-limits', { replace: true }],
      ]);
    });
    document.body.replaceChildren();
    const second = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`PUT ${DAYS}`, problem(403, 'forbidden'));
    });
    await press(second.user, 'Save');
    await screen.findByText(/^Only an admin of this server/);
  });

  it('offers to load again', async () => {
    const opened = admin('token-limits', (server) => {
      server.on(`GET ${DAYS}`, 'lost', group({ admin_max_days: 30 }));
    });
    await opened.user.click(await screen.findByRole('button', { name: 'Load again' }));
    await heading('Setting');
    expect(alertText()).toBe('');
  });

  it('leads out when reading is not allowed or the session has ended', async () => {
    admin('token-limits', (server) => {
      server.on(`GET ${DAYS}`, problem(403, 'forbidden'));
    });
    await screen.findByText(/^Only an admin of this server/);
    document.body.replaceChildren();
    const { navigations } = admin('token-limits', (server) => {
      server.on(`GET ${DAYS}`, problem(401, 'unauthenticated'));
      server.on(SESSION, signedIn(), signedOut());
    });
    await waitFor(() => {
      expect(navigations).toHaveLength(1);
    });
  });

  it('tells a visitor who has left that it was saved', async () => {
    const { answer, send } = later();
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`PUT ${DAYS}`, answer);
    });
    const told = vi.spyOn(toast, 'ok');
    await press(opened.user, 'Save');
    opened.unmount();
    send(written('updated', { admin_max_days: 30 }));
    await waitFor(() => {
      expect(told).toHaveBeenCalledExactlyOnceWith('Saved.');
    });
  });
});

describe('a conflict', () => {
  /** Saves 50 days on top of version 1, while the server holds `now`. */
  async function conflict(now: Response): Promise<Opened> {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`GET ${DAYS}`, group({ admin_max_days: 30 }), now);
      server.on(`PUT ${DAYS}`, CONFLICT);
    });
    await type(opened, '50');
    await press(opened.user, 'Save');
    return opened;
  }

  it('shows both versions and overwrites nothing', async () => {
    const opened = await conflict(group({ admin_max_days: 7 }, '"v5"'));
    const title = await heading('This setting was changed in the meantime');
    expect(document.activeElement).toBe(title);
    expect(table('Both versions')).toEqual(['Longest life in days | 7 days | 50 days']);
    expect(opened.server.operations().filter((one) => one.startsWith('PUT'))).toHaveLength(1);
    await press(opened.user, 'Take the version of the server');
    expect(document.activeElement).toBe(await heading('Setting'));
    expect(days().value).toBe('7');
    expect(alertText()).toBe('');
  });

  it('lets the visitor go on with their version, on top of the new one', async () => {
    const opened = await conflict(group({ admin_max_days: 7 }, '"v5"'));
    await heading('This setting was changed in the meantime');
    await press(opened.user, 'Go on with mine');
    await heading('Setting');
    expect(days().value).toBe('50');
    expect(alertText()).toMatch(/^Nothing is saved yet\./);
    opened.server.on(`PUT ${DAYS}`, written('updated', { admin_max_days: 50 }));
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(opened.server.seen.at(-1)?.based).toBe('"v5"');
    expect(alertText()).toBe('');
  });

  it('shows the default when somebody has reset the group', async () => {
    await conflict(problem(404, 'not-found'));
    await heading('This setting was changed in the meantime');
    expect(table('Both versions')).toEqual(['Longest life in days | 90 days | 50 days']);
  });

  it('is none when the server already holds what was wanted', async () => {
    await conflict(group({ admin_max_days: 50 }, '"v5"'));
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('says so when the new version cannot be read', async () => {
    const opened = await conflict(problem(500, 'internal'));
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    expect(days().value).toBe('50');
    expect(opened.server.operations().filter((one) => one.startsWith('PUT'))).toHaveLength(1);
  });

  it('asks again before a reset removes the version of somebody else', async () => {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`GET ${DAYS}`, group({ admin_max_days: 30 }), group({ admin_max_days: 7 }, '"v5"'));
      server.on(`DELETE ${DAYS}`, CONFLICT, written('deleted'));
    });
    await press(opened.user, 'Reset to the default');
    await press(opened.user, 'Reset');
    await heading('This setting was changed in the meantime');
    expect(table('Both versions')).toEqual(['Longest life in days | 7 days | 90 days']);
    await press(opened.user, 'Go on with mine');
    await heading('Setting');
    expect(alertText()).toMatch(/^Nothing is reset yet\./);
    await press(opened.user, 'Reset to the default');
    await press(opened.user, 'Reset');
    await waitFor(() => {
      expect(status()).toBe('The default applies again.');
    });
    expect(opened.server.seen.at(-1)?.based).toBe('"v5"');
  });

  it('is none when somebody else has already reset it', async () => {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`GET ${DAYS}`, group({ admin_max_days: 30 }), problem(404, 'not-found'));
      server.on(`DELETE ${DAYS}`, problem(404, 'not-found'));
    });
    await press(opened.user, 'Reset to the default');
    await press(opened.user, 'Reset');
    await heading('Setting');
    expect(status()).toBe('The default applies again.');
  });
});

describe('an answer that is lost', () => {
  async function lost(now: Response): Promise<Opened> {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`GET ${DAYS}`, group({ admin_max_days: 30 }), now);
      server.on(`PUT ${DAYS}`, 'lost');
    });
    await type(opened, '50');
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(alertText()).toMatch(/^The server did not answer, so it is not certain/);
    });
    await press(opened.user, 'Check now');
    return opened;
  }

  it('was saved', async () => {
    await lost(group({ admin_max_days: 50 }, '"v2"'));
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(alertText()).toBe('');
    expect(screen.queryByRole('button', { name: 'Check now' })).toBeNull();
  });

  it('was not saved', async () => {
    await lost(group({ admin_max_days: 30 }));
    await waitFor(() => {
      expect(alertText()).toMatch(/^The change did not reach the server\./);
    });
    expect(days().value).toBe('50');
  });

  it('met a change of somebody else', async () => {
    await lost(group({ admin_max_days: 7 }, '"v5"'));
    await heading('This setting was changed in the meantime');
  });

  it('can be checked again when that fails too', async () => {
    await lost(problem(500, 'internal'));
    await waitFor(() => {
      expect(alertText()).not.toMatch(/^The server did not answer, so/);
    });
    expect(screen.getByRole('button', { name: 'Check now' })).toBeTruthy();
  });

  it('is nothing to check after a preview', async () => {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`PUT ${DAYS}`, 'lost');
    });
    await press(opened.user, 'Preview');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    expect(screen.queryByRole('button', { name: 'Check now' })).toBeNull();
  });
});

describe('the season page', () => {
  it('saves a decoration by its name', async () => {
    const opened = admin('season', (server) => {
      server.on('GET /settings/appearance', group({ season: 'off' }));
      server.on('PUT /settings/appearance', written('updated', { season: 'pride' }));
    });
    await heading('Setting');
    const select = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Decoration' });
    expect(select.value).toBe('off');
    await opened.user.selectOptions(select, 'Pride');
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(opened.server.seen.at(-1)?.body).toBe('{"season":"pride"}');
  });
});

describe('a failure of any kind', () => {
  const FAILURES: readonly (readonly [string, () => Response | 'lost'])[] = [
    ['too many requests', (): Response => problem(429, 'rate-limited', { 'retry-after': '5' })],
    ['a locked second factor', (): Response => problem(429, 'second-factor-locked')],
    ['a second factor out of order', (): Response => problem(503, 'second-factor-unavailable')],
    ['a request the server refuses', (): Response => problem(400, 'x')],
    ['an error of the server', (): Response => problem(500, 'internal')],
    ['no answer', (): 'lost' => 'lost'],
  ];
  const said = (): Promise<void> =>
    waitFor(() => {
      expect(alertText()).not.toBe('');
    });

  it.each(FAILURES)('is said by a settings form: %s', async (_name, failure) => {
    const opened = await limits(group({ admin_max_days: 30 }), (server) => {
      server.on(`PUT ${DAYS}`, failure());
      server.on(`DELETE ${DAYS}`, failure());
    });
    await press(opened.user, 'Preview');
    await said();
    await press(opened.user, 'Save');
    await said();
    await press(opened.user, 'Reset to the default');
    expect(alertText()).toBe('');
    await press(opened.user, 'Reset');
    await said();
    opened.unmount();
    admin('token-limits', (server) => {
      server.on(`GET ${DAYS}`, failure());
    });
    await screen.findByRole('button', { name: 'Load again' });
    await said();
  });

  it.each(FAILURES)('is said by the page of the stored secrets: %s', async (_name, failure) => {
    const opened = admin('secrets', (server) => {
      server.on(
        'GET /admin/secrets',
        failure(),
        json({
          writable: true,
          active_key: 'b',
          keys: [{ id: 'a', configured: true, secrets: 1 }],
          unavailable: [],
        }),
      );
      server.on('POST /admin/secrets/rewrap', failure());
    });
    const again = await screen.findByRole('button', { name: 'Load again' });
    await said();
    await opened.user.click(again);
    await heading('Secrets can be stored');
    expect(alertText()).toBe('');
    await press(opened.user, 'Encrypt with the active key');
    await said();
  });
});
