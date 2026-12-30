import { toast } from '@mozra-the-great/kern';
import { render, screen, waitFor, within } from '@testing-library/svelte';
import type { UserEvent } from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Shell from '../src/app/Shell.svelte';
import { i18n } from '../src/i18n/index.ts';
import {
  challenged,
  json,
  later,
  PASSWORD,
  factor,
  problem,
  profile,
  signedIn,
  signedOut,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { createRouter, must, settle, TOOLS, shown } from './app-helpers.ts';

const READ = 'GET /auth/session';
const LOGIN = 'POST /auth/login';
const CONFIRM = 'POST /auth/login/second-factor';
const LEAVE = 'DELETE /auth/session';
const LEAVE_ALL = 'DELETE /auth/sessions';
const linksBox = (): HTMLInputElement =>
  screen.getByRole('checkbox', {
    name: 'When I sign out everywhere, also end the edit links of my texts',
  });

const nameField = (): HTMLInputElement =>
  screen.getByRole('textbox', { name: 'Login name or e-mail address' });
const passwordField = (): HTMLInputElement => screen.getByLabelText('Password');
const codeField = (): HTMLInputElement =>
  screen.getByRole('textbox', { name: 'Code from your authenticator app' });
async function fillIn(user: UserEvent, password = PASSWORD): Promise<void> {
  await user.type(nameField(), 'alice');
  await user.type(passwordField(), password);
  await press(user, 'Sign in');
}

async function toSecondStep(
  prepare: (server: FakeServer) => void = () => undefined,
): Promise<Opened> {
  const opened = open('login', (server) => {
    server.on(LOGIN, challenged());
    prepare(server);
  });
  await fillIn(opened.user);
  await screen.findByRole('heading', { level: 2, name: 'Confirm it is you' });
  return opened;
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  window.history.replaceState(null, '', '/');
  window.localStorage.clear();
  vi.restoreAllMocks();
});

