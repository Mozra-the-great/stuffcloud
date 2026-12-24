import { toast } from '@mozra-the-great/kern';
import { screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { keepNext } from '../src/account/provider/trip.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  json,
  later,
  PASSWORD,
  problem,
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
      'stuffcloud.provider-next': '/account/tokens',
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
  function back(
    prepare: (server: FakeServer) => void,
    search = `?state=${STATE}&code=c0de`,
  ): Opened {
    window.history.replaceState(null, '', `/login/oidc${search}`);
    return open('provider', prepare);
  }

  it('takes the answer out of the address at once and goes on to the page', async () => {
    keepNext('/account/tokens');
    const answer = later();
    const { navigations, server } = back((fake) => {
      fake.on(FINISH, answer.answer);
    });
    expect(window.location.href).toMatch(/\/login\/oidc$/);
    expect(window.sessionStorage.length).toBe(0);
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
    keepNext('/account/tokens');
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

  it('has nothing to finish when it is opened by hand', async () => {
    const { server } = back(() => undefined, '');
    await waitFor(() => {
      expect(alertText()).toMatch(/^There is no sign-in to finish here/);
    });
    expect(server.operations()).toEqual([READ]);
  });

  it('goes on when it is opened by hand with a session', async () => {
    const { navigations } = back((server) => {
      server.on(READ, signedIn());
    }, '');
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
