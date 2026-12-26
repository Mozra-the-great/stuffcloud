import { toast } from '@mozra-the-great/kern';
import { screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { UserEvent } from '@testing-library/user-event';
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
import { must, settle } from './app-helpers.ts';

const READ = 'GET /auth/session';
const SIGNUP = 'GET /settings/signup';
const FEATURES = 'GET /features';
const REGISTER = 'POST /auth/register';
const ASK = 'POST /auth/password-reset/request';
const RESET = 'POST /auth/password-reset';
const CHANGE = 'POST /account/password';
const STEP_UP = 'POST /auth/step-up';
const SECRET = 'ab'.repeat(32);
const OTHER = 'cd'.repeat(32);
const NEXT = 'another long phrase';

const field = (name: string): HTMLInputElement => screen.getByLabelText(name);
const sent = (server: FakeServer, operation: string): unknown[] =>
  server.seen
    .filter((call) => call.operation === operation)
    .map((call): unknown => JSON.parse(call.body));
const done = (): Response => new Response(null, { status: 204 });

async function typeNew(user: UserEvent, password = NEXT, repeated = password): Promise<void> {
  // Pasted, not typed letter by letter: the same for the page, and much quicker.
  await user.click(field('New password'));
  await user.paste(password);
  await user.click(field('Repeat the new password'));
  await user.paste(repeated);
}

/** Opens a page at an address with a fragment, as a link in a mail does. */
function follow(
  page: 'register' | 'reset',
  hash: string,
  prepare: (server: FakeServer) => void,
): Opened {
  window.history.replaceState(null, '', `/${page}${hash}`);
  return open(page, prepare);
}

/** Pastes another link into the address bar of the same tab. */
function paste(hash: string): void {
  window.history.replaceState(null, '', hash);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  window.history.replaceState(null, '', '/');
  window.localStorage.clear();
});