describe('the login page', () => {
  it('has the fields password managers know, in a form that never puts them in an address', async () => {
    open('login', () => undefined);
    expect(nameField().autocomplete).toBe('username');
    expect(nameField().getAttribute('autocapitalize')).toBe('none');
    expect(passwordField().type).toBe('password');
    expect(passwordField().autocomplete).toBe('current-password');
    const form = must(nameField().form);
    expect(form.method).toBe('post');
    expect(form.hasAttribute('action')).toBe(false);
    expect(screen.getByRole('form', { name: 'Sign in' })).toBe(form);
    expect(alertText()).toBe('');
    await settle();
    expect(alertText()).toBe('');
  });

  it('signs in and goes to the page that asked for it, in place of itself', async () => {
    const { server, user, navigations } = open(
      'login',
      (s) => {
        s.on(LOGIN, signedIn());
      },
      'next=%2Ftools%3Fcategory%3Dpdf',
    );
    await user.type(nameField(), '  alice ');
    await user.type(passwordField(), ` ${PASSWORD} {Enter}`);
    await waitFor(() => {
      expect(navigations).toEqual([['/tools?category=pdf', { replace: true }]]);
    });
    // The name is trimmed, the password is taken as it is.
    expect(JSON.parse(must(server.seen.at(-1)).body)).toEqual({
      login: 'alice',
      password: ` ${PASSWORD} `,
    });
  });

  it.each(['next=https%3A%2F%2Fother.example', 'next=%2F%2Fother.example', ''])(
    'goes to the account for the target %j',
    async (query) => {
      const { user, navigations } = open(
        'login',
        (server) => {
          server.on(LOGIN, signedIn());
        },
        query,
      );
      await fillIn(user);
      await waitFor(() => {
        expect(navigations).toEqual([['/account', { replace: true }]]);
      });
    },
  );

  it('sends somebody who is signed in on at once', async () => {
    const { server, navigations } = open('login', (s) => {
      s.on(READ, signedIn());
    });
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
    expect(server.operations()).toEqual([READ]);
  });

  it('says at once that there is no server to sign in to', async () => {
    open('login', (server) => {
      server.on(READ, 'lost');
    });
    await waitFor(() => {
      expect(alertText()).toBe('The server does not answer. Check the connection and try again.');
    });
  });

  it('asks for what is missing, puts the focus there and sends nothing', async () => {
    const { server, user } = open('login', () => undefined);
    await settle();
    await press(user, 'Sign in');
    expect(screen.getByText('Enter your login name or e-mail address.')).toBeTruthy();
    expect(screen.getByText('Enter your password.')).toBeTruthy();
    expect(document.activeElement).toBe(nameField());
    expect(nameField().getAttribute('aria-invalid')).toBe('true');

    await user.type(nameField(), 'alice');
    expect(screen.queryByText('Enter your login name or e-mail address.')).toBeNull();
    await user.keyboard('{Enter}');
    expect(document.activeElement).toBe(passwordField());
    await user.clear(nameField());
    await user.type(nameField(), '   {Enter}');
    expect(document.activeElement).toBe(nameField());
    expect(server.operations()).toEqual([READ]);
  });

  it('has one message for wrong credentials, empties the password and waits in its field', async () => {
    const { user, navigations } = open('login', (server) => {
      server.on(LOGIN, problem(401, 'invalid-credentials'));
    });
    await fillIn(user, 'wrong');
    await waitFor(() => {
      expect(alertText()).toBe('The login name or the password is wrong.');
    });
    expect(nameField().value).toBe('alice');
    expect(passwordField().value).toBe('');
    expect(document.activeElement).toBe(passwordField());
    // An emptied field is no complaint about an empty field.
    expect(screen.queryByText('Enter your password.')).toBeNull();
    expect(navigations).toEqual([]);

    i18n.setLocale('de');
    await settle();
    expect(alertText()).toBe('Der Anmeldename oder das Passwort ist falsch.');
  });

  it.each([
    ['1', 'Too many attempts. Wait 1 second, then try again.'],
    ['30', 'Too many attempts. Wait 30 seconds, then try again.'],
    ['60', 'Too many attempts. Wait 1 minute, then try again.'],
    ['900', 'Too many attempts. Wait 15 minutes, then try again.'],
    ['86400', 'Too many attempts. Wait 24 hours, then try again.'],
    ['later', 'Too many attempts. Wait a moment, then try again.'],
  ])('says how long to wait for Retry-After: %s', async (value, text) => {
    const { user } = open('login', (server) => {
      server.on(LOGIN, problem(429, 'too-many-requests', { 'retry-after': value }));
    });
    await fillIn(user);
    await waitFor(() => {
      expect(alertText()).toBe(text);
    });
    // Nothing was checked, so nothing has to be typed again; the button has the focus back.
    expect(passwordField().value).toBe(PASSWORD);
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Sign in' }));
  });

  it.each([
    ['lost' as const, 'The server does not answer. Check the connection and try again.'],
    [
      problem(400, 'malformed-body'),
      'The server refused the request. Reload the page and try again.',
    ],
  ])('says when the server is the problem', async (step, text) => {
    const { user } = open('login', (server) => {
      server.on(LOGIN, step);
    });
    await fillIn(user);
    await waitFor(() => {
      expect(alertText()).toBe(text);
    });
  });

  it('sends one login however often it is pressed, and empties the old message meanwhile', async () => {
    const slow = later();
    const { server, user } = open('login', (s) => {
      s.on(LOGIN, problem(401, 'invalid-credentials'), slow.answer);
    });
    await fillIn(user, 'wrong');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    await user.type(passwordField(), `${PASSWORD}{Enter}`);
    await waitFor(() => {
      expect(server.operations().filter((name) => name === LOGIN)).toHaveLength(2);
    });
    expect(alertText()).toBe('');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Sign in' }).disabled).toBe(true);
    must(nameField().form).requestSubmit();
    await settle();
    expect(server.operations().filter((name) => name === LOGIN)).toHaveLength(2);
    slow.send(signedIn());
  });

  it('does not pull a visitor back who has left while the login was under way', async () => {
    const slow = later();
    const { server, user, navigations, unmount } = open('login', (s) => {
      s.on(LOGIN, slow.answer);
    });
    await fillIn(user);
    await waitFor(() => {
      expect(server.operations()).toContain(LOGIN);
    });
    unmount();
    slow.send(signedIn());
    await settle();
    expect(navigations).toEqual([]);
  });

  it('does not act on the first question once it is gone or the login has begun', async () => {
    const gone = later();
    const first = open('login', (server) => {
      server.on(READ, gone.answer);
    });
    first.unmount();
    gone.send(signedIn());
    await settle();
    expect(first.navigations).toEqual([]);

    const slow = later();
    const second = open('login', (server) => {
      server.on(READ, slow.answer, signedOut());
      server.on(LOGIN, problem(401, 'invalid-credentials'));
    });
    await fillIn(second.user);
    await waitFor(() => {
      expect(alertText()).toBe('The login name or the password is wrong.');
    });
    slow.send(problem(500, 'internal'));
    await settle();
    expect(alertText()).toBe('The login name or the password is wrong.');
  });
});

