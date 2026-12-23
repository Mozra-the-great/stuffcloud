import { toast } from '@mozra-the-great/kern';
import { screen, waitFor } from '@testing-library/svelte';
import type { UserEvent } from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../src/i18n/index.ts';
import {
  challenged,
  json,
  PASSWORD,
  problem,
  signedIn,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { settle } from './app-helpers.ts';
import { fakeWebAuthn, named, openPrompt, startedSignature } from './passkey-helpers.ts';

// Signing in with a passkey (#34, ADR 0031): alone, and as the second step.

const FEATURES = 'GET /features';
const LOGIN = 'POST /auth/login';
const SIGN_IN_START = 'POST /auth/passkey/options';
const SIGN_IN = 'POST /auth/passkey';

const button = (name: string): HTMLElement => screen.getByRole('button', { name });
const nameField = (): HTMLElement =>
  screen.getByRole('textbox', { name: 'Login name or e-mail address' });

let browser: ReturnType<typeof fakeWebAuthn>;

beforeEach(() => {
  i18n.setLocale('en');
  browser = fakeWebAuthn();
});

afterEach(() => {
  toast.clear();
  window.localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function password(user: UserEvent): Promise<void> {
  await user.type(nameField(), 'alice');
  await user.type(screen.getByLabelText('Password'), PASSWORD);
  await press(user, 'Sign in');
}

describe('signing in with a passkey alone', () => {
  async function openLogin(
    prepare: (server: FakeServer) => void = () => undefined,
  ): Promise<Opened> {
    const opened = open('login', (server) => {
      server.on(FEATURES, json({ mail: false, passkeys: true }));
      server.on(SIGN_IN_START, startedSignature());
      prepare(server);
    });
    await screen.findByText('Or without a password:');
    return opened;
  }

  it('needs neither a name nor a password', async () => {
    const { user, navigations } = await openLogin((server) => {
      server.on(SIGN_IN, signedIn());
    });
    await press(user, 'Sign in with a passkey');
    await waitFor(() => {
      expect(navigations).toHaveLength(1);
    });
  });

  it.each([
    ['without an answer', 'lost' as const],
    ['on a server without passkeys', json({ mail: true, passkeys: false })],
  ])('is not offered %s', async (_name, step) => {
    open('login', (server) => {
      server.on(FEATURES, step);
    });
    await settle();
    expect(button('Sign in')).toBeTruthy();
    expect(screen.queryByText('Or without a password:')).toBeNull();
  });

  it('is a text where the browser cannot do it, and the password works', async () => {
    vi.stubGlobal('isSecureContext', false);
    const { user, navigations } = open('login', (server) => {
      server.on(FEATURES, json({ mail: false, passkeys: true }));
      server.on(LOGIN, signedIn());
    });
    expect(
      await screen.findByText(/need a secure connection .* Sign in with your password\.$/),
    ).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Sign in with a passkey' })).toBeNull();
    await password(user);
    await waitFor(() => {
      expect(navigations).toHaveLength(1);
    });
  });

  it('says what went wrong, and gives the focus back', async () => {
    const { user } = await openLogin((server) => {
      server.on(SIGN_IN, problem(401, 'invalid-credentials'));
    });
    browser.get.mockRejectedValueOnce(named('NotAllowedError'));
    await press(user, 'Sign in with a passkey');
    await waitFor(() => {
      expect(alertText()).toMatch(/^No passkey was used.* or sign in with your password\.$/);
      expect(document.activeElement).toBe(button('Sign in with a passkey'));
    });
    await press(user, 'Sign in with a passkey');
    await waitFor(() => {
      expect(alertText()).toMatch(/^The server did not accept the passkey/);
    });
  });

  it('says that the server is not there', async () => {
    const { user } = await openLogin((server) => {
      server.on(SIGN_IN_START, 'lost');
    });
    await press(user, 'Sign in with a passkey');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
  });

  it('gives way to the password, and the focus stays there', async () => {
    const { user, navigations } = await openLogin((server) => {
      server.on(LOGIN, problem(401, 'invalid-credentials'));
    });
    browser.get.mockImplementation(openPrompt);
    await press(user, 'Sign in with a passkey');
    await waitFor(() => {
      expect(browser.get).toHaveBeenCalled();
    });
    await password(user);
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    expect(browser.get.mock.calls[0]?.[0].signal.aborted).toBe(true);
    expect(alertText()).not.toMatch(/passkey/);
    expect(document.activeElement).not.toBe(button('Sign in with a passkey'));
    expect(navigations).toEqual([]);
  });

  it('closes the prompt with the page', async () => {
    const { user, unmount } = await openLogin();
    browser.get.mockImplementation(openPrompt);
    await press(user, 'Sign in with a passkey');
    await waitFor(() => {
      expect(browser.get).toHaveBeenCalled();
    });
    unmount();
    expect(browser.get.mock.calls[0]?.[0].signal.aborted).toBe(true);
    await settle();
  });
});

describe('a passkey as the second step', () => {
  async function secondStep(
    methods: readonly string[],
    prepare: (server: FakeServer) => void = () => undefined,
  ): Promise<Opened> {
    const opened = open('login', (server) => {
      server.on(LOGIN, challenged(methods));
      server.on(SIGN_IN_START, startedSignature());
      prepare(server);
    });
    await password(opened.user);
    await screen.findByRole('heading', { level: 2, name: 'Confirm it is you' });
    return opened;
  }

  it('stands next to the others', async () => {
    const { user, server, navigations } = await secondStep(
      ['recovery_code', 'passkey', 'totp'],
      (one) => {
        one.on(SIGN_IN, signedIn());
      },
    );
    expect(button('Use a recovery code')).toBeTruthy();
    await press(user, 'Use a passkey');
    expect(screen.queryByRole('textbox')).toBeNull();
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Use a passkey'));
    });
    expect(browser.get).not.toHaveBeenCalled();
    await press(user, 'Use a passkey');
    await waitFor(() => {
      expect(navigations).toHaveLength(1);
    });
    expect(server.seen.find((call) => call.operation === SIGN_IN_START)?.body).toBe(
      JSON.stringify({ challenge: 'c'.repeat(64) }),
    );
  });

  it('can be left for another way while the prompt is open', async () => {
    const { user } = await secondStep(['passkey', 'recovery_code']);
    browser.get.mockImplementation(openPrompt);
    await press(user, 'Use a passkey');
    await waitFor(() => {
      expect(browser.get).toHaveBeenCalled();
    });
    await press(user, 'Use a recovery code');
    await settle();
    expect(document.activeElement).toBe(screen.getByRole('textbox'));
    expect(alertText()).toBe('');
    expect(button('Confirm').hasAttribute('disabled')).toBe(false);
    // And so can the whole step.
    await press(user, 'Use a passkey');
    await press(user, 'Use a passkey');
    await press(user, 'Start again');
    await settle();
    expect(document.activeElement).toBe(nameField());
    expect(alertText()).toBe('');
  });

  it('starts again when the password step is over', async () => {
    const { user } = await secondStep(['passkey'], (server) => {
      server.on(SIGN_IN_START, problem(401, 'invalid-credentials'));
    });
    await press(user, 'Use a passkey');
    await screen.findByLabelText('Password');
    await waitFor(() => {
      expect(alertText()).toBe('This sign-in took too long or was used already. Start again.');
    });
  });

  it('names another way when it fails', async () => {
    const { user } = await secondStep(['passkey', 'recovery_code'], (server) => {
      server.on(SIGN_IN, problem(401, 'invalid-credentials'));
    });
    await press(user, 'Use a passkey');
    await waitFor(() => {
      expect(alertText()).toMatch(/Try again, or confirm another way\.$/);
      expect(document.activeElement).toBe(button('Use a passkey'));
    });
  });

  it('is left out where the browser cannot do it, unless there is nothing else', async () => {
    vi.stubGlobal('isSecureContext', false);
    const { unmount } = await secondStep(['passkey', 'recovery_code']);
    expect(screen.queryByRole('button', { name: 'Use a passkey' })).toBeNull();
    expect(screen.getByRole('textbox')).toBeTruthy();
    expect(screen.getByText(/secure connection.*Confirm another way/)).toBeTruthy();
    unmount();
    const only = await secondStep(['passkey']);
    await press(only.user, 'Use a passkey');
    await waitFor(() => {
      expect(alertText()).toMatch(/secure connection/);
    });
  });
});
