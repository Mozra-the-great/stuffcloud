import { toast } from '@mozra-the-great/kern';
import { screen, waitFor, within } from '@testing-library/svelte';
import type { UserEvent } from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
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
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { settle } from './app-helpers.ts';
import {
  added,
  fakeWebAuthn,
  named,
  openPrompt,
  passkey,
  passkeys,
  startedCreation,
  startedSignature,
} from './passkey-helpers.ts';

// The passkeys of the signed-in account (#34, ADR 0031): every answer of the server ends in a text.

const READ = 'GET /auth/session';
const LIST = 'GET /account/passkeys';
const STATE = 'GET /account/second-factor';
const FEATURES = 'GET /features';
const PASSWORD_STEP_UP = 'POST /auth/step-up';
const STEP_UP_START = 'POST /auth/step-up/passkey/options';
const STEP_UP = 'POST /auth/step-up/passkey';
const ADD_START = 'POST /account/passkeys/options';
const ADD = 'POST /account/passkeys';
const ONE = '/account/passkeys/p1';
const CODES = ['AAAA-BBBB-CCCC-DDDD', 'EEEE-FFFF-GGGG-HHHH'];
const NEXT = ['/login?next=%2Faccount%2Fpasskeys', { replace: true }];

const button = (name: string): HTMLElement => screen.getByRole('button', { name });
const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const stale = (): Response => problem(403, 'step-up-required');
const fresh = (): Response => json({ csrf_token: TOKENS.third });
const pause = (): Response => problem(429, 'rate-limited', { 'retry-after': '90' });
const said = (text: RegExp): Promise<void> =>
  waitFor(() => {
    expect(alertText()).toMatch(text);
  });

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

async function openPage(
  prepare: (server: FakeServer) => void = () => undefined,
  first = 'Your passkeys',
): Promise<Opened> {
  const opened = open('passkeys', (server) => {
    server.on(READ, signedIn());
    server.on(LIST, passkeys(passkey()));
    server.on(STATE, factor('active'));
    server.on(FEATURES, json({ mail: false, passkeys: true }));
    server.on(ADD_START, startedCreation());
    prepare(server);
  });
  await heading(first);
  return opened;
}

describe('the list of the passkeys', () => {
  it('shows what each one is', async () => {
    await openPage((server) => {
      server.on(
        LIST,
        passkeys(
          passkey({ meta: { last_used_at: '2026-12-20T12:00:00Z', synced: true } }),
          passkey({ id: 'p2', name: 'Key' }),
          passkey({ id: 'p3', name: 'Old', meta: { usable: false, rp_id: 'old.example' } }),
          passkey({
            id: 'p4',
            name: 'Before',
            meta: { usable: false, rp_id: window.location.hostname },
          }),
        ),
      );
    });
    const list = screen.getByRole('list', { name: 'Your passkeys' });
    const texts = within(list)
      .getAllByRole('listitem')
      .map((item) => item.textContent.replace(/\s+/g, ' ').trim());
    const moment = (at: string): string =>
      i18n.date(new Date(at), { dateStyle: 'medium', timeStyle: 'short' }).replace(/\s+/g, ' ');
    const added = moment('2026-12-01T12:00:00Z');
    expect(added).toMatch(/^Dec 1, 2026, .*\d:\d\d/);
    expect(texts[0]).toContain(`Added ${added}, last used ${moment('2026-12-20T12:00:00Z')}.`);
    expect(texts[0]).toMatch(/^Laptop .*Synced/);
    expect(texts[1]).toContain(`Added ${added}, not used yet.`);
    expect(texts[1]).toMatch(/^Key .*On one device only/);
    expect(texts[2]).toMatch(/^Old .*Made for old\.example, does not work/);
    expect(texts[3]).toMatch(/^Before .*this server cannot check its kind of key/);
    expect(button('Rename Key')).toBeTruthy();
    expect(button('Remove Key')).toBeTruthy();
  });

  it('asks for a sign-in without a session, and has a way on without a server', async () => {
    const first = open('passkeys', (server) => {
      server.on(READ, signedOut());
    });
    expect(screen.getByText('Loading your passkeys')).toBeTruthy();
    await waitFor(() => {
      expect(first.navigations).toEqual([NEXT]);
    });
    first.unmount();
    const second = open('passkeys', (server) => {
      server.on(READ, 'lost', signedIn());
      server.on(LIST, passkeys());
      server.on(STATE, factor('off'));
    });
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
    await press(second.user, 'Try again');
    await heading('You have no passkey yet');
  });

  it.each([
    ['the list', LIST],
    ['the second factor', STATE],
  ])('does not guess without %s', async (_name, operation) => {
    open('passkeys', (server) => {
      server.on(READ, signedIn());
      server.on(LIST, passkeys());
      server.on(STATE, factor('off'));
      server.on(operation, 'lost');
    });
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
  });

  it('says why none can be added here', async () => {
    vi.stubGlobal('isSecureContext', false);
    const { unmount } = await openPage();
    expect(screen.getByText(/need a secure connection.*Use another device/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Add a passkey' })).toBeNull();
    expect(button('Remove Laptop')).toBeTruthy();
    unmount();
    await openPage((server) => {
      server.on(FEATURES, json({ mail: false, passkeys: false }));
    });
    expect(await screen.findByText(/do not work on this server/)).toBeTruthy();
  });

  it('is read again when the page comes back from the cache of the browser', async () => {
    const { server } = await openPage();
    const reads = (): number => server.seen.filter((call) => call.operation === LIST).length;
    const before = reads();
    window.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: false }));
    await settle();
    expect(reads()).toBe(before);
    window.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: true }));
    await waitFor(() => {
      expect(reads()).toBe(before + 1);
    });
  });
});