describe('the registration', () => {
  const openForm = async (
    prepare: (server: FakeServer) => void = () => undefined,
  ): Promise<Opened> => {
    const opened = follow('register', '', (server) => {
      server.on(SIGNUP, json({ mode: 'open' }));
      prepare(server);
    });
    await screen.findByRole('form', { name: 'Create an account' });
    return opened;
  };

  async function fill(user: UserEvent): Promise<void> {
    await user.type(field('Login name'), ' alice ');
    await user.type(field('E-mail address'), ' alice@example.com ');
    await typeNew(user);
  }

  it('has the fields password managers know', async () => {
    await openForm();
    expect(field('Login name').autocomplete).toBe('username');
    expect(field('E-mail address').autocomplete).toBe('email');
    for (const name of ['New password', 'Repeat the new password']) {
      expect(field(name).autocomplete).toBe('new-password');
      expect(field(name).type).toBe('password');
    }
    expect(must(field('Login name').form).method).toBe('post');
    expect(screen.getByRole('link', { name: /account you have/ }).getAttribute('href')).toBe(
      '/login',
    );
  });

  it('creates the account, is signed in and goes to it', async () => {
    const { server, user, navigations } = await openForm((s) => {
      s.on(REGISTER, signedIn());
    });
    await fill(user);
    await press(user, 'Create account');
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
    expect(sent(server, REGISTER)).toEqual([
      { login: 'alice', email: 'alice@example.com', password: NEXT },
    ]);
  });

  it('asks for what is missing, field by field, and sends nothing', async () => {
    const { server, user } = await openForm();
    await press(user, 'Create account');
    expect(screen.getByText('Enter a login name.')).toBeTruthy();
    expect(screen.getByText('Enter your e-mail address.')).toBeTruthy();
    expect(screen.getByText('Enter a new password.')).toBeTruthy();
    expect(document.activeElement).toBe(field('Login name'));
    await user.type(field('Login name'), 'alice');
    expect(screen.queryByText('Enter a login name.')).toBeNull();
    await user.keyboard('{Enter}');
    expect(document.activeElement).toBe(field('E-mail address'));
    await user.type(field('E-mail address'), 'a@example.com{Enter}');
    expect(document.activeElement).toBe(field('New password'));
    await typeNew(user, NEXT, 'something else');
    await user.keyboard('{Enter}');
    expect(screen.getByText('The two passwords are not the same.')).toBeTruthy();
    expect(document.activeElement).toBe(field('Repeat the new password'));
    await user.type(field('Repeat the new password'), 'x');
    expect(screen.queryByText('The two passwords are not the same.')).toBeNull();
    expect(server.operations()).not.toContain(REGISTER);
  });

  it('shows what the server says about each field, in the language of the page', async () => {
    const { user } = await openForm((s) => {
      s.on(
        REGISTER,
        wrongFields({ login: 'taken', email: 'taken' }),
        wrongFields({ login: 'invalid_value', email: 'invalid_value', password: 'invalid_value' }),
        wrongFields({ password: 'invalid_value' }),
        wrongFields({ surprise: 'unknown_field' }),
      );
    });
    await fill(user);
    await press(user, 'Create account');
    await screen.findByText('This login name is not available. Choose another one.');
    expect(screen.getByText('This e-mail address cannot be used for a new account.')).toBeTruthy();
    expect(document.activeElement).toBe(field('Login name'));
    expect(field('New password').value).toBe(NEXT);
    i18n.setLocale('de');
    await settle();
    expect(screen.getByText(/Dieser Anmeldename ist nicht verfügbar/)).toBeTruthy();
    i18n.setLocale('en');
    await settle();

    await press(user, 'Create account');
    await screen.findByText('This cannot be a login name.');
    expect(screen.getByText(/This e-mail address is not accepted/)).toBeTruthy();
    await press(user, 'Create account');
    await waitFor(() => {
      expect(document.activeElement).toBe(field('New password'));
    });
    expect(screen.getByText(/This password is not accepted/)).toBeTruthy();
    expect(field('New password').value + field('Repeat the new password').value).toBe('');
    await typeNew(user);
    await press(user, 'Create account');
    await waitFor(() => {
      expect(alertText()).toMatch(/refused the request/);
    });
  });

  it.each([
    [problem(403, 'signup-closed'), /does not take this registration/],
    [problem(429, 'too-many-requests', { 'retry-after': '3600' }), /Wait 60 minutes/],
    ['lost' as const, /not certain that the account was created/],
    [problem(400, 'malformed-body'), /refused the request/],
  ])('says why it did not work', async (step, text) => {
    const { user, navigations } = await openForm((s) => {
      s.on(REGISTER, step);
    });
    await fill(user);
    await press(user, 'Create account');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Create account' }));
    expect(navigations).toEqual([]);
  });

  it.each([
    ['invite-only', json({ mode: 'invite-only' }), /need an invitation/],
    ['the default', problem(404, 'not-found'), /need an invitation/],
    ['oidc-only', json({ mode: 'oidc-only' }), /does not take registrations/],
  ])('has no form without an invitation for: %s', async (_name, step, text) => {
    follow('register', '', (server) => {
      server.on(SIGNUP, step);
    });
    expect(screen.getByText('Checking whether you can register here')).toBeTruthy();
    expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.queryByRole('form')).toBeNull();
  });

  it('has no form with an invitation either when accounts come from elsewhere', async () => {
    follow('register', `#invitation=${SECRET}`, (server) => {
      server.on(SIGNUP, json({ mode: 'oidc-only' }));
    });
    expect(await screen.findByText(/does not take registrations/)).toBeTruthy();
  });

  it('uses the invitation of the link, which leaves the address at once', async () => {
    const { server, user } = follow('register', `#invitation=${SECRET}`, (s) => {
      s.on(SIGNUP, json({ mode: 'invite-only' }));
      s.on(REGISTER, wrongFields({ invitation: 'invalid_value' }));
    });
    expect(window.location.href).toMatch(/\/register$/);
    await screen.findByRole('form');
    expect(document.documentElement.outerHTML).not.toContain(SECRET);
    await fill(user);
    await press(user, 'Create account');
    await waitFor(() => {
      expect(alertText()).toMatch(/^This invitation does not work/);
    });
    expect(sent(server, REGISTER)).toMatchObject([{ invitation: SECRET }]);
    // It is spent: the page is back at asking for one, and takes the next link in the same tab.
    expect(screen.queryByRole('form')).toBeNull();
    paste(`#invitation=${OTHER}`);
    await screen.findByRole('form');
    expect(alertText()).toBe('');
    expect(window.location.hash).toBe('');
  });

  it('says when a link was cut, and leaves another fragment alone', async () => {
    follow('register', '#invitation=abc', (server) => {
      server.on(SIGNUP, json({ mode: 'invite-only' }));
    });
    expect(alertText()).toMatch(/^This invitation link is incomplete/);
    expect(window.location.hash).toBe('');
    paste('#main');
    await settle();
    expect(alertText()).toMatch(/^This invitation link is incomplete/);
    expect(window.location.hash).toBe('#main');
  });

  it('shows the error page without a server, and tries again', async () => {
    const { user } = follow('register', '', (server) => {
      server.on(SIGNUP, 'lost', json({ mode: 'open' }));
    });
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
    await press(user, 'Try again');
    expect(await screen.findByRole('form')).toBeTruthy();
  });

  it('takes one submit at a time and does not pull back a visitor who has left', async () => {
    const slow = later();
    const { server, user, navigations, unmount } = await openForm((s) => {
      s.on(REGISTER, slow.answer);
    });
    await fill(user);
    await press(user, 'Create account');
    must(field('Login name').form).requestSubmit();
    await settle();
    expect(sent(server, REGISTER)).toHaveLength(1);
    unmount();
    slow.send(signedIn());
    await settle();
    expect(navigations).toEqual([]);
  });

  it('does not act on the first question once it is gone', async () => {
    const slow = later();
    const { unmount } = follow('register', '', (server) => {
      server.on(SIGNUP, slow.answer);
    });
    unmount();
    slow.send(json({ mode: 'open' }));
    await settle();
    expect(document.querySelector('main')).toBeNull();
  });
});

