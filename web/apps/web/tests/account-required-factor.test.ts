import { toast } from '@mozra-the-great/kern';
import { screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { keepTrip } from '../src/account/provider/trip.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  factor,
  group,
  json,
  later,
  PASSWORD,
  problem,
  profile,
  signedIn,
  signedOut,
  TOKENS,
  written,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { settle } from './app-helpers.ts';
import { added, fakeWebAuthn, passkey, passkeys, startedCreation } from './passkey-helpers.ts';

// An account that has to set up a second factor before anything else works (#514, ADR 0077): where it is led, what the
// pages offer it, and the page of the admin area that asks for it.

const READ = 'GET /auth/session';
const LOGIN = 'POST /auth/login';
const LEAVE = 'DELETE /auth/session';
const STATE = 'GET /account/second-factor';
const START = 'POST /account/totp';
const CONFIRM = 'POST /account/totp/confirm';
const OFF = 'DELETE /account/totp';
const LIST = 'GET /account/passkeys';
const NEXT = 'next=%2Ftools%3Fcategory%3Dpdf';
const SECRET = 'ABCDEFGH'.repeat(4);
const CODES = ['AAAA-BBBB-CCCC-DDDD', 'EEEE-FFFF-GGGG-HHHH'];
const NEEDED = /^This server asks for a second factor for your account\. Set one up to go on/;
const NEEDED_AFTER = /^This server asks for a second factor for your account\. Without this one/;

const held = (): Response => signedIn(TOKENS.second, { second_factor_setup_required: true });
const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const target = (name: string): string | null =>
  screen.getByRole('link', { name }).getAttribute('href');
const back = (): HTMLElement | null => screen.queryByRole('link', { name: 'Back to the account' });

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  window.history.replaceState(null, '', '/');
  window.localStorage.clear();
  window.sessionStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('the way to the set-up', () => {
  const SET_UP = [`/account/second-factor?${NEXT}`, { replace: true }];

  it('is where a sign-in ends, and it keeps where they wanted to go', async () => {
    const { user, navigations } = open(
      'login',
      (server) => {
        server.on(LOGIN, held());
      },
      NEXT,
    );
    await user.type(screen.getByRole('textbox', { name: 'Login name or e-mail address' }), 'alice');
    await user.type(screen.getByLabelText('Password'), `${PASSWORD}{Enter}`);
    await waitFor(() => {
      expect(navigations).toEqual([SET_UP]);
    });
  });

  it('is where the login page sends somebody who is signed in already', async () => {
    const { navigations } = open(
      'login',
      (server) => {
        server.on(READ, held());
      },
      NEXT,
    );
    await waitFor(() => {
      expect(navigations).toEqual([SET_UP]);
    });
  });

  it('is where a sign-in through the provider ends', async () => {
    keepTrip({ purpose: 'sign-in', next: '/tools?category=pdf' });
    window.history.replaceState(null, '', `/login/oidc?state=${'5a'.repeat(32)}&code=c0de`);
    const { navigations } = open('provider', (server) => {
      server.on('POST /auth/oidc', held());
    });
    await waitFor(() => {
      expect(navigations).toEqual([SET_UP]);
    });
  });

  it('starts at every page that needs a whole session: they lead to the login page', async () => {
    const { navigations } = open('tokens', (server) => {
      server.on(READ, held());
    });
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Ftokens', { replace: true }]]);
    });
  });
});