describe('adding a passkey', () => {
  const nameField = (): HTMLElement => screen.getByRole('textbox', { name: 'Name' });

  async function toName(prepare: (server: FakeServer) => void = () => undefined): Promise<Opened> {
    const opened = await openPage(prepare);
    await press(opened.user, 'Add a passkey');
    await heading('Add a passkey');
    return opened;
  }

  async function create(user: UserEvent, name = 'Phone'): Promise<void> {
    await user.type(nameField(), name);
    await press(user, 'Create the passkey');
  }

  it('confirms the session first, and shows the codes of the first one once', async () => {
    const { user, server } = await openPage((one) => {
      one.on(LIST, passkeys());
      one.on(STATE, factor('off'));
      one.on(ADD_START, stale(), startedCreation());
      one.on(PASSWORD_STEP_UP, fresh());
      one.on(ADD, added(CODES));
    }, 'You have no passkey yet');
    await press(user, 'Add a passkey');
    await user.type(await screen.findByLabelText('Current password'), PASSWORD);
    await press(user, 'Confirm');
    await heading('Add a passkey');
    expect(screen.getByText(/It is your first second factor/)).toBeTruthy();
    await press(user, 'Create the passkey');
    expect(screen.getByText('Enter a name.')).toBeTruthy();
    expect(browser.create).not.toHaveBeenCalled();
    await create(user, ' Phone ');
    const title = await heading('Save your recovery codes');
    await waitFor(() => {
      expect(document.activeElement).toBe(title);
    });
    expect(document.documentElement.outerHTML).toContain(CODES[0]);
    expect(screen.getByText(/The passkey is added\. Your other sessions have ended/)).toBeTruthy();
    expect(server.seen.find((call) => call.operation === ADD)?.body).toContain('"name":"Phone"');
    server.on(LIST, passkeys(passkey()));
    await press(user, 'I have saved them');
    await heading('Your passkeys');
    expect(document.documentElement.outerHTML).not.toContain(CODES[0]);
  });

  it('goes back to the list when there are no codes', async () => {
    const { user } = await toName((server) => {
      server.on(ADD, added());
    });
    expect(screen.queryByText(/It is your first second factor/)).toBeNull();
    await create(user);
    const title = await heading('Your passkeys');
    await waitFor(() => {
      expect(document.activeElement).toBe(title);
    });
  });

  it('says what went wrong at the prompt, keeps the name and the registration', async () => {
    const { user, server } = await toName((one) => {
      one.on(ADD, added());
    });
    browser.create.mockRejectedValueOnce(named('InvalidStateError'));
    await create(user);
    await said(
      /^This device has a passkey for your account already\. Use another device or browser\.$/,
    );
    await press(user, 'Create the passkey');
    await heading('Your passkeys');
    expect(server.seen.filter((call) => call.operation === ADD_START)).toHaveLength(1);
  });

  it('starts another one after a refused name, and names what is left on the device', async () => {
    const { user, server } = await toName((one) => {
      one.on(ADD, wrongFields({ name: 'invalid_value' }), added());
    });
    await create(user);
    expect(await screen.findByText(/^This name is not accepted/)).toBeTruthy();
    await said(/^Your device may show a passkey now that does not work here/);
    await waitFor(() => {
      expect(document.activeElement).toBe(nameField());
    });
    await create(user, '2');
    await heading('Your passkeys');
    expect(server.seen.filter((call) => call.operation === ADD_START)).toHaveLength(2);
  });

  it.each([
    [
      'a refused passkey',
      wrongFields({ credential: 'invalid_value' }),
      /^The server did not accept the .* delete it there\.$/,
    ],
    ['a pause', pause(), /. Your device may show .* delete it there\.$/],
    ['a refusal', problem(403, 'forbidden'), /. Your device may show .* delete it there\.$/],
  ])('stays at the name after %s', async (_name, step, text) => {
    const { user } = await toName((server) => {
      server.on(ADD, step);
    });
    await create(user);
    await said(text);
    expect(nameField()).toBeTruthy();
  });

  it.each([
    ['the limit', problem(409, 'limit-reached'), /^Your account has as many passkeys/],
    ['no passkeys', problem(409, 'passkeys-unavailable'), /^Passkeys do not work on this server/],
    ['no answer', 'lost' as const, /^The server did not answer\. Look here whether/],
    ['a session of another tab', problem(401, 'unauthenticated'), /delete it there\.$/],
  ])('goes back to the list after %s', async (_name, step, text) => {
    const { user } = await toName((server) => {
      server.on(ADD, step);
    });
    await create(user);
    await heading('Your passkeys');
    await said(text);
  });

  it.each([
    ['the limit', problem(409, 'limit-reached'), /^Your account has as many passkeys/],
    ['no passkeys', problem(409, 'passkeys-unavailable'), /^Passkeys do not work on this server/],
    ['no answer', 'lost' as const, /^The server did not answer, so nothing was changed/],
    ['a pause', pause(), /./],
  ])('says so when it cannot start: %s', async (_name, step, text) => {
    const { user } = await openPage((server) => {
      server.on(ADD_START, step);
    });
    await press(user, 'Add a passkey');
    await said(text);
    await heading('Your passkeys');
  });

  it('asks for a sign-in when the session has ended', async () => {
    const { user, server, navigations } = await toName((one) => {
      one.on(ADD, 'lost');
    });
    server.on(READ, signedOut());
    await create(user);
    await waitFor(() => {
      expect(navigations).toEqual([NEXT]);
    });
    expect(
      screen.getByText(/^The passkey may have been added\. Sign in and look here/),
    ).toBeTruthy();
  });

  it('is cancelled with its prompt, and says nothing then', async () => {
    const { user } = await toName();
    browser.create.mockImplementation(openPrompt);
    await create(user);
    await waitFor(() => {
      expect(browser.create).toHaveBeenCalled();
    });
    await press(user, 'Cancel');
    await heading('Your passkeys');
    expect(browser.create.mock.calls[0]?.[0].signal.aborted).toBe(true);
    expect(alertText()).toBe('');
  });

  it.each([
    ['with codes', added(CODES), /its recovery codes were not shown/],
    ['without', added(), /^The passkey is added\. Your other sessions/],
  ])('is said when the visitor has left meanwhile, %s', async (_name, step, text) => {
    const { answer, send } = later();
    const [warn, ok] = [vi.spyOn(toast, 'warn'), vi.spyOn(toast, 'ok')];
    const { user, unmount } = await toName((server) => {
      server.on(ADD, answer);
    });
    await create(user);
    await settle();
    unmount();
    send(step);
    await waitFor(() => {
      expect([...warn.mock.calls, ...ok.mock.calls].map(([first]) => first)).toEqual([
        expect.stringMatching(text),
      ]);
    });
  });

  it('forgets the codes when the page goes into the cache of the browser', async () => {
    const { user } = await toName((server) => {
      server.on(ADD, added(CODES));
    });
    await create(user);
    await heading('Save your recovery codes');
    window.dispatchEvent(new Event('pagehide'));
    await heading('Your passkeys');
    expect(document.documentElement.outerHTML).not.toContain(CODES[0]);
  });
});

