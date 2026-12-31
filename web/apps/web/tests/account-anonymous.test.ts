import { Blob as NodeBlob, File as NodeFile } from 'node:buffer';
import { toast } from '@mozra-the-great/kern';
import { fireEvent, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Refusal } from '../src/account/anonymous/key.ts';
import { refusalText, stateText } from '../src/account/anonymous/texts.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  json,
  later,
  problem,
  signedOut,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { open, press, type Opened } from './account-page.ts';
import { must } from './app-helpers.ts';

// The page for sites without an account (#54): what somebody sees and hears, where the focus is, and what the server gets.

const HOSTING = 'GET /anonymous-hosting';
const MAKE = 'POST /anonymous-sites';
const SITE = 'GET /anonymous-site';
const START = 'POST /anonymous-site/versions';
const FILES = '/anonymous-site/versions/v1/files';
const PUBLISH = 'POST /anonymous-site/versions/v1/publish';
const DROP = 'DELETE /anonymous-site/versions/v1';
const DELETE = 'DELETE /anonymous-site';
const END = 'PUT /anonymous-site/lifetime';
const DOWN = 'POST /anonymous-site/take-down';
const UP = 'POST /anonymous-site/put-up';
const GET_TEXT = 'GET /anonymous-site/text';
const PUT_TEXT = 'PUT /anonymous-site/text';

const KEY = 'ab'.repeat(32);
const ADDRESS = 'k7f3q9.example.org';
const ENDS = '2027-01-30T10:00:00Z';

const hosting = (more: object = {}): Response =>
  json({
    available: true,
    zones: [{ domain: 'example.org', site_base: 'example.org' }],
    default_lifetime: '7d',
    max_days: 30,
    site_limits: { bytes: 1_000_000, files: 5, folders: 5 },
    texts: { files: 50, file_bytes: 1, bytes: 1 },
    entry_bytes: 4096,
    ...more,
  });
const VERSION = { id: 'v1', state: 'draft', usage: { bytes: 0, files: 0, folders: 0 } };
const document_ = (meta: object = {}): object => ({
  visibility: 'internal',
  meta: { address: ADDRESS, state: 'draft', etag: '"1"', ...meta },
});
const ONLINE = { state: 'published', expires_at: ENDS };
const TEXT = { ...ONLINE, text: { title: 'Notes', files: 1 } };
const site = (meta: object = {}): Response => json(document_(meta));
const written = (meta: object = {}, more: object = {}): Response =>
  json({ result: 'updated', dry_run: false, diff: [], resource: document_(meta), ...more });
const made = (): Response => written({}, { result: 'created', key: KEY });
const stored = (): Response => json({ result: 'created', file: {}, usage: {} }, 201);
const text = (content = 'one', etag = '"t1"'): Response =>
  json({
    title: 'Notes',
    files: [{ name: 'notes.md', language: null, content }],
    meta: { address: ADDRESS, etag, pictures_shown: false },
  });

const file = (path: string, content = 'x'): File =>
  Object.assign(new NodeFile([content], String(path.split('/').at(-1))), {
    webkitRelativePath: path,
  }) as unknown as File;
const GARDEN = [file('garden/index.html', '<h1>Hi</h1>'), file('garden/css/a b.css')];
const CSS = `PUT ${FILES}/css/a%20b.css`;
const INDEX = `PUT ${FILES}/index.html`;

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const button = (name: string): HTMLElement => screen.getByRole('button', { name });
const said = (role: 'status' | 'alert'): string =>
  must(document.querySelector(`main .k-status-message[role="${role}"]`)).textContent.trim();

async function pick(files: readonly File[]): Promise<void> {
  const input = must(document.querySelector<HTMLInputElement>('[data-folder]'));
  Object.defineProperty(input, 'files', { configurable: true, value: files });
  await fireEvent.change(input);
}

/** A server on which everything works. */
function start(prepare: (server: FakeServer) => void = () => undefined): Opened {
  return open('anonymous', (server) => {
    server.on('GET /auth/session', signedOut());
    server.on(HOSTING, hosting());
    server.on(MAKE, made());
    server.on(SITE, site());
    server.on(START, written({ version: VERSION }));
    server.on(INDEX, stored());
    server.on(CSS, stored());
    server.on(PUBLISH, written(ONLINE));
    server.on(DROP, written());
    prepare(server);
  });
}
const writes = ({ server }: Opened): readonly string[] =>
  server.operations().filter((name) => !name.startsWith('GET'));

