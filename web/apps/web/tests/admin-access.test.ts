import { screen, waitFor, within } from '@testing-library/svelte';
import { toast } from '@mozra-the-great/kern';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../src/i18n/index.ts';
import {
  json,
  later,
  PASSWORD,
  problem,
  profile,
  signedIn,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';

// The pages with invitations, reset links, service accounts and API tokens (#39).

const INVITATIONS = '/admin/invitations';
const ACCOUNTS = '/admin/service-accounts';
const RESET = '/admin/users/bob/password-reset';
const TOKENS_OF = '/admin/users/backup-bot/tokens';
const CREATED = '2026-12-20T12:00:00Z';
const LINK = `https://stuff.example/register#invitation=${'a'.repeat(64)}`;
const SECRET = `sct_${'a'.repeat(64)}`;
const STALE = problem(412, 'precondition-failed');
const GONE = problem(404, 'not-found');
const STEP_UP = problem(403, 'step-up-required');
const OUT = problem(401, 'unauthenticated');

const invitations = (...ids: number[]): Response =>
  json({ invitations: ids.map((id) => ({ id, created_at: CREATED, expires_at: CREATED })) });
const accounts = (...roles: string[]): Response =>
  json({
    service_accounts: roles.map((role) => ({
      role,
      meta: { id: 7, login: 'backup-bot', etag: `"${role}"`, created_at: CREATED },
    })),
  });
const token = (name: string, prefix = 'sct_11111111', owner = 'backup-bot'): object => ({
  scopes: ['sites:read'],
  meta: { owner, name, prefix, etag: '"v1"', created_at: CREATED },
});
const tokens = (...list: object[]): Response => json({ tokens: list });
const link = (): Response => json({ link: LINK, expires_at: CREATED }, 201);

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const field = (name: string): HTMLInputElement => screen.getByRole('textbox', { name });
const status = (): string =>
  document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';
const said = (text: string | RegExp): Promise<void> =>
  waitFor(() => {
    expect(alertText()).toMatch(text);
  });
const rows = (): string[] =>
  screen
    .queryAllByRole('rowheader')
    .map((cell) => cell.closest('tr')?.textContent.replace(/\s+/g, ' ').trim() ?? '');

function admin(page: string, prepare: (server: FakeServer) => void): Opened {
  return open(
    'admin',
    (server) => {
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile({ role: 'admin' }));
      server.on('POST /auth/step-up', json({ csrf_token: TOKENS.third }));
      prepare(server);
    },
    '',
    page,
  );
}

async function confirm({ user }: Opened): Promise<void> {
  await user.type(await screen.findByLabelText('Current password'), PASSWORD);
  await press(user, 'Confirm');
}

const writes = ({ server }: Opened): string[] =>
  server.operations().filter((one) => !/^(?:GET |POST \/auth\/step-up$)/.test(one));

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  vi.restoreAllMocks();
});

