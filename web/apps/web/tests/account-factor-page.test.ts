import { toast } from '@mozra-the-great/kern';
import { screen, waitFor } from '@testing-library/svelte';
import type { UserEvent } from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { qrScene } from '../src/account/second-factor/show.ts';
import { i18n } from '../src/i18n/index.ts';
import { layerPath } from '../src/tools/qr/render.ts';
import {
  factor,
  json,
  later,
  PASSWORD,
  problem,
  signedIn,
  signedOut,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { settle } from './app-helpers.ts';

const READ = 'GET /auth/session';
const STATE = 'GET /account/second-factor';
const START = 'POST /account/totp';
const CONFIRM = 'POST /account/totp/confirm';
const CODES = 'POST /account/recovery-codes';
const OFF = 'DELETE /account/totp';
const STEP_UP = 'POST /auth/step-up';
const SECRET = 'ABCDEFGH'.repeat(4);
const OTPAUTH = `otpauth://totp/x:alice?secret=${SECRET}`;
const LIST = ['AAAA-BBBB-CCCC-DDDD', 'EEEE-FFFF-GGGG-HHHH'];
const LOGIN = ['/login?next=%2Faccount%2Fsecond-factor', { replace: true }];

const started = (): Response =>
  json({ secret: SECRET, uri: OTPAUTH, issuer: 'stuff.example' }, 201);
const made = (): Response => json({ codes: LIST, csrf_token: TOKENS.third });
const stale = (): Response => problem(403, 'step-up-required');
const fresh = (more: object = {}): Response => json({ csrf_token: TOKENS.third, ...more });

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const codeField = (): HTMLElement =>
  screen.getByRole('textbox', { name: 'Code from your authenticator app' });
const pageText = (): string => document.documentElement.outerHTML;

async function start(
  status: 'off' | 'pending' | 'active',
  prepare: (server: FakeServer) => void = () => undefined,
): Promise<Opened> {
  const opened = open('factor', (server) => {
    server.on(READ, signedIn());
    server.on(STATE, factor(status));
    prepare(server);
  });
  await heading(
    {
      off: 'The second factor is off',
      pending: 'The set-up is not finished',
      active: 'The second factor is on',
    }[status],
  );
  return opened;
}

/** Up to the secret on the page. */
async function enrol(prepare: (server: FakeServer) => void): Promise<Opened> {
  const opened = await start('off', (server) => {
    server.on(START, started());
    prepare(server);
  });
  await press(opened.user, 'Set up');
  await heading('Connect your authenticator app');
  return opened;
}

async function enter(user: UserEvent, code = '123456'): Promise<void> {
  await user.click(codeField());
  await user.paste(code);
  await user.keyboard('{Enter}');
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  window.localStorage.clear();
  vi.restoreAllMocks();
});

describe('the overview', () => {
  it('says what the second factor is when it is on', async () => {
    await start('active', (server) => {
      server.on(STATE, factor('active', { recovery_codes_remaining: 4 }));
    });
    expect(screen.getByText(/^On since /)).toBeTruthy();
    expect(screen.getByText('4 recovery codes are left.')).toBeTruthy();
    expect(screen.queryByText(/^Make new ones soon/)).toBeNull();
    expect(screen.queryByText(/since the last right one/)).toBeNull();
  });

  it('warns about few codes and about wrong ones', async () => {
    await start('active', (server) => {
      server.on(
        STATE,
        factor('active', { recovery_codes_remaining: 3, failed_attempts: 1, enabled_at: null }),
      );
    });
    expect(screen.getByText(/^Make new ones soon/)).toBeTruthy();
    expect(screen.getByText(/^1 wrong code since the last right one/)).toBeTruthy();
    expect(screen.queryByText(/^On since /)).toBeNull();
  });

  it('says what turning it on does, also for a set-up that was not finished', async () => {
    const { unmount } = await start('off');
    expect(screen.getByText(/other devices end\. API tokens stay valid/)).toBeTruthy();
    unmount();
    await start('pending');
    expect(screen.getByText(/the earlier secret stops working/)).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Start the set-up again' })).toBeTruthy();
  });

  it('asks for a sign-in without a session, and has a way on without a server', async () => {
    const first = open('factor', (server) => {
      server.on(READ, signedOut());
    });
    expect(screen.getByText('Checking the second factor')).toBeTruthy();
    await waitFor(() => {
      expect(first.navigations).toEqual([LOGIN]);
    });
    first.unmount();
    const { user } = open('factor', (server) => {
      server.on(READ, 'lost', signedIn());
      server.on(STATE, 'lost', factor('off'));
    });
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
    await press(user, 'Try again');
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
    await press(user, 'Try again');
    await heading('The second factor is off');
  });
});

