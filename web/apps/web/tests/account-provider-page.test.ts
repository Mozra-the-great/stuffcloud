import { toast } from '@mozra-the-great/kern';
import { screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { keepTrip, noteSent } from '../src/account/provider/trip.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  factor,
  json,
  later,
  PASSWORD,
  problem,
  profile,
  signedIn,
  signedOut,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { settle } from './app-helpers.ts';

// The pages of a sign-in through a provider (#36, ADR 0043): the button, the way back, the choice of a name.

const READ = 'GET /auth/session';
const FEATURES = 'GET /features';
const BEGIN = 'POST /auth/oidc/options';
const FINISH = 'POST /auth/oidc';
const NAME = 'POST /auth/oidc/account';
const LOGIN = 'POST /auth/login';
const PROVIDER = 'https://id.example.com/authorize?x=1';
const STATE = 'ab'.repeat(32);
const TICKET = 'cd'.repeat(32);

const button = (name: string): HTMLElement => screen.getByRole('button', { name });
const nameField = (): HTMLElement => screen.getByRole('textbox', { name: 'Login name' });
const calls = (server: FakeServer, operation: string): number =>
  server.operations().filter((name) => name === operation).length;
const redirect = (): Response => json({ authorization_url: PROVIDER, expires_at: 'x' });
const asked = (taken: string | null = 'alice', until = '2026-12-22T12:10:00Z'): Response =>
  json({ ticket: TICKET, taken, expires_at: until }, 202);

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  vi.restoreAllMocks();
  toast.clear();
  window.history.replaceState(null, '', '/');
  window.localStorage.clear();
  window.sessionStorage.clear();
});

describe('the button on the login page', () => {
  async function openLogin(
    prepare: (server: FakeServer) => void = () => undefined,
    query = '',
  ): Promise<Opened> {
    const opened = open(
      'login',
      (server) => {
        server.on(FEATURES, json({ mail: false, oidc: 'Example login' }));
        server.on(BEGIN, redirect());
        prepare(server);
      },
      query,
    );
    await screen.findByRole('button', { name: 'Example login' });
    return opened;
  }

  it.each([
    ['without an answer', 'lost' as const],
    ['on a server without single sign-on', json({ mail: true, passkeys: false })],
  ])('is not there %s', async (_name, step) => {
    open('login', (server) => {
      server.on(FEATURES, step);
    });
    await settle();
    expect(screen.queryByText('Or through the sign-in provider of this server:')).toBeNull();
    expect(button('Sign in')).toBeTruthy();
  });

  it('goes to the provider and keeps the page to go on to', async () => {
    const { user, navigations } = await openLogin(undefined, 'next=%2Faccount%2Ftokens');
    await press(user, 'Example login');
    await waitFor(() => {
      expect(navigations).toEqual([[PROVIDER, undefined]]);
    });
    expect(Object.fromEntries(Object.entries(window.sessionStorage))).toEqual({
      'stuffcloud.provider-trip': 'sign-in /account/tokens',
    });
    // The page stays as it is until the browser has gone, and is usable when it comes back to it.
    expect(screen.getByText('Going to the sign-in provider')).toBeTruthy();
    window.dispatchEvent(new Event('pageshow'));
    await waitFor(() => {
      expect(screen.queryByText('Going to the sign-in provider')).toBeNull();
    });
  });

  it.each([
    [problem(409, 'oidc-not-configured'), /does not use a sign-in provider any more/],
    [problem(503, 'provider-unavailable'), /The sign-in provider does not answer\./],
    ['lost' as const, /The server does not answer/],
    [problem(429, 'too-many-requests', { 'retry-after': '5' }), /Wait 5 seconds/],
  ])('says what went wrong and keeps the focus (%#)', async (step, text) => {
    const { user, navigations } = await openLogin((server) => {
      server.on(BEGIN, step);
    });
    await press(user, 'Example login');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
      expect(document.activeElement).toBe(button('Example login'));
    });
    expect(navigations).toEqual([]);
    expect(window.sessionStorage.length).toBe(0);
  });

  it('gives way to the password: a late address is not followed', async () => {
    const address = later();
    const { user, navigations } = await openLogin((server) => {
      server.on(BEGIN, address.answer);
      server.on(LOGIN, problem(401, 'invalid-credentials'));
    });
    await press(user, 'Example login');
    await user.type(screen.getByRole('textbox', { name: 'Login name or e-mail address' }), 'alice');
    await user.type(screen.getByLabelText('Password'), PASSWORD);
    await press(user, 'Sign in');
    await waitFor(() => {
      expect(alertText()).toMatch(/is wrong/);
    });
    address.send(redirect());
    await settle();
    expect(navigations).toEqual([]);
  });

  it('is not followed when the visitor has left the page', async () => {
    const address = later();
    const { user, navigations, unmount } = await openLogin((server) => {
      server.on(BEGIN, address.answer);
    });
    await press(user, 'Example login');
    unmount();
    address.send(redirect());
    await settle();
    expect(navigations).toEqual([]);
  });
});