describe('the page of the second factor', () => {
  async function page(prepare: (server: FakeServer) => void = () => undefined): Promise<Opened> {
    const opened = open(
      'factor',
      (server) => {
        server.on(READ, held());
        server.on(STATE, factor('off', { required: true }));
        prepare(server);
      },
      NEXT,
    );
    await heading('The second factor is off');
    return opened;
  }

  it('says why, and offers everything that works and nothing else', async () => {
    await page();
    expect(screen.getByText(NEEDED)).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Set up' })).toBeTruthy();
    expect(target('Use a passkey instead')).toBe(`/account/passkeys?${NEXT}`);
    expect(target('Delete the account')).toBe('/account/data');
    expect(screen.getByRole('button', { name: 'Sign out' })).toBeTruthy();
    expect(back()).toBeNull();
  });

  it('says none of that to anybody else', async () => {
    open('factor', (server) => {
      server.on(READ, signedIn());
      server.on(STATE, factor('off', { required: false }));
    });
    await heading('The second factor is off');
    expect(screen.queryByText(NEEDED)).toBeNull();
    expect(screen.queryByRole('link', { name: 'Use a passkey instead' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Delete the account' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Sign out' })).toBeNull();
    expect(back()).not.toBeNull();
  });

  it('leads on when the recovery codes are saved', async () => {
    const { user, navigations } = await page((server) => {
      server.on(START, json({ secret: SECRET, uri: 'otpauth://totp/x', issuer: 'x' }, 201));
      server.on(CONFIRM, json({ codes: CODES, csrf_token: TOKENS.third }));
    });
    await press(user, 'Set up');
    await heading('Connect your authenticator app');
    await user.type(
      screen.getByRole('textbox', { name: 'Code from your authenticator app' }),
      '123456{Enter}',
    );
    await heading('Save your recovery codes');
    expect(navigations).toEqual([]);
    await press(user, 'I have saved them');
    expect(navigations).toEqual([['/tools?category=pdf', { replace: true }]]);
  });

  it('comes back here after a sign-in when the session ends meanwhile', async () => {
    const { user, server, navigations } = await page((fake) => {
      fake.on(START, problem(401, 'unauthenticated'));
    });
    server.on(READ, signedOut());
    await press(user, 'Set up');
    await waitFor(() => {
      expect(navigations).toEqual([
        [`/login?next=${encodeURIComponent(`/account/second-factor?${NEXT}`)}`, { replace: true }],
      ]);
    });
  });

  it('signs out, once', async () => {
    const slow = later();
    const { server, navigations } = await page((fake) => {
      fake.on(LEAVE, slow.answer);
    });
    const button = screen.getByRole('button', { name: 'Sign out' });
    button.click();
    await settle();
    button.click();
    slow.send(new Response(null, { status: 204 }));
    await waitFor(() => {
      expect(navigations).toEqual([['/login', { replace: true }]]);
    });
    expect(server.operations().filter((name) => name === LEAVE)).toHaveLength(1);
    expect(screen.getByText('You are signed out.')).toBeTruthy();
  });

  it.each([
    ['lost' as const, /does not answer/],
    [problem(499, 'odd'), /./],
  ])('says that signing out did not work, and stays (%#)', async (step, text) => {
    const { user, navigations } = await page((server) => {
      server.on(LEAVE, step);
    });
    expect(alertText()).toBe('');
    await press(user, 'Sign out');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Sign out' }));
    expect(navigations).toEqual([]);
  });

  it.each([
    ['needed, and there is no passkey', { required: true }, true],
    ['needed, and a passkey stays', { required: true, passkeys: 1 }, false],
    ['not needed', { required: false }, false],
  ])('says before the app is turned off what follows: %s', async (_name, more, said) => {
    const { user } = open('factor', (server) => {
      server.on(READ, signedIn());
      server.on(STATE, factor('active', more));
      server.on(OFF, 'lost');
    });
    await heading('The second factor is on');
    expect(screen.queryByText(NEEDED_AFTER)).toBeNull();
    await press(user, 'New recovery codes');
    expect(screen.queryByText(NEEDED_AFTER)).toBeNull();
    await press(user, 'Cancel');
    await press(user, 'Turn off');
    expect(screen.queryByText(NEEDED_AFTER) !== null).toBe(said);
  });
});