describe('invitations', () => {
  const list = async (
    prepare: (server: FakeServer) => void,
    ...answers: (Response | Promise<Response>)[]
  ): Promise<Opened> => {
    const opened = admin('invitations', (server) => {
      server.on(`GET ${INVITATIONS}`, ...answers);
      prepare(server);
    });
    await heading('Pending invitations');
    return opened;
  };

  it('shows no list of before while it reads the one with the new invitation', async () => {
    const late = later();
    const { user } = await list(
      (server) => {
        server.on(`POST ${INVITATIONS}`, link());
      },
      invitations(),
      late.answer,
    );
    await press(user, 'Create the invitation');
    await heading('The invitation is ready');
    await press(user, 'Done');
    expect(screen.queryByRole('heading', { name: 'Pending invitations' })).toBeNull();
    expect(document.body.innerHTML).not.toContain('a'.repeat(64));
    expect(document.activeElement?.textContent).toBe('Loading the list');
    late.send(invitations(1));
    const shown = await heading('Pending invitations');
    await waitFor(() => {
      expect(document.activeElement).toBe(shown);
    });
    expect(rows()).toHaveLength(1);
  });

  it('shows the link of a new one once', async () => {
    const opened = await list(
      (server) => {
        server.on(`POST ${INVITATIONS}`, link());
      },
      invitations(),
      invitations(1),
    );
    await opened.user.type(field('Only for this e-mail address'), ' bob@example.com ');
    await press(opened.user, 'Create the invitation');
    expect(document.activeElement).toBe(await heading('The invitation is ready'));
    expect(screen.getByText(LINK)).toBeTruthy();
    expect(opened.server.seen.at(-1)?.body).toBe(
      '{"email":"bob@example.com","expires_in_hours":168}',
    );
    await press(opened.user, 'Copy the link');
    await press(opened.user, 'Done');
    expect(document.activeElement).toBe(await heading('Pending invitations'));
    expect(document.body.innerHTML).not.toContain('a'.repeat(64));
    await waitFor(() => {
      expect(rows()).toHaveLength(1);
    });
    expect(field('Only for this e-mail address').value).toBe('');
  });

  it('says who made each one', async () => {
    const one = (id: number, more: object): object => ({
      id,
      created_at: CREATED,
      expires_at: CREATED,
      ...more,
    });
    await list(
      () => undefined,
      json({
        invitations: [
          one(1, {}),
          one(2, { created_by: 'alice' }),
          one(3, { created_by: 'alice', actor: 'user:1/token:7' }),
        ],
      }),
    );
    const [operator, alice, token] = rows();
    expect(operator).toContain('The operator, on the machine of the server');
    expect(alice).toMatch(/alice(?!,)/);
    expect(token).toContain('alice, with API token 7');
  });

  it.each(['0', '721', 'x', ''])('sends nothing for %j hours', async (hours) => {
    const opened = await list(() => undefined, invitations());
    await opened.user.clear(field('Valid for hours'));
    if (hours !== '') {
      await opened.user.type(field('Valid for hours'), hours);
    }
    await press(opened.user, 'Create the invitation');
    expect(screen.getByText('Enter a whole number from 1 to 720.')).toBeTruthy();
    expect(document.activeElement).toBe(field('Valid for hours'));
    await opened.user.clear(field('Valid for hours'));
    await opened.user.type(field('Valid for hours'), '720');
    expect(screen.queryByText('Enter a whole number from 1 to 720.')).toBeNull();
    expect(writes(opened)).toEqual([]);
  });

  it('says what the server does not take', async () => {
    const opened = await list((server) => {
      server.on(
        `POST ${INVITATIONS}`,
        wrongFields({ email: 'invalid_value' }),
        wrongFields({ other: 'x' }),
        problem(409, 'limit-reached'),
      );
    }, invitations());
    await press(opened.user, 'Create the invitation');
    await screen.findByText(/^Enter an e-mail address, or leave/);
    expect(document.activeElement).toBe(field('Only for this e-mail address'));
    await opened.user.type(field('Only for this e-mail address'), 'x');
    expect(screen.queryByText(/^Enter an e-mail address, or leave/)).toBeNull();
    await press(opened.user, 'Create the invitation');
    await said(/refused/);
    await press(opened.user, 'Create the invitation');
    await said(/^Too many invitations/);
  });

  it('looks up what became of a lost answer', async () => {
    const opened = await list(
      (server) => {
        server.on(`POST ${INVITATIONS}`, 'lost');
      },
      invitations(1),
      invitations(1),
      invitations(1, 2),
      problem(500, 'internal'),
      invitations(1, 2),
    );
    await press(opened.user, 'Create the invitation');
    await said(/nothing has changed so far/);
    await press(opened.user, 'Create the invitation');
    await said(/there is a new invitation/);
    await press(opened.user, 'Create the invitation');
    await said(/not certain that it was done/);
    expect(document.activeElement).toBe(await heading('The list is not there'));
    await press(opened.user, 'Load again');
    await heading('Pending invitations');
    expect(alertText()).toBe('');
  });

  it('withdraws one after a question', async () => {
    const opened = await list(
      (server) => {
        server.on(
          `DELETE ${INVITATIONS}/1`,
          'lost',
          'lost',
          GONE,
          problem(400, 'x'),
          new Response(null, { status: 204 }),
        );
      },
      invitations(1),
      invitations(1),
      invitations(),
      invitations(1),
      invitations(1),
      invitations(1),
      invitations(),
    );
    const withdraw = async (): Promise<void> => {
      await press(opened.user, 'Withdraw invitation 1');
      expect(document.activeElement).toBe(await heading('Withdraw invitation 1?'));
      await press(opened.user, 'Withdraw');
      expect(document.activeElement).toBe(await heading('Pending invitations'));
    };
    await press(opened.user, 'Withdraw invitation 1');
    await press(opened.user, 'Cancel');
    await heading('Pending invitations');
    expect(writes(opened)).toEqual([]);
    await withdraw();
    await said(/nothing has changed so far/);
    await withdraw();
    await said('The invitation is withdrawn.');
    expect(rows()).toEqual([]);
  });

  it('says that one is gone, or refused', async () => {
    const opened = await list((server) => {
      server.on(
        `DELETE ${INVITATIONS}/1`,
        GONE,
        problem(400, 'x'),
        new Response(null, { status: 204 }),
      );
    }, invitations(1));
    for (const text of [/not there any more/, /refused/, /^$/]) {
      await press(opened.user, 'Withdraw invitation 1');
      await press(opened.user, 'Withdraw');
      await heading('Pending invitations');
      await said(text);
    }
    expect(status()).toBe('The invitation is withdrawn.');
  });

  it('tells a visitor who has left that nobody has the link', async () => {
    const warn = vi.spyOn(toast, 'warn');
    const { answer, send } = later();
    const opened = await list((server) => {
      server.on(`POST ${INVITATIONS}`, answer);
    }, invitations());
    await press(opened.user, 'Create the invitation');
    opened.unmount();
    send(link());
    await waitFor(() => {
      expect(warn).toHaveBeenCalledWith(expect.stringMatching(/^You left the page/), {
        duration: 0,
      });
    });
  });
});

describe('a reset link', () => {
  const form = async (prepare: (server: FakeServer) => void): Promise<Opened> => {
    const opened = admin('reset-link', prepare);
    await heading('New reset link');
    return opened;
  };
  const ask = async ({ user }: Opened, name = 'bob'): Promise<void> => {
    await user.clear(field('Login name of the account'));
    await user.type(field('Login name of the account'), name);
    await press(user, 'Create the link');
  };

  it('is shown once, after the password', async () => {
    const opened = await form((server) => {
      server.on(`POST ${RESET}`, STEP_UP, link());
    });
    await ask(opened);
    await confirm(opened);
    expect(document.activeElement).toBe(await heading('The link for bob is ready'));
    expect(screen.getByText(LINK)).toBeTruthy();
    await press(opened.user, 'Done');
    await heading('New reset link');
    expect(document.body.innerHTML).not.toContain('a'.repeat(64));
    expect(field('Login name of the account').value).toBe('');
  });

  it('keeps the name when the step-up is cancelled or the account is unknown', async () => {
    const opened = await form((server) => {
      server.on(`POST ${RESET}`, STEP_UP, STEP_UP, GONE);
    });
    await ask(opened);
    await press(opened.user, 'Cancel');
    expect(document.activeElement).toBe(await heading('New reset link'));
    expect(field('Login name of the account').value).toBe('bob');
    await press(opened.user, 'Create the link');
    await confirm(opened);
    await screen.findByText('No account has this login name.');
    expect(document.activeElement).toBe(field('Login name of the account'));
  });

  it('sends no name that is none', async () => {
    const opened = await form(() => undefined);
    await ask(opened, 'no/one');
    expect(screen.getByText(/^Enter a login name:/)).toBeTruthy();
    expect(document.activeElement).toBe(field('Login name of the account'));
    await opened.user.type(field('Login name of the account'), 'x');
    expect(screen.queryByText(/^Enter a login name:/)).toBeNull();
    expect(writes(opened)).toEqual([]);
  });

  it('tells an account without a link here from a role that was taken away', async () => {
    const opened = await form((server) => {
      server.on(`POST ${RESET}`, problem(403, 'forbidden'));
    });
    await ask(opened);
    await said(/stuffcloud-app reset-link/);
    opened.server.on('GET /account', 'lost');
    await press(opened.user, 'Create the link');
    await said(/answer|reach/);
    opened.server.on('GET /account', profile({ role: 'user' }));
    await press(opened.user, 'Create the link');
    await screen.findByText(/^Only an admin of this server/);
  });

  it('says that a lost one is of no use to anybody, also after the password', async () => {
    const opened = await form((server) => {
      server.on(`POST ${RESET}`, STEP_UP, 'lost', problem(429, 'rate-limited'));
    });
    await ask(opened);
    await confirm(opened);
    await said(/nobody has it/);
    expect(document.activeElement).toBe(await heading('New reset link'));
    await press(opened.user, 'Create the link');
    await waitFor(() => {
      expect(alertText()).not.toMatch(/nobody has it/);
      expect(alertText()).not.toBe('');
    });
  });

  it('leaves with the session, and says so when the visitor has left', async () => {
    const opened = await form((server) => {
      server.on(`POST ${RESET}`, STEP_UP);
      server.on('POST /auth/step-up', OUT);
    });
    await ask(opened);
    opened.server.on('GET /auth/session', json({ authenticated: false, csrf_token: TOKENS.first }));
    await confirm(opened);
    await waitFor(() => {
      expect(opened.navigations).toEqual([
        ['/login?next=%2Fadmin%2Freset-link', { replace: true }],
      ]);
    });
    opened.unmount();

    const warn = vi.spyOn(toast, 'warn');
    for (const [answer, calls] of [
      [GONE, 0],
      [link(), 1],
    ] as const) {
      const wait = later();
      const other = await form((server) => {
        server.on(`POST ${RESET}`, wait.answer);
      });
      await ask(other);
      other.unmount();
      wait.send(answer);
      await waitFor(() => {
        expect(warn).toHaveBeenCalledTimes(calls);
      });
    }
  });
});

