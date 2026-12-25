import { screen, waitFor, within } from '@testing-library/svelte';
import { toast } from '@mozra-the-great/kern';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  askDeletion,
  copyName,
  deleteAccount,
  fateOf,
  fetchCopy,
  goesLines,
  signedInAsAnother,
  staysLines,
  type Goes,
} from '../src/account/data/data.ts';
import { SessionStore } from '../src/account/session.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  factor,
  fakeServer,
  json,
  later,
  ORIGIN,
  PASSWORD,
  problem,
  profile,
  signedIn,
  signedOut,
  TOKENS,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';
import { must } from './app-helpers.ts';
import { captureDownloads, type DownloadCapture } from './download-capture.ts';

// A copy of the own account, and its deletion (#41, ADR 0045).

const SESSION = 'GET /auth/session';
const EXPORT = 'POST /account/export';
const DELETE = 'DELETE /account';
const STEP_UP = problem(403, 'step-up-required');
const NOTHING = {
  password: false,
  authenticator_app: false,
  recovery_codes: 0,
  passkeys: 0,
  identities: 0,
  sessions: 0,
  tokens: 0,
  invitations: 0,
  reset_links: 0,
  sign_in_changes: 0,
  sites: 0,
  held_names: 0,
};
const ALL = {
  email: 'alice@example.com',
  password: true,
  authenticator_app: true,
  recovery_codes: 9,
  passkeys: 2,
  identities: 1,
  sessions: 3,
  tokens: 1,
  invitations: 4,
  reset_links: 1,
  sign_in_changes: 5,
  sites: 2,
  held_names: 1,
};
const TOKEN = {
  scopes: ['sites:read'],
  meta: {
    owner: 'carol',
    name: 'child',
    prefix: 'sct_11111111',
    etag: '"v1"',
    created_at: '2026-12-20T12:00:00Z',
  },
};
const gone = (deleted: object = NOTHING, more: object = {}): Response =>
  json({ dry_run: false, login: 'alice', etag: '"alice-7"', deleted, ...more });

/** The end of an archive without files: enough for the page, which reads nothing else. */
function archiveEnd(comment = '', announced = comment.length): Uint8Array<ArrayBuffer> {
  const bytes = new Uint8Array(22 + comment.length);
  const view = new DataView(bytes.buffer);
  view.setUint32(0, 0x06054b50, true);
  view.setUint16(20, announced, true);
  bytes.set(new TextEncoder().encode(comment), 22);
  return bytes;
}

/** An answer with an archive. */
function archive(...parts: readonly (string | Uint8Array<ArrayBuffer>)[]): Response {
  const encoder = new TextEncoder();
  const bytes = parts.flatMap((part) => [
    ...(typeof part === 'string' ? encoder.encode(part) : part),
  ]);
  return new Response(new Uint8Array(bytes), { headers: { 'content-type': 'application/zip' } });
}