describe('asking for a reset link', () => {
  const openForm = async (prepare: (server: FakeServer) => void): Promise<Opened> => {
    const opened = follow('reset', '', (server) => {
      server.on(FEATURES, json({ mail: true }));
      prepare(server);
    });
    await screen.findByRole('form', { name: 'Reset your password' });
    return opened;
  };
  const name = 'Login name or e-mail address';

  it('says the same whoever is asked for, with the focus on the answer', async () => {
    const { server, user } = await openForm((s) => {
      s.on(ASK, new Response(null, { status: 202 }));
    });
    i18n.setLocale('de');
    await settle();
    await user.type(field('Anmeldename oder E-Mail-Adresse'), ' nobody {Enter}');
    const heading = await screen.findByRole('heading', { level: 2 });
    expect(document.activeElement).toBe(heading);
    expect(sent(server, ASK)).toEqual([{ login: 'nobody', language: 'de' }]);
    i18n.setLocale('en');
    await settle();
    expect(screen.getByText(/^If there is an account with this name/)).toBeTruthy();
    expect(screen.queryByText(/nobody/)).toBeNull();
    expect(screen.queryByRole('form')).toBeNull();
  });

  it('asks for the name first', async () => {
    const { server, user } = await openForm(() => undefined);
    await press(user, 'Send the link');
    expect(screen.getByText('Enter your login name or e-mail address.')).toBeTruthy();
    expect(document.activeElement).toBe(field(name));
    await user.type(field(name), 'a');
    expect(screen.queryByText('Enter your login name or e-mail address.')).toBeNull();
    expect(server.seen.map((call) => call.operation)).toEqual([FEATURES]);
  });

  it('has no form where no mail is sent', async () => {
    follow('reset', '', (server) => {
      server.on(FEATURES, json({ mail: false }));
    });
    expect(screen.getByText('Checking how this server resets passwords')).toBeTruthy();
    expect(await screen.findByText(/sends no e-mail/)).toBeTruthy();
    expect(screen.queryByRole('form')).toBeNull();
  });

  it('turns to that when the mail was switched off meanwhile', async () => {
    const { user } = await openForm((s) => {
      s.on(ASK, problem(409, 'mail-not-configured'));
    });
    await user.type(field(name), 'alice{Enter}');
    expect(await screen.findByText(/sends no e-mail/)).toBeTruthy();
  });

  it.each([
    ['lost' as const, /does not answer/],
    [problem(429, 'too-many-requests', { 'retry-after': '60' }), /Wait 1 minute,/],
  ])('says why it did not work', async (step, text) => {
    const { user } = await openForm((s) => {
      s.on(ASK, step);
    });
    await user.type(field(name), 'alice{Enter}');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
  });

  it('shows the error page without a server, and tries again', async () => {
    const { user } = follow('reset', '', (server) => {
      server.on(FEATURES, 'lost', json({ mail: true }));
    });
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
    await press(user, 'Try again');
    expect(await screen.findByRole('form')).toBeTruthy();
  });
});