/** The page of a site that somebody has the key of. */
async function withKey(
  meta: object,
  prepare: (server: FakeServer) => void = () => undefined,
): Promise<Opened> {
  const opened = start((server) => {
    server.on(SITE, site(meta));
    prepare(server);
  });
  await opened.user.type(await screen.findByLabelText('Key'), KEY);
  await press(opened.user, 'Open');
  await heading(`Your site ${ADDRESS}`);
  return opened;
}

beforeEach(() => {
  i18n.setLocale('en');
  vi.stubGlobal('Blob', NodeBlob);
});

afterEach(() => {
  toast.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('what is possible', () => {
  it('says the limits, and offers the login', async () => {
    start();
    expect(screen.getByText('Looking at what is possible here')).toBeDefined();
    await screen.findByText('It is deleted after 30 days at the latest.');
    expect(screen.getByText('It can have 1 MB and 5 files.')).toBeDefined();
    expect(screen.getByRole<HTMLAnchorElement>('link', { name: 'Log in' }).pathname).toBe('/login');
    // One zone is no choice.
    expect(screen.queryByLabelText('Domain')).toBeNull();
    const choice = screen.getByLabelText<HTMLSelectElement>('How long it is there');
    expect([...choice.options].map(({ text: one }) => one)).toEqual([
      '1 hour',
      '1 day',
      '7 days',
      '30 days',
    ]);
    expect(choice.value).toBe('7d');
  });

  it('offers what is not too long, and the longest in place of a default that is', async () => {
    start((server) => {
      server.on(HOSTING, hosting({ max_days: 7, default_lifetime: 'permanent' }));
    });
    const choice = await screen.findByLabelText<HTMLSelectElement>('How long it is there');
    expect([...choice.options].map(({ value }) => value)).toEqual(['1h', '1d', '7d']);
    expect(choice.value).toBe('7d');
  });

  it.each([{ available: false, zones: [] }, { zones: [] }])(
    'says plainly that it is not, and still opens a site with its key: %j',
    async (more) => {
      start((server) => {
        server.on(HOSTING, hosting(more));
      });
      await screen.findByText(/^You cannot upload anything here without an account/);
      expect(screen.getByText(/^It is not switched on/)).toBeDefined();
      expect(screen.getByText(/^It works only from the network of the server/)).toBeDefined();
      expect(screen.queryByRole('heading', { name: 'New site' })).toBeNull();
      expect(screen.getByLabelText('Key')).toBeDefined();
      expect(screen.getByRole('link', { name: 'Log in' })).toBeDefined();
    },
  );

  it.each<Response | 'lost'>([
    'lost',
    json([]),
    hosting({ max_days: '30' }),
    hosting({ site_limits: null }),
    hosting({ zones: [{}] }),
  ])('can be asked again without an answer: case %#', async (answer) => {
    const { user } = start((server) => {
      server.on(HOSTING, answer, hosting());
    });
    await user.click(await screen.findByRole('button', { name: /again/i }));
    await heading('New site');
  });
});

describe('a new site', () => {
  it('gets the files one by one, and shows its key once', async () => {
    const opened = start();
    const { user, server } = opened;
    await user.selectOptions(await screen.findByLabelText('How long it is there'), '1d');
    await pick(GARDEN);
    const title = await heading(`Your site ${ADDRESS}`);
    await waitFor(() => {
      expect(said('status')).toBe('It is online.');
    });
    expect(document.activeElement).toBe(title);
    expect(writes(opened)).toEqual([MAKE, START, INDEX, CSS, PUBLISH]);
    const [create, ...rest] = server.seen.filter(({ operation }) => operation !== HOSTING);
    expect(create?.authorization).toBeUndefined();
    expect(
      rest
        .filter(({ operation }) => operation.includes('anonymous-site/') || operation === SITE)
        .map(({ authorization }) => authorization),
    ).toEqual(Array.from({ length: 5 }, () => `SiteKey ${KEY}`));
    expect(
      JSON.parse(String(server.seen.find(({ operation }) => operation === MAKE)?.body)),
    ).toEqual({
      zone: 'example.org',
    });
    expect(server.seen.find(({ operation }) => operation === INDEX)?.body).toBe('<h1>Hi</h1>');
    expect(
      JSON.parse(String(server.seen.find(({ operation }) => operation === PUBLISH)?.body)),
    ).toEqual({ lifetime: '1d' });
    // In no address.
    expect(server.seen.map(({ url }) => url).join()).not.toContain(KEY);
    expect(screen.getByRole<HTMLAnchorElement>('link', { name: ADDRESS }).href).toBe(
      `http://${ADDRESS}/`,
    );
    expect(screen.getByText(/^It is online until Jan 30, 2027, \d+:00/)).toBeDefined();

    expect(screen.getByText(KEY)).toBeDefined();
    expect(screen.getByText(/There is no replacement/)).toBeDefined();
    const copied = vi.spyOn(window.navigator.clipboard, 'writeText').mockResolvedValue();
    await press(user, 'Copy the key');
    expect(copied).toHaveBeenCalledWith(KEY);
    // While nobody has said that they have it, the browser asks before it closes the tab.
    const leaving = (): boolean =>
      window.dispatchEvent(new Event('beforeunload', { cancelable: true }));
    expect(leaving()).toBe(false);
    expect(screen.queryByRole('button', { name: 'Close and forget the key' })).toBeNull();
    await press(user, 'I have kept it');
    expect(leaving()).toBe(true);
    expect(document.documentElement.outerHTML).not.toContain(KEY);
    await waitFor(() => {
      expect(document.activeElement).toBe(title);
    });
    await press(user, 'Close and forget the key');
    await heading('New site');
    expect(document.activeElement?.textContent).toBe('Upload without an account');
    expect(
      JSON.stringify([Object.entries(localStorage), Object.entries(sessionStorage)]),
    ).not.toContain(KEY);
  });

  it('is made in the chosen domain', async () => {
    const { user, server } = start((fake) => {
      fake.on(HOSTING, hosting({ zones: [{ domain: 'example.org' }, { domain: 'example.net' }] }));
    });
    await user.selectOptions(await screen.findByLabelText('Domain'), 'example.net');
    await pick(GARDEN);
    await heading(`Your site ${ADDRESS}`);
    expect(server.seen.find(({ operation }) => operation === MAKE)?.body).toBe(
      '{"zone":"example.net"}',
    );
  });

  it('takes what was dropped', async () => {
    const opened = start();
    await heading('New site');
    const entry = {
      fullPath: '/index.html',
      isFile: true,
      file: (resolve: (one: File) => void) => {
        resolve(file('index.html'));
      },
    };
    await fireEvent.drop(must(document.querySelector('.pick > *')), {
      dataTransfer: { files: [], items: [{ webkitGetAsEntry: () => entry }] },
    });
    await waitFor(() => {
      expect(writes(opened)).toEqual([MAKE, START, INDEX, PUBLISH]);
    });
  });

  it('is not made for files that are none', async () => {
    const opened = start();
    await heading('New site');
    await pick([file('garden/a.html')]);
    await waitFor(() => {
      expect(said('alert')).toMatch(/^There is no index\.html at the top/);
    });
    expect(writes(opened)).toEqual([]);
  });

  it.each([
    [problem(409, 'limit-reached'), /^There are as many sites without an account/],
    [problem(403, 'forbidden'), /^The server does not allow this at the moment/],
    [problem(409, 'hosting-not-configured'), /^This server hosts no sites/],
    [problem(429, 'too-many-requests', { 'retry-after': '7' }), /7 seconds/],
    // Without a key it is a site of nobody.
    [written(), /^The server does not answer/],
  ])('says why there is none: case %#', async (answer, why) => {
    start((server) => {
      server.on(MAKE, answer);
    });
    await heading('New site');
    await pick(GARDEN);
    await waitFor(() => {
      expect(said('alert')).toMatch(why);
    });
    await pick([]);
    expect(said('alert')).toMatch(why);
  });

  it('is taken back when nobody is there to see its key', async () => {
    const answer = later();
    const opened = start((server) => {
      server.on(MAKE, answer.answer);
      server.on(DELETE, json({ result: 'deleted' }));
    });
    await heading('New site');
    await pick(GARDEN);
    await waitFor(() => {
      expect(writes(opened)).toEqual([MAKE]);
    });
    opened.unmount();
    answer.send(made());
    await waitFor(() => {
      expect(writes(opened)).toEqual([MAKE, DELETE]);
    });
  });
});

describe('an upload that is not finished', () => {
  /** Uploads to a site that is made for it. */
  async function halted(prepare: (server: FakeServer) => void): Promise<Opened> {
    const opened = start(prepare);
    await heading('New site');
    await pick(GARDEN);
    await heading(`Your site ${ADDRESS}`);
    return opened;
  }

  it('goes on where it was', async () => {
    const opened = await halted((server) => {
      server.on(CSS, problem(429, 'too-many-requests', { 'retry-after': '7' }), 'lost', stored());
    });
    expect(said('alert')).toMatch(/7 seconds/);
    expect(screen.getByText(/^Nothing of it is online yet/)).toBeDefined();
    await press(opened.user, 'Go on with the upload');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^The server does not answer/);
    });
    await press(opened.user, 'Go on with the upload');
    await waitFor(() => {
      expect(said('status')).toBe('It is online.');
    });
    expect(writes(opened)).toEqual([MAKE, START, INDEX, CSS, CSS, CSS, PUBLISH]);
    expect(screen.queryByRole('button', { name: 'Go on with the upload' })).toBeNull();
  });

  it.each([
    [CSS, problem(404, 'not-found')],
    [CSS, problem(409, 'conflict')],
    [PUBLISH, problem(404, 'not-found')],
    [PUBLISH, problem(409, 'conflict')],
  ])('begins again when its version is gone: %s, case %#', async (where, answer) => {
    const opened = await halted((server) => {
      server.on(where, answer, where === CSS ? stored() : written(ONLINE));
    });
    expect(said('alert')).toMatch(/^The site is not as this page thought/);
    const before = writes(opened).length;
    await press(opened.user, 'Go on with the upload');
    await waitFor(() => {
      expect(said('status')).toBe('It is online.');
    });
    expect(writes(opened).slice(before)).toEqual([START, INDEX, CSS, PUBLISH]);
  });

  it.each([
    [CSS, problem(400, 'bad-request'), /^The server does not take css\/a b\.css/],
    [CSS, problem(409, 'limit-reached'), /^There is no room for it/],
    [PUBLISH, problem(409, 'limit-reached'), /^There is no room for it/],
  ])('needs other files: case %#', async (where, answer, why) => {
    const { user } = await halted((server) => {
      server.on(where, answer);
    });
    expect(said('alert')).toMatch(why);
    expect(screen.queryByRole('button', { name: 'Go on with the upload' })).toBeNull();
    await press(user, 'Choose files');
    expect(document.activeElement).toBe(await heading(`Files for ${ADDRESS}`));
    expect(screen.getByLabelText('How long it is there')).toBeDefined();
  });

  it('names the file that the browser cannot read', async () => {
    const gone = file('garden/index.html');
    vi.spyOn(gone, 'arrayBuffer').mockRejectedValue(new Error('gone'));
    start();
    await heading('New site');
    await pick([gone]);
    await waitFor(() => {
      expect(said('alert')).toMatch(/^The browser cannot read index\.html/);
    });
  });

  it('drops what another upload has left behind', async () => {
    const opened = await halted((server) => {
      server.on(SITE, site({ version: { ...VERSION } }));
    });
    expect(writes(opened)).toEqual([MAKE, DROP, START, INDEX, CSS, PUBLISH]);
  });

  it.each([
    [problem(403, 'forbidden'), /^The server does not allow this at the moment/],
    [written(), /^The site is not as this page thought/],
  ])('says why it cannot begin: case %#', async (answer, why) => {
    await halted((server) => {
      server.on(START, answer);
    });
    expect(said('alert')).toMatch(why);
    expect(button('Go on with the upload')).toBeDefined();
  });

  it('looks whether it was published when the answer is lost', async () => {
    await halted((server) => {
      server.on(PUBLISH, 'lost');
      server.on(SITE, site(), site(ONLINE));
    });
    expect(said('status')).toBe('It is online.');
  });

  it('is not online while its version waits', async () => {
    const opened = await halted((server) => {
      server.on(PUBLISH, 'lost', written(ONLINE));
      server.on(SITE, site(), site({ ...ONLINE, version: VERSION }));
    });
    expect(said('alert')).toMatch(/^The server does not answer/);
    await press(opened.user, 'Go on with the upload');
    await waitFor(() => {
      expect(said('status')).toBe('It is online.');
    });
    expect(writes(opened)).toEqual([MAKE, START, INDEX, CSS, PUBLISH, PUBLISH]);
  });

  it('is cancelled, and nothing of it stays', async () => {
    const answer = later();
    const opened = start((server) => {
      server.on(CSS, answer.answer);
    });
    await heading('New site');
    await pick(GARDEN);
    const title = await heading(`Upload to ${ADDRESS}`);
    expect(document.activeElement).toBe(title);
    await waitFor(() => {
      expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('0.5');
    });
    expect(said('status')).toBe('Sending the files');
    // The key is there from the beginning.
    expect(screen.getByText(KEY)).toBeDefined();
    await press(opened.user, 'Cancel');
    answer.send(problem(503, 'storage-unavailable'));
    await waitFor(() => {
      expect(said('status')).toBe('Cancelled. Nothing of it is online.');
    });
    expect(writes(opened)).toEqual([MAKE, START, INDEX, CSS, DROP]);
    expect(screen.queryByRole('button', { name: 'Go on with the upload' })).toBeNull();
  });

  it('is cancelled before it has a version', async () => {
    const answer = later();
    const opened = start((server) => {
      server.on(START, answer.answer);
    });
    await heading('New site');
    await pick(GARDEN);
    await heading(`Upload to ${ADDRESS}`);
    await press(opened.user, 'Cancel');
    answer.send(problem(503, 'storage-unavailable'));
    await waitFor(() => {
      expect(said('status')).toBe('Cancelled. Nothing of it is online.');
    });
    expect(writes(opened)).toEqual([MAKE, START]);
  });

  it('says that it is being put online, and ends with the page', async () => {
    const answer = later();
    const opened = start((server) => {
      server.on(PUBLISH, answer.answer);
    });
    await heading('New site');
    await pick(GARDEN);
    await waitFor(() => {
      expect(said('status')).toBe('Putting it online');
    });
    expect(screen.queryByRole('button', { name: 'Cancel' })).toBeNull();
    await waitFor(() => {
      expect(writes(opened)).toContain(PUBLISH);
    });
    opened.unmount();
    answer.send(problem(403, 'forbidden'));
    await answer.answer;
    expect(writes(opened)).toEqual([MAKE, START, INDEX, CSS, PUBLISH]);
  });

  it('ends when the key opens nothing any more', async () => {
    const opened = start((server) => {
      server.on(CSS, problem(429, 'too-many-requests'), problem(401, 'unauthenticated'));
    });
    await heading('New site');
    await pick(GARDEN);
    await press(
      opened.user,
      await screen
        .findByRole('button', { name: 'Go on with the upload' })
        .then(() => 'Go on with the upload'),
    );
    await heading('New site');
    expect(said('alert')).toMatch(/^This key opens no site/);
  });
});