describe('the way back', () => {
  /** This tab began the sign-in, unless the test says otherwise. */
  function back(
    prepare: (server: FakeServer) => void,
    search = `?state=${STATE}&code=c0de`,
    begun: 'now' | 'before' | 'never' = 'now',
  ): Opened {
    if (begun === 'never') {
      window.sessionStorage.clear();
    } else if (begun === 'before') {
      window.sessionStorage.setItem('stuffcloud.provider-trip', 'over');
    } else if (window.sessionStorage.length === 0) {
      keepTrip({ purpose: 'sign-in', next: '/account' });
    }
    window.history.replaceState(null, '', `/login/oidc${search}`);
    return open('provider', prepare);
  }

  it('takes the answer out of the address at once and goes on to the page', async () => {
    keepTrip({ purpose: 'sign-in', next: '/account/tokens' });
    const answer = later();
    const { navigations, server } = back((fake) => {
      fake.on(FINISH, answer.answer);
    });
    expect(window.location.href).toMatch(/\/login\/oidc$/);
    expect(Object.values(window.sessionStorage)).toEqual(['over']);
    expect(screen.getByText('Finishing the sign-in')).toBeTruthy();
    expect(screen.queryByRole('link')).toBeNull();
    answer.send(signedIn());
    await waitFor(() => {
      expect(navigations).toEqual([['/account/tokens', { replace: true }]]);
    });
    expect(calls(server, FINISH)).toBe(1);
  });

  it.each([
    [problem(401, 'invalid-credentials'), /^This sign-in was not accepted\./],
    [problem(409, 'oidc-not-configured'), /^This server does not use a sign-in provider/],
    [problem(503, 'provider-unavailable'), /^The sign-in provider does not answer this server/],
    [problem(403, 'forbidden'), /^The server refused the request\. Start again\.$/],
  ])('ends with a reason and the way to the sign-in (%#)', async (step, text) => {
    keepTrip({ purpose: 'sign-in', next: '/account/tokens' });
    const { navigations } = back((server) => {
      server.on(FINISH, step);
    });
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.getByRole('link', { name: 'Back to the sign-in' }).getAttribute('href')).toBe(
      '/login?next=%2Faccount%2Ftokens',
    );
    expect(navigations).toEqual([]);
  });

  it.each([
    ['?error=access_denied', /did not let you in, or you cancelled/],
    ['?error=server_error&error_description=Call%20us', /reported an error/],
  ])('says so when the provider says no: %s', async (search, text) => {
    const { server } = back(() => undefined, search);
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(document.body.textContent).not.toContain('Call us');
    expect(server.operations()).toEqual([]);
  });

  it.each([
    ['never', []],
    ['before', [READ]],
  ] as const)(
    'has nothing to finish without an answer, and asks the server only after a trip: %s',
    async (begun, operations) => {
      const { server } = back(() => undefined, '', begun);
      await waitFor(() => {
        expect(alertText()).toMatch(/^There is no sign-in to finish here/);
      });
      expect(server.operations()).toEqual(operations);
    },
  );

  // Somebody else may have written the address (#479): it costs no attempt and starts no session by itself.
  it.each(['never', 'before'] as const)(
    'sends an answer that this tab did not ask for only after a click: %s',
    async (begun) => {
      const { user, navigations, server } = back(
        (fake) => {
          fake.on(FINISH, signedIn());
        },
        undefined,
        begun,
      );
      expect(screen.getByText(/none was started in this tab\. Go on only if/)).toBeTruthy();
      expect(screen.getByRole('link', { name: 'Back to the sign-in' })).toBeTruthy();
      expect(window.location.href).toMatch(/\/login\/oidc$/);
      await settle();
      expect(server.operations()).toEqual([]);
      await press(user, 'Finish the sign-in');
      await waitFor(() => {
        expect(navigations).toEqual([['/account', { replace: true }]]);
      });
      expect(calls(server, FINISH)).toBe(1);
      const sent = server.seen.find((call) => call.operation === FINISH);
      expect(JSON.parse(sent?.body ?? '')).toMatchObject({ state: STATE, code: 'c0de' });
    },
  );

  it('says after the click what went wrong, and can send it again', async () => {
    const { user } = back(
      (server) => {
        server.on(FINISH, 'lost', problem(401, 'invalid-credentials'));
      },
      undefined,
      'never',
    );
    await press(user, 'Finish the sign-in');
    await screen.findByRole('button', { name: 'Try again' });
    expect(screen.queryByText(/none was started in this tab/)).toBeNull();
    await press(user, 'Try again');
    await waitFor(() => {
      expect(alertText()).toMatch(/^This sign-in was not accepted/);
      expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
    });
  });

  it('goes on when the page is loaded again with a session', async () => {
    const { navigations } = back(
      (server) => {
        server.on(READ, signedIn());
      },
      '',
      'before',
    );
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
  });

  it('sends the same answer again after a wait', async () => {
    const { user, navigations, server } = back((fake) => {
      fake.on(FINISH, problem(429, 'too-many-requests', { 'retry-after': '5' }), signedIn());
    });
    await screen.findByRole('button', { name: 'Try again' });
    expect(alertText()).toMatch(/Wait 5 seconds/);
    await press(user, 'Try again');
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
    const sent = server.seen.filter((call) => call.operation === FINISH).map((call) => call.body);
    expect(sent).toHaveLength(2);
    expect(sent[0]).toBe(sent[1]);
  });

  it('looks whether it worked when the answer is lost, and goes on if so', async () => {
    const { navigations } = back((server) => {
      server.on(READ, signedOut(), signedIn());
      server.on(FINISH, 'lost');
    });
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
  });

  it('asks again when it stays unknown, and gives the focus to the title when the button goes', async () => {
    const { user, navigations } = back((server) => {
      server.on(FINISH, 'lost', 'lost', problem(401, 'invalid-credentials'));
    });
    await screen.findByRole('button', { name: 'Try again' });
    expect(alertText()).toMatch(/it is not certain that you are signed in/);
    await press(user, 'Try again');
    await waitFor(() => {
      expect(alertText()).toMatch(/it is not certain that you are signed in/);
    });
    expect(document.activeElement).toBe(button('Try again'));
    await press(user, 'Try again');
    await waitFor(() => {
      expect(alertText()).toMatch(/^This sign-in was not accepted/);
      expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
    });
    expect(navigations).toEqual([]);
  });

  it('goes on with the retry when there is a session by now', async () => {
    const { user, navigations, server } = back((fake) => {
      fake.on(READ, signedOut(), signedOut(), signedIn());
      fake.on(FINISH, 'lost');
    });
    await press(
      user,
      await screen.findByRole('button', { name: 'Try again' }).then(() => 'Try again'),
    );
    await waitFor(() => {
      expect(navigations).toHaveLength(1);
    });
    expect(calls(server, FINISH)).toBe(1);
  });

  it.each([signedIn(), 'lost' as const])(
    'leaves the visitor where they are when they went elsewhere (%#)',
    async (step) => {
      const answer = later();
      const { navigations, unmount } = back((server) => {
        server.on(READ, signedOut(), signedIn());
        server.on(FINISH, step === 'lost' ? step : answer.answer);
      });
      unmount();
      answer.send(signedIn());
      await settle();
      expect(navigations).toEqual([]);
    },
  );

  describe('the choice of a login name', () => {
    async function ask(prepare: (server: FakeServer) => void, first = asked()): Promise<Opened> {
      const opened = back((server) => {
        server.on(FINISH, first);
        prepare(server);
      });
      await waitFor(() => {
        expect(document.activeElement).toBe(
          screen.getByRole('heading', { level: 2, name: 'Choose a login name' }),
        );
      });
      return opened;
    }

    it('says why, until when and how often, and creates the account', async () => {
      const { user, navigations, server } = await ask((fake) => {
        fake.on(NAME, wrongFields({ login: 'taken' }), wrongFields({ login: 'x' }), signedIn());
      });
      expect(screen.getByText(/somebody has the login name “alice” already/)).toBeTruthy();
      const time = i18n.date(new Date('2026-12-22T12:10:00Z'), { timeStyle: 'short' });
      expect(screen.getByText(`You can try five names, until ${time}.`)).toBeTruthy();
      await press(user, 'Create account');
      expect(await screen.findByText('Enter a login name.')).toBeTruthy();
      expect(calls(server, NAME)).toBe(0);
      expect(document.activeElement).toBe(nameField());
      await user.type(nameField(), ' bob ');
      expect(screen.queryByText('Enter a login name.')).toBeNull();
      await press(user, 'Create account');
      expect(await screen.findByText(/This login name is not available/)).toBeTruthy();
      expect(document.activeElement).toBe(nameField());
      await press(user, 'Create account');
      expect(await screen.findByText('This cannot be a login name.')).toBeTruthy();
      await press(user, 'Create account');
      await waitFor(() => {
        expect(navigations).toEqual([['/account', { replace: true }]]);
      });
      const sent = server.seen.filter((call) => call.operation === NAME);
      expect(JSON.parse(sent[0]?.body ?? '')).toEqual({ ticket: TICKET, login: 'bob' });
    });

    it('says when the name at the provider can be none here', async () => {
      await ask(() => undefined, asked(null, 'soon'));
      expect(screen.getByText(/cannot be a login name of this server/)).toBeTruthy();
      expect(screen.getByText('You can try five names within ten minutes.')).toBeTruthy();
    });

    it.each([
      [problem(401, 'invalid-credentials'), /^This sign-in has ended: it lasts ten minutes/],
      [problem(409, 'oidc-not-configured'), /does not use a sign-in provider any more/],
      [problem(403, 'forbidden'), /^The server refused the request/],
    ])('ends with a reason, and the focus is on the title (%#)', async (step, text) => {
      const { user } = await ask((server) => {
        server.on(NAME, step);
      });
      await user.type(nameField(), 'bob');
      await press(user, 'Create account');
      await waitFor(() => {
        expect(alertText()).toMatch(text);
        expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
      });
      expect(screen.queryByRole('textbox')).toBeNull();
      expect(screen.getByRole('link', { name: 'Back to the sign-in' })).toBeTruthy();
    });

    it('stays when it has to wait or no answer comes, and looks whether it worked', async () => {
      const { user, navigations } = await ask((server) => {
        server.on(READ, signedOut(), signedOut(), signedIn());
        server.on(NAME, problem(429, 'too-many-requests', { 'retry-after': '5' }), 'lost');
      });
      await user.type(nameField(), 'bob');
      await press(user, 'Create account');
      await waitFor(() => {
        expect(alertText()).toMatch(/Wait 5 seconds/);
      });
      await press(user, 'Create account');
      await waitFor(() => {
        expect(alertText()).toMatch(/it is not certain that the account was created/);
      });
      expect(navigations).toEqual([]);
      await press(user, 'Create account');
      await waitFor(() => {
        expect(navigations).toEqual([['/account', { replace: true }]]);
      });
    });

    it('does not go on when the visitor went elsewhere', async () => {
      const answer = later();
      const { user, navigations, unmount } = await ask((server) => {
        server.on(NAME, answer.answer);
      });
      await user.type(nameField(), 'bob');
      await press(user, 'Create account');
      unmount();
      answer.send(signedIn());
      await settle();
      expect(navigations).toEqual([]);
    });
  });
});