describe('the reset link', () => {
  const button = 'Set the new password';
  const withLink = (prepare: (server: FakeServer) => void): Opened =>
    follow('reset', `#token=${SECRET}`, (server) => {
      server.on(FEATURES, json({ mail: true }));
      prepare(server);
    });

  it('sets the password, says what ended and goes to the login page', async () => {
    const { server, user, navigations } = withLink((s) => {
      s.on(RESET, done());
    });
    expect(window.location.href).toMatch(/\/reset$/);
    expect(document.documentElement.outerHTML).not.toContain(SECRET);
    expect(
      screen.getByText(
        /API token of the account ends\. Passkeys, the second factor and linked accounts of a sign-in provider stay/,
      ),
    ).toBeTruthy();
    // Nothing is sent before the visitor sends something.
    expect(server.operations()).toEqual([]);
    await typeNew(user);
    await press(user, button);
    await waitFor(() => {
      expect(navigations).toEqual([['/login', { replace: true }]]);
    });
    expect(sent(server, RESET)).toEqual([{ token: SECRET, password: NEXT }]);
    expect(screen.getByText(/^The new password is set\. Every session and every API/)).toBeTruthy();
    expect(
      screen.getByText(
        /unlink every account that is not yours on the page .* also while this server uses no provider: your account page links to it below the last changes\. Edit links of your texts still work too: withdraw those you do not know on the page “Who can change your texts”\. If you cannot sign in, ask the admin/,
      ),
    ).toBeTruthy();
  });

  it('ends the edit links too when the visitor wants that, and says it', async () => {
    const { server, user } = withLink((s) => {
      s.on(RESET, done());
    });
    const box = screen.getByRole<HTMLInputElement>('checkbox', {
      name: 'Also end the edit links of my texts',
    });
    expect(box.checked).toBe(false);
    await user.click(box);
    await typeNew(user);
    await press(user, button);
    await screen.findByText(
      /last changes\. The edit links of your texts have ended\. If you cannot sign in, ask the admin/,
    );
    expect(screen.queryByText(/still work too/)).toBeNull();
    expect(sent(server, RESET)).toEqual([{ token: SECRET, password: NEXT, end_edit_links: true }]);
  });

  it('checks the two fields first', async () => {
    const { server, user } = withLink(() => undefined);
    await press(user, button);
    expect(document.activeElement).toBe(field('New password'));
    await typeNew(user, 'a', 'b');
    await press(user, button);
    expect(document.activeElement).toBe(field('Repeat the new password'));
    expect(server.operations()).toEqual([]);
  });

  it('keeps the link when only the password is refused', async () => {
    const { server, user } = withLink((s) => {
      s.on(RESET, wrongFields({ password: 'invalid_value' }), done());
    });
    await typeNew(user, 'short');
    await press(user, button);
    await screen.findByText(/This password is not accepted/);
    expect(document.activeElement).toBe(field('New password'));
    expect(field('New password').value).toBe('');
    await typeNew(user);
    await press(user, button);
    await waitFor(() => {
      expect(sent(server, RESET)).toHaveLength(2);
    });
    expect(sent(server, RESET)[1]).toEqual({ token: SECRET, password: NEXT });
  });

  it('offers a new link when this one does not work', async () => {
    const { user } = withLink((s) => {
      s.on(RESET, wrongFields({ token: 'invalid_value' }));
    });
    await typeNew(user);
    await press(user, button);
    await waitFor(() => {
      expect(alertText()).toMatch(/^This link does not work/);
    });
    expect(await screen.findByRole('button', { name: 'Send the link' })).toBeTruthy();
    paste(`#token=${OTHER}`);
    expect(await screen.findByRole('button', { name: button })).toBeTruthy();
    expect(alertText()).toBe('');
  });

  it('says when the link was cut', async () => {
    follow('reset', '#token=abc', (server) => {
      server.on(FEATURES, json({ mail: false }));
    });
    expect(alertText()).toMatch(/^This link is incomplete/);
    expect(await screen.findByText(/sends no e-mail/)).toBeTruthy();
  });

  it.each([
    ['lost' as const, /not certain that the password was changed/],
    [problem(429, 'too-many-requests', { 'retry-after': '5' }), /Wait 5 seconds/],
    [wrongFields({ surprise: 'unknown_field' }), /refused the request/],
  ])('says why it did not work', async (step, text) => {
    const { user } = withLink((s) => {
      s.on(RESET, step);
    });
    await typeNew(user);
    await press(user, button);
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
  });

  it('tells a visitor who has left, and does not pull them back', async () => {
    const slow = later();
    const { user, navigations, unmount } = withLink((s) => {
      s.on(READ, signedOut());
      s.on(RESET, slow.answer);
    });
    await typeNew(user);
    await press(user, button);
    unmount();
    slow.send(done());
    await settle();
    expect(navigations).toEqual([]);
  });
});

