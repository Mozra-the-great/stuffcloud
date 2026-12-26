import { toast } from '@mozra-the-great/kern';
import { screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import { endSession, readSessions, wayText } from '../src/account/sessions/sessions.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  factor,
  fakeServer,
  json,
  later,
  ORIGIN,
  PASSWORD,
  problem,
  signedIn,
  signedOut,
  TOKENS,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { must, settle } from './app-helpers.ts';

// The sessions of the own account (#512, ADR 0075).

const READ = 'GET /auth/session';
const LIST = 'GET /account/sessions';
const OWN = '0a'.repeat(16);
const OTHER = '0b'.repeat(16);
const OLD = '0c'.repeat(16);
const END = `DELETE /account/sessions/${OTHER}`;
const EVERYWHERE = 'DELETE /auth/sessions';
const STEP_UP = 'POST /auth/step-up';
const stale = (): Response => problem(403, 'step-up-required');

const one = (id: string, more: Readonly<Record<string, unknown>> = {}): object => ({
  id,
  created_at: '2026-12-21T07:15:00Z',
  last_used_at: '2026-12-21T19:42:00Z',
  signed_in_with: 'passkey',
  current: false,
  ...more,
});
const own = one(OWN, {
  created_at: '2026-12-22T11:58:00Z',
  last_used_at: '2026-12-22T12:00:00Z',
  signed_in_with: 'password',
  current: true,
});
const old = one(OLD, { created_at: '2026-12-20T21:03:00Z', signed_in_with: undefined });
const sessions = (...list: readonly object[]): Response => json({ sessions: list });

/** A time as the page writes it, in the zone of whoever runs the test. */
const moment = (time: string): string =>
  i18n.date(new Date(time), { dateStyle: 'medium', timeStyle: 'short' });
const BEGAN = moment('2026-12-21T07:15:00Z');
const endButton = `End the session from ${BEGAN}`;

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on(READ, signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  vi.restoreAllMocks();
});

describe('reading the sessions', () => {
  const read = async (answer: Response | 'lost'): Promise<unknown> => {
    const [session] = store((server) => {
      server.on(LIST, answer);
    });
    return readSessions(session);
  };

  it('takes everything the page shows', async () => {
    expect(await read(sessions(own, one(OTHER, { signed_in_with: 'provider' }), old))).toEqual({
      kind: 'read',
      items: [
        {
          id: OWN,
          began: new Date('2026-12-22T11:58:00Z'),
          used: new Date('2026-12-22T12:00:00Z'),
          way: 'password',
          current: true,
        },
        {
          id: OTHER,
          began: new Date('2026-12-21T07:15:00Z'),
          used: new Date('2026-12-21T19:42:00Z'),
          way: 'provider',
          current: false,
        },
        {
          id: OLD,
          began: new Date('2026-12-20T21:03:00Z'),
          used: new Date('2026-12-21T19:42:00Z'),
          way: undefined,
          current: false,
        },
      ],
    });
  });

  it.each(['telepathy', 'toString', 7, ['password'], null, undefined])(
    'names no way it does not know: %s',
    async (way) => {
      expect(await read(sessions(one(OTHER, { signed_in_with: way })))).toMatchObject({
        items: [{ id: OTHER, way: undefined }],
      });
    },
  );

  it('takes only a clear yes for the session of this browser', async () => {
    expect(await read(sessions(one(OTHER, { current: 'true' })))).toMatchObject({
      items: [{ current: false }],
    });
  });

  it.each([{ id: 7 }, { created_at: 'odd' }, { last_used_at: undefined }])(
    'does not show a list with an entry it cannot read: %o',
    async (wrong) => {
      expect(await read(sessions(own, one(OTHER, wrong)))).not.toMatchObject({ kind: 'read' });
    },
  );

  it('says when there is no answer', async () => {
    expect(await read('lost')).toEqual({ kind: 'unreachable' });
  });

  it.each([
    ['password', 'With the password', 'Mit dem Passwort'],
    ['passkey', 'With a passkey', 'Mit einem Passkey'],
    ['provider', 'Through the sign-in provider', 'Über den Anmeldedienst'],
  ] as const)('puts the way %s into words', (way, english, german) => {
    expect(wayText(way)).toBe(english);
    i18n.setLocale('de');
    expect(wayText(way)).toBe(german);
  });
});