describe('the set-up', () => {
  it('shows the secret, takes the first code and shows the recovery codes once', async () => {
    const { server, user } = await enrol((s) => {
      s.on(CONFIRM, made());
    });
    expect(document.activeElement).toBe(await heading('Connect your authenticator app'));
    const drawn = screen.getByRole('img', { name: /^QR code with the secret/ });
    const scene = qrScene(OTPAUTH);
    expect(drawn.getAttribute('viewBox')).toBe(`0 0 ${String(scene?.side)} ${String(scene?.side)}`);
    expect([...drawn.querySelectorAll('path')].map((path) => path.getAttribute('d'))).toEqual(
      scene?.layers.map(layerPath),
    );
    expect(screen.getByText('ABCD EFGH ABCD EFGH ABCD EFGH ABCD EFGH')).toBeTruthy();
    expect(codeField().getAttribute('autocomplete')).toBe('one-time-code');
    server.on(STATE, factor('active'));
    await enter(user, '123 456');
    expect(await heading('Save your recovery codes')).toBe(document.activeElement);
    expect(server.seen.at(-1)?.body).toBe('{"code":"123456"}');
    expect(screen.getAllByRole('listitem').map((item) => item.textContent)).toEqual(LIST);
    expect(screen.getByText(/^The second factor is on\. Your other sessions/)).toBeTruthy();
    expect(pageText()).not.toContain(SECRET);

    await press(user, 'I have saved them');
    await heading('The second factor is on');
    expect(pageText()).not.toContain(LIST[0]);
  });

  it('copies the secret and the codes without showing them in the message', async () => {
    const { user } = await enrol((s) => {
      s.on(CONFIRM, made());
    });
    const write = vi.spyOn(navigator.clipboard, 'writeText');
    await press(user, 'Copy the secret');
    expect(write).toHaveBeenLastCalledWith(SECRET);
    await waitFor(() => {
      expect(document.body.textContent).toContain('the secret');
    });
    expect(document.body.textContent).not.toContain(SECRET);
    await enter(user);
    await heading('Save your recovery codes');
    await press(user, 'Copy the recovery codes');
    expect(write).toHaveBeenLastCalledWith(LIST.join('\n'));
    write.mockRejectedValueOnce(new Error('denied'));
    await press(user, 'Copy the recovery codes');
    expect(await screen.findByText(/^Could not copy/)).toBeTruthy();
  });

  it('says what is wrong with a code and keeps the secret', async () => {
    const { server, user } = await enrol((s) => {
      s.on(CONFIRM, wrongFields({ code: 'invalid_value' }));
    });
    await enter(user, '12');
    expect(screen.getByText('The code has six digits.')).toBeTruthy();
    expect(server.operations()).not.toContain(CONFIRM);
    await user.clear(codeField());
    expect(screen.queryByText('The code has six digits.')).toBeNull();
    await enter(user);
    await screen.findByText(/^This code does not work\. Check the clock/);
    expect(document.activeElement).toBe(codeField());
    expect(screen.getByText('ABCD EFGH ABCD EFGH ABCD EFGH ABCD EFGH')).toBeTruthy();
  });

  it('drops the secret on "Cancel", and says that the set-up is open', async () => {
    const { server, user } = await enrol(() => undefined);
    server.on(STATE, factor('pending'));
    await press(user, 'Cancel');
    expect(await heading('The set-up is not finished')).toBe(document.activeElement);
    expect(pageText()).not.toContain('ABCD EFGH');
  });

  it.each([
    ['off', 'The second factor is off', /^This set-up has ended/],
    ['active', 'The second factor is on', /^This set-up has ended/],
  ] as const)('has ended meanwhile: %s', async (status, title, text) => {
    const { server, user } = await enrol((s) => {
      s.on(CONFIRM, problem(409, 'conflict'));
    });
    server.on(STATE, factor(status));
    await enter(user);
    await heading(title);
    expect(alertText()).toMatch(text);
  });

  it('says that it is the server when it cannot keep or open the secret', async () => {
    const text =
      'The server cannot set up authenticator apps at the moment. Nothing was changed. Try again later.';
    const unavailable = (): Response => problem(503, 'second-factor-unavailable');
    const { user } = await start('off', (s) => {
      s.on(START, unavailable(), started());
      s.on(CONFIRM, unavailable());
    });
    await press(user, 'Set up');
    await waitFor(() => {
      expect(alertText()).toBe(text);
    });
    await press(user, 'Set up');
    await heading('Connect your authenticator app');
    expect(alertText()).toBe('');
    await enter(user);
    await waitFor(() => {
      expect(alertText()).toBe(text);
    });
    // The step stays: the same secret works once the server has its key again.
    expect(screen.getByText('ABCD EFGH ABCD EFGH ABCD EFGH ABCD EFGH')).toBeTruthy();
  });

  it('waits when there were too many wrong codes', async () => {
    const { user } = await enrol((s) => {
      s.on(CONFIRM, problem(429, 'too-many-requests', { 'retry-after': '30' }));
    });
    await enter(user);
    await waitFor(() => {
      expect(alertText()).toMatch(/Wait 30 seconds/);
    });
    expect(codeField()).toBeTruthy();
  });

  describe('without an answer to the first code', () => {
    const lose = async (): Promise<Opened> => {
      const opened = await enrol((s) => {
        s.on(CONFIRM, 'lost');
      });
      await enter(opened.user);
      await waitFor(() => {
        expect(alertText()).toMatch(/not certain that the second factor is on/);
      });
      return opened;
    };

    it('leads to new codes when the authenticator is active', async () => {
      const { server, user } = await lose();
      server.on(STATE, factor('active'));
      await press(user, 'Check now');
      await heading('The second factor is on');
      expect(alertText()).toMatch(/its recovery codes were not shown\. Make new ones/);
      expect(screen.getByRole('button', { name: 'New recovery codes' })).toBeTruthy();
    });

    it('goes on with the same secret when the code did not arrive', async () => {
      const { server, user } = await lose();
      server.on(STATE, factor('pending'));
      await press(user, 'Check now');
      await waitFor(() => {
        expect(alertText()).toMatch(/^The code did not arrive/);
      });
      expect(screen.queryByRole('button', { name: 'Check now' })).toBeNull();
      expect(document.activeElement).toBe(await heading('Connect your authenticator app'));
      server.on(CONFIRM, made());
      await enter(user);
      await heading('Save your recovery codes');
    });

    it('starts again when the set-up is gone', async () => {
      const { server, user } = await lose();
      server.on(STATE, factor('off'));
      await press(user, 'Check now');
      await heading('The second factor is off');
      expect(alertText()).toMatch(/^This set-up has ended/);
    });

    it('keeps the secret while the server stays away', async () => {
      const { server, user } = await lose();
      server.on(READ, 'lost');
      await press(user, 'Check now');
      await settle();
      expect(screen.getByText('ABCD EFGH ABCD EFGH ABCD EFGH ABCD EFGH')).toBeTruthy();
      expect(alertText()).toMatch(/not certain/);
    });

    it('explains the sign-in when the session went with the answer', async () => {
      const { server, user, navigations } = await lose();
      server.on(READ, signedOut());
      await press(user, 'Check now');
      await waitFor(() => {
        expect(navigations).toEqual([LOGIN]);
      });
      expect(screen.getByText(/^The second factor may be on/)).toBeTruthy();
    });
  });

  it('tells a visitor who has left that the codes were not seen', async () => {
    const slow = later();
    const { user, unmount } = await enrol((s) => {
      s.on(CONFIRM, slow.answer);
    });
    const warn = vi.spyOn(toast, 'warn');
    await enter(user);
    unmount();
    slow.send(made());
    await waitFor(() => {
      expect(warn).toHaveBeenCalledOnce();
    });
    expect(warn.mock.calls[0]?.[0]).toMatch(/its recovery codes were not shown/);
  });

  it('forgets the secret and the codes when the page goes into the back/forward cache', async () => {
    const { server, user } = await enrol((s) => {
      s.on(CONFIRM, made());
    });
    window.dispatchEvent(new Event('pagehide'));
    await settle();
    expect(pageText()).not.toContain('ABCD EFGH');
    server.on(STATE, factor('pending'));
    window.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: false }));
    await settle();
    expect(screen.queryByRole('heading', { name: 'The set-up is not finished' })).toBeNull();
    window.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: true }));
    await heading('The set-up is not finished');
    await press(user, 'Start the set-up again');
    await heading('Connect your authenticator app');
    await enter(user);
    await heading('Save your recovery codes');
    window.dispatchEvent(new Event('pagehide'));
    await settle();
    expect(pageText()).not.toContain(LIST[0]);
  });
});