describe('the shortest password', () => {
  const pages = [
    ['register', '', 'GET /settings/signup', json({ mode: 'open' })],
    ['reset', `#token=${SECRET}`, SIGNUP, json({})],
    ['password', '', READ, signedIn()],
  ] as const;

  it.each(pages)(
    'is named on the page %s, as the server says it',
    async (page, hash, operation, step) => {
      window.history.replaceState(null, '', `/x${hash}`);
      open(page, (server) => {
        server.on(operation, step);
        server.on(FEATURES, json({ mail: true, password_min_length: 9 }));
      });
      expect(await screen.findByText('At least 9 characters.')).toBeTruthy();
    },
  );

  it.each(pages)(
    'is not claimed on the page %s without an answer',
    async (page, hash, operation, step) => {
      window.history.replaceState(null, '', `/x${hash}`);
      open(page, (server) => {
        server.on(operation, step);
        server.on(FEATURES, json({ mail: true }));
      });
      expect(await screen.findByText('A long one is a good one.')).toBeTruthy();
    },
  );
});

describe('the password change', () => {
  const button = 'Set the new password';
  const openForm = async (prepare: (server: FakeServer) => void): Promise<Opened> => {
    const opened = open('password', (server) => {
      server.on(READ, signedIn());
      prepare(server);
    });
    await screen.findByRole('form', { name: 'Change your password' });
    return opened;
  };
  async function fill(user: UserEvent, current = PASSWORD): Promise<void> {
    await user.type(field('Current password'), current);
    await typeNew(user);
    await press(user, button);
  }
  const stale = (): Response => problem(403, 'step-up-required');
  const codeField = (): Promise<HTMLElement> =>
    screen.findByRole('textbox', { name: 'Code from your authenticator app' });

  it('says what it ends, and tells a password manager whose password it is', async () => {
    await openForm(() => undefined);
    expect(screen.getByText(/API tokens stay valid/)).toBeTruthy();
    expect(field('Current password').autocomplete).toBe('current-password');
    const name = must(document.querySelector<HTMLInputElement>('input[name="username"]'));
    expect([name.value, name.autocomplete, name.hidden]).toEqual(['alice', 'username', true]);
    expect(screen.getByRole('link', { name: 'Back to the account' }).getAttribute('href')).toBe(
      '/account',
    );
  });

  it('changes the password, says what ended and goes back', async () => {
    const { user, navigations } = await openForm((s) => {
      s.on(CHANGE, done());
    });
    await fill(user);
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
    expect(screen.getByText(/^Your password is changed\. Your other sessions have/)).toBeTruthy();
  });

  it('asks for what is missing', async () => {
    const { server, user } = await openForm(() => undefined);
    await press(user, button);
    expect(screen.getByText('Enter your current password.')).toBeTruthy();
    expect(document.activeElement).toBe(field('Current password'));
    await user.type(field('Current password'), 'x');
    expect(screen.queryByText('Enter your current password.')).toBeNull();
    await user.keyboard('{Enter}');
    expect(document.activeElement).toBe(field('New password'));
    expect(server.operations()).toEqual([READ]);
  });

  it('goes on in the field the server refused', async () => {
    const { user } = await openForm((s) => {
      s.on(
        CHANGE,
        wrongFields({ current_password: 'invalid_value' }),
        wrongFields({ new_password: 'invalid_value' }),
        wrongFields({ surprise: 'unknown_field' }),
      );
    });
    await fill(user, 'not it');
    await screen.findByText('This is not your current password.');
    expect(document.activeElement).toBe(field('Current password'));
    expect(field('Current password').value).toBe('');
    expect(field('New password').value).toBe(NEXT);
    await user.type(field('Current password'), `${PASSWORD}{Enter}`);
    await screen.findByText(/This password is not accepted/);
    expect(document.activeElement).toBe(field('New password'));
    await typeNew(user);
    await press(user, button);
    await waitFor(() => {
      expect(alertText()).toMatch(/refused the request/);
    });
  });

  it('asks an account with a second factor for a code when the session is not fresh', async () => {
    const { server, user, navigations } = await openForm((s) => {
      s.on(CHANGE, stale(), done());
      s.on(
        STEP_UP,
        wrongFields({ code: 'missing_field' }),
        wrongFields({ code: 'invalid_value' }),
        problem(429, 'too-many-requests', { 'retry-after': '60' }),
        json({ csrf_token: '3'.repeat(64), recovery_codes_remaining: 1 }),
      );
    });
    await fill(user);
    const code = await codeField();
    expect(document.activeElement).toBe(code);
    await user.type(code, '111111{Enter}');
    await waitFor(() => {
      expect(alertText()).toBe('This code does not work. Try a new one.');
    });
    expect(document.activeElement).toBe(code);
    await user.type(code, '222222{Enter}');
    await waitFor(() => {
      expect(alertText()).toMatch(/Wait 1 minute, then try again\. A recovery code may work/);
    });
    await press(user, 'Use a recovery code');
    expect(alertText()).toBe('');
    await user.type(
      screen.getByRole('textbox', { name: 'Recovery code' }),
      'ABCD-EFGH-IJKL-MNOP{Enter}',
    );
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
    expect(sent(server, STEP_UP).at(-1)).toEqual({ password: PASSWORD, code: 'ABCDEFGHIJKLMNOP' });
    expect(screen.getByText('You used a recovery code. 1 is left.')).toBeTruthy();
  });

  it('goes back to the form, with what was typed and the focus in it', async () => {
    const { user } = await openForm((s) => {
      s.on(CHANGE, stale(), stale(), wrongFields({ new_password: 'invalid_value' }));
      s.on(
        STEP_UP,
        wrongFields({ code: 'missing_field' }),
        wrongFields({ code: 'missing_field' }),
        json({ csrf_token: '3'.repeat(64) }),
      );
    });
    await fill(user);
    await codeField();
    await press(user, 'Start again');
    await waitFor(() => {
      expect(document.activeElement).toBe(field('Current password'));
    });
    expect(field('New password').value).toBe(NEXT);

    await press(user, button);
    await user.type(await codeField(), '123456{Enter}');
    await screen.findByText(/This password is not accepted/);
    await waitFor(() => {
      expect(document.activeElement).toBe(field('New password'));
    });
  });

  it('leaves the code step for a refusal that has nothing to do with the code', async () => {
    const { user } = await openForm((s) => {
      s.on(CHANGE, stale());
      s.on(
        STEP_UP,
        wrongFields({ code: 'missing_field' }),
        wrongFields({ surprise: 'unknown_field' }),
      );
    });
    await fill(user);
    await user.type(await codeField(), '123456{Enter}');
    await waitFor(() => {
      expect(alertText()).toMatch(/refused the request/);
    });
    expect(document.activeElement).toBe(field('Current password'));
  });

  it('leads to a sign-in when the session has ended, and says that nothing was changed', async () => {
    const { user, navigations } = await openForm((s) => {
      s.on(CHANGE, problem(401, 'unauthenticated'));
    });
    await fill(user);
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Fpassword', { replace: true }]]);
    });
    expect(screen.getByText(/so the password was not changed/)).toBeTruthy();
  });

  it('does not claim to know when no answer came', async () => {
    const { user } = await openForm((s) => {
      s.on(CHANGE, 'lost');
    });
    await fill(user);
    await waitFor(() => {
      expect(alertText()).toMatch(/not certain that the password was changed/);
    });
  });

  it('asks for a sign-in without a session, and shows the error page without a server', async () => {
    const first = open('password', () => undefined);
    expect(screen.getByText('Checking who is signed in')).toBeTruthy();
    await waitFor(() => {
      expect(first.navigations).toEqual([['/login?next=%2Faccount%2Fpassword', { replace: true }]]);
    });
    first.unmount();
    const { user } = open('password', (server) => {
      server.on(READ, 'lost', signedIn());
    });
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
    await press(user, 'Try again');
    expect(await screen.findByRole('form')).toBeTruthy();
  });

  it('acts on nothing once it is gone', async () => {
    const slow = later();
    const first = open('password', (server) => {
      server.on(READ, slow.answer);
    });
    first.unmount();
    slow.send(signedOut());
    await settle();
    expect(first.navigations).toEqual([]);

    const change = later();
    const second = await openForm((s) => {
      s.on(CHANGE, change.answer);
    });
    await fill(second.user);
    second.unmount();
    change.send(done());
    await settle();
    expect(second.navigations).toEqual([]);
  });
});