describe('renaming a passkey', () => {
  async function toRename(...steps: (Response | 'lost')[]): Promise<Opened> {
    const opened = await openPage((server) => {
      server.on(`PUT ${ONE}`, ...steps);
      server.on(STEP_UP_START, startedSignature());
      server.on(STEP_UP, fresh());
    });
    await press(opened.user, 'Rename Laptop');
    await heading('Rename the passkey');
    return opened;
  }

  it('starts with the name it has', async () => {
    const { user, server } = await toRename(json({ result: 'updated' }));
    const field = screen.getByRole<HTMLInputElement>('textbox', { name: 'Name' });
    expect(field.value).toBe('Laptop');
    await user.clear(field);
    await press(user, 'Save the name');
    expect(screen.getByText('Enter a name.')).toBeTruthy();
    await user.type(field, 'Work');
    expect(screen.queryByText('Enter a name.')).toBeNull();
    await press(user, 'Save the name');
    await heading('Your passkeys');
    expect(screen.getByText('The name is changed.')).toBeTruthy();
    expect(server.seen.find((call) => call.operation === `PUT ${ONE}`)?.body).toBe(
      '{"name":"Work"}',
    );
  });

  it('stays when the server does not take the name', async () => {
    const { user } = await toRename(wrongFields({ name: 'invalid_value' }));
    await press(user, 'Save the name');
    expect(await screen.findByText(/^This name is not accepted/)).toBeTruthy();
    expect(alertText()).toBe('');
    await press(user, 'Cancel');
    await heading('Your passkeys');
  });

  it.each([
    ['another tab', problem(412, 'precondition-failed'), /^This was changed in the meantime/],
    ['no answer', 'lost' as const, /look here which name the passkey has/],
  ])('goes back to the list after %s', async (_name, step, text) => {
    const { user } = await toRename(step);
    await press(user, 'Save the name');
    await heading('Your passkeys');
    await said(text);
  });

  it('says that it did not work after another field', async () => {
    const { user } = await toRename(wrongFields({ other: 'x' }));
    await press(user, 'Save the name');
    await said(/./);
    expect(button('Save the name')).toBeTruthy();
  });

  it('confirms an older session first and keeps the name meanwhile', async () => {
    const { user, server } = await toRename(stale(), json({ result: 'updated' }));
    const field = screen.getByRole('textbox', { name: 'Name' });
    await user.clear(field);
    await user.type(field, 'Work');
    await press(user, 'Save the name');
    await user.click(await screen.findByRole('button', { name: 'Use a passkey' }));
    await heading('Your passkeys');
    expect(screen.getByText('The name is changed.')).toBeTruthy();
    const sent = server.seen.filter((call) => call.operation === `PUT ${ONE}`);
    expect(sent.map((call) => call.body)).toEqual(['{"name":"Work"}', '{"name":"Work"}']);
  });

  it('comes back to the field when the name is refused after the confirmation', async () => {
    const { user } = await toRename(stale(), wrongFields({ name: 'invalid_value' }));
    await press(user, 'Save the name');
    await user.click(await screen.findByRole('button', { name: 'Use a passkey' }));
    await heading('Rename the passkey');
    expect(await screen.findByText(/^This name is not accepted/)).toBeTruthy();
    expect(screen.getByRole<HTMLInputElement>('textbox', { name: 'Name' }).value).toBe('Laptop');
  });
});