describe('new recovery codes', () => {
  const ask = async (prepare: (server: FakeServer) => void): Promise<Opened> => {
    const opened = await start('active', prepare);
    await press(opened.user, 'New recovery codes');
    await heading('Make new recovery codes?');
    return opened;
  };

  it('says what happens first, and does nothing on "Cancel"', async () => {
    const { server, user } = await ask(() => undefined);
    expect(screen.getByText(/Every earlier code stops working at once/)).toBeTruthy();
    await press(user, 'Cancel');
    await heading('The second factor is on');
    expect(server.operations()).not.toContain(CODES);
  });

  it('shows them', async () => {
    const { user } = await ask((s) => {
      s.on(CODES, json({ codes: LIST }));
    });
    await press(user, 'Make new codes');
    await heading('Save your recovery codes');
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
  });

  it('says that the old ones may be gone when no answer came', async () => {
    const { user } = await ask((s) => {
      s.on(CODES, 'lost');
    });
    await press(user, 'Make new codes');
    await heading('The second factor is on');
    expect(alertText()).toMatch(/earlier recovery codes may have stopped working/);
  });

  it('shows the state of now when another tab has changed it', async () => {
    const { server, user } = await ask((s) => {
      s.on(CODES, problem(409, 'conflict'));
    });
    server.on(STATE, factor('off'));
    await press(user, 'Make new codes');
    await heading('The second factor is off');
    expect(alertText()).toMatch(/^This was changed in the meantime/);
  });

  it('can be tried again when another tab has renewed the session', async () => {
    const { user } = await ask((s) => {
      s.on(CODES, problem(401, 'unauthenticated'));
    });
    await press(user, 'Make new codes');
    await heading('The second factor is on');
    await waitFor(() => {
      expect(alertText()).toMatch(/^Nothing was changed/);
    });
  });

  it('leads to the sign-in when the session has ended', async () => {
    const { server, user, navigations } = await ask((s) => {
      s.on(CODES, problem(401, 'unauthenticated'));
    });
    server.on(READ, signedOut());
    await press(user, 'Make new codes');
    await waitFor(() => {
      expect(navigations).toEqual([LOGIN]);
    });
    expect(screen.getByText(/^Your session has ended/)).toBeTruthy();
    expect(screen.queryByRole('heading', { name: 'Something went wrong' })).toBeNull();
  });

  it.each([
    [problem(403, 'forbidden'), /refused the request/],
    [wrongFields({ x: 'unknown_field' }), /refused the request/],
    [problem(429, 'too-many-requests', { 'retry-after': '5' }), /Wait 5 seconds/],
  ])('stays at the question for a refusal', async (step, text) => {
    const { user } = await ask((s) => {
      s.on(CODES, step);
    });
    await press(user, 'Make new codes');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Make new codes' }));
  });
});