describe('a site with its key', () => {
  it('wants a key, and says when it opens nothing', async () => {
    const { user, server } = start((fake) => {
      fake.on(SITE, problem(401, 'unauthenticated'), problem(403, 'forbidden'), site(ONLINE));
    });
    const field = await screen.findByLabelText<HTMLInputElement>('Key');
    expect(field.autocomplete).toBe('off');
    await user.type(field, `${KEY}a`);
    await press(user, 'Open');
    expect(screen.getByText(/^This is no key/)).toBeDefined();
    expect(document.activeElement).toBe(field);
    expect(server.operations()).toEqual([]);
    await user.type(field, '{Backspace} ');
    expect(screen.queryByText(/^This is no key/)).toBeNull();
    await press(user, 'Open');
    await screen.findByText(/^This key opens no site/);
    await waitFor(() => {
      expect(document.activeElement).toBe(field);
    });
    await press(user, 'Open');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^The server does not allow this/);
    });
    await press(user, 'Open');
    await heading(`Your site ${ADDRESS}`);
    // Whoever has it needs no copy, and the page does not repeat it.
    expect(document.documentElement.outerHTML).not.toContain(KEY);
    await press(user, 'Close and forget the key');
    expect(screen.getByLabelText<HTMLInputElement>('Key').value).toBe('');
  });

  it('gets a new version, and keeps its end', async () => {
    const opened = await withKey(ONLINE);
    await press(opened.user, 'Upload a new version');
    expect(screen.queryByLabelText('How long it is there')).toBeNull();
    await pick([file('garden/a.html')]);
    await waitFor(() => {
      expect(said('alert')).toMatch(/^There is no index\.html/);
    });
    await press(opened.user, 'Back');
    expect(said('alert')).toBe('');
    await press(opened.user, 'Upload a new version');
    await fireEvent.drop(must(document.querySelector('.pick > *')), {
      dataTransfer: {
        files: [],
        items: [
          {
            webkitGetAsEntry: () => ({
              fullPath: '/index.html',
              isFile: true,
              file: (resolve: (one: File) => void) => {
                resolve(file('index.html'));
              },
            }),
          },
        ],
      },
    });
    await waitFor(() => {
      expect(said('status')).toBe('It is online.');
    });
    expect(writes(opened)).toEqual([START, INDEX, PUBLISH]);
    expect(opened.server.seen.at(-1)?.body).toBe('{"lifetime":null}');
  });

  it('gets another end', async () => {
    const { user, server } = await withKey(ONLINE, (fake) => {
      fake.on(
        END,
        wrongFields({ lifetime: 'invalid_value' }),
        written({ ...ONLINE, expires_at: '2027-01-01T10:00:00Z' }),
      );
    });
    await press(user, 'Change the end');
    await user.selectOptions(screen.getByLabelText('How long it is there'), '30d');
    await press(user, 'Change the end');
    await waitFor(() => {
      expect(said('alert')).toBe(
        'The site would last too long. It can be there for 30 days from when it was first online.',
      );
    });
    await user.selectOptions(screen.getByLabelText('How long it is there'), '1h');
    await press(user, 'Change the end');
    await waitFor(() => {
      expect(said('status')).toBe('The site has its new end.');
    });
    expect(screen.getByText(/^It is online until Jan 1, 2027/)).toBeDefined();
    expect(server.seen.at(-1)?.body).toBe('{"lifetime":"1h"}');
  });

  it('is taken offline and put online', async () => {
    const { user } = await withKey(ONLINE, (server) => {
      server.on(DOWN, written({ ...ONLINE, state: 'unpublished' }));
      server.on(UP, problem(409, 'conflict'), 'lost', written(ONLINE));
      server.on(
        SITE,
        site(ONLINE),
        site({ ...ONLINE, state: 'unpublished' }),
        problem(500, 'internal'),
      );
    });
    await press(user, 'Take offline');
    await waitFor(() => {
      expect(said('status')).toBe('The site is offline.');
    });
    expect(screen.queryByRole('link', { name: ADDRESS })).toBeNull();
    expect(screen.getByText(/^It is offline\. It is deleted soon after Jan 30/)).toBeDefined();
    await press(user, 'Put online');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^The site is not as this page thought/);
    });
    await press(user, 'Put online');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^The server does not answer/);
    });
    await press(user, 'Put online');
    await waitFor(() => {
      expect(said('status')).toBe('The site is online again.');
    });
  });

  it.each<readonly [string, readonly (Response | 'lost')[], Response]>([
    ['with an answer', [json({ result: 'deleted' })], site(ONLINE)],
    ['without one', ['lost'], problem(401, 'unauthenticated')],
  ])('is deleted after a question, %s', async (_what, answers, now) => {
    const { user } = await withKey(ONLINE, (server) => {
      server.on(DELETE, ...answers);
      server.on(SITE, site(ONLINE), now);
    });
    await press(user, 'Delete the site');
    expect(document.activeElement).toBe(await heading(`Delete ${ADDRESS}?`));
    await press(user, 'Back');
    await heading(`Your site ${ADDRESS}`);
    await press(user, 'Delete the site');
    await press(user, 'Delete the site');
    await heading('New site');
    expect(said('status')).toBe('The site is deleted.');
    expect(document.activeElement?.textContent).toBe('Upload without an account');
  });

  it('is still there when the server says so', async () => {
    const { user } = await withKey(ONLINE, (server) => {
      server.on(DELETE, 'lost', problem(403, 'forbidden'));
    });
    await press(user, 'Delete the site');
    await press(user, 'Delete the site');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^The server does not answer/);
    });
    await press(user, 'Delete the site');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^The server does not allow this/);
    });
  });

  it('says what a moderator did', async () => {
    await withKey({ ...ONLINE, blocked_since: ENDS });
    expect(screen.getByText(/^A moderator took this site down/)).toBeDefined();
    expect(screen.queryByRole('link', { name: ADDRESS })).toBeNull();
  });

  it('is left when the visitor goes, whatever the answer is', async () => {
    const answer = later();
    const { user, unmount, server } = await withKey(ONLINE, (fake) => {
      fake.on(DOWN, answer.answer);
    });
    await press(user, 'Take offline');
    unmount();
    answer.send(problem(409, 'conflict'));
    await answer.answer;
    expect(server.operations().at(-1)).toBe(DOWN);
  });
});