describe('the second step', () => {
  it('takes the place of the password form, with the focus in its field', async () => {
    await toSecondStep();
    expect(screen.queryByLabelText('Password')).toBeNull();
    expect(screen.getByRole('form', { name: 'Confirm it is you' })).toBeTruthy();
    expect(document.activeElement).toBe(codeField());
    expect(codeField().autocomplete).toBe('one-time-code');
    expect(codeField().inputMode).toBe('numeric');
    // Six cells, shown as 000-000, that only the eye sees: the one field says it all.
    const cells = [...must(codeField().parentElement).querySelectorAll('span')];
    expect(cells.map((cell) => cell.textContent.trim())).toEqual(['', '', '', '-', '', '', '']);
    expect(cells.every((cell) => cell.getAttribute('aria-hidden') === 'true')).toBe(true);
    expect(codeField().getAttribute('aria-describedby')).not.toBeNull();
    expect(must(codeField().form).method).toBe('post');
  });

  it('signs in with a code, written as people write it', async () => {
    const { server, user, navigations } = await toSecondStep((s) => {
      s.on(CONFIRM, signedIn());
    });
    await user.type(codeField(), '123 456{Enter}');
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
    expect(JSON.parse(must(server.seen.at(-1)).body)).toEqual({
      challenge: 'c'.repeat(64),
      code: '123456',
    });
    expect(screen.queryByText(/recovery code\. /)).toBeNull();
  });

  it('waits for the button or Enter, also with all six digits, and takes no other characters', async () => {
    const { server, user } = await toSecondStep();
    await user.type(codeField(), 'a1b2-3 456789');
    expect(codeField().value).toBe('123456');
    await settle();
    expect(server.operations()).not.toContain(CONFIRM);
  });

  it('spends no attempt on a text that cannot be a code', async () => {
    const { server, user } = await toSecondStep();
    await user.type(codeField(), '12345{Enter}');
    expect(screen.getByText('The code has six digits.')).toBeTruthy();
    expect(document.activeElement).toBe(codeField());
    expect(server.operations()).not.toContain(CONFIRM);
    await user.type(codeField(), '6');
    expect(screen.queryByText('The code has six digits.')).toBeNull();

    await press(user, 'Use a recovery code');
    const field = screen.getByRole('textbox', { name: 'Recovery code' });
    await user.type(field, 'ABCD{Enter}');
    expect(screen.getByText('A recovery code has 16 letters and digits.')).toBeTruthy();
    await user.type(field, 'E');
    expect(screen.queryByText('A recovery code has 16 letters and digits.')).toBeNull();
    expect(server.operations()).not.toContain(CONFIRM);
  });

  it('has one message for a wrong code and an ended sign-in, and starts again on request', async () => {
    const { user } = await toSecondStep((server) => {
      server.on(CONFIRM, problem(401, 'invalid-credentials'));
    });
    await user.type(codeField(), '654321{Enter}');
    await waitFor(() => {
      expect(alertText()).toMatch(/^This code does not work\. Try a new one, or start again/);
    });
    expect(codeField().value).toBe('');
    expect(document.activeElement).toBe(codeField());

    await press(user, 'Start again');
    await settle();
    expect(alertText()).toBe('');
    expect(document.activeElement).toBe(nameField());
    expect(passwordField().value).toBe('');
  });

  it('takes a recovery code, and says how many are left until it is dismissed', async () => {
    const { server, user, navigations } = await toSecondStep((s) => {
      s.on(CONFIRM, signedIn(undefined, { recovery_codes_remaining: 7 }));
    });
    await user.type(codeField(), '12');
    await press(user, 'Use a recovery code');
    const field = screen.getByRole<HTMLInputElement>('textbox', { name: 'Recovery code' });
    expect(document.activeElement).toBe(field);
    expect(field.value).toBe('');
    expect(field.autocomplete).toBe('off');
    await user.type(field, 'abcd-efgh-ijkl-mnop{Enter}');
    await waitFor(() => {
      expect(navigations).toHaveLength(1);
    });
    expect(JSON.parse(must(server.seen.at(-1)).body)).toMatchObject({ code: 'abcdefghijklmnop' });
    expect(screen.getByText('You used a recovery code. 7 are left.')).toBeTruthy();
  });

  it('switches back to the app and drops the message of the other code', async () => {
    const { user } = await toSecondStep((server) => {
      server.on(CONFIRM, problem(403, 'second-factor-locked'));
    });
    await user.type(codeField(), '123456{Enter}');
    await waitFor(() => {
      expect(alertText()).toBe(
        'The authenticator app is locked after too many wrong codes. Use a recovery code.',
      );
    });
    await press(user, 'Use a recovery code');
    expect(alertText()).toBe('');
    await press(user, 'Use the authenticator app');
    expect(document.activeElement).toBe(codeField());
  });

  it('says that it is the server when codes cannot be checked', async () => {
    const { user } = await toSecondStep((server) => {
      server.on(CONFIRM, problem(503, 'second-factor-unavailable'));
    });
    await user.type(codeField(), '123456{Enter}');
    await waitFor(() => {
      expect(alertText()).toBe(
        'The server cannot check codes of the authenticator app at the moment. Your code was not the problem. Use a recovery code.',
      );
    });
  });

  it('points to the recovery code while the app has to wait, not while a recovery code has to', async () => {
    const { user } = await toSecondStep((server) => {
      server.on(CONFIRM, problem(429, 'too-many-requests', { 'retry-after': '120' }));
    });
    await user.type(codeField(), '123456{Enter}');
    await waitFor(() => {
      expect(alertText()).toBe(
        'Too many attempts. Wait 2 minutes, then try again. A recovery code may work before that.',
      );
    });
    await press(user, 'Use a recovery code');
    await user.type(
      screen.getByRole('textbox', { name: 'Recovery code' }),
      'ABCDEFGHIJKLMNOP{Enter}',
    );
    await waitFor(() => {
      expect(alertText()).toBe('Too many attempts. Wait 2 minutes, then try again.');
    });
  });

  it('asks for the one kind of code the server takes', async () => {
    const { user } = open('login', (server) => {
      server.on(LOGIN, challenged(['recovery_code']));
    });
    await fillIn(user);
    const field = await screen.findByRole('textbox', { name: 'Recovery code' });
    expect(document.activeElement).toBe(field);
    expect(screen.queryByRole('button', { name: 'Use the authenticator app' })).toBeNull();
  });

  it('sends one code however often it is pressed', async () => {
    const slow = later();
    const { server, user } = await toSecondStep((s) => {
      s.on(CONFIRM, slow.answer);
    });
    await user.type(codeField(), '123456{Enter}');
    must(codeField().form).requestSubmit();
    await settle();
    expect(server.operations().filter((name) => name === CONFIRM)).toHaveLength(1);
    slow.send(signedIn());
  });
});