describe('the page of the passkeys', () => {
  async function page(
    session: Response,
    list: Response,
    more: Readonly<Record<string, unknown>>,
    prepare: (server: FakeServer) => void = () => undefined,
  ): Promise<Opened> {
    fakeWebAuthn();
    const opened = open(
      'passkeys',
      (server) => {
        server.on(READ, session);
        server.on(LIST, list);
        server.on(STATE, factor('off', more));
        server.on('GET /features', json({ mail: false, passkeys: true }));
        prepare(server);
      },
      NEXT,
    );
    await waitFor(() => {
      expect(screen.getAllByRole('heading', { level: 2 }).length).toBeGreaterThan(0);
    });
    return opened;
  }

  it('says why, and leads to what works', async () => {
    await page(held(), passkeys(), { required: true });
    expect(screen.getByText(NEEDED)).toBeTruthy();
    expect(back()).toBeNull();
    expect(screen.getAllByRole('link').map((link) => link.getAttribute('href'))).toContain(
      `/account/second-factor?${NEXT}`,
    );
  });

  it('says none of that to anybody else', async () => {
    await page(signedIn(), passkeys(), { required: false });
    expect(screen.queryByText(NEEDED)).toBeNull();
    expect(back()).not.toBeNull();
    expect(screen.getAllByRole('link').map((link) => link.getAttribute('href'))).toContain(
      '/account/second-factor',
    );
  });

  it('leads on when the recovery codes of the first one are saved', async () => {
    const { user, navigations } = await page(held(), passkeys(), { required: true }, (server) => {
      server.on('POST /account/passkeys/options', startedCreation());
      server.on('POST /account/passkeys', added(CODES));
    });
    await press(user, 'Add a passkey');
    await user.type(await screen.findByRole('textbox', { name: 'Name' }), 'Phone');
    await press(user, 'Create the passkey');
    await heading('Save your recovery codes');
    await press(user, 'I have saved them');
    expect(navigations).toEqual([['/tools?category=pdf', { replace: true }]]);
  });

  it.each([
    [true, NEEDED_AFTER],
    [false, /^It is your last second factor/],
  ])('says before the last one goes what follows (needed: %s)', async (required, text) => {
    const { user } = await page(signedIn(), passkeys(passkey()), { required, passkeys: 1 });
    await user.click(screen.getByRole('button', { name: /^Remove/ }));
    expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.queryByText(required ? /^It is your last/ : NEEDED_AFTER)).toBeNull();
  });
});

describe('the page of the own data', () => {
  it.each([true, false])('gives no copy yet, but deletes the account (held: %s)', async (wait) => {
    open('data', (server) => {
      server.on(READ, wait ? held() : signedIn());
      server.on('GET /account', profile());
      server.on('GET /features', json({ mail: true, password_min_length: 12, passkeys: false }));
    });
    await screen.findByRole('button', { name: 'Delete the account' });
    expect(screen.queryByRole('heading', { name: 'A copy of your data' }) === null).toBe(wait);
    expect(screen.queryAllByText(/copy/i).length === 0).toBe(wait);
    expect(screen.queryByRole('button', { name: /copy/i }) === null).toBe(wait);
    expect(back()).not.toBeNull();
  });
});