const LINKS = 'GET /account/identities';
const BEGIN_LINK = 'POST /account/identities/options';
const LINK = 'POST /account/identities';
const UNLINK = 'DELETE /account/identities/7';
const STEP_UP = 'POST /auth/step-up';
const BEGIN_STEP_UP = 'POST /auth/step-up/oidc/options';
const PROVIDER_STEP_UP = 'POST /auth/step-up/oidc';
const ISSUER = 'https://id.example.com/';
const stale = (): Response => problem(403, 'step-up-required');
const renewed = (): Response => json({ csrf_token: '4'.repeat(64) });
const links = (...entries: readonly object[]): Response =>
  json({
    identities: entries.map((entry) => ({
      id: '7',
      issuer: ISSUER,
      usable: true,
      created_at: '2026-12-20T08:00:00Z',
      last_login_at: null,
      ...entry,
    })),
  });

/** What a link says when the provider names nobody (#493). */
const UNNAMED =
  'Your account is linked, but the sign-in provider does not say with which account there. If you are not sure that it is yours, unlink it now and link it again. Your other sessions have ended.';

/** A tab that keeps nothing. */
function withoutStorage(): void {
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new DOMException('no', 'SecurityError');
  });
}

describe('the way back with a session', () => {
  function back(
    purpose: 'link' | 'step-up',
    prepare: (server: FakeServer) => void,
    search = `?state=${STATE}&code=c0de`,
  ): Opened {
    keepTrip({ purpose, next: '/account/provider' });
    window.history.replaceState(null, '', `/login/oidc${search}`);
    return open('provider', (server) => {
      server.on(READ, signedIn());
      prepare(server);
    });
  }

  it.each([
    ['link', LINK, UNNAMED],
    [
      'step-up',
      PROVIDER_STEP_UP,
      'Confirmed. Start the change again within the next five minutes.',
    ],
  ] as const)('finishes it and goes back: %s', async (purpose, operation, text) => {
    const { navigations, server } = back(purpose, (fake) => {
      fake.on(operation, renewed());
    });
    expect(await screen.findByText(text)).toBeTruthy();
    expect(navigations).toEqual([['/account/provider', { replace: true }]]);
    expect(server.operations()).toEqual([READ, operation]);
    expect(Object.values(window.sessionStorage)).toEqual(['over']);
  });

  // #493: the server may have done it, and nobody has said so.
  it.each([
    ['link', LINK, 'Sign-in provider', /^This page was loaded again.* was linked, nor with which/],
    [
      'step-up',
      PROVIDER_STEP_UP,
      'Confirm that it is you',
      /^This page was loaded again.* that your session is confirmed\./,
    ],
  ] as const)(
    'says what is not certain when it is loaded again meanwhile: %s',
    async (purpose, operation, title, text) => {
      const answer = later();
      const { server, unmount } = back(purpose, (fake) => {
        fake.on(operation, answer.answer);
      });
      await waitFor(() => {
        expect(calls(server, operation)).toBe(1);
      });
      unmount();
      for (let load = 0; load < 2; load += 1) {
        window.history.replaceState(null, '', '/login/oidc');
        const again = open('provider', () => undefined);
        await waitFor(() => {
          expect(alertText()).toMatch(text);
        });
        expect(screen.getByRole('heading', { level: 1, name: title })).toBeTruthy();
        expect(screen.getByRole('link', { name: 'Back' }).getAttribute('href')).toBe(
          '/account/provider',
        );
        expect(again.server.operations()).toEqual([]);
        again.unmount();
      }
    },
  );

  it('takes an answer that arrives after that for a sign-in nobody began', () => {
    noteSent({ purpose: 'link', next: '/account/provider' });
    window.history.replaceState(null, '', `/login/oidc?state=${STATE}&code=c0de`);
    const { server } = open('provider', () => undefined);
    expect(screen.getByRole('heading', { level: 1, name: 'Sign in' })).toBeTruthy();
    expect(screen.getByText(/An account cannot be linked this way/)).toBeTruthy();
    expect(server.operations()).toEqual([]);
  });

  it.each([
    [
      'en',
      'Your account is linked with “\u2068mallory\u2069” at the sign-in provider. If that is not you,',
    ],
    [
      'de',
      'Dein Konto ist mit „\u2068mallory\u2069“ beim Anmeldeanbieter verknüpft. Bist du das nicht,',
    ],
  ] as const)('says once which account was linked: %s', async (locale, text) => {
    i18n.setLocale(locale);
    const { navigations } = back('link', (fake) => {
      fake.on(LINK, json({ csrf_token: '4'.repeat(64), account_name: 'mallory' }));
    });
    expect(await screen.findByText((shown) => shown.startsWith(text))).toBeTruthy();
    expect(navigations).toEqual([['/account/provider', { replace: true }]]);
    expect(JSON.stringify(Object.entries(window.sessionStorage))).not.toContain('mallory');
  });

  it.each([undefined, null, 7, ['mallory']])(
    'names no account when the answer has none: %j',
    async (name) => {
      const { navigations } = back('link', (fake) => {
        fake.on(LINK, json({ csrf_token: '4'.repeat(64), account_name: name }));
      });
      expect(await screen.findByText(UNNAMED)).toBeTruthy();
      expect(navigations).toEqual([['/account/provider', { replace: true }]]);
    },
  );

  it.each([
    ['link', LINK, 'Sign-in provider', /was linked, nor with which one\. Go back and look/],
    [
      'step-up',
      PROVIDER_STEP_UP,
      'Confirm that it is you',
      /not certain that it worked\. Go back and look/,
    ],
  ] as const)(
    'says that it is not certain when no answer comes: %s',
    async (purpose, operation, title, text) => {
      const { navigations } = back(purpose, (server) => {
        server.on(operation, 'lost');
      });
      await waitFor(() => {
        expect(alertText()).toMatch(text);
      });
      expect(screen.getByRole('heading', { level: 1, name: title })).toBeTruthy();
      expect(screen.getByRole('link', { name: 'Back' }).getAttribute('href')).toBe(
        '/account/provider',
      );
      expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull();
      expect(navigations).toEqual([]);
    },
  );

  it.each([
    [
      wrongFields({ code: 'invalid_value' }),
      /Nothing was changed\..* may not have asked for a new sign-in, or somebody else has signed in here/,
    ],
    [
      problem(409, 'provider-without-login-time'),
      /does not say when you signed in there.* tell the administrator of this server\.$/,
    ],
    [problem(409, 'conflict'), /^Nothing was linked/],
    [problem(409, 'oidc-not-configured'), /^This server does not use a sign-in provider now/],
    [problem(503, 'provider-unavailable'), /Try again in a moment\.$/],
    [problem(403, 'forbidden'), /^The server refused the request/],
  ])('ends with a reason and the way back (%#)', async (step, text) => {
    back('link', (server) => {
      server.on(LINK, step);
    });
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(screen.getByRole('link', { name: 'Back' })).toBeTruthy();
  });

  it('leads to the sign-in when the session is over', async () => {
    back('link', (server) => {
      server.on(LINK, problem(401, 'unauthenticated'));
    });
    await waitFor(() => {
      expect(alertText()).toMatch(/^Your session here has ended, and nothing was changed/);
    });
    expect(screen.getByRole('link', { name: 'Back to the sign-in' }).getAttribute('href')).toBe(
      '/login?next=%2Faccount%2Fprovider',
    );
  });

  it('sends the same answer again after a wait', async () => {
    const { user, navigations, server } = back('step-up', (fake) => {
      fake.on(
        PROVIDER_STEP_UP,
        problem(429, 'too-many-requests', { 'retry-after': '5' }),
        renewed(),
      );
    });
    await screen.findByRole('button', { name: 'Try again' });
    await press(user, 'Try again');
    await waitFor(() => {
      expect(navigations).toEqual([['/account/provider', { replace: true }]]);
    });
    expect(calls(server, PROVIDER_STEP_UP)).toBe(2);
  });

  it('leads back when the provider says no', async () => {
    back('link', () => undefined, '?error=access_denied');
    await waitFor(() => {
      expect(alertText()).toMatch(/you cancelled there/);
    });
    expect(screen.getByRole('link', { name: 'Back' })).toBeTruthy();
  });
});