describe('turning it off', () => {
  const ask = async (prepare: (server: FakeServer) => void): Promise<Opened> => {
    const opened = await start('active', prepare);
    await press(opened.user, 'Turn off');
    await heading('Turn the second factor off?');
    return opened;
  };

  it('says what happens, does it once and says so', async () => {
    const slow = later();
    const { server } = await ask((s) => {
      s.on(OFF, slow.answer);
    });
    expect(screen.getByText(/needs only your password/)).toBeTruthy();
    expect(screen.getByText(/API tokens stay valid/)).toBeTruthy();
    const button = screen.getByRole('button', { name: 'Turn off' });
    button.click();
    button.click();
    await settle();
    server.on(STATE, factor('off'));
    slow.send(fresh());
    await heading('The second factor is off');
    expect(server.operations().filter((name) => name === OFF)).toHaveLength(1);
    expect(screen.getByText(/^The second factor is off\. Your other sessions/)).toBeTruthy();
  });

  it('says that it is not certain without an answer', async () => {
    const { user } = await ask((s) => {
      s.on(OFF, 'lost');
    });
    await press(user, 'Turn off');
    await heading('The second factor is on');
    expect(alertText()).toMatch(/look here whether the second factor is off/);
  });

  it('says that a restricted account has no factor here', async () => {
    const { user } = await ask((s) => {
      s.on(OFF, problem(409, 'provider-only'));
    });
    await press(user, 'Turn off');
    await heading('The second factor is on');
    expect(alertText()).toMatch(/^Nothing was changed: an admin has restricted your account/);
  });

  it('says why the last factor stays', async () => {
    const { user } = await ask((s) => {
      s.on(OFF, problem(409, 'last-second-factor'));
    });
    await press(user, 'Turn off');
    await heading('The second factor is on');
    expect(alertText()).toMatch(/^Nothing was changed: this is the last second factor/);
  });

  it('keeps that said while the server stays away', async () => {
    const { server, user } = await ask((s) => {
      s.on(OFF, 'lost');
    });
    server.on(READ, 'lost', signedIn());
    await press(user, 'Turn off');
    await screen.findByRole('heading', { level: 1, name: 'Something went wrong' });
    expect(screen.getByText(/look here whether the second factor is off/)).toBeTruthy();
    await press(user, 'Try again');
    await heading('The second factor is on');
  });

  it('acts on nothing once the page is gone', async () => {
    const slow = later();
    const { user, navigations, unmount } = await ask((s) => {
      s.on(OFF, slow.answer);
    });
    await press(user, 'Turn off');
    unmount();
    slow.send(problem(401, 'unauthenticated'));
    await settle();
    expect(navigations).toEqual([]);
  });
});