describe('removing a passkey', () => {
  async function ask(prepare: (server: FakeServer) => void = () => undefined): Promise<Opened> {
    const opened = await openPage(prepare);
    await press(opened.user, 'Remove Laptop');
    await heading('Remove the passkey Laptop?');
    return opened;
  }

  it('confirms the session with the passkey itself', async () => {
    const { user } = await ask((server) => {
      server.on(STATE, factor('off', { passkeys: 1 }));
      server.on(`DELETE ${ONE}`, stale(), fresh());
      server.on(STEP_UP_START, startedSignature());
      server.on(STEP_UP, fresh());
    });
    expect(screen.getByText(/^It is your last second factor/)).toBeTruthy();
    await press(user, 'Remove');
    await user.click(await screen.findByRole('button', { name: 'Use a passkey' }));
    await heading('Your passkeys');
    expect(screen.getByText(/^The passkey is removed/)).toBeTruthy();
    expect(alertText()).toBe('');
  });

  it('says nothing of a last factor when there is another one', async () => {
    const first = await ask();
    expect(screen.queryByText(/last second factor/)).toBeNull();
    first.unmount();
    await ask((server) => {
      server.on(LIST, passkeys(passkey(), passkey({ id: 'p2', name: 'Key' })));
      server.on(STATE, factor('off'));
    });
    expect(screen.queryByText(/last second factor/)).toBeNull();
  });

  it.each([
    ['the last way in', problem(409, 'last-login-method'), /^This passkey is the only way/],
    ['the last factor', problem(409, 'last-second-factor'), /no recovery code left\. Make new/],
    ['a restriction', problem(409, 'provider-only'), /admin has restricted your account to the/],
    ['another tab', problem(404, 'not-found'), /^This was changed in the meantime/],
    ['no answer', 'lost' as const, /look here whether the passkey is gone/],
  ])('goes back to the list after %s', async (_name, step, text) => {
    const { user } = await ask((server) => {
      server.on(`DELETE ${ONE}`, step);
    });
    await press(user, 'Remove');
    await heading('Your passkeys');
    await said(text);
  });

  it('is said when the visitor has left meanwhile', async () => {
    const { answer, send } = later();
    const ok = vi.spyOn(toast, 'ok');
    const { user, unmount } = await ask((server) => {
      server.on(`DELETE ${ONE}`, answer);
    });
    await press(user, 'Remove');
    unmount();
    send(fresh());
    await waitFor(() => {
      expect(ok).toHaveBeenCalledTimes(1);
    });
  });
});