describe('the page of the admin area', () => {
  const PATH = '/settings/second-factor';
  const demand = (toSetUp: unknown, provider: unknown): object => ({
    factor_demand: { to_set_up: toSetUp, without_password: provider },
  });
  const answer = async (whom: string, more: object): Promise<Response> =>
    json({
      ...((await written('updated', { required_for: whom }).json()) as object),
      ...more,
    });
  const status = (): string =>
    screen
      .getAllByRole('status')
      .map(({ textContent }) => textContent.trim())
      .find((text) => text !== '') ?? '';
  const choose = (user: Opened['user'], name: RegExp): Promise<void> =>
    user.click(screen.getByRole('radio', { name }));
  const writes = (server: FakeServer): readonly string[] =>
    server.seen
      .filter(({ operation, url }) => operation === `PUT ${PATH}` && !url.includes('dry_run'))
      .map(({ body }) => body);

  async function page(
    whom: string | undefined,
    prepare: (server: FakeServer) => void,
  ): Promise<Opened> {
    const opened = open(
      'admin',
      (server) => {
        server.on(READ, signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on(
          `GET ${PATH}`,
          whom === undefined ? problem(404, 'not-found') : group({ required_for: whom }),
        );
        prepare(server);
      },
      '',
      'second-factor',
    );
    await heading('Setting');
    return opened;
  }

  it('asks before more people need one, says how many, and then does it', async () => {
    const two = await answer('everybody', demand(2, 1));
    const { user, server } = await page('administrators', (fake) => {
      fake.on(`PUT ${PATH}`, two);
    });
    expect(screen.getByRole('radio', { name: /^Admins/ })).toHaveProperty('checked', true);
    expect(
      screen.getByText(
        /Service accounts have none; their API tokens go on working, so look through them\.$/,
      ),
    ).toBeTruthy();
    expect(target('Your second factor')).toBe('/account/second-factor');
    await choose(user, /^Everybody/);
    await press(user, 'Save');
    expect(document.activeElement).toBe(await heading('Ask for a second factor?'));
    const told =
      '2 accounts have to set one up first. 1 account without a password is left to the sign-in provider.';
    expect(screen.getByText(told)).toBeTruthy();
    expect(
      screen.getByText('It counts at once, also for people who are signed in. Tell them before.'),
    ).toBeTruthy();
    expect(writes(server)).toEqual([]);
    await press(user, 'Save');
    await waitFor(() => {
      expect(status()).toBe(`Saved. ${told}`);
    });
    expect(writes(server)).toEqual(['{"required_for":"everybody"}']);
  });

  it('asks from the default on, and says nothing about nobody', async () => {
    const none = await answer('administrators', demand(0, 0));
    const { user, server } = await page(undefined, (fake) => {
      fake.on(`PUT ${PATH}`, none);
    });
    expect(screen.getByRole('radio', { name: /^Nobody/ })).toHaveProperty('checked', true);
    await choose(user, /^Admins/);
    await press(user, 'Save');
    await heading('Ask for a second factor?');
    expect(screen.queryByText(/set one up first\.|left to the sign-in/)).toBeNull();
    await press(user, 'Cancel');
    expect(writes(server)).toEqual([]);
  });

  it('does not ask before fewer people need one', async () => {
    const { user, server } = await page('everybody', (fake) => {
      fake.on(`PUT ${PATH}`, written('updated', { required_for: 'nobody' }));
    });
    await choose(user, /^Nobody/);
    await press(user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(writes(server)).toEqual(['{"required_for":"nobody"}']);
  });

  it('does not take half a number for one', async () => {
    const halves = [demand('2', 1), demand(2, undefined), { factor_demand: 2 }];
    for (const more of halves) {
      const step = await answer('everybody', more);
      const { user, unmount } = await page('nobody', (fake) => {
        fake.on(`PUT ${PATH}`, step);
      });
      await choose(user, /^Everybody/);
      await press(user, 'Preview');
      await waitFor(() => {
        expect(status()).toBe('Saving would change 1 setting. Nothing is saved yet.');
      });
      unmount();
    }
  });

  it.each(['before the question', 'after it'])(
    'does not let an admin shut themselves out: %s',
    async (when) => {
      const refused = problem(409, 'own-second-factor-missing');
      const fine = await answer('everybody', demand(1, 0));
      const { user, server } = await page('nobody', (fake) => {
        fake.on(`PUT ${PATH}`, ...(when === 'after it' ? [fine] : []), refused);
      });
      await choose(user, /^Everybody/);
      await press(user, 'Save');
      if (when === 'after it') {
        await heading('Ask for a second factor?');
        await press(user, 'Save');
      }
      await waitFor(() => {
        expect(alertText()).toMatch(/^Nothing was saved: your own account has no second factor/);
      });
      await heading('Setting');
      expect(screen.getByRole('radio', { name: /^Everybody/ })).toHaveProperty('checked', true);
      expect(writes(server)).toHaveLength(when === 'after it' ? 1 : 0);
    },
  );
});