describe('service accounts', () => {
  const list = async (
    prepare: (server: FakeServer) => void,
    ...answers: Response[]
  ): Promise<Opened> => {
    const opened = admin('service-accounts', (server) => {
      server.on(`GET ${ACCOUNTS}`, ...answers);
      prepare(server);
    });
    await heading('Service accounts');
    return opened;
  };
  const PATH = `${ACCOUNTS}/backup-bot`;
  const create = async ({ user }: Opened): Promise<void> => {
    await user.clear(field('Login name'));
    await user.type(field('Login name'), 'backup-bot');
    await press(user, 'Create the account');
  };

  it('creates one', async () => {
    const opened = await list(
      (server) => {
        server.on(`PUT ${PATH}`, json({ result: 'created' }, 201));
      },
      accounts(),
      accounts('moderator'),
    );
    await press(opened.user, 'Create the account');
    expect(screen.getByText(/^Not possible: 3 to 32/)).toBeTruthy();
    expect(document.activeElement).toBe(field('Login name'));
    await opened.user.selectOptions(screen.getByRole('combobox', { name: 'Role' }), 'moderator');
    await create(opened);
    await waitFor(() => {
      expect(status()).toBe('The account backup-bot is there. It still needs a token.');
    });
    expect(rows()[0]).toContain('Moderator');
    expect(opened.server.seen.find(({ operation }) => operation === `PUT ${PATH}`)).toMatchObject({
      based: 'new',
      body: '{"role":"moderator"}',
    });
    expect(field('Login name').value).toBe('');
  });

  it('says why it was not created', async () => {
    const opened = await list(
      (server) => {
        server.on(
          `PUT ${PATH}`,
          STALE,
          problem(409, 'conflict'),
          'lost',
          'lost',
          problem(400, 'x'),
        );
      },
      accounts(),
      accounts(),
      accounts('user'),
    );
    await create(opened);
    await screen.findByText('There is a service account with this name already.');
    expect(document.activeElement).toBe(field('Login name'));
    await create(opened);
    await screen.findByText('The account of a person has this name.');
    await create(opened);
    await said(/nothing has changed so far/);
    await create(opened);
    await said('The account backup-bot is there. It still needs a token.');
    await create(opened);
    await said(/refused/);
    // One that was there before is not the new one.
    opened.server.on(`PUT ${PATH}`, 'lost');
    await create(opened);
    await said(/nothing has changed so far/);
  });

  it('changes the role of the version it shows', async () => {
    const opened = await list(
      (server) => {
        const asked = json({ result: 'updated', dry_run: true });
        server.on(
          `PUT ${PATH}`,
          ...[asked, 'lost' as const, asked, 'lost' as const, asked, STALE],
          json({ affected_tokens: [token('child', 'sct_22222222', 'bob')] }),
          json({ result: 'updated' }),
          STALE,
        );
      },
      accounts('user'),
      accounts('user'),
      accounts('admin'),
      accounts('moderator'),
      accounts('user'),
      accounts('user'),
    );
    const choose = async (role: string): Promise<void> => {
      await press(opened.user, 'Change role of backup-bot');
      expect(document.activeElement).toBe(await heading('Change role of backup-bot'));
      await opened.user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), role);
      await press(opened.user, 'Continue');
    };
    const change = async (role = 'admin'): Promise<void> => {
      await choose(role);
      await screen.findByRole('heading', { level: 2, name: /^Give backup-bot the role/ });
      await press(opened.user, 'Change role');
      await heading('Service accounts');
    };
    await press(opened.user, 'Change role of backup-bot');
    await press(opened.user, 'Continue');
    await screen.findByText('This is the role the account has.');
    expect(document.activeElement).toBe(screen.getByRole('combobox', { name: 'New role' }));
    await press(opened.user, 'Cancel');
    await heading('Service accounts');
    expect(writes(opened)).toEqual([]);
    await change();
    await said(/nothing has changed so far/);
    expect(opened.server.seen.at(-2)?.based).toBe('"user"');
    await change();
    await said('The role of backup-bot is changed.');
    await change('user');
    await said(/changed in the meantime/);
    // A lower role: which tokens go is known, which of its own lose rights is not.
    await choose('user');
    expect(document.activeElement).toBe(await heading('Give backup-bot the role User?'));
    expect(screen.getByText(/^Its own tokens stay, but can do no more/)).toBeTruthy();
    expect(
      within(screen.getByRole('table', { name: 'These API tokens are revoked' })).getByText('bob'),
    ).toBeTruthy();
    expect(opened.server.seen.at(-1)).toMatchObject({
      based: '"moderator"',
      body: '{"role":"user"}',
      url: expect.stringMatching(/\?dry_run=true$/) as string,
    });
    await press(opened.user, 'Change role');
    await waitFor(() => {
      expect(status()).toBe('The role of backup-bot is changed.');
    });
    expect(opened.server.seen.at(-2)?.url).not.toContain('?');
    expect(alertText()).toBe('');
    // The question is not asked about another version than the page shows.
    await choose('admin');
    await said(/changed in the meantime/);
    await heading('Service accounts');
  });

  it('confirms the session before it creates one, and goes on with what was typed', async () => {
    const opened = await list(
      (server) => {
        server.on(
          `PUT ${PATH}`,
          ...[STEP_UP, STEP_UP, problem(409, 'conflict')],
          ...[STEP_UP, 'lost' as const, STEP_UP, json({ result: 'created' }, 201)],
        );
      },
      accounts(),
      accounts(),
      accounts('user'),
    );
    await create(opened);
    await screen.findByLabelText('Current password');
    await press(opened.user, 'Cancel');
    expect(document.activeElement).toBe(await heading('Service accounts'));
    expect(field('Login name').value).toBe('backup-bot');
    await create(opened);
    await confirm(opened);
    await screen.findByText('The account of a person has this name.');
    expect(document.activeElement).toBe(field('Login name'));
    expect(field('Login name').value).toBe('backup-bot');
    await create(opened);
    await confirm(opened);
    await said(/nothing has changed so far/);
    expect(document.activeElement).toBe(await heading('Service accounts'));
    await create(opened);
    await confirm(opened);
    await waitFor(() => {
      expect(status()).toBe('The account backup-bot is there. It still needs a token.');
    });
    expect(document.activeElement).toBe(await heading('Service accounts'));
    expect(rows()).toHaveLength(1);
  });

  it('confirms the session before it changes a role, and asks again when that has run out', async () => {
    const asked = json({ result: 'updated', dry_run: true });
    const opened = await list(
      (server) => {
        server.on(`PUT ${PATH}`, STEP_UP, asked, STEP_UP, asked, json({ result: 'updated' }));
      },
      accounts('user'),
      accounts('admin'),
    );
    const question = 'Give backup-bot the role Admin?';
    await press(opened.user, 'Change role of backup-bot');
    await opened.user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), 'admin');
    await press(opened.user, 'Continue');
    await confirm(opened);
    expect(document.activeElement).toBe(await heading(question));
    await press(opened.user, 'Change role');
    await confirm(opened);
    expect(document.activeElement).toBe(await heading(question));
    expect(opened.server.seen.at(-1)?.url).toMatch(/\?dry_run=true$/);
    await press(opened.user, 'Change role');
    await waitFor(() => {
      expect(status()).toBe('The role of backup-bot is changed.');
    });
    expect(rows()[0]).toContain('Admin');
  });

  it('leaves when the session has ended at the confirmation', async () => {
    const opened = await list((server) => {
      server.on(`PUT ${PATH}`, STEP_UP);
      server.on('POST /auth/step-up', OUT);
    }, accounts());
    await create(opened);
    await screen.findByLabelText('Current password');
    opened.server.on('GET /auth/session', json({ authenticated: false, csrf_token: TOKENS.first }));
    await confirm(opened);
    await waitFor(() => {
      expect(opened.navigations).toEqual([
        ['/login?next=%2Fadmin%2Fservice-accounts', { replace: true }],
      ]);
    });
  });

  it('says how many sites may be hosted again with the new role', async () => {
    const { user } = await list((server) => {
      server.on(`PUT ${PATH}`, json({ hosting_returned: { sites: 2, accounts: 1 } }));
    }, accounts('user'));
    await press(user, 'Change role of backup-bot');
    await user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), 'admin');
    await press(user, 'Continue');
    await heading('Give backup-bot the role Admin?');
    expect(screen.getByText(/^2 published sites of 1 account may be hosted again/)).toBeTruthy();
  });

  it('names the tokens that a higher role wakes up', async () => {
    const { user } = await list((server) => {
      server.on(`PUT ${PATH}`, json({ woken_tokens: [token('sleeper')] }));
    }, accounts('user'));
    await press(user, 'Change role of backup-bot');
    await user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), 'admin');
    await press(user, 'Continue');
    await heading('Give backup-bot the role Admin?');
    const table = screen.getByRole('table', { name: 'These tokens work again' });
    expect(within(table).getByText('sleeper')).toBeTruthy();
    expect(screen.queryByRole('table', { name: 'These API tokens are revoked' })).toBeNull();
  });

  it('deletes one after a question', async () => {
    const opened = await list(
      (server) => {
        const free = (): Response => json({ result: 'deleted', dry_run: true });
        server.on(`DELETE ${PATH}`, free(), free(), 'lost', free(), GONE, free(), 'lost');
      },
      accounts('user'),
      accounts('user'),
      accounts('user'),
      accounts(),
    );
    const remove = async (): Promise<void> => {
      await press(opened.user, 'Delete backup-bot');
      expect(document.activeElement).toBe(await heading('Delete backup-bot?'));
      await press(opened.user, 'Delete');
      await heading('Service accounts');
    };
    await press(opened.user, 'Delete backup-bot');
    await heading('Delete backup-bot?');
    expect(opened.server.seen.at(-1)).toMatchObject({ based: '"user"' });
    expect(opened.server.seen.at(-1)?.url).toMatch(/\?dry_run=true$/);
    await press(opened.user, 'Cancel');
    await heading('Service accounts');
    await remove();
    expect(opened.server.seen.filter(({ url }) => url.endsWith('/backup-bot'))).toHaveLength(1);
    await said(/nothing has changed so far/);
    await remove();
    await said(/not there any more/);
    await remove();
    await said('The account backup-bot is deleted.');
    expect(rows()).toEqual([]);
    opened.unmount();

    const other = await list(
      (server) => {
        server.on(`DELETE ${PATH}`, json({ dry_run: true }), json({ result: 'deleted' }));
      },
      accounts('user'),
      accounts(),
    );
    await press(other.user, 'Delete backup-bot');
    await heading('Delete backup-bot?');
    await press(other.user, 'Delete');
    await waitFor(() => {
      expect(status()).toBe('The account backup-bot is deleted.');
    });
  });

  it('does not delete one that has sites, and says which they are', async () => {
    const stranded = (total: number): Response =>
      json(
        {
          type: 'https://docs.example/problems.md#stranded-sites',
          title: 'Sites in the way',
          status: 409,
          affected_sites: {
            total,
            sites: [
              {
                address: 'garden.example.org',
                zone: 'example.org',
                name: 'garden',
                visibility: 'internal',
                reason: 'account_deleted',
              },
            ],
          },
        },
        409,
      );
    const opened = await list((server) => {
      // The second time a site is made while the question is open.
      server.on(`DELETE ${PATH}`, stranded(3), json({ dry_run: true }), stranded(1));
    }, accounts('user'));
    await press(opened.user, 'Delete backup-bot');
    expect(document.activeElement).toBe(await heading('Sites are in the way'));
    const text = (): string => document.body.textContent;
    expect(text()).toContain('backup-bot still has 3 sites, so it was not deleted.');
    expect(rows()).toEqual([
      expect.stringMatching(/garden\.example\.org.*Its account would be gone/),
    ]);
    expect(text()).toContain('And 2 more.');
    expect(text()).toContain('revoke all its tokens');
    await press(opened.user, 'Back to the list');
    expect(document.activeElement).toBe(await heading('Service accounts'));
    await press(opened.user, 'Delete backup-bot');
    await heading('Delete backup-bot?');
    await press(opened.user, 'Delete');
    await heading('Sites are in the way');
    expect(text()).toContain('backup-bot still has 1 site, so it was not deleted.');
  });

  it('does not delete one with files that nobody would delete', async () => {
    const opened = await list((server) => {
      const files = (): Response => problem(409, 'site-files-remain');
      // The second time hosting is switched off while the question is open.
      server.on(`DELETE ${PATH}`, files(), json({ dry_run: true }), files());
    }, accounts('user'));
    const why = /^backup-bot was not deleted: files of its sites are still on this server/;
    await press(opened.user, 'Delete backup-bot');
    await said(why);
    expect(document.activeElement).toBe(await heading('Service accounts'));
    await press(opened.user, 'Delete backup-bot');
    await heading('Delete backup-bot?');
    expect(alertText()).toBe('');
    await press(opened.user, 'Delete');
    await said(why);
    expect(document.activeElement).toBe(await heading('Service accounts'));
    expect(rows()).toHaveLength(1);
  });

  it('says so when the question about sites has no answer', async () => {
    const opened = await list((server) => {
      server.on(`DELETE ${PATH}`, 'lost');
    }, accounts('user'));
    await press(opened.user, 'Delete backup-bot');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
    // Nothing was to be deleted yet, so nothing is said about whether it was.
    expect(alertText()).not.toMatch(/nothing has changed so far/);
    await heading('Service accounts');
    expect(rows()).toHaveLength(1);
  });

  it('does nothing any more when the visitor has left', async () => {
    for (const [prepare, act] of [
      ['PUT', create],
      [
        'PUT',
        async ({ user }: Opened): Promise<void> => {
          await press(user, 'Change role of backup-bot');
          await user.selectOptions(screen.getByRole('combobox', { name: 'New role' }), 'admin');
          await press(user, 'Continue');
        },
      ],
      [
        'DELETE',
        async ({ user }: Opened): Promise<void> => {
          await press(user, 'Delete backup-bot');
        },
      ],
    ] as const) {
      const { answer, send } = later();
      const opened = await list((server) => {
        server.on(`${prepare} ${PATH}`, answer);
      }, accounts('user'));
      await act(opened);
      const before = opened.server.seen.length;
      opened.unmount();
      send(json({ result: 'updated' }));
      await answer;
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(opened.server.seen).toHaveLength(before);
    }
  });
});