/** An answer that ends before it is whole. */
function brokenOff(): Response {
  return new Response(
    new ReadableStream({
      start(controller): void {
        controller.enqueue(new TextEncoder().encode('PK and the first file'));
        controller.error(new TypeError('connection lost'));
      },
    }),
    { headers: { 'content-type': 'application/zip' } },
  );
}

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on(SESSION, signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

let downloads: DownloadCapture;

beforeEach(() => {
  i18n.setLocale('en');
  downloads = captureDownloads();
});

afterEach(() => {
  toast.clear();
  vi.restoreAllMocks();
});

describe('the copy', () => {
  it('is the whole archive with the files, asked for with a write', async () => {
    const [session, server] = store((made) => {
      made.on(EXPORT, archive('the files', archiveEnd()));
    });
    const result = await fetchCopy(session);
    if (result.kind !== 'copy') {
      throw new Error(result.kind);
    }
    expect(result.incomplete).toBe(false);
    expect(result.file.type).toBe('application/zip');
    expect(result.file.size).toBe(31);
    expect((await result.file.text()).startsWith('the filesPK')).toBe(true);
    expect(server.seen.at(-1)).toMatchObject({ operation: EXPORT, token: TOKENS.second, body: '' });
    expect(new URL(server.seen.at(-1)?.url ?? '').search).toBe('?files=true');
  });

  it.each([
    ['x', true],
    ['The files of the sites are NOT in this copy.', true],
    ['y'.repeat(1024), true],
    // Longer than any comment of the server.
    ['y'.repeat(1025), undefined],
  ])('says with a comment that files are missing', async (comment, incomplete) => {
    const [session] = store((server) => {
      server.on(EXPORT, archive('x'.repeat(2000), archiveEnd(comment)));
    });
    const result = await fetchCopy(session);
    expect(result.kind === 'copy' ? result.incomplete : undefined).toBe(incomplete);
  });

  it.each([
    ['left_out: lost\nSome files are missing.', ['data.copy.lost']],
    ['left_out: busy, unreadable', ['data.copy.unreadable', 'data.copy.busy']],
    // What a newer server may say.
    ['left_out: eaten, too_many\n', ['data.copy.tooMany']],
    ['left_out: eaten', []],
    ['The reason is lost', []],
    ['Not first\nleft_out: lost', []],
    ['left_out: lost_and_found, not_busy', []],
    ['', []],
  ])('has the reasons of the server: %s', async (comment, reasons) => {
    const [session] = store((server) => {
      server.on(EXPORT, archive('the files', archiveEnd(comment)));
    });
    expect(await fetchCopy(session)).toMatchObject({ kind: 'copy', reasons });
  });

  it('is not fooled by an archive among the files', async () => {
    const [session] = store((server) => {
      server.on(EXPORT, archive(archiveEnd(), 'more', archiveEnd('missing')));
    });
    expect(await fetchCopy(session)).toMatchObject({ kind: 'copy', incomplete: true });
  });

  it.each([
    ['broke off', brokenOff()],
    ['is cut short by a proxy', archive('the first file')],
    ['is cut short after an archive among the files', archive(archiveEnd(), 'more')],
    ['ends in the middle of its end', archive(archiveEnd().slice(0, 21))],
    ['ends in the middle of its comment', archive(archiveEnd('abc', 4))],
    // The length of a comment fits by chance, and what comes before it is no end.
    ['ends with nothing but zeros', archive(new Uint8Array(22))],
    ['is a page', new Response('<!doctype html><title>A page that is long enough</title>')],
    ['is empty', archive()],
  ])('is not taken when the answer %s', async (_name, answer) => {
    const [session] = store((server) => {
      server.on(EXPORT, answer);
    });
    expect(await fetchCopy(session)).toEqual({ kind: 'broken' });
  });

  it.each([
    [STEP_UP, { kind: 'step-up-needed' }],
    [problem(429, 'too-many-requests', { 'retry-after': '90' }), { kind: 'wait', seconds: 90 }],
    [problem(401, 'unauthenticated'), { kind: 'signed-out' }],
    [problem(500, 'internal'), { kind: 'unreachable' }],
    ['lost' as const, { kind: 'unreachable' }],
  ])('says why there is none', async (answer, expected) => {
    const [session] = store((server) => {
      server.on(EXPORT, answer);
    });
    expect(await fetchCopy(session)).toEqual(expected);
  });

  it('has the day in its name', () => {
    expect(copyName(new Date(2026, 0, 5, 23, 59))).toBe('stuffcloud-account-2026-01-05.zip');
    expect(copyName(new Date(2026, 11, 24))).toBe('stuffcloud-account-2026-12-24.zip');
  });
});

const goesOf = async (answer: Response): Promise<Goes> => {
  const [session] = store((server) => {
    server.on(DELETE, answer);
  });
  const result = await askDeletion(session);
  if (result.kind !== 'done') {
    throw new Error(result.kind);
  }
  return result;
};

const ASKED: Goes = {
  kind: 'done',
  login: 'alice',
  etag: '"alice-7"',
  email: undefined,
  password: false,
  authenticatorApp: false,
  counts: {
    recovery_codes: 0,
    passkeys: 0,
    identities: 0,
    sessions: 0,
    tokens: 0,
    invitations: 0,
    reset_links: 0,
    sign_in_changes: 0,
    sites: 0,
  },
  heldNames: 0,
  tokens: [],
  toCheck: [],
};

describe('deleting the account', () => {
  it('asks first and keeps the session, then ends it', async () => {
    const [session, server] = store((made) => {
      made.on(DELETE, gone(ALL, { affected_tokens: [TOKEN] }));
    });
    await session.read();
    const asked = await askDeletion(session);
    expect(asked).toMatchObject({
      kind: 'done',
      login: 'alice',
      etag: '"alice-7"',
      heldNames: 1,
      email: 'alice@example.com',
      password: true,
      authenticatorApp: true,
      counts: { sessions: 3, sign_in_changes: 5 },
      tokens: [{ name: 'child', owner: 'carol' }],
      toCheck: [],
    });
    expect(session.view.kind).toBe('signed-in');
    expect((await deleteAccount(session, asked as Goes)).kind).toBe('done');
    expect(session.view).toEqual({ kind: 'signed-out' });
    expect(
      server.seen
        .filter(({ operation }) => operation === DELETE)
        .map(({ url, based }) => [new URL(url).search, based]),
    ).toEqual([
      ['?dry_run=true', undefined],
      ['', '"alice-7"'],
    ]);
  });

  it.each([
    ['a refusal', problem(409, 'last-admin'), { kind: 'last-admin' }],
    ['another one', problem(409, 'own-account'), { kind: 'own-account' }],
    ['files', problem(409, 'site-files-remain'), { kind: 'site-files-remain' }],
    ['an old session', STEP_UP, { kind: 'step-up-needed' }],
    ['a page', json('<!doctype html>'), { kind: 'unreachable' }],
    ['no name', json({ deleted: NOTHING }), { kind: 'unreachable' }],
    ['no numbers', json({ login: 'alice', deleted: {} }), { kind: 'unreachable' }],
    [
      'one number missing',
      json({ login: 'alice', deleted: { ...NOTHING, sessions: undefined } }),
      { kind: 'unreachable' },
    ],
    ['nothing in it', json({ login: 'alice' }), { kind: 'unreachable' }],
    [
      'no number of held names',
      json({ login: 'alice', deleted: { ...NOTHING, held_names: '1' } }),
      { kind: 'unreachable' },
    ],
    ['another account', problem(412, 'precondition-failed'), { kind: 'changed' }],
    ['a strange token', gone(NOTHING, { affected_tokens: [{}] }), { kind: 'unreachable' }],
  ])('takes %s for what it is', async (_name, answer, expected) => {
    const [session] = store((server) => {
      server.on(DELETE, answer);
    });
    await session.read();
    expect(await deleteAccount(session, ASKED)).toEqual(expected);
    expect(session.view.kind).toBe('signed-in');
  });

  it('is over when a site may still be up', async () => {
    const [session] = store((server) => {
      server.on(DELETE, problem(503, 'still-served'));
    });
    await session.read();
    expect(await deleteAccount(session, ASKED)).toEqual({ kind: 'still-served' });
    expect(session.view).toEqual({ kind: 'signed-out' });
  });

  it('says what goes, and nothing about what there is none of', async () => {
    expect(goesLines(await goesOf(gone()))).toEqual([
      'The account alice, with its role and settings',
    ]);
    const lines = goesLines(await goesOf(gone(ALL)));
    expect(lines).toEqual([
      'The account alice, with its role and settings',
      'The e-mail address alice@example.com',
      'The password',
      'The authenticator app as a second factor',
      '9 recovery codes',
      '2 passkeys',
      'The link to 1 account at a login provider',
      '3 sessions: the account is signed out everywhere',
      '1 API token: programs that use it lose their access',
      '4 pending invitations: their links stop working',
      '1 link for a new password',
      '5 notes about changes to the ways to sign in',
      '2 sites',
      'Invitations to this e-mail address, if there are any',
    ]);
  });

  it('knows an address only when it is a text', async () => {
    expect((await goesOf(gone({ ...NOTHING, email: 5 }))).email).toBeUndefined();
  });

  it('has no tag when the server names none, which then refuses the deletion', async () => {
    for (const etag of [undefined, 7]) {
      expect((await goesOf(gone(NOTHING, { etag }))).etag).toBe('');
    }
  });

  it('says what stays, and names the service accounts of an admin', async () => {
    const none = staysLines(await goesOf(gone()));
    expect(none).toHaveLength(3);
    expect(none[0]).toContain('log of the server');
    expect(none[1]).toContain('Backups');
    expect(none[2]).toContain('free space');
    // The names of the sites are held, so nobody takes over an address that others know.
    // That is so without a site too, and not for a site whose name was drawn.
    expect(staysLines(await goesOf(gone({ ...NOTHING, sites: 1 })))).toHaveLength(3);
    const one = staysLines(await goesOf(gone({ ...NOTHING, held_names: 1 })));
    expect(one).toHaveLength(4);
    expect(one[3]).toContain('nobody can take them for up to 90 days');
    const more = await goesOf(gone(NOTHING, { service_accounts_to_check: ['backup-bot', 'ci'] }));
    expect(staysLines(more)[3]).toBe(
      'These service accounts and their API tokens, even if this account made them: backup-bot and ci',
    );
  });

  it.each([
    ['there', signedIn()],
    ['left', signedOut()],
    ['unknown', 'lost' as const],
  ])('knows that the account is %s after a lost answer', async (fate, answer) => {
    const [session] = store((server) => {
      server.on(SESSION, answer);
    });
    expect(await fateOf(session, 'alice')).toBe(fate);
  });

  it('does not take the session of somebody else for the account', async () => {
    const [session] = store(() => undefined);
    expect(await fateOf(session, 'bob')).toBe('left');
  });

  it.each([
    ['the same account is signed in', signedIn(), 'alice', false],
    ['another account is signed in', signedIn(), 'bob', true],
    ['nobody is signed in', signedOut(), 'alice', false],
    ['the server does not answer', 'lost' as const, 'alice', false],
  ])('knows whether somebody else came when %s', async (_name, answer, login, another) => {
    const [session] = store((server) => {
      server.on(SESSION, answer);
    });
    expect(await signedInAsAnother(session, login)).toBe(another);
  });
});

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const status = (): string =>
  must(document.querySelector('main .k-status-message[role="status"]')).textContent.trim();
const main = (): string => screen.getByRole('main').textContent.replace(/\s+/g, ' ');
const START = 'Delete the account';
const ASK = 'Delete the account alice for good?';
const NOW = 'Delete the account for good';
const FIELD = 'To confirm, enter the login name alice';

async function page(
  prepare: (server: FakeServer) => void,
  features: object = { mail: true, password_min_length: 12, passkeys: false },
): Promise<Opened> {
  const opened = open('data', (server) => {
    server.on(SESSION, signedIn());
    server.on('GET /account', profile());
    server.on('GET /features', json(features));
    server.on('GET /account/second-factor', factor('off'));
    server.on(
      'POST /auth/step-up',
      json({ csrf_token: TOKENS.third, expires_at: '2026-12-22T12:05:00Z' }),
    );
    prepare(server);
  });
  await heading('A copy of your data');
  return opened;
}

async function confirm({ user }: Opened): Promise<void> {
  await user.type(await screen.findByLabelText('Current password'), PASSWORD);
  await press(user, 'Confirm');
}

/** Opens the question and types the login name. */
async function ask(opened: Opened): Promise<void> {
  await press(opened.user, START);
  await heading(ASK);
  await opened.user.type(screen.getByLabelText(FIELD), 'alice');
}

describe('the page', () => {
  it('leads to the sign-in and back when nobody is signed in', async () => {
    const { navigations } = open('data', () => undefined);
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Fdata', { replace: true }]]);
    });
  });

  it.each([
    ['session', SESSION],
    ['profile', 'GET /account'],
  ])('offers to try again when the %s does not come', async (_name, operation) => {
    const { user, server } = open('data', (made) => {
      made.on(SESSION, signedIn());
      made.on('GET /account', profile());
      made.on('GET /features', 'lost');
      made.on(operation, 'lost');
    });
    expect(await screen.findByRole('button', { name: 'Load again' })).toBeTruthy();
    server.on(operation, operation === SESSION ? signedIn() : profile());
    await press(user, 'Load again');
    expect(await heading('A copy of your data')).toBeTruthy();
  });

  it('says what is in the copy and what is not', async () => {
    await page(() => undefined);
    expect(main()).toContain('login name, e-mail address, role');
    expect(main()).toContain('Your sites, the names of deleted sites');
    expect(main()).toContain('Not in it: your password, codes and other secrets');
  });

  it('downloads the copy after the password, and keeps nothing of it', async () => {
    const opened = await page((server) => {
      server.on(EXPORT, STEP_UP, archive('only-in-the-copy', archiveEnd()));
    });
    const revoked = vi.spyOn(URL, 'revokeObjectURL');
    await press(opened.user, 'Download the copy');
    await confirm(opened);
    await waitFor(() => {
      expect(status()).toMatch(/^The copy is complete\. Your browser saves it as stuffcloud-/);
    });
    const [saved, ...others] = await downloads.texts();
    expect(others).toEqual([]);
    expect(saved?.name).toBe(copyName(new Date()));
    expect(saved?.text).toContain('only-in-the-copy');
    expect(alertText()).toBe('');
    expect(document.documentElement.outerHTML).not.toContain('only-in-the-copy');
    expect(document.activeElement).toBe(await heading('A copy of your data'));
    await waitFor(
      () => {
        expect(revoked).toHaveBeenCalledWith('blob:download/0');
      },
      { timeout: 3000 },
    );
  });

  it.each([
    ['hosting_off', 'Hosting is switched off on this server. Ask its operator', false],
    ['storage_unavailable', 'The storage of the files cannot be used at the moment.', true],
    ['lost', 'not in the storage any more. Ask the operator', false],
    ['too_many', 'more files than fit into a copy. Ask the operator', false],
    ['unreadable', 'could not be read.', true],
    ['busy', 'Too many copies were made at the same time.', true],
  ])('says what to do when files are missing: %s', async (reason, text, waiting) => {
    const { user } = await page((server) => {
      server.on(EXPORT, archive(archiveEnd(`left_out: ${reason}\nwhy`)));
    });
    await press(user, 'Download the copy');
    await waitFor(() => {
      expect(alertText()).toContain(text);
    });
    // Only where waiting can help.
    expect(alertText().includes('Try again later')).toBe(waiting);
  });

  it('saves a copy without the files of the sites and says so', async () => {
    const { user } = await page((server) => {
      server.on(EXPORT, archive(archiveEnd('NOT in this copy')));
    });
    await press(user, 'Download the copy');
    await waitFor(() => {
      expect(alertText()).toContain('Files of your sites are missing in the copy');
    });
    expect(alertText()).toContain(copyName(new Date()));
    expect(alertText()).not.toContain('Try again later');
    expect(downloads.files).toHaveLength(1);
    expect(status()).toBe('');
  });

  it.each([
    [
      brokenOff(),
      'The copy broke off on the way, so nothing was saved. Check the connection and try again. It also breaks off when your session ends',
    ],
    [
      problem(429, 'too-many-requests', { 'retry-after': '90' }),
      'You have asked for several copies lately, or one is still being made. Too many attempts.',
    ],
    ['lost' as const, 'The server does not answer.'],
    [problem(400, 'bad-request'), 'The server refused the request.'],
  ])('says why there is no copy', async (answer, text) => {
    const { user } = await page((server) => {
      server.on(EXPORT, answer);
    });
    await press(user, 'Download the copy');
    await waitFor(() => {
      expect(alertText()).toContain(text);
    });
    expect(downloads.files).toEqual([]);
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Download the copy' }));
  });

  it('says when the browser does not save it', async () => {
    vi.spyOn(URL, 'createObjectURL').mockImplementation(() => {
      throw new Error('no');
    });
    const { user } = await page((server) => {
      server.on(EXPORT, archive(archiveEnd()));
    });
    await press(user, 'Download the copy');
    await waitFor(() => {
      expect(alertText()).toContain('Your browser did not save the copy.');
    });
    expect(status()).toBe('');
  });

  it('saves nothing for somebody who has left', async () => {
    const { answer, send } = later();
    const { user, unmount } = await page((server) => {
      server.on(EXPORT, answer);
    });
    await press(user, 'Download the copy');
    unmount();
    send(archive(archiveEnd()));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(downloads.files).toEqual([]);
  });

  it('goes back to the part it was asked in when the password is not given', async () => {
    const { user } = await page((server) => {
      server.on(EXPORT, STEP_UP);
      server.on(DELETE, STEP_UP);
    });
    await press(user, 'Download the copy');
    await screen.findByLabelText('Current password');
    await press(user, 'Cancel');
    expect(document.activeElement).toBe(await heading('A copy of your data'));
    await press(user, START);
    await screen.findByLabelText('Current password');
    await press(user, 'Cancel');
    expect(document.activeElement).toBe(await heading(START));
  });

  it('deletes only after the password, the list and the typed name, and says so', async () => {
    const opened = await page((server) => {
      server.on(DELETE, STEP_UP, gone(ALL, { affected_tokens: [TOKEN] }), gone(ALL));
    });
    const { user, server } = opened;
    await press(user, START);
    await confirm(opened);
    expect(document.activeElement).toBe(await heading(ASK));
    expect(main()).toContain('This cannot be undone.');
    expect(main()).toContain('3 sessions');
    expect(main()).toContain('Backups of the operator');
    expect(main()).toContain('the login name alice is free at once');
    expect(main()).toContain('A last e-mail to alice@example.com confirms it.');
    expect(
      within(screen.getByRole('table', { name: 'These API tokens stop working' })).getByText(
        'carol',
      ),
    ).toBeTruthy();
    for (const wrong of ['', 'alic', 'Alice']) {
      const field = screen.getByLabelText(FIELD);
      await user.clear(field);
      if (wrong !== '') {
        await user.type(field, wrong);
      }
      await press(user, NOW);
      expect(screen.getByText('This is not the login name. Enter alice.')).toBeTruthy();
      expect(document.activeElement).toBe(field);
    }
    expect(server.seen.filter(({ operation }) => operation === DELETE)).toHaveLength(2);
    await user.clear(screen.getByLabelText(FIELD));
    await user.type(screen.getByLabelText(FIELD), ' alice ');
    expect(screen.queryByText('This is not the login name. Enter alice.')).toBeNull();
    await press(user, NOW);
    expect(document.activeElement).toBe(await heading('Your account is deleted'));
    expect(main()).toContain('You are signed out everywhere.');
    expect(main()).toContain('A last e-mail to alice@example.com should confirm it');
    expect(screen.getByRole('link', { name: 'To the start page' }).getAttribute('href')).toBe('/');
    expect(screen.queryByRole('link', { name: 'Back to the account' })).toBeNull();
  });

  it.each([
    ['the server sends none', ALL, { mail: false }],
    ['the account has no address', NOTHING, { mail: true }],
  ])('promises no mail when %s', async (_name, deleted, features) => {
    const opened = await page((server) => {
      server.on(DELETE, gone(deleted));
    }, features);
    await ask(opened);
    expect(main()).not.toContain('last e-mail');
    expect(screen.queryByRole('table')).toBeNull();
    await press(opened.user, NOW);
    await heading('Your account is deleted');
    expect(main()).not.toContain('last e-mail');
  });

  it('says that the account is deleted and a site may still be up', async () => {
    const opened = await page((server) => {
      server.on(DELETE, gone(ALL), problem(503, 'still-served'));
    });
    await ask(opened);
    await press(opened.user, NOW);
    expect(document.activeElement).toBe(await heading('Your account is deleted'));
    expect(main()).toContain('You are signed out everywhere.');
    expect(main()).toContain('one of yours may still be up');
    expect(main()).toContain('A last e-mail to alice@example.com should confirm it');
    expect(screen.getByRole('link', { name: 'To the start page' })).toBeTruthy();
  });

  it('gives the question up without deleting', async () => {
    const opened = await page((server) => {
      server.on(DELETE, gone());
    });
    await ask(opened);
    await press(opened.user, 'Cancel');
    expect(document.activeElement).toBe(await heading(START));
    expect(opened.server.seen.filter(({ operation }) => operation === DELETE)).toHaveLength(1);
  });

  it('shows the last admin the way out', async () => {
    const { user } = await page((server) => {
      server.on(DELETE, problem(409, 'last-admin'));
    });
    await press(user, START);
    expect(document.activeElement).toBe(await heading('Not possible yet: you are the last admin'));
    expect(main()).toContain('Nothing was deleted.');
    expect(screen.getByRole('link', { name: 'To the people' }).getAttribute('href')).toBe(
      '/admin/users',
    );
    await press(user, 'Back');
    expect(document.activeElement).toBe(await heading(START));
  });

  it('says that files are in the way, before the question and after it', async () => {
    const opened = await page((server) => {
      server.on(
        DELETE,
        problem(409, 'site-files-remain'),
        gone(),
        // Hosting was switched off while the question was open.
        problem(409, 'site-files-remain'),
      );
    });
    const title = 'Not possible yet: hosting is switched off';
    await press(opened.user, START);
    expect(document.activeElement).toBe(await heading(title));
    expect(main()).toContain('Nothing was deleted. Files of your sites are still on this server');
    expect(main()).toContain('Ask the operator of this server to switch hosting on again');
    await press(opened.user, 'Back');
    expect(document.activeElement).toBe(await heading(START));
    await ask(opened);
    await press(opened.user, NOW);
    expect(document.activeElement).toBe(await heading(title));
    i18n.setLocale('de');
    await heading('Das geht noch nicht: Das Hosten ist ausgeschaltet');
    expect(main()).toContain('Es wurde nichts gelöscht.');
  });

  it('asks for the password again when the confirmation has run out, and shows anew what goes', async () => {
    const opened = await page((server) => {
      server.on(DELETE, gone(), STEP_UP, gone({ ...NOTHING, passkeys: 1 }));
    });
    await ask(opened);
    await press(opened.user, NOW);
    await confirm(opened);
    await heading(ASK);
    expect(main()).toContain('1 passkey');
  });

  it('asks anew when the account is not what was confirmed any more', async () => {
    const opened = await page((server) => {
      server.on(
        DELETE,
        gone(),
        problem(412, 'precondition-failed'),
        gone({ ...NOTHING, passkeys: 1 }, { etag: '"alice-8"' }),
        gone(),
      );
    });
    await ask(opened);
    await press(opened.user, NOW);
    await waitFor(() => {
      expect(alertText()).toMatch(/^Nothing was deleted: the account has changed/);
    });
    expect(document.activeElement).toBe(await heading(ASK));
    expect(main()).toContain('1 passkey');
    // What was typed for the old question does not count for the new one.
    const field = screen.getByLabelText<HTMLInputElement>(FIELD);
    expect(field.value).toBe('');
    await opened.user.type(field, 'alice');
    await press(opened.user, NOW);
    await heading('Your account is deleted');
    expect(
      opened.server.seen.filter(({ operation }) => operation === DELETE).map(({ based }) => based),
    ).toEqual([undefined, '"alice-7"', undefined, '"alice-8"']);
  });

  it('says why it cannot ask anew', async () => {
    const opened = await page((server) => {
      server.on(DELETE, gone(), problem(412, 'precondition-failed'), 'lost');
    });
    await ask(opened);
    await press(opened.user, NOW);
    await waitFor(() => {
      expect(alertText()).toContain('The server does not answer.');
    });
    expect(document.activeElement).toBe(await heading(START));
  });

  it.each([
    ['lost' as const, 'The server does not answer.'],
    [problem(409, 'own-account'), 'The server refused the request.'],
  ])('says why nothing can be shown', async (answer, text) => {
    const { user } = await page((server) => {
      server.on(DELETE, answer);
    });
    await press(user, START);
    await waitFor(() => {
      expect(alertText()).toContain(text);
    });
  });

  it('says when the account may not do it', async () => {
    const { user } = await page((server) => {
      server.on(DELETE, problem(403, 'forbidden'));
    });
    await press(user, START);
    expect((await screen.findByText(/^The server refused the request/)).getAttribute('role')).toBe(
      'alert',
    );
  });

  it('leads to the sign-in when the session has ended', async () => {
    const { user, navigations } = await page((server) => {
      server.on(DELETE, problem(401, 'unauthenticated'));
    });
    await press(user, START);
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Fdata', { replace: true }]]);
    });
  });

  it('says after a lost answer that the account is still there, and goes on from there', async () => {
    const opened = await page((server) => {
      server.on(DELETE, gone(), 'lost', problem(401, 'unauthenticated'));
    });
    await ask(opened);
    await press(opened.user, NOW);
    await waitFor(() => {
      expect(alertText()).toBe(
        'The server did not answer, and the account is still there. Try again.',
      );
    });
    expect(document.activeElement).toBe(await heading(ASK));
    // The first one was done after all: the session is gone, and the page does not just ask for a sign-in.
    await press(opened.user, NOW);
    expect(document.activeElement).toBe(await heading('Your account is probably deleted'));
    expect(alertText()).toBe('');
    expect(opened.navigations).toEqual([]);
  });

  it('says after a lost answer that the account is probably gone, and how to be sure', async () => {
    const opened = await page((server) => {
      server.on(DELETE, gone(), 'lost');
    });
    await ask(opened);
    opened.server.on(SESSION, 'lost', signedOut());
    await press(opened.user, NOW);
    expect(document.activeElement).toBe(
      await heading('It is not certain whether your account is deleted'),
    );
    await press(opened.user, 'Look again');
    await heading('Your account is probably deleted');
    expect(main()).toContain('try to sign in as alice');
    expect(screen.getByRole('link', { name: 'To the sign-in' }).getAttribute('href')).toBe(
      '/login',
    );
  });

  it.each([
    ['is done', gone(), 'Your account is deleted'],
    [
      'leaves a site up',
      problem(503, 'still-served'),
      /^Your account is deleted\. The server could not take every site off/,
    ],
    ['is lost', problem(500, 'internal'), /^You left the page before the server answered/],
  ])('says it also to somebody who has left when the deletion %s', async (_name, answer, text) => {
    const waiting = later();
    const opened = await page((server) => {
      server.on(DELETE, gone(), waiting.answer);
    });
    await ask(opened);
    const said = [vi.spyOn(toast, 'ok'), vi.spyOn(toast, 'warn')];
    await press(opened.user, NOW);
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Cancel' }).disabled).toBe(true);
    opened.unmount();
    waiting.send(answer);
    await waitFor(() => {
      expect(said.flatMap((spy) => spy.mock.calls.map(([message]) => message))).toEqual([
        typeof text === 'string' ? text : expect.stringMatching(text),
      ]);
    });
  });
});