describe('ending one', () => {
  it.each([
    [new Response(null, { status: 204 }), { kind: 'ended' }],
    [json({}), { kind: 'unreachable' }],
    [problem(404, 'not-found'), { kind: 'gone' }],
    [stale(), { kind: 'step-up-needed' }],
    ['lost' as const, { kind: 'unreachable' }],
  ])('tells the answers apart (%#)', async (answer, result) => {
    const [session, server] = store((fake) => {
      fake.on(END, answer);
    });
    const now = new Date();
    const entry = { id: OTHER, began: now, used: now, way: undefined, current: false };
    const got = await endSession(session, entry);
    if (answer instanceof Response && answer.status === 200) {
      expect(got.kind).not.toBe('ended');
    } else {
      expect(got).toEqual(result);
    }
    expect(server.seen.at(-1)).toMatchObject({ operation: END, token: TOKENS.second });
  });
});

describe('the page of the sessions', () => {
  async function page(prepare: (server: FakeServer) => void = () => undefined): Promise<Opened> {
    const opened = open('sessions', (server) => {
      server.on(READ, signedIn());
      server.on(LIST, sessions(own, one(OTHER), old));
      server.on('GET /features', json({ mail: false }));
      server.on('GET /account/passkeys', json({ passkeys: [] }));
      server.on('GET /account/second-factor', factor('off'));
      prepare(server);
    });
    await screen.findByRole('heading', { level: 2, name: 'Your sessions' });
    return opened;
  }
  const calls = (server: FakeServer, operation: string): number =>
    server.operations().filter((name) => name === operation).length;
  const status = (): string =>
    must(document.querySelector('main .k-status-message[role="status"]')).textContent.trim();
  const everywhere = (): HTMLElement => screen.getByRole('button', { name: 'Sign out everywhere' });

  it('asks for a sign-in when there is none', async () => {
    const { navigations } = open('sessions', () => undefined);
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Fsessions', { replace: true }]]);
    });
  });

  it('can be tried again without an answer', async () => {
    const { user } = open('sessions', (server) => {
      server.on(READ, 'lost', signedIn());
      server.on(LIST, sessions(own));
    });
    await user.click(await screen.findByRole('button', { name: /try again/i }));
    expect(await screen.findByText('This session')).toBeTruthy();
  });

  it('says so when this account may not see it', async () => {
    open('sessions', (server) => {
      server.on(READ, signedIn());
      server.on(LIST, problem(403, 'forbidden'));
    });
    expect(await screen.findByText(/^The server refused/)).toBeTruthy();
    expect(screen.queryByRole('heading', { level: 2 })).toBeNull();
  });

  it('shows each one with its times to the minute, and ends every one but its own', async () => {
    await page();
    const items = screen.getAllByRole('listitem');
    const [mine, other, unknown] = items.map((item) => item.textContent);
    expect(BEGAN).toMatch(/2026.*\d\d?:15/);
    expect(mine).toContain(`Signed in ${moment('2026-12-22T11:58:00Z')}`);
    expect(mine).toContain('With the password');
    expect(mine).toContain('This session');
    expect(other).toContain(`Signed in ${BEGAN}`);
    expect(other).toContain(`Last used ${moment('2026-12-21T19:42:00Z')}, to the minute`);
    expect(other).toContain('With a passkey');
    expect(other).not.toContain('This session');
    expect(unknown).not.toMatch(/With|Through|undefined/);
    expect(must(items[2]).querySelectorAll('span:not(button span)')).toHaveLength(1);
    expect(within(must(items[0])).queryByRole('button')).toBeNull();
    expect(screen.getByRole('button', { name: endButton })).toBeTruthy();
    // A thief with the very cookie of this browser is not in the list.
    expect(
      screen.getByText(/^Whoever copied the cookie .* has no entry of their own/),
    ).toBeTruthy();
    expect(screen.getByRole('link', { name: 'Manage API tokens' }).getAttribute('href')).toBe(
      '/account/tokens',
    );
  });

  it('ends one after a question and the password', async () => {
    const { user, server } = await page((fake) => {
      fake.on(LIST, sessions(own, one(OTHER)), sessions(own));
      fake.on(END, stale(), new Response(null, { status: 204 }));
      fake.on(STEP_UP, json({ csrf_token: TOKENS.third }));
    });
    await press(user, endButton);
    expect(document.activeElement?.textContent).toBe(`${endButton}?`);
    // Whoever suspects a thief has the other way here, and next to the confirmation.
    expect(everywhere()).toBeTruthy();
    await press(user, 'Cancel');
    await press(user, endButton);
    expect(calls(server, END)).toBe(0);
    await press(user, 'End');
    await user.type(await screen.findByLabelText('Current password'), PASSWORD);
    expect(everywhere()).toBeTruthy();
    expect(
      screen.getByText(/ends every session of your account at once, this one too/),
    ).toBeTruthy();
    await press(user, 'Confirm');
    await waitFor(() => {
      expect(status()).toBe('The session has ended.');
    });
    expect(document.activeElement?.textContent).toBe('Your sessions');
    expect(screen.queryByRole('button', { name: endButton })).toBeNull();
    expect(server.seen.filter(({ operation }) => operation === END).at(-1)?.token).toBe(
      TOKENS.third,
    );
  });

  it('goes back to the list when the password is not given', async () => {
    const { user, server } = await page((fake) => {
      fake.on(END, stale());
    });
    await press(user, endButton);
    await press(user, 'End');
    await screen.findByLabelText('Current password');
    await press(user, 'Cancel');
    expect(await screen.findByRole('button', { name: endButton })).toBeTruthy();
    expect(calls(server, END)).toBe(1);
  });

  it.each([
    [problem(404, 'not-found'), sessions(own), /^That session had ended already\./],
    ['lost' as const, sessions(own, one(OTHER)), /the session is still there/],
    ['lost' as const, sessions(own), /^The session has ended\./],
  ])('says what became of it (%#)', async (answer, after, text) => {
    const { user } = await page((server) => {
      server.on(LIST, sessions(own, one(OTHER)), after);
      server.on(END, answer);
    });
    await press(user, endButton);
    await press(user, 'End');
    await waitFor(() => {
      expect(alertText()).toMatch(text);
    });
    expect(document.activeElement?.textContent).toBe('Your sessions');
  });

  it('asks for a sign-in when its own session has ended meanwhile', async () => {
    const { user, navigations } = await page((server) => {
      server.on(READ, signedIn(), signedOut());
      server.on(END, problem(401, 'unauthenticated'));
    });
    await press(user, endButton);
    await press(user, 'End');
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Fsessions', { replace: true }]]);
    });
  });

  it('stays quiet when the visitor has left', async () => {
    const answer = later();
    const { user, server, unmount } = await page((fake) => {
      fake.on(END, answer.answer);
    });
    await press(user, endButton);
    await press(user, 'End');
    unmount();
    answer.send(new Response(null, { status: 204 }));
    await settle();
    expect(calls(server, LIST)).toBe(1);
  });

  describe('signing out everywhere', () => {
    const toasts = (): string => document.body.textContent;

    it('needs no password, also in the middle of the confirmation', async () => {
      const said = vi.spyOn(toast, 'ok');
      const { user, server, navigations } = await page((fake) => {
        fake.on(END, stale());
        fake.on(EVERYWHERE, json({ ended: 3, revoked_tokens: 0, ended_edit_links: 0 }));
      });
      await press(user, endButton);
      await press(user, 'End');
      await screen.findByLabelText('Current password');
      await press(user, 'Sign out everywhere');
      await waitFor(() => {
        expect(navigations).toEqual([['/login', { replace: true }]]);
      });
      expect(said.mock.calls[0]?.[0]).toMatch(/3/);
      expect(calls(server, STEP_UP)).toBe(0);
      expect(new URL(must(server.seen.at(-1)).url).search).toBe('');
    });

    it('is there without the list too', async () => {
      const { user } = open('sessions', (server) => {
        server.on(READ, signedIn());
        server.on(LIST, 'lost');
        server.on(EVERYWHERE, 'lost');
      });
      await user.click(await screen.findByRole('button', { name: 'Sign out everywhere' }));
      expect(await screen.findByText(/You may still be signed in/)).toBeTruthy();
    });

    it.each([
      ['lost' as const, 'You may still be signed in.', /The server did not answer before/],
      [problem(403, 'forbidden'), 'You are still signed in.', /./],
    ])('says why it is not done, and what is open afterwards (%#)', async (first, text, later) => {
      const warned = vi.spyOn(toast, 'warn');
      const { user, navigations } = await page((server) => {
        server.on(READ, signedIn(), signedOut());
        server.on(EVERYWHERE, first, problem(401, 'unauthenticated'));
      });
      await press(user, 'Sign out everywhere');
      await waitFor(() => {
        expect(toasts()).toContain(text);
      });
      expect(document.activeElement).toBe(everywhere());
      expect(navigations).toEqual([]);
      await press(user, 'Sign out everywhere');
      await waitFor(() => {
        expect(navigations).toEqual([['/login', { replace: true }]]);
      });
      expect(warned.mock.calls[0]?.[0]).toMatch(later);
    });

    it('does not lead anywhere when the visitor has left', async () => {
      const answer = later();
      const { user, navigations, unmount } = await page((server) => {
        server.on(EVERYWHERE, answer.answer);
      });
      await press(user, 'Sign out everywhere');
      unmount();
      answer.send(json({ ended: 1, revoked_tokens: 0, ended_edit_links: 0 }));
      await settle();
      expect(navigations).toEqual([]);
    });
  });
});