describe('the page of the linked accounts', () => {
  async function openLinks(prepare: (server: FakeServer) => void): Promise<Opened> {
    const opened = open('links', (server) => {
      server.on(READ, signedIn());
      server.on(FEATURES, json({ mail: false, oidc: 'Example login' }));
      server.on(LINKS, links());
      server.on('GET /account/passkeys', json({ passkeys: [] }));
      server.on('GET /account/second-factor', factor('off'));
      prepare(server);
    });
    await screen.findByRole('heading', { level: 2, name: 'Linked accounts' });
    return opened;
  }

  it('asks for a sign-in when there is none', async () => {
    const { navigations } = open('links', () => undefined);
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Fprovider', { replace: true }]]);
    });
  });

  it.each([READ, FEATURES])('can be tried again without an answer to %s', async (operation) => {
    const { user } = open('links', (server) => {
      server.on(READ, signedIn());
      server.on(FEATURES, json({ mail: false }));
      server.on(LINKS, links());
      server.on(operation, 'lost', operation === READ ? signedIn() : json({ mail: false }));
    });
    await user.click(await screen.findByRole('button', { name: /try again/i }));
    expect(await screen.findByText('Your account is not linked.')).toBeTruthy();
    expect(screen.getByText('This server does not use a sign-in provider now.')).toBeTruthy();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('says so when this account may not see it', async () => {
    open('links', (server) => {
      server.on(READ, signedIn());
      server.on(FEATURES, json({ mail: false }));
      server.on(LINKS, problem(403, 'forbidden'));
    });
    expect(await screen.findByText(/^The server refused/)).toBeTruthy();
    expect(screen.queryByRole('heading', { level: 2 })).toBeNull();
  });

  it('shows what is linked and which one works', async () => {
    await openLinks((server) => {
      server.on(
        LINKS,
        links(
          { last_login_at: '2026-12-22T08:00:00Z' },
          { id: '5', issuer: 'https://old.example/', usable: false, created_at: 'odd' },
        ),
      );
    });
    const [now, old] = screen.getAllByRole('listitem').map((item) => item.textContent);
    expect(now).toContain(ISSUER);
    expect(now).toContain('Signs you in.');
    expect(now).toMatch(/Linked .*, last used /);
    expect(old).toContain('Does not sign you in');
    expect(old).not.toContain('Linked');
    expect(old).toContain('not used yet.');
    // One account at the provider is enough.
    expect(screen.queryByRole('button', { name: 'Link with Example login' })).toBeNull();
  });

  it('links after the session is confirmed', async () => {
    const { user, navigations } = await openLinks((server) => {
      server.on(BEGIN_LINK, stale(), json({ authorization_url: PROVIDER, expires_at: 'x' }));
      server.on(STEP_UP, renewed());
    });
    await press(user, 'Link with Example login');
    await user.type(await screen.findByLabelText('Current password'), PASSWORD);
    await press(user, 'Confirm');
    await waitFor(() => {
      expect(navigations).toEqual([[PROVIDER, undefined]]);
    });
    expect(window.sessionStorage.getItem('stuffcloud.provider-trip')).toBe(
      'link /account/provider',
    );
  });

  it.each([
    [problem(409, 'conflict'), /is linked already/],
    [problem(409, 'oidc-not-configured'), /does not use a sign-in provider now/],
    [problem(503, 'provider-unavailable'), /does not answer this server/],
    ['lost' as const, /The server does not answer/],
  ])('says why it cannot link (%#)', async (step, text) => {
    const { user, navigations } = await openLinks((server) => {
      server.on(BEGIN_LINK, step);
    });
    await press(user, 'Link with Example login');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(navigations).toEqual([]);
    expect(window.sessionStorage.length).toBe(0);
  });

  it('does not leave for a link that could not be finished here (#493)', async () => {
    const { user, navigations } = await openLinks((server) => {
      server.on(BEGIN_LINK, json({ authorization_url: PROVIDER, expires_at: 'x' }));
    });
    withoutStorage();
    await press(user, 'Link with Example login');
    await waitFor(() => {
      expect(alertText()).toMatch(/keep anything in this tab.* Nothing was linked\./);
    });
    expect(navigations).toEqual([]);
  });

  it('unlinks after a question', async () => {
    const { user, server } = await openLinks((fake) => {
      fake.on(LINKS, links({}), links());
      fake.on(UNLINK, renewed());
    });
    await press(user, `Unlink ${ISSUER}`);
    expect(document.activeElement?.textContent).toBe(`Unlink ${ISSUER}?`);
    await press(user, 'Cancel');
    await press(user, `Unlink ${ISSUER}`);
    expect(calls(server, UNLINK)).toBe(0);
    await press(user, 'Unlink');
    expect(await screen.findByText('Unlinked. Your other sessions have ended.')).toBeTruthy();
    expect(screen.getByText('Your account is not linked.')).toBeTruthy();
    expect(document.activeElement?.textContent).toBe('Linked accounts');
  });

  it('tells a restricted account that the provider stays its only way', async () => {
    const { user } = await openLinks((server) => {
      server.on(LINKS, links({}));
      server.on('GET /account', profile({ provider_only: true, has_password: false }));
      server.on(UNLINK, problem(409, 'last-login-method'));
    });
    expect(screen.getByText(/^An admin has restricted your account to the/)).toBeTruthy();
    expect(screen.queryByText(/Your other ways to sign in stay/)).toBeNull();
    await press(user, `Unlink ${ISSUER}`);
    await press(user, 'Unlink');
    await waitFor(() => {
      expect(alertText()).toMatch(/through the provider only, so its last link was not removed/);
    });
  });

  it.each([
    [problem(409, 'last-login-method'), links({}), /only way to sign in to your account/],
    ['lost' as const, links({}), /your account is still linked/],
    ['lost' as const, links(), /^Unlinked\./],
  ])('says why it is still linked, or that it is gone (%#)', async (step, after, text) => {
    const { user } = await openLinks((server) => {
      server.on(LINKS, links({}), after);
      server.on(UNLINK, step);
    });
    await press(user, `Unlink ${ISSUER}`);
    await press(user, 'Unlink');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(document.activeElement?.textContent).toBe('Linked accounts');
  });

  it.each([BEGIN_LINK, UNLINK, LINKS])(
    'stays quiet when the visitor has left: %s',
    async (last) => {
      const answer = later();
      const { user, navigations, unmount } = await openLinks((server) => {
        server.on(LINKS, last === UNLINK ? links({}) : links());
        server.on(BEGIN_LINK, answer.answer);
        server.on(UNLINK, answer.answer);
      });
      if (last === UNLINK) {
        await press(user, `Unlink ${ISSUER}`);
        await press(user, 'Unlink');
      } else {
        await press(user, 'Link with Example login');
      }
      unmount();
      answer.send(json({ authorization_url: PROVIDER, expires_at: 'x' }));
      await settle();
      expect(navigations).toEqual([]);
    },
  );

  describe('the confirmation through the provider', () => {
    async function openStepUp(prepare: (server: FakeServer) => void): Promise<Opened> {
      const opened = await openLinks((server) => {
        server.on(LINKS, links({}));
        server.on(UNLINK, stale(), renewed());
        prepare(server);
      });
      await press(opened.user, `Unlink ${ISSUER}`);
      await press(opened.user, 'Unlink');
      await screen.findByRole('button', { name: 'Example login' });
      return opened;
    }

    it('leaves the page and says where to go on', async () => {
      window.history.replaceState(null, '', '/account/provider');
      const { user, navigations } = await openStepUp((server) => {
        server.on(BEGIN_STEP_UP, json({ authorization_url: PROVIDER, expires_at: 'x' }));
      });
      await press(user, 'Example login');
      await waitFor(() => {
        expect(navigations).toEqual([[PROVIDER, undefined]]);
      });
      expect(window.sessionStorage.getItem('stuffcloud.provider-trip')).toBe(
        'step-up /account/provider',
      );
      window.dispatchEvent(new Event('pageshow'));
      await waitFor(() => {
        expect(screen.queryByText('Going to the sign-in provider')).toBeNull();
      });
    });

    it.each([
      [problem(503, 'provider-unavailable'), /does not answer\. Try again/, true],
      [problem(409, 'conflict'), /cannot confirm this account any more/, false],
      [problem(409, 'oidc-not-configured'), /cannot confirm this account any more/, false],
      ['lost' as const, /The server does not answer/, true],
    ])('says why it does not work (%#)', async (step, text, offered) => {
      const { user } = await openStepUp((server) => {
        server.on(BEGIN_STEP_UP, step);
      });
      await press(user, 'Example login');
      await waitFor(() => {
        expect(alertText()).toMatch(text);
      });
      expect(screen.queryByRole('button', { name: 'Example login' }) !== null).toBe(offered);
    });

    it('does not leave when it could not be finished here (#493)', async () => {
      const { user, navigations } = await openStepUp((server) => {
        server.on(BEGIN_STEP_UP, json({ authorization_url: PROVIDER, expires_at: 'x' }));
      });
      withoutStorage();
      await press(user, 'Example login');
      await waitFor(() => {
        expect(alertText()).toMatch(/keep anything in this tab.* Confirm in another way/);
        expect(document.activeElement).toBe(button('Example login'));
      });
      expect(navigations).toEqual([]);
    });

    it('gives way to the password: a late address is not followed', async () => {
      const address = later();
      const { user, navigations } = await openStepUp((server) => {
        server.on(BEGIN_STEP_UP, address.answer);
        server.on(STEP_UP, wrongFields({ password: 'invalid_value' }));
      });
      await press(user, 'Example login');
      await user.type(screen.getByLabelText('Current password'), PASSWORD);
      await press(user, 'Confirm');
      address.send(json({ authorization_url: PROVIDER, expires_at: 'x' }));
      await settle();
      expect(navigations).toEqual([]);
    });

    it('is not offered to an account that is not linked', async () => {
      const { user } = await openLinks((server) => {
        server.on(BEGIN_LINK, stale());
      });
      await press(user, 'Link with Example login');
      await screen.findByLabelText('Current password');
      await settle();
      expect(screen.queryByRole('button', { name: 'Example login' })).toBeNull();
      await press(user, 'Cancel');
      expect(button('Link with Example login')).toBeTruthy();
    });
  });
});

it('the account page leads to it when the server has a provider', async () => {
  open('account', (server) => {
    server.on(READ, signedIn());
    server.on(FEATURES, json({ mail: false, oidc: 'Example login' }));
  });
  const link = await screen.findByRole('link', { name: 'Manage the sign-in provider' });
  expect(link.getAttribute('href')).toBe('/account/provider');
});