describe('confirming the session with a passkey', () => {
  async function toStepUp(prepare: (server: FakeServer) => void): Promise<Opened> {
    const opened = await openPage((server) => {
      server.on(ADD_START, stale());
      server.on(STEP_UP_START, startedSignature());
      prepare(server);
    });
    await press(opened.user, 'Add a passkey');
    await screen.findByLabelText('Current password');
    return opened;
  }

  it.each([
    ['refused', wrongFields({ credential: 'invalid_value' }), /or enter your password\.$/],
    ['none left', problem(409, 'conflict'), /^Your account has no passkey that works here/],
    ['off', problem(409, 'passkeys-unavailable'), /^Passkeys do not work on this server/],
    ['a pause', pause(), /./],
    ['no answer', 'lost' as const, /./],
  ])('says what went wrong: %s', async (_name, step, text) => {
    const { user } = await toStepUp((server) => {
      server.on(STEP_UP, step);
    });
    await user.click(await screen.findByRole('button', { name: 'Use a passkey' }));
    await said(text);
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Use a passkey'));
    });
  });

  it('gives way to the password, and to "Cancel"', async () => {
    const { user } = await toStepUp((server) => {
      server.on(PASSWORD_STEP_UP, wrongFields({ password: 'invalid_value' }));
    });
    browser.get.mockImplementation(openPrompt);
    await user.click(await screen.findByRole('button', { name: 'Use a passkey' }));
    await waitFor(() => {
      expect(browser.get).toHaveBeenCalled();
    });
    await user.type(screen.getByLabelText('Current password'), 'not it');
    await press(user, 'Confirm');
    expect(await screen.findByText('This is not your current password.')).toBeTruthy();
    expect(browser.get.mock.calls[0]?.[0].signal.aborted).toBe(true);
    expect(alertText()).toBe('');
    await press(user, 'Use a passkey');
    await press(user, 'Cancel');
    await heading('Your passkeys');
    expect(alertText()).toBe('');
  });

  it('is a text where the browser cannot do it', async () => {
    vi.stubGlobal('isSecureContext', false);
    const { user } = await openPage((server) => {
      server.on(`DELETE ${ONE}`, stale());
      server.on(PASSWORD_STEP_UP, wrongFields({ code: 'missing_field' }));
      server.on(STATE, factor('off', { passkeys: 1 }));
    });
    await press(user, 'Remove Laptop');
    await press(user, 'Remove');
    expect(await screen.findByText(/secure connection.*Enter your password\.$/)).toBeTruthy();
    // Without an app and without WebAuthn a recovery code is what is left.
    await user.type(screen.getByLabelText('Current password'), PASSWORD);
    await press(user, 'Confirm');
    await heading('Confirm it is you');
    expect(screen.queryByRole('button', { name: /^Use / })).toBeNull();
  });
});