describe('API tokens', () => {
  const ONE = `${TOKENS_OF}/nightly`;

  /** The tokens of the service account. */
  const own = async (
    prepare: (server: FakeServer) => void,
    ...answers: Response[]
  ): Promise<Opened> => {
    const opened = admin('service-accounts', (server) => {
      server.on(`GET ${ACCOUNTS}`, accounts('user'));
      server.on(`GET ${TOKENS_OF}`, ...answers);
      prepare(server);
    });
    await heading('Service accounts');
    await press(opened.user, 'Tokens of backup-bot');
    await heading('API tokens of backup-bot');
    return opened;
  };
  const fill = async ({ user }: Opened): Promise<void> => {
    await user.clear(field('Name'));
    await user.type(field('Name'), 'nightly');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Sites' }), 'read');
  };

  it('creates one and shows its secret once', async () => {
    const opened = await own(
      (server) => {
        server.on(`PUT ${ONE}`, STEP_UP, json({ secret: SECRET, cascaded: [token('old')] }, 201));
      },
      tokens(),
      tokens(token('nightly')),
    );
    await press(opened.user, 'Create the token');
    expect(document.activeElement).toBe(field('Name'));
    await fill(opened);
    expect(screen.queryByText('Choose at least one right.')).toBeNull();
    await opened.user.clear(field('Valid for days'));
    await press(opened.user, 'Create the token');
    await confirm(opened);
    expect(document.activeElement).toBe(await heading('The token nightly is ready'));
    expect(screen.getByText(SECRET)).toBeTruthy();
    expect(
      within(screen.getByRole('table', { name: 'These tokens were revoked with it' })).getByText(
        'old',
      ),
    ).toBeTruthy();
    expect(opened.server.seen.at(-1)).toMatchObject({
      based: 'new',
      body: '{"scopes":["sites:read"],"expires_at":null}',
    });
    await press(opened.user, 'Done');
    await heading('API tokens of backup-bot');
    expect(document.body.innerHTML).not.toContain(SECRET);
    expect(field('Name').value).toBe('');
    await waitFor(() => {
      expect(rows()[0]).toMatch(/^nightly.*Sites \(read\).*Never/);
    });
    await press(opened.user, 'Back to the service accounts');
    await heading('Service accounts');
  });

  it('counts the days from now', async () => {
    const opened = await own((server) => {
      server.on(`PUT ${ONE}`, json({ secret: SECRET }, 201));
    }, tokens());
    await fill(opened);
    const before = Date.now();
    await press(opened.user, 'Create the token');
    await heading('The token nightly is ready');
    const { expires_at: expires } = JSON.parse(String(opened.server.seen.at(-1)?.body)) as {
      expires_at: string;
    };
    const days = (Date.parse(expires) - before) / 86_400_000;
    expect(days).toBeGreaterThan(89.99);
    expect(days).toBeLessThan(90.01);
  });

  it('says what the server does not take', async () => {
    const opened = await own((server) => {
      server.on(
        `PUT ${ONE}`,
        STALE,
        wrongFields({ 'scopes/0': 'invalid_value' }),
        wrongFields({ expires_at: 'invalid_value' }),
        wrongFields({ other: 'x' }),
        problem(409, 'limit-reached'),
        json({ result: 'updated' }),
      );
    }, tokens());
    await fill(opened);
    const create = (): Promise<void> => press(opened.user, 'Create the token');
    await create();
    await screen.findByText('This account has a token with this name already.');
    expect(document.activeElement).toBe(field('Name'));
    await fill(opened);
    expect(screen.queryByText('This account has a token with this name already.')).toBeNull();
    await create();
    await screen.findByText('The role of the account does not allow this.');
    expect(document.activeElement).toBe(screen.getByRole('combobox', { name: 'Sites' }));
    await create();
    await screen.findByText(/^The server does not take this expiry/);
    await opened.user.type(field('Valid for days'), '0');
    expect(screen.queryByText(/^The server does not take this expiry/)).toBeNull();
    await create();
    await said(/refused/);
    await create();
    await said(/^This account has as many tokens/);
    await create();
    await said(/refused/);
  });

  it('goes to the wrong field after the password, and back when it is cancelled', async () => {
    const opened = await own((server) => {
      server.on(`PUT ${ONE}`, STEP_UP, STEP_UP, STALE);
    }, tokens());
    await fill(opened);
    await press(opened.user, 'Create the token');
    await press(opened.user, 'Cancel');
    expect(document.activeElement).toBe(await heading('API tokens of backup-bot'));
    expect(field('Name').value).toBe('nightly');
    await press(opened.user, 'Create the token');
    await confirm(opened);
    await screen.findByText('This account has a token with this name already.');
    await waitFor(() => {
      expect(document.activeElement).toBe(field('Name'));
    });
  });

  it('looks up what became of a lost answer', async () => {
    const opened = await own(
      (server) => {
        server.on(`PUT ${ONE}`, 'lost');
        server.on(`POST ${ONE}/rotate`, json({}), 'lost', json({}), 'lost');
        server.on(`DELETE ${ONE}`, json({}), 'lost');
      },
      tokens(),
      tokens(),
      tokens(token('nightly')),
      tokens(token('nightly')),
      tokens(token('nightly')),
      tokens(token('nightly', 'sct_22222222')),
      tokens(),
    );
    await fill(opened);
    await press(opened.user, 'Create the token');
    await said(/nothing has changed so far/);
    await press(opened.user, 'Create the token');
    await said(/the token nightly is there\. Nobody has its secret/);
    // One that was there before is not the new one.
    await press(opened.user, 'Create the token');
    await said(/nothing has changed so far/);
    const rotate = async (): Promise<void> => {
      await press(opened.user, 'New secret for nightly');
      await heading('Make a new secret for nightly of backup-bot?');
      await press(opened.user, 'New secret');
    };
    await rotate();
    await said(/nothing has changed so far/);
    await rotate();
    await said(/nightly has a new secret\. Nobody has it/);
    await press(opened.user, 'Revoke nightly of backup-bot');
    await heading('Revoke nightly of backup-bot?');
    await press(opened.user, 'Revoke');
    await said('The token nightly is revoked.');
    expect(rows()).toEqual([]);
  });

  it('rotates after the password and a question', async () => {
    const opened = await own(
      (server) => {
        server.on(
          `POST ${ONE}/rotate`,
          STEP_UP,
          json({ cascaded: [token('child')] }),
          STEP_UP,
          json({ secret: SECRET }),
          json({}),
          wrongFields({ scopes: 'x' }),
        );
      },
      tokens(token('nightly')),
    );
    await press(opened.user, 'New secret for nightly');
    await confirm(opened);
    await heading('Make a new secret for nightly of backup-bot?');
    expect(
      within(screen.getByRole('table', { name: /^These tokens are revoked with it/ })).getByText(
        'child',
      ),
    ).toBeTruthy();
    // The step-up can end while the question is open.
    await press(opened.user, 'New secret');
    await confirm(opened);
    expect(document.activeElement).toBe(await heading('The token nightly is ready'));
    expect(screen.queryByRole('table')).toBeNull();
    await press(opened.user, 'Done');
    await heading('API tokens of backup-bot');
    await press(opened.user, 'New secret for nightly');
    await heading('Make a new secret for nightly of backup-bot?');
    await press(opened.user, 'New secret');
    await said(/^This token no longer meets the rules/);
  });

  it('lists those of all accounts and only revokes there', async () => {
    const opened = admin('tokens', (server) => {
      server.on(
        'GET /admin/tokens',
        tokens(token('nightly', 'sct_11111111', 'bob'), token('nightly')),
        tokens(token('nightly', 'sct_11111111', 'bob')),
      );
      server.on(`DELETE ${ONE}`, STALE, json({}), json({}));
    });
    await heading('API tokens');
    expect(screen.queryByRole('button', { name: /^New secret/ })).toBeNull();
    expect(screen.queryByRole('textbox')).toBeNull();
    await press(opened.user, 'Revoke nightly of backup-bot');
    await said(/changed in the meantime/);
    expect(rows()).toHaveLength(1);
    // The row of the button has gone.
    expect(document.activeElement).not.toBe(document.body);
    opened.unmount();

    const other = admin('tokens', (server) => {
      server.on('GET /admin/tokens', tokens(token('nightly')), tokens());
      server.on(`DELETE ${ONE}`, json({}));
    });
    await heading('API tokens');
    await press(other.user, 'Revoke nightly of backup-bot');
    await press(other.user, 'Cancel');
    await heading('API tokens');
    await press(other.user, 'Revoke nightly of backup-bot');
    await heading('Revoke nightly of backup-bot?');
    await press(other.user, 'Revoke');
    await waitFor(() => {
      expect(status()).toBe('The token nightly is revoked.');
    });
    expect(document.activeElement).toBe(await heading('API tokens'));
  });

  const rich = (more: object = {}, etag = '"v1"'): object => ({
    scopes: ['sites:write', 'admin:new:read'],
    expires_at: null,
    ...more,
    meta: {
      owner: 'backup-bot',
      name: 'nightly',
      prefix: 'sct_11111111',
      etag,
      created_at: CREATED,
    },
  });
  const cells = (name: string): string[] =>
    within(screen.getByRole('table', { name }))
      .getAllByRole('row')
      .slice(1)
      .map((row) => row.textContent.replace(/\s+/g, ' ').trim());

  it('changes what one may do and when it ends, after a question', async () => {
    const narrow = json({ result: 'updated', cascaded: [token('child')] });
    const opened = await own(
      (server) => {
        server.on(`PUT ${ONE}`, STEP_UP, narrow, json({ result: 'updated' }));
      },
      tokens(rich()),
      tokens(rich({ scopes: ['sites:read', 'admin:new:read'] }, '"v2"')),
    );
    const { user, server } = opened;
    await press(user, 'Change nightly');
    expect(document.activeElement).toBe(await heading('Change nightly of backup-bot'));
    expect(screen.queryByRole('textbox', { name: 'Name' })).toBeNull();
    expect(screen.queryByRole('textbox', { name: 'Valid for days' })).toBeNull();
    expect(screen.getByText(/does not know: admin:new:read\./)).toBeTruthy();
    const sites = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Sites' });
    expect(sites.value).toBe('write');
    await press(user, 'Continue');
    await screen.findByText(/^This is what the token has already/);
    expect(writes(opened)).toEqual([]);
    await user.selectOptions(sites, 'read');
    expect(screen.queryByText(/^This is what the token has already/)).toBeNull();
    await press(user, 'Continue');
    await confirm(opened);
    const question = 'Change nightly of backup-bot?';
    expect(document.activeElement).toBe(await heading(question));
    expect(cells(question)).toEqual([
      expect.stringMatching(
        /Sites \(read and change\), admin:new:read.*Sites \(read\), admin:new:read/,
      ) as unknown as string,
      expect.stringMatching(/Never.*Never/) as unknown as string,
    ]);
    expect(cells('These tokens are revoked, because they go beyond what is left')).toHaveLength(1);
    expect(server.seen.at(-1)).toMatchObject({
      based: '"v1"',
      url: expect.stringMatching(/\?dry_run=true$/) as string,
    });
    await press(user, 'Change');
    await waitFor(() => {
      expect(status()).toBe('The token nightly is changed.');
    });
    expect(server.seen.find(({ url }) => url.endsWith('/nightly'))).toMatchObject({
      based: '"v1"',
      body: '{"scopes":["sites:read","admin:new:read"],"expires_at":null}',
    });
    expect(document.activeElement).toBe(await heading('API tokens of backup-bot'));
  });

  it('counts a new expiry from today, and can be left at every step', async () => {
    const opened = await own(
      (server) => {
        server.on(`PUT ${ONE}`, json({ result: 'updated' }));
      },
      tokens(rich({ expires_at: CREATED })),
    );
    const { user, server } = opened;
    await press(user, 'Change nightly');
    await press(user, 'Cancel');
    await heading('API tokens of backup-bot');
    await press(user, 'Change nightly');
    await press(user, 'Continue');
    await screen.findByText(/^This is what the token has already/);
    await user.click(screen.getByRole('radio', { name: /^Count again from today/ }));
    expect(screen.queryByText(/^This is what the token has already/)).toBeNull();
    await user.clear(field('Valid for days'));
    await user.type(field('Valid for days'), '7');
    const before = Date.now();
    await press(user, 'Continue');
    await heading('Change nightly of backup-bot?');
    const { expires_at: expires } = JSON.parse(String(server.seen.at(-1)?.body)) as {
      expires_at: string;
    };
    expect((Date.parse(expires) - before) / 86_400_000).toBeCloseTo(7, 2);
    await press(user, 'Cancel');
    await heading('API tokens of backup-bot');
  });

  it('leads to the field of a change that the server does not take', async () => {
    const opened = await own(
      (server) => {
        server.on(
          `PUT ${ONE}`,
          STEP_UP,
          wrongFields({ 'scopes/0': 'invalid_value' }),
          wrongFields({ expires_at: 'invalid_value' }),
          wrongFields({ expires_at: 'invalid_value' }),
          STALE,
        );
      },
      tokens(rich({ expires_at: CREATED })),
    );
    const { user } = opened;
    await press(user, 'Change nightly');
    const sites = (): HTMLElement => screen.getByRole('combobox', { name: 'Sites' });
    await user.selectOptions(sites(), 'read');
    await press(user, 'Continue');
    await confirm(opened);
    await screen.findByText('The role of the account does not allow this.');
    await waitFor(() => {
      expect(document.activeElement).toBe(sites());
    });
    // An expiry that stays may be one that the rules of today refuse.
    await press(user, 'Continue');
    await screen.findByText(/^The server does not take this expiry/);
    expect(document.activeElement).toBe(screen.getByRole('radio', { name: /^As before/ }));
    await user.click(screen.getByRole('radio', { name: /^Count again/ }));
    expect(screen.queryByText(/^The server does not take this expiry/)).toBeNull();
    await press(user, 'Continue');
    await screen.findByText(/^The server does not take this expiry/);
    expect(document.activeElement).toBe(field('Valid for days'));
    await press(user, 'Continue');
    await said(/changed in the meantime/);
    await heading('API tokens of backup-bot');
  });

  it('looks up what became of a lost change', async () => {
    const opened = await own(
      (server) => {
        const asked = json({ result: 'updated' });
        server.on(`PUT ${ONE}`, asked, 'lost', asked, 'lost', asked, 'lost');
      },
      tokens(rich()),
      tokens(rich()),
      tokens(rich({ scopes: ['sites:read'] }, '"v2"')),
      tokens(rich({ scopes: ['sites:read'] }, '"v3"')),
    );
    for (const text of [/nothing has changed so far/, /changed/, 'The token nightly is changed.']) {
      await press(opened.user, 'Change nightly');
      await opened.user.selectOptions(screen.getByRole('combobox', { name: 'Sites' }), 'read');
      if (text !== 'The token nightly is changed.') {
        await press(opened.user, 'Continue');
      } else {
        await opened.user.click(screen.getByRole('radio', { name: /^Count again/ }));
        await opened.user.clear(field('Valid for days'));
        await press(opened.user, 'Continue');
      }
      await heading('Change nightly of backup-bot?');
      await press(opened.user, 'Change');
      await said(text);
    }
  });

  it('revokes all of an account at once', async () => {
    const opened = await own(
      (server) => {
        server.on(
          `DELETE ${TOKENS_OF}`,
          json({ tokens: [token('nightly'), token('child', 'sct_22222222', 'bob')] }),
          json({ tokens: [token('nightly'), token('child', 'sct_22222222', 'bob')] }),
        );
      },
      tokens(token('nightly')),
      tokens(),
    );
    await press(opened.user, 'Revoke all tokens');
    expect(document.activeElement).toBe(await heading('Revoke all tokens of backup-bot?'));
    expect(cells('These tokens are revoked')).toHaveLength(2);
    await press(opened.user, 'Cancel');
    await heading('API tokens of backup-bot');
    await press(opened.user, 'Revoke all tokens');
    await heading('Revoke all tokens of backup-bot?');
    await press(opened.user, 'Revoke all tokens');
    await waitFor(() => {
      expect(status()).toBe('2 tokens are revoked.');
    });
    expect(screen.queryByRole('button', { name: 'Revoke all tokens' })).toBeNull();
    const last = opened.server.seen.filter(({ operation }) => operation.startsWith('DELETE'));
    expect(last.map(({ url }) => new URL(url).search)).toEqual([
      '?dry_run=true',
      '?dry_run=true',
      '',
    ]);
  });

  it('asks whose tokens where the list has those of all, and looks up a lost answer', async () => {
    const OF_BOB = '/admin/users/bob/tokens';
    const both = tokens(token('nightly'), token('home', 'sct_22222222', 'bob'));
    const opened = admin('tokens', (server) => {
      const asked = json({ tokens: [token('home', 'sct_22222222', 'bob')] });
      server.on('GET /admin/tokens', both, both, tokens(token('nightly')));
      server.on(`DELETE ${OF_BOB}`, GONE, asked, 'lost', asked, 'lost');
    });
    await heading('API tokens');
    const account = (): HTMLSelectElement => screen.getByRole('combobox', { name: 'Account' });
    expect(account().value).toBe('backup-bot');
    expect([...account().options].map(({ value }) => value)).toEqual(['backup-bot', 'bob']);
    await opened.user.selectOptions(account(), 'bob');
    await press(opened.user, 'Continue');
    await said(/not there any more/);
    // That answer read the list again: the last one is there already.
    opened.server.on('GET /admin/tokens', both, tokens(token('nightly')));
    for (const text of [/nothing has changed so far/, '1 token is revoked.']) {
      await opened.user.selectOptions(account(), 'bob');
      await press(opened.user, 'Continue');
      await heading('Revoke all tokens of bob?');
      await press(opened.user, 'Revoke all tokens');
      await said(text);
    }
    expect(account().value).toBe('backup-bot');
  });

  it('does nothing any more when the visitor has left a question', async () => {
    const all = `DELETE ${TOKENS_OF}`;
    const change = `PUT ${ONE}`;
    const ask = async ({ user }: Opened, name: string): Promise<void> => {
      await press(user, name);
      if (name === 'Change nightly') {
        await user.selectOptions(screen.getByRole('combobox', { name: 'Sites' }), 'read');
        await press(user, 'Continue');
      }
    };
    for (const [operation, button, action] of [
      [all, 'Revoke all tokens', undefined],
      [all, 'Revoke all tokens', 'Revoke all tokens'],
      [change, 'Change nightly', undefined],
      [change, 'Change nightly', 'Change'],
    ] as const) {
      const wait = later();
      const opened = await own((server) => {
        const first = json({ result: 'updated', tokens: [] });
        server.on(operation, ...(action === undefined ? [wait.answer] : [first, wait.answer]));
      }, tokens(rich()));
      await ask(opened, button);
      if (action !== undefined) {
        await screen.findByRole('heading', { level: 2, name: /\?$/ });
        await press(opened.user, action);
      }
      const before = opened.server.seen.length;
      opened.unmount();
      wait.send(json({ result: 'updated', tokens: [] }));
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(opened.server.seen).toHaveLength(before);
    }
  });

  it('leaves with the session and with the role', async () => {
    const opened = await own(
      (server) => {
        server.on(`DELETE ${ONE}`, problem(403, 'forbidden'));
      },
      tokens(token('nightly')),
    );
    await press(opened.user, 'Revoke nightly of backup-bot');
    await screen.findByText(/^Only an admin of this server/);
    opened.unmount();

    const other = await own(
      (server) => {
        server.on(`POST ${ONE}/rotate`, STEP_UP);
        server.on('POST /auth/step-up', OUT);
      },
      tokens(token('nightly')),
    );
    await press(other.user, 'New secret for nightly');
    other.server.on('GET /auth/session', json({ authenticated: false, csrf_token: TOKENS.first }));
    await confirm(other);
    await waitFor(() => {
      expect(other.navigations).toEqual([
        ['/login?next=%2Fadmin%2Fservice-accounts', { replace: true }],
      ]);
    });
  });

  it('tells a visitor who has left that nobody has the secret', async () => {
    const warn = vi.spyOn(toast, 'warn');
    for (const [answer, calls] of [
      [GONE, 0],
      [json({ secret: SECRET }, 201), 1],
    ] as const) {
      const wait = later();
      const opened = await own((server) => {
        server.on(`PUT ${ONE}`, wait.answer);
      }, tokens());
      await fill(opened);
      await press(opened.user, 'Create the token');
      opened.unmount();
      wait.send(answer);
      await waitFor(() => {
        expect(warn).toHaveBeenCalledTimes(calls);
      });
    }
    for (const steps of [1, 2]) {
      const wait = later();
      const opened = await own(
        (server) => {
          server.on(`DELETE ${ONE}`, ...(steps === 1 ? [wait.answer] : [json({}), wait.answer]));
        },
        tokens(token('nightly')),
      );
      await press(opened.user, 'Revoke nightly of backup-bot');
      if (steps === 2) {
        await press(opened.user, 'Revoke');
      }
      const before = opened.server.seen.length;
      opened.unmount();
      wait.send(steps === 1 ? json({}) : GONE);
      await new Promise((resolve) => setTimeout(resolve, 10));
      expect(opened.server.seen).toHaveLength(before);
    }
    expect(warn).toHaveBeenCalledTimes(1);
  });
});

describe('a failure of any kind', () => {
  it.each([
    problem(429, 'rate-limited', { 'retry-after': '5' }),
    problem(429, 'second-factor-locked'),
    problem(503, 'second-factor-unavailable'),
    problem(400, 'x'),
    problem(500, 'internal'),
  ])('is said by every page with a list: %#', async (failure) => {
    for (const [page, operation] of [
      ['invitations', INVITATIONS],
      ['service-accounts', ACCOUNTS],
      ['tokens', '/admin/tokens'],
    ] as const) {
      const opened = admin(page, (server) => {
        server.on(`GET ${operation}`, failure);
      });
      await heading('The list is not there');
      expect(alertText()).not.toBe('');
      opened.unmount();
    }
  });
});