describe('the confirmation of an older session', () => {
  const password = (): HTMLInputElement => screen.getByLabelText('Current password');
  const ask = async (prepare: (server: FakeServer) => void): Promise<Opened> => {
    const opened = await start('active', (s) => {
      s.on(CODES, stale(), json({ codes: LIST }));
      prepare(s);
    });
    await press(opened.user, 'New recovery codes');
    await press(opened.user, 'Make new codes');
    await heading('Enter your password again');
    return opened;
  };
  const send = async (user: UserEvent, text = PASSWORD): Promise<void> => {
    await user.click(password());
    await user.paste(text);
    await user.keyboard('{Enter}');
  };

  it('goes on with what was asked for', async () => {
    const { server, user } = await ask((s) => {
      s.on(STEP_UP, wrongFields({ password: 'invalid_value' }), fresh());
    });
    expect(document.activeElement).toBe(password());
    expect(password().autocomplete).toBe('current-password');
    await user.keyboard('{Enter}');
    expect(screen.getByText('Enter your current password.')).toBeTruthy();
    await send(user, 'not it');
    await screen.findByText('This is not your current password.');
    expect(document.activeElement).toBe(password());
    expect(password().value).toBe('');
    await send(user);
    await heading('Save your recovery codes');
    expect(server.seen.at(-1)).toMatchObject({ operation: CODES, token: TOKENS.third });
  });

  it('asks for a code when there is a second factor', async () => {
    const { user } = await ask((s) => {
      s.on(
        STEP_UP,
        wrongFields({ code: 'missing_field' }),
        wrongFields({ code: 'invalid_value' }),
        problem(429, 'too-many-requests', { 'retry-after': '60' }),
        problem(403, 'second-factor-locked'),
        problem(503, 'second-factor-unavailable'),
        fresh({ recovery_codes_remaining: 6 }),
      );
    });
    await send(user);
    await waitFor(() => {
      expect(document.activeElement).toBe(codeField());
    });
    await enter(user);
    await waitFor(() => {
      expect(alertText()).toBe('This code does not work. Try a new one.');
    });
    await enter(user);
    await waitFor(() => {
      expect(alertText()).toMatch(/Wait 1 minute, then try again\. A recovery code may work/);
    });
    await user.keyboard('{Enter}');
    await waitFor(() => {
      expect(alertText()).toMatch(/is locked/);
    });
    await user.keyboard('{Enter}');
    await waitFor(() => {
      expect(alertText()).toMatch(/^The server cannot check codes .* Use a recovery code\.$/);
    });
    await press(user, 'Use a recovery code');
    expect(alertText()).toBe('');
    await user.click(screen.getByRole('textbox', { name: 'Recovery code' }));
    await user.paste('ABCD-EFGH-IJKL-MNOP');
    await user.keyboard('{Enter}');
    await heading('Save your recovery codes');
    expect(screen.getByText('You used a recovery code. 6 are left.')).toBeTruthy();
  });

  it('can go back to the password, and be cancelled', async () => {
    const { user } = await ask((s) => {
      s.on(STEP_UP, wrongFields({ code: 'missing_field' }));
    });
    await send(user);
    await waitFor(() => {
      expect(codeField()).toBeTruthy();
    });
    await press(user, 'Start again');
    await waitFor(() => {
      expect(document.activeElement).toBe(password());
    });
    await press(user, 'Cancel');
    await heading('The second factor is on');
  });

  it.each([
    ['lost' as const, /does not answer/],
    [wrongFields({ surprise: 'unknown_field' }), /refused the request/],
    [
      problem(429, 'too-many-requests', { 'retry-after': '60' }),
      /Wait 1 minute, then try again\.$/,
    ],
  ])('says why it did not work', async (step, text) => {
    const { user } = await ask((s) => {
      s.on(STEP_UP, step);
    });
    await send(user);
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
  });

  it('can be tried again when another tab has renewed the session', async () => {
    const { user } = await ask((s) => {
      s.on(STEP_UP, problem(401, 'unauthenticated'));
    });
    await send(user);
    await heading('The second factor is on');
    await waitFor(() => {
      expect(alertText()).toMatch(/^Nothing was changed/);
    });
  });

  it('leads to the sign-in when the session has ended', async () => {
    const { server, user, navigations } = await ask((s) => {
      s.on(STEP_UP, problem(401, 'unauthenticated'));
    });
    server.on(READ, signedOut());
    await send(user);
    await waitFor(() => {
      expect(navigations).toEqual([LOGIN]);
    });
  });

  it('acts on nothing once the page is gone', async () => {
    const slow = later();
    const { server, user, unmount } = await ask((s) => {
      s.on(STEP_UP, slow.answer);
    });
    await send(user);
    unmount();
    slow.send(fresh());
    await settle();
    expect(server.operations().filter((name) => name === CODES)).toHaveLength(1);
  });
});