describe('the links of the login page', () => {
  it('leads to the reset always, and to the registration where everybody may register', async () => {
    const { user } = open('login', (server) => {
      server.on('GET /settings/signup', json({ mode: 'open' }));
      server.on(LOGIN, challenged());
    });
    expect(
      (await screen.findByRole('link', { name: 'Create an account' })).getAttribute('href'),
    ).toBe('/register');
    expect(screen.getByRole('link', { name: 'Forgot your password?' }).getAttribute('href')).toBe(
      '/password-reset',
    );
    await fillIn(user);
    await screen.findByRole('heading', { level: 2, name: 'Confirm it is you' });
    expect(screen.queryByRole('link')).toBeNull();
  });

  it.each([
    ['invite-only', json({ mode: 'invite-only' })],
    ['oidc-only', json({ mode: 'oidc-only' })],
    ['never written', problem(404, 'not-found')],
    ['no answer', 'lost' as const],
  ])('has no link to the registration for: %s', async (_name, step) => {
    open('login', (server) => {
      server.on('GET /settings/signup', step);
    });
    await settle();
    expect(screen.getAllByRole('link')).toHaveLength(1);
  });
});

describe('the account page', () => {
  async function openAccount(prepare: (server: FakeServer) => void): Promise<Opened> {
    const opened = open('account', (server) => {
      server.on(READ, signedIn());
      prepare(server);
    });
    await screen.findByText('alice');
    return opened;
  }

  it('says who is signed in and since when', async () => {
    await openAccount(() => undefined);
    expect(screen.getByRole('heading', { level: 1, name: 'Account' })).toBeTruthy();
    const since = i18n.date(new Date('2026-12-22T09:30:00Z'), {
      dateStyle: 'medium',
      timeStyle: 'short',
    });
    expect(screen.getByText(since)).toBeTruthy();
    expect(screen.queryByText('Checking who is signed in')).toBeNull();
  });

  it('shows the profile and the way to the password', async () => {
    await openAccount((server) => {
      server.on('GET /account', profile());
      server.on('GET /account/sign-in-changes', json({ changes: [] }));
    });
    expect(await screen.findByText('alice@example.com')).toBeTruthy();
    expect(screen.getByText('User')).toBeTruthy();
    expect(
      screen.getByText(i18n.date(new Date('2026-01-05T12:00:00Z'), { dateStyle: 'medium' })),
    ).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Change password' }).getAttribute('href')).toBe(
      '/account/password',
    );
    expect(screen.queryByText(/could not be loaded/)).toBeNull();
  });

  it.each([
    ['moderator', 'Moderator'],
    ['admin', 'Administrator'],
  ])('names the role %s; no address and no password are possible', async (role, name) => {
    await openAccount((server) => {
      server.on('GET /account', profile({ role, email: null, has_password: false }));
    });
    expect(await screen.findByText(name)).toBeTruthy();
    expect(screen.getByText('None')).toBeTruthy();
    expect(screen.queryByRole('link', { name: 'Change password' })).toBeNull();
  });

  it('says that an account signs in through the provider only, until when, and offers nothing else', async () => {
    const until = '2027-01-06T12:00:00Z';
    await openAccount((server) => {
      server.on(
        'GET /account',
        profile({ provider_only: true, provider_access_until: until, has_password: false }),
      );
    });
    expect(await screen.findByText('Through the sign-in provider only')).toBeTruthy();
    expect(screen.getByText(/^An admin has set this\./)).toBeTruthy();
    const date = i18n.date(new Date(until), { dateStyle: 'medium', timeStyle: 'short' });
    expect(
      screen.getByText(new RegExp(`your sessions end on ${date.replace(/\s/g, '\\s')} and`)),
    ).toBeTruthy();
    for (const name of ['Change password', 'Manage passkeys', 'Manage the second factor']) {
      expect(screen.queryByRole('link', { name })).toBeNull();
    }
  });

  it('says nothing of it to anybody else, and no time that it does not know', async () => {
    await openAccount((server) => {
      server.on('GET /account', profile({ provider_only: false }));
    });
    await screen.findByText('alice@example.com');
    expect(screen.queryByText(/An admin has set this/)).toBeNull();
    expect(screen.getByRole('link', { name: 'Manage passkeys' })).toBeTruthy();
  });

  it.each([
    ['off', factor('off'), 'Off'],
    ['pending', factor('pending'), 'Set-up not finished'],
    ['on', factor('active', { recovery_codes_remaining: 1 }), 'On, 1 recovery code left'],
  ])('shows the second factor when it is %s, and the way to it', async (_name, step, text) => {
    await openAccount((server) => {
      server.on('GET /account', profile());
      server.on('GET /account/second-factor', step);
    });
    expect(await screen.findByText(text)).toBeTruthy();
    expect(
      screen.getByRole('link', { name: 'Manage the second factor' }).getAttribute('href'),
    ).toBe('/account/second-factor');
  });

  it('leaves the second factor out without an answer, or without a password', async () => {
    await openAccount((server) => {
      server.on('GET /account', profile({ has_password: false }));
      server.on('GET /account/second-factor', factor('off'));
    });
    await screen.findByText('alice@example.com');
    expect(screen.queryByText('Second factor')).toBeNull();
    expect(screen.queryByRole('link', { name: 'Manage the second factor' })).toBeNull();
  });

  it('says so when the profile does not load; the sign-out works all the same', async () => {
    await openAccount((server) => {
      server.on('GET /account', 'lost');
    });
    expect(
      await screen.findByText('The other details of the account could not be loaded.'),
    ).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Sign out' })).toBeTruthy();
  });

  const CHANGES = 'GET /account/sign-in-changes';
  const change = (kind: string, at: string): { kind: string; at: string } => ({ kind, at });
  const shown = (at: string): string =>
    i18n.date(new Date(at), { dateStyle: 'medium', timeStyle: 'short' });

  it('lists the last changes of the sign-in by kind, so that none is pushed out of sight', async () => {
    await openAccount((server) => {
      server.on(
        CHANGES,
        json({
          changes: [
            change('password_changed', '2026-12-23T10:00:00Z'),
            change('passkey_added', '2026-12-22T09:00:00Z'),
            change('password_changed', '2026-12-21T08:00:00Z'),
            change('api_token_changed', '2026-12-20T07:00:00Z'),
            change('api_token_created', '2026-12-20T06:00:00Z'),
          ],
        }),
      );
    });
    const title = await screen.findByRole('heading', {
      level: 2,
      name: 'Last changes to your sign-in and API tokens',
    });
    const list = must(title.nextElementSibling);
    expect([...list.children].map((one) => [one.localName, one.textContent])).toEqual([
      ['dt', 'Password changed'],
      ['dd', shown('2026-12-23T10:00:00Z')],
      ['dd', shown('2026-12-21T08:00:00Z')],
      ['dt', 'Passkey added'],
      ['dd', shown('2026-12-22T09:00:00Z')],
      ['dt', 'API token: new secret, more rights or a longer life'],
      ['dd', shown('2026-12-20T07:00:00Z')],
      ['dt', 'API token created'],
      ['dd', shown('2026-12-20T06:00:00Z')],
    ]);
    const hint = screen.getByText(/^If you do not recognise one, somebody else can use/);
    expect(hint.textContent).toContain(
      'unlink every account of a sign-in provider that is not yours',
    );
    expect(hint.textContent).toContain('revoke every API token you do not know');
    expect(within(hint).getByRole('link', { name: 'Manage API tokens' }).getAttribute('href')).toBe(
      '/account/tokens',
    );
    // Not in the menu while there is no provider, and needed all the same (#493).
    expect(
      screen
        .getAllByRole('link', { name: 'Manage the sign-in provider' })
        .map((link) => [link.getAttribute('href'), hint.contains(link)]),
    ).toEqual([['/account/provider', true]]);
    expect(hint.textContent).toContain('also while this server uses no provider');
    expect(screen.queryByText('The last changes could not be loaded.')).toBeNull();
    expect(screen.queryByText(/^A token of a service account is none of yours/)).toBeNull();
  });

  it.each([
    ['service_token_created', 'API token of a service account created'],
    [
      'service_token_changed',
      'API token of a service account: new secret, more rights or a longer life',
    ],
  ])('says for %s where such a token is revoked', async (kind, name) => {
    await openAccount((server) => {
      server.on(CHANGES, json({ changes: [change(kind, '2026-12-23T10:00:00Z')] }));
    });
    expect(await screen.findByText(name)).toBeTruthy();
    expect(screen.getByText(/look at the service accounts in the admin area/)).toBeTruthy();
  });

  it.each([
    ['there is none', json({ changes: [] }), 'None so far.'],
    ['they do not load', 'lost' as const, 'The last changes could not be loaded.'],
  ])('says when %s', async (_name, step, text) => {
    await openAccount((server) => {
      server.on(CHANGES, step);
    });
    expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.queryByText(/^If you do not recognise one/)).toBeNull();
  });

  it('leaves the time out when the server gives none', async () => {
    open('account', (server) => {
      server.on(READ, signedIn(undefined, { session: null }));
    });
    await screen.findByText('alice');
    expect(screen.queryByText('Since')).toBeNull();
  });

  it('asks for a sign-in that leads back, and shows nothing of an account before', async () => {
    const { navigations } = open('account', () => undefined);
    expect(screen.getByText('Checking who is signed in')).toBeTruthy();
    expect(screen.queryByRole('button')).toBeNull();
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount', { replace: true }]]);
    });
  });

  it('shows the error page without a server, and tries again', async () => {
    const { user } = open('account', (server) => {
      server.on(READ, 'lost', signedIn());
    });
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
    await press(user, 'Try again');
    expect(await screen.findByText('alice')).toBeTruthy();
  });

  it('signs out, says so and goes to the login page', async () => {
    const { server, user, navigations } = await openAccount((s) => {
      s.on(LEAVE, new Response(null, { status: 204 }));
    });
    await press(user, 'Sign out');
    await waitFor(() => {
      expect(navigations).toEqual([['/login', { replace: true }]]);
    });
    expect(screen.getByText('You are signed out.')).toBeTruthy();
    expect(server.operations()).toEqual([READ, LEAVE]);
  });

  it('signs out everywhere, says what that covers and how many sessions it ended', async () => {
    const { server, user, navigations } = await openAccount((s) => {
      s.on(LEAVE_ALL, json({ ended: 1, revoked_tokens: 0, ended_edit_links: 0 }));
    });
    const button = screen.getByRole('button', { name: 'Sign out everywhere' });
    expect(
      document.getElementById(must(button.getAttribute('aria-describedby')))?.textContent,
    ).toBe('Ends the sessions of all your browsers and devices. API tokens stay valid.');
    await user.click(button);
    await waitFor(() => {
      expect(navigations).toEqual([['/login', { replace: true }]]);
    });
    expect(screen.getByText('You are signed out. 1 session was ended.')).toBeTruthy();
    expect(server.seen.at(-1)?.url).not.toContain('end_edit_links');
  });

  it.each([
    [1, '1 edit link was ended.'],
    [0, '0 edit links were ended.'],
  ])(
    'ends the edit links with the sessions when the visitor wants that: %i',
    async (ended, said) => {
      const { server, user } = await openAccount((s) => {
        s.on(LEAVE_ALL, json({ ended: 2, revoked_tokens: 0, ended_edit_links: ended }));
      });
      const box = linksBox();
      expect(box.checked).toBe(false);
      expect(
        document.getElementById(must(box.getAttribute('aria-describedby')))?.textContent,
      ).toMatch(/The links stay valid unless you tick this\.$/);
      await user.click(box);
      await press(user, 'Sign out everywhere');
      expect(
        await screen.findByText(`You are signed out. 2 sessions were ended. ${said}`),
      ).toBeTruthy();
      expect(server.seen.at(-1)?.url).toMatch(/\/auth\/sessions\?end_edit_links=true$/);
    },
  );

  it('ends no edit link when only this browser is signed out', async () => {
    const { server, user } = await openAccount((s) => {
      s.on(LEAVE, new Response(null, { status: 204 }));
    });
    await user.click(linksBox());
    await press(user, 'Sign out');
    expect(await screen.findByText('You are signed out.')).toBeTruthy();
    expect(server.operations().at(-1)).toBe(LEAVE);
  });

  it('says that the edit links did not end either when the session was gone already', async () => {
    const { user } = await openAccount((s) => {
      s.on(LEAVE_ALL, problem(401, 'unauthenticated'));
      s.on(READ, signedIn(), signedOut());
    });
    await user.click(linksBox());
    await press(user, 'Sign out everywhere');
    expect(
      await screen.findByText(/Sign in to end them\. The edit links of your texts were not ended/),
    ).toBeTruthy();
  });

  const SESSIONS_OPEN = 'it is not certain whether your other sessions were ended.';
  const LINKS_OPEN = 'Nor is it certain whether the edit links of your texts were ended.';
  const LINKS_STAYED = 'The edit links of your texts were not ended.';
  it.each([
    ['with the links both times', [true, true], [SESSIONS_OPEN, LINKS_OPEN]],
    ['with the links only at first', [true, false], [SESSIONS_OPEN, LINKS_OPEN]],
    ['with the links only at last', [false, true], [SESSIONS_OPEN, LINKS_STAYED]],
    ['with the links in between', [false, true, false], [SESSIONS_OPEN, LINKS_OPEN]],
    ['without the links', [false, false], [SESSIONS_OPEN]],
  ])(
    'says that it is not certain what ended when an answer was lost before: %s',
    async (_, choices, said) => {
      const { user } = await openAccount((s) => {
        const lost = choices.slice(1).map(() => 'lost' as const);
        s.on(LEAVE_ALL, ...lost, problem(401, 'unauthenticated'));
        s.on(READ, signedIn(), signedOut());
      });
      for (const [n, links] of choices.entries()) {
        if (linksBox().checked !== links) {
          await user.click(linksBox());
        }
        await press(user, 'Sign out everywhere');
        if (n < choices.length - 1) {
          await waitFor(() => {
            expect(alertText()).toBe('The server does not answer. You may still be signed in.');
          });
        }
      }
      const text = (await screen.findByText(/^This browser is signed out\./)).textContent;
      for (const sentence of [SESSIONS_OPEN, LINKS_OPEN, LINKS_STAYED]) {
        expect(text.includes(sentence), sentence).toBe(said.includes(sentence));
      }
      expect(text).not.toContain('signed out already');
    },
  );

  it.each([
    ['only this browser was to be signed out', 'Sign out', LEAVE, 'lost' as const],
    ['the server refused it', 'Sign out everywhere', LEAVE_ALL, problem(400, 'bad-request')],
  ])('is certain that nothing else ended when %s before', async (_, button, operation, step) => {
    const { server, user } = await openAccount((s) => {
      s.on(operation, step);
      s.on(READ, signedIn(), signedOut());
    });
    await user.click(linksBox());
    await press(user, button);
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    server.on(LEAVE_ALL, problem(401, 'unauthenticated'));
    await press(user, 'Sign out everywhere');
    expect(
      await screen.findByText(
        /so your other sessions were not ended.*links of your texts were not/,
      ),
    ).toBeTruthy();
  });

  it('does not claim that the other sessions ended when this one was gone already', async () => {
    const { user, navigations } = await openAccount((s) => {
      s.on(LEAVE_ALL, problem(401, 'unauthenticated'));
      s.on(READ, signedIn(), signedOut());
    });
    await press(user, 'Sign out everywhere');
    await waitFor(() => {
      expect(navigations).toEqual([['/login', { replace: true }]]);
    });
    expect(
      screen.getByText(/signed out already, so your other sessions were not ended/),
    ).toBeTruthy();
  });

  it.each([
    ['lost' as const, 'The server does not answer. You may still be signed in.'],
    [problem(400, 'bad-request'), 'The server refused the request. You are still signed in.'],
  ])('stays when the sign-out did not work, with the focus on its button', async (step, text) => {
    const { user, navigations } = await openAccount((server) => {
      server.on(LEAVE, step);
    });
    await press(user, 'Sign out');
    await waitFor(() => {
      expect(alertText()).toBe(text);
    });
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Sign out' }));
    expect(navigations).toEqual([]);
  });

  it('takes one sign-out at a time, and reports it to a visitor who has left', async () => {
    const slow = later();
    const { user, navigations, unmount } = await openAccount((server) => {
      server.on(LEAVE, slow.answer);
    });
    await press(user, 'Sign out');
    for (const button of within(screen.getByRole('main')).getAllByRole<HTMLButtonElement>(
      'button',
    )) {
      expect(button.disabled).toBe(true);
    }
    unmount();
    slow.send(new Response(null, { status: 204 }));
    await settle();
    expect(navigations).toEqual([]);
  });

  it('does not act on an answer that comes after it is gone', async () => {
    const slow = later();
    const { navigations, unmount } = open('account', (server) => {
      server.on(READ, slow.answer);
    });
    unmount();
    slow.send(signedOut());
    await settle();
    expect(navigations).toEqual([]);
  });
});