describe('a text', () => {
  const content = (): HTMLTextAreaElement => screen.getByLabelText<HTMLTextAreaElement>('Content');

  it('is written and changed with the key', async () => {
    const { user, server } = start((fake) => {
      fake.on(PUT_TEXT, written(TEXT), written(TEXT));
      fake.on(GET_TEXT, text());
      fake.on(SITE, site(TEXT), site({ ...TEXT, state: 'unpublished' }));
    });
    await user.click(await screen.findByRole('radio', { name: 'Text' }));
    await user.type(content(), 'Hello');
    await press(user, 'Publish');
    await heading(`Your site ${ADDRESS}`);
    expect(said('status')).toBe('It is online.');
    expect(screen.getByText(KEY)).toBeDefined();
    const first = must(server.seen.find(({ operation }) => operation === PUT_TEXT));
    expect(new URL(first.url).search).toBe('?lifetime=7d');
    expect(first.based).toBeUndefined();
    expect(first.authorization).toBe(`SiteKey ${KEY}`);
    expect(JSON.parse(first.body)).toEqual({
      title: '',
      files: [{ name: 'text.md', language: null, content: 'Hello' }],
    });
    expect(screen.queryByRole('button', { name: 'Upload a new version' })).toBeNull();

    await press(user, 'Change the text');
    expect(document.activeElement).toBe(await heading(`Text for ${ADDRESS}`));
    expect(content().value).toBe('one');
    await user.type(content(), '!');
    await press(user, 'Publish');
    await waitFor(() => {
      expect(said('status')).toBe('The text is saved. The site is still offline.');
    });
    const second = must(server.seen.findLast(({ operation }) => operation === PUT_TEXT));
    expect(new URL(second.url).search).toBe('');
    expect(second.based).toBe('"t1"');
  });

  it('stays in the form when the server does not take it', async () => {
    const { user, server } = start((fake) => {
      fake.on(
        PUT_TEXT,
        wrongFields({ 'files/0/name': 'invalid_value' }),
        wrongFields({ files: 'too_many' }),
        wrongFields({ other: 'x' }),
        problem(409, 'limit-reached'),
        problem(403, 'forbidden'),
        written(ONLINE),
      );
    });
    await user.click(await screen.findByRole('radio', { name: 'Text' }));
    await user.clear(screen.getByLabelText('File name'));
    await press(user, 'Publish');
    expect(screen.getByText('Enter a file name.')).toBeDefined();
    expect(server.operations()).toEqual([]);
    await user.type(screen.getByLabelText('File name'), 'a/b');
    await user.type(content(), 'Hello');
    await press(user, 'Publish');
    await heading(`Text for ${ADDRESS}`);
    expect(screen.getByText(/^A file cannot have this name/)).toBeDefined();
    expect(content().value).toBe('Hello');
    for (const why of [
      /^There are too many files/,
      /^The server refused the request/,
      /^There is no room for it/,
      /^The server does not allow this/,
    ]) {
      await press(user, 'Publish');
      await waitFor(() => {
        expect(said('alert')).toMatch(why);
      });
    }
    await press(user, 'Publish');
    await heading(`Your site ${ADDRESS}`);
    // The site was made once.
    expect(server.operations().filter((name) => name === MAKE)).toHaveLength(1);
  });

  it.each([
    [wrongFields({ files: 'too_many' }), /^There are too many files/],
    [wrongFields({ other: 'x' }), /^The server refused the request/],
  ])('says what is no matter of one field right away: case %#', async (answer, why) => {
    const { user } = start((server) => {
      server.on(PUT_TEXT, answer);
    });
    await user.click(await screen.findByRole('radio', { name: 'Text' }));
    await press(user, 'Publish');
    await heading(`Text for ${ADDRESS}`);
    expect(said('alert')).toMatch(why);
  });

  it('is not made when there is no site', async () => {
    const { user, server } = start((fake) => {
      fake.on(MAKE, problem(409, 'limit-reached'));
    });
    await user.click(await screen.findByRole('radio', { name: 'Text' }));
    await press(user, 'Publish');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^There are as many sites/);
    });
    expect(server.operations()).not.toContain(PUT_TEXT);
  });

  it('is looked for when the answer is lost', async () => {
    const { user } = start((server) => {
      server.on(PUT_TEXT, 'lost');
      server.on(
        GET_TEXT,
        json({
          title: '',
          files: [{ name: 'text.md', language: null, content: 'Hello' }],
          meta: { address: ADDRESS, etag: '"t1"' },
        }),
      );
      server.on(SITE, site(TEXT));
    });
    await user.click(await screen.findByRole('radio', { name: 'Text' }));
    await user.type(content(), 'Hello');
    await press(user, 'Publish');
    await heading(`Your site ${ADDRESS}`);
    expect(said('status')).toBe('It is online.');
  });

  it('is not written over one that is newer', async () => {
    const { user } = await withKey(TEXT, (server) => {
      server.on(GET_TEXT, text(), text('theirs', '"t2"'), 'lost');
      server.on(PUT_TEXT, problem(412, 'precondition-failed'));
    });
    await press(user, 'Change the text');
    await heading(`Text for ${ADDRESS}`);
    await press(user, 'Publish');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^Not saved: somebody else has changed the text/);
    });
    expect(content().value).toBe('one');
    await press(user, 'Load the current version');
    await waitFor(() => {
      expect(content().value).toBe('theirs');
    });
    expect(screen.queryByRole('button', { name: 'Load the current version' })).toBeNull();
    await press(user, 'Back');
    await press(user, 'Change the text');
    await waitFor(() => {
      expect(said('alert')).toMatch(/^The server does not answer/);
    });
    await heading(`Your site ${ADDRESS}`);
  });

  it('is written to a site that has nothing yet', async () => {
    const { user, server } = await withKey({}, (fake) => {
      fake.on(PUT_TEXT, problem(401, 'unauthenticated'));
    });
    await press(user, 'Write a text');
    await user.selectOptions(await screen.findByLabelText('How long it is there'), '1h');
    await press(user, 'Publish');
    await heading('New site');
    expect(said('alert')).toMatch(/^This key opens no site/);
    expect(server.operations()).not.toContain(GET_TEXT);
  });
});

describe('what the page says', () => {
  it.each<readonly [Refusal, RegExp]>([
    [{ kind: 'step-up-needed' }, /^The server refused the request/],
    [{ kind: 'refused' }, /^The server refused the request/],
    [{ kind: 'gone' }, /^The site is not as this page thought/],
    [{ kind: 'changed' }, /^The site is not as this page thought/],
  ])('about %j', (refusal, why) => {
    expect(refusalText(refusal, 1)()).toMatch(why);
  });

  it('about a site that is over, or without an end', () => {
    const one = { address: ADDRESS, blocked: false, text: false, version: undefined };
    expect(stateText({ ...one, state: 'expired', ends: new Date(ENDS) })).toMatch(
      /^Its time was over on Jan 30, 2027/,
    );
    expect(stateText({ ...one, state: 'published', ends: undefined })).toBe('It is online until .');
  });
});