describe('a password change with a passkey', () => {
  const CHANGE = 'POST /account/password';
  const WANTED = 'a new long password';

  async function toCode(prepare: (server: FakeServer) => void = () => undefined): Promise<Opened> {
    const opened = open('password', (server) => {
      server.on(READ, signedIn());
      server.on(LIST, passkeys(passkey()));
      server.on(STATE, factor('off', { passkeys: 1 }));
      server.on(FEATURES, json({ mail: false, passkeys: true }));
      server.on(CHANGE, stale());
      server.on(PASSWORD_STEP_UP, wrongFields({ code: 'missing_field' }));
      server.on(STEP_UP_START, startedSignature());
      prepare(server);
    });
    await screen.findByLabelText('Current password');
    for (const [name, text] of [
      ['current-password', PASSWORD],
      ['new-password', WANTED],
      ['repeat-password', WANTED],
    ]) {
      const field = document.querySelector<HTMLInputElement>(`input[name="${String(name)}"]`);
      if (field !== null) {
        await opened.user.type(field, String(text));
      }
    }
    await opened.user.keyboard('{Enter}');
    await heading('Confirm it is you');
    return opened;
  }

  it('confirms with it and changes the password', async () => {
    const { user, server, navigations } = await toCode((one) => {
      one.on(CHANGE, stale(), new Response(null, { status: 204 }));
      one.on(STEP_UP, fresh());
    });
    await press(user, 'Use a passkey');
    await waitFor(() => {
      expect(navigations).toEqual([['/account', { replace: true }]]);
    });
    expect(server.seen.filter((call) => call.operation === CHANGE)).toHaveLength(2);
  });

  it('says what went wrong, and sends nothing after another way was chosen', async () => {
    const { user, server } = await toCode();
    browser.get.mockRejectedValueOnce(named('NotAllowedError'));
    await press(user, 'Use a passkey');
    await said(/Try again, or confirm another way\.$/);
    browser.get.mockImplementation(openPrompt);
    await press(user, 'Use a passkey');
    await press(user, 'Use a recovery code');
    await settle();
    expect(alertText()).toBe('');
    expect(server.seen.filter((call) => call.operation === CHANGE)).toHaveLength(1);
  });

  it('says why the browser cannot do it', async () => {
    vi.stubGlobal('isSecureContext', false);
    await toCode();
    expect(screen.getByText(/secure connection.*Confirm another way/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Use a passkey' })).toBeNull();
  });
});

describe('the other pages of an account with a passkey', () => {
  it('count it as the second factor of the account', async () => {
    open('account', (server) => {
      server.on(READ, signedIn());
      server.on('GET /account', profile({ has_password: false }));
      server.on(STATE, factor('off', { passkeys: 2, recovery_codes_remaining: 7 }));
    });
    expect(await screen.findByText('A passkey, 7 recovery codes left')).toBeTruthy();
    expect(screen.getByText('Passkeys').nextElementSibling?.textContent).toBe('2');
    expect(screen.getByRole('link', { name: 'Manage passkeys' }).getAttribute('href')).toBe(
      '/account/passkeys',
    );
    expect(screen.getByRole('link', { name: 'Manage the second factor' })).toBeTruthy();
  });

  it('do not say that the second factor is off', async () => {
    const { user } = open('factor', (server) => {
      server.on(READ, signedIn());
      server.on(STATE, factor('off', { passkeys: 1, recovery_codes_remaining: 7 }));
    });
    await heading('The authenticator app is off');
    expect(screen.getByText(/^Your account has a passkey, so/)).toBeTruthy();
    expect(screen.getByText(/the ones you have stop working/)).toBeTruthy();
    expect(screen.getByText('7 recovery codes are left.')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Turn off' })).toBeNull();
    await press(user, 'New recovery codes');
    await heading('Make new recovery codes?');
  });

  it('say what goes on without the app', async () => {
    const { user } = open('factor', (server) => {
      server.on(READ, signedIn());
      server.on(STATE, factor('active', { passkeys: 1 }));
      server.on('DELETE /account/totp', fresh());
    });
    await heading('The second factor is on');
    await press(user, 'Turn off');
    await heading('Turn the authenticator app off?');
    await press(user, 'Turn off');
    expect(await screen.findByText(/^The authenticator app is off\. Your other/)).toBeTruthy();
  });

  it('know a set-up that was not finished', async () => {
    open('factor', (server) => {
      server.on(READ, signedIn());
      server.on(STATE, factor('pending', { passkeys: 1 }));
    });
    await heading('The set-up is not finished');
    expect(screen.getByText(/^A set-up was started/)).toBeTruthy();
    expect(button('New recovery codes')).toBeTruthy();
  });
});