describe('in the shell', () => {
  function renderShell(path: string): { readonly calls: number } {
    const asked = { calls: 0 };
    vi.spyOn(globalThis, 'fetch').mockImplementation(() => {
      asked.calls += 1;
      return Promise.resolve(signedOut());
    });
    window.history.replaceState(null, '', path);
    render(Shell, { router: createRouter(TOOLS), tools: shown(TOOLS) });
    return asked;
  }

  it('links to the account from every page, the same for everybody, without asking the server', async () => {
    const asked = renderShell('/tools/merge-pdf');
    await screen.findByRole('heading', { level: 1, name: 'Tool merge-pdf' });
    await settle();
    const link = within(screen.getByRole('banner')).getByRole('link', { name: 'Account' });
    expect(link.getAttribute('href')).toBe('/account');
    expect(link.getAttribute('aria-current')).toBeNull();
    expect(asked.calls).toBe(0);
  });

  it('leads a visitor without a session from the account to the login page, with the focus on its heading', async () => {
    renderShell('/account');
    const heading = await screen.findByRole('heading', { level: 1, name: 'Sign in' });
    await settle();
    expect(window.location.pathname + window.location.search).toBe('/login?next=%2Faccount');
    expect(document.activeElement).toBe(heading);
    expect(document.title).toBe('Sign in · stuffcloud');
    expect(
      within(screen.getByRole('banner'))
        .getByRole('link', { name: 'Account' })
        .getAttribute('aria-current'),
    ).toBe('page');
  });
});
