import { screen, waitFor } from '@testing-library/svelte';
import { toast } from '@mozra-the-great/kern';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../src/i18n/index.ts';
import {
  factor,
  json,
  PASSWORD,
  problem,
  profile,
  signedIn,
  TOKENS,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { fakeWebAuthn, passkeys } from './passkey-helpers.ts';

// In another tab alice signs out and bob signs in, while a page of this tab still shows alice (#453). The
// server knows only the session of the browser, so whatever is confirmed here must not be sent for bob.

const SESSION = 'GET /auth/session';
const REFUSED = problem(403, 'csrf-rejected', {}, 'the CSRF token does not match');
const CHANGED =
  'Nothing was changed: somebody signed in as bob in another tab. This browser is signed in as bob now, no longer as alice.';
const COUNTS = {
  password: true,
  authenticator_app: false,
  recovery_codes: 0,
  passkeys: 0,
  identities: 0,
  sessions: 1,
  tokens: 0,
  invitations: 0,
  reset_links: 0,
  sign_in_changes: 0,
  sites: 0,
  held_names: 0,
};

function alice(server: FakeServer): void {
  server.on(SESSION, signedIn(TOKENS.first));
  server.on('GET /account', profile());
  server.on('GET /features', json({ mail: false, password_min_length: 12, passkeys: true }));
  server.on('GET /account/second-factor', factor('off'));
  server.on('GET /account/passkeys', passkeys());
  server.on('GET /account/sign-in-changes', json({ changes: [] }));
}

/** From now on every token of alice is refused. */
function bobSignsIn(server: FakeServer, ...writes: readonly string[]): void {
  server.on(
    SESSION,
    signedIn(TOKENS.second, { user: { login: 'bob', role: 'user', kind: 'person' } }),
  );
  server.on('GET /account', profile({ login: 'bob', email: 'bob@example.com' }));
  for (const operation of writes) {
    server.on(operation, REFUSED);
  }
}

/** The tokens `operation` was sent with. */
const sent = ({ server }: Opened, operation: string): (string | null)[] =>
  server.seen.filter((call) => call.operation === operation).map(({ token }) => token);

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('somebody else signed in in another tab', () => {
  it('a confirmed deletion is not sent for them', async () => {
    const opened = open('data', (server) => {
      alice(server);
      server.on('DELETE /account', json({ login: 'alice', etag: '"a"', deleted: COUNTS }));
    });
    const { user, server, navigations } = opened;
    await user.click(await screen.findByRole('button', { name: 'Delete the account' }));
    const field = await screen.findByLabelText('To confirm, enter the login name alice');
    bobSignsIn(server, 'DELETE /account');
    await user.type(field, 'alice');
    await press(user, 'Delete the account for good');
    // The sign-in finds bob signed in and leads back, so the page is read anew.
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Fdata', { replace: true }]]);
    });
    expect(sent(opened, 'DELETE /account')).toEqual([TOKENS.first, TOKENS.first]);
  });

  it('they are not told that their account is probably deleted when an answer was lost', async () => {
    const warned = vi.spyOn(toast, 'warn');
    const { user, server } = open('data', (made) => {
      alice(made);
      made.on('DELETE /account', json({ login: 'alice', etag: '"a"', deleted: COUNTS }), 'lost');
    });
    await user.click(await screen.findByRole('button', { name: 'Delete the account' }));
    await user.type(
      await screen.findByLabelText('To confirm, enter the login name alice'),
      'alice',
    );
    server.on(
      SESSION,
      signedIn(TOKENS.second, { user: { login: 'bob', role: 'user', kind: 'person' } }),
    );
    await press(user, 'Delete the account for good');
    await screen.findByRole('heading', { name: 'Your account is probably deleted' });
    expect(screen.getByRole('main').textContent).toContain('try to sign in as alice');
    // Whether something was changed is just what is not known.
    expect(warned.mock.calls.map(([text]) => text)).toEqual([
      'Somebody signed in as bob in another tab. This browser is signed in as bob now, no longer as alice.',
    ]);
  });

  it.each([
    ['Sign out', 'DELETE /auth/session'],
    ['Sign out everywhere', 'DELETE /auth/sessions'],
  ])('"%s" does not sign them out', async (name, operation) => {
    const said = vi.spyOn(toast, 'ok');
    const opened = open('account', alice);
    const button = await screen.findByRole('button', { name });
    await screen.findByText('alice@example.com');
    bobSignsIn(opened.server, operation);
    await opened.user.click(button);
    await waitFor(() => {
      expect(opened.navigations).toEqual([['/login', { replace: true }]]);
    });
    expect(sent(opened, operation)).toEqual([TOKENS.first]);
    expect(said).not.toHaveBeenCalled();
  });

  it('their password is not changed', async () => {
    const opened = open('password', alice);
    const current = await screen.findByLabelText('Current password');
    bobSignsIn(opened.server, 'POST /account/password');
    await opened.user.type(current, PASSWORD);
    await opened.user.type(screen.getByLabelText('New password'), `${PASSWORD} two`);
    await opened.user.type(screen.getByLabelText('Repeat the new password'), `${PASSWORD} two`);
    await press(opened.user, 'Set the new password');
    await waitFor(() => {
      expect(opened.navigations).toEqual([
        ['/login?next=%2Faccount%2Fpassword', { replace: true }],
      ]);
    });
    expect(sent(opened, 'POST /account/password')).toEqual([TOKENS.first]);
  });

  it.each([
    ['factor', 'POST /account/totp', 'Set up'],
    ['passkeys', 'POST /account/passkeys/options', 'Add a passkey'],
  ] as const)('the page "%s" shows their account and says so', async (page, operation, name) => {
    if (page === 'passkeys') {
      fakeWebAuthn();
    }
    const warned = vi.spyOn(toast, 'warn');
    const opened = open(page, alice);
    const button = await screen.findByRole('button', { name });
    bobSignsIn(opened.server, operation);
    await opened.user.click(button);
    await waitFor(() => {
      expect(warned.mock.calls).toEqual([[CHANGED, { duration: 0 }]]);
    });
    await screen.findByRole('button', { name });
    expect(sent(opened, operation)).toEqual([TOKENS.first]);
    // Not the text for a session of alice that another tab has renewed.
    expect(alertText()).toBe('');
    expect(opened.navigations).toEqual([]);
  });
});
