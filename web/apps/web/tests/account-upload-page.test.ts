import { Blob as NodeBlob, File as NodeFile } from 'node:buffer';
import { fireEvent, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Bundle } from '../src/account/upload/bundle.ts';
import { LOOK_AGAIN_MS, LOOKS } from '../src/account/upload/site-upload.svelte.ts';
import type { BundleRunner } from '../src/account/upload/runner.ts';
import { i18n } from '../src/i18n/index.ts';
import { json, later, problem, signedIn, signedOut, type FakeServer } from './account-helpers.ts';
import { open, press, type Opened } from './account-page.ts';
import { must } from './app-helpers.ts';
import { carryTo, MOST, site, stored, version, written } from './upload-helpers.ts';

// The page of the upload to an own site (#52): what somebody sees and hears, and where the focus is.

const run = vi.hoisted(() => vi.fn<BundleRunner['run']>());
const terminate = vi.hoisted(() => vi.fn<() => void>());
vi.mock('../src/account/upload/runner.ts', () => ({
  createBundleRunner: () => ({ run, terminate }),
}));

const SITE = 'GET /sites/example.org/garden';
const SEND = 'POST /sites/example.org/garden/archive';
const PUBLISH = 'POST /sites/example.org/garden/versions/v1/publish';
const DROP = 'DELETE /sites/example.org/garden/versions/v1';
const HOSTING = 'GET /hosting';
const OTHER = { id: 2, name: 'shop', address: 'shop.example.org' };

const file = (name: string, path = ''): File =>
  Object.assign(new NodeFile(['x'], name), { webkitRelativePath: path }) as unknown as File;
const packed: Bundle = { kind: 'packed', archive: new NodeBlob(['packed']) as Blob };

let opened: Opened;

function start(prepare: (server: FakeServer) => void = () => undefined): Opened {
  opened = open('upload', (server) => {
    server.on('GET /auth/session', signedIn());
    server.on(HOSTING, json({ enabled: true, site_limits: MOST, archives: { ratio: 70 } }));
    server.on('GET /sites', json({ sites: [site()] }));
    server.on(SITE, json(site()));
    server.on(SEND, stored());
    prepare(server);
  });
  carryTo(() => opened.server);
  return opened;
}

const heading = (name: string): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
/** The site was read, and files can be chosen. */
const ready = (): Promise<HTMLElement> => screen.findByRole('button', { name: 'Choose a folder' });
const isDisabled = (control: HTMLElement): boolean => control.matches(':disabled');
const status = (): string =>
  must(document.querySelector('.upload > [role="status"]')).textContent.trim();
const alert = (): string =>
  must(document.querySelector('.upload > [role="alert"]')).textContent.trim();
const CHOOSE = 'New version for garden.example.org';
const WAITING = 'New version of garden.example.org, not published yet';

/** What the dialog of the browser gives after the button was pressed. */
async function pick(selector: string, files: readonly File[]): Promise<void> {
  const input = must(document.querySelector<HTMLInputElement>(selector));
  Object.defineProperty(input, 'files', { configurable: true, value: files });
  await fireEvent.change(input);
}
const pickFolder = (): Promise<void> =>
  pick('[data-folder]', [file('index.html', 'garden/index.html')]);

const dropped = (...names: readonly string[]): object => ({
  dataTransfer: {
    files: names.map((name) => file(name)),
    items: names.map((name) => ({
      webkitGetAsEntry: () => ({
        fullPath: `/${name}`,
        isFile: true,
        file: (resolve: (one: File) => void) => {
          resolve(file(name));
        },
      }),
    })),
  },
});

beforeEach(() => {
  i18n.setLocale('en');
  run.mockReset().mockResolvedValue(packed);
  terminate.mockReset();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('the page', () => {
  it('uploads a folder, says what was left out, and publishes it', async () => {
    const { server, user } = start((fake) => {
      fake.on(SEND, stored(2, ['.DS_Store', 'Thumbs.db']));
      fake.on(PUBLISH, written());
    });
    await ready();
    // The page was opened, nobody has done anything: the focus is not moved.
    expect(document.activeElement).toBe(document.body);
    expect(screen.getByText(/Up to 1 MB and 5 files/)).toBeDefined();
    expect(screen.queryByRole('combobox')).toBeNull();
    const dialog = vi
      .spyOn(HTMLInputElement.prototype, 'click')
      .mockImplementation(() => undefined);
    await press(user, 'Choose a folder');
    expect(dialog.mock.contexts).toEqual([document.querySelector('[data-folder]')]);
    dialog.mockRestore();
    await pickFolder();
    expect(run.mock.calls[0]?.[0].map(({ path }) => path)).toEqual(['index.html']);
    await waitFor(async () => {
      expect(document.activeElement).toBe(await heading(WAITING));
    });
    expect(screen.getByText('2 kB, 3 files')).toBeDefined();
    expect(
      screen.getByText('Left out 2 files that no visitor needs: .DS_Store, Thumbs.db'),
    ).toBeDefined();
    expect(status()).toBe('The new version is stored. Publish it to put it online.');
    await press(user, 'Publish');
    await waitFor(async () => {
      expect(document.activeElement).toBe(await heading('Published: garden.example.org'));
    });
    expect(screen.getByText('The new version is online.')).toBeDefined();
    expect(screen.getByRole<HTMLAnchorElement>('link', { name: 'Open the site' }).href).toBe(
      'http://garden.example.org/',
    );
    await press(user, 'Upload another version');
    await waitFor(async () => {
      expect(document.activeElement).toBe(await heading(CHOOSE));
    });
    expect(server.operations().filter((name) => !name.startsWith('GET'))).toEqual([SEND, PUBLISH]);
  });

  it('shows how far it is, and cancels', async () => {
    const { user } = start((server) => {
      server.on(SEND, later().answer);
    });
    let finish: (bundle: Bundle) => void = () => undefined;
    run.mockImplementation(
      (_files, options) =>
        new Promise((resolve) => {
          options?.onProgress?.({ completed: 1, total: 4 });
          finish = resolve;
        }),
    );
    await ready();
    await pickFolder();
    expect(document.activeElement).toBe(await heading('Upload to garden.example.org'));
    expect(status()).toBe('Packing the files');
    expect(
      screen.getByRole('progressbar', { name: 'Packing the files' }).getAttribute('aria-valuenow'),
    ).toBe('0.25');
    finish(packed);
    const checking = 'The server is checking and storing the files';
    const unknown = await screen.findByRole('progressbar', { name: checking });
    expect(unknown.getAttribute('aria-valuenow')).toBeNull();
    expect(status()).toBe(checking);
    await press(user, 'Cancel');
    await waitFor(async () => {
      expect(document.activeElement).toBe(await heading(CHOOSE));
    });
    expect(status()).toBe('Cancelled. Nothing of it was kept.');
    expect(alert()).toBe('');
  });

  it('takes one file for what the picker gave, and what was dropped only once', async () => {
    start();
    await ready();
    await pick('.k-filedrop input', [file('site.zip')]);
    await heading(WAITING);
    expect(run).not.toHaveBeenCalled();
    opened.unmount();
    expect(terminate).toHaveBeenCalledOnce();

    start();
    await ready();
    const zone = must(document.querySelector('.k-filedrop .drop'));
    await fireEvent.drop(zone, dropped('index.html', 'a.css'));
    await heading(WAITING);
    expect(run).toHaveBeenCalledOnce();
    expect(run.mock.calls[0]?.[0].map(({ path }) => path)).toEqual(['index.html', 'a.css']);
  });

  it('does nothing for a drop without files, and picks after it', async () => {
    start();
    await ready();
    const zone = must(document.querySelector('.k-filedrop .drop'));
    await fireEvent.drop(zone, { dataTransfer: { files: [], items: [] } });
    await fireEvent.drop(zone);
    await pick('[data-folder]', []);
    expect([alert(), status()]).toEqual(['', '']);
    await pick('.k-filedrop input', [file('a.html')]);
    await waitFor(() => {
      expect(alert()).toContain('There is no index.html');
    });
    // A browser without entries still has the files.
    const items = [{ webkitGetAsEntry: () => null }];
    await fireEvent.drop(zone, { dataTransfer: { files: [file('index.html')], items } });
    await heading(WAITING);
    expect(run).toHaveBeenCalledOnce();
  });

  it('says that it reads a folder, and takes no second one meanwhile', async () => {
    start();
    await ready();
    let give: (one: File) => void = () => undefined;
    const slow = {
      dataTransfer: {
        files: [],
        items: [
          {
            webkitGetAsEntry: () => ({
              fullPath: '/index.html',
              isFile: true,
              file: (resolve: typeof give) => {
                give = resolve;
              },
            }),
          },
        ],
      },
    };
    const zone = must(document.querySelector('.k-filedrop .drop'));
    await fireEvent.drop(zone, slow);
    await waitFor(() => {
      expect(status()).toBe('Reading the folder');
    });
    expect(isDisabled(screen.getByRole('button', { name: 'Choose a folder' }))).toBe(true);
    await fireEvent.drop(zone, dropped('other.html'));
    give(file('index.html'));
    await heading(WAITING);
    expect(run).toHaveBeenCalledOnce();
  });

  it('sends the same archive again when the connection ended', async () => {
    const { user, server } = start((fake) => {
      fake.on(SEND, 'lost', stored());
    });
    await ready();
    expect(screen.queryByRole('button', { name: 'Send again' })).toBeNull();
    await pickFolder();
    await waitFor(() => {
      expect(alert()).toContain('you can send it again');
    });
    await press(user, 'Send again');
    await heading(WAITING);
    expect(run).toHaveBeenCalledOnce();
    expect(server.operations().filter((name) => name === SEND)).toHaveLength(2);
  });

  it('shows a version that waits, with more names than it lists, and discards it', async () => {
    const names = Array.from({ length: 20 }, (_none, at) => `${String(at)}/.gitkeep`);
    const { user } = start((server) => {
      server.on(SEND, stored(30, names));
      server.on(DROP, written());
    });
    await ready();
    await pickFolder();
    await heading(WAITING);
    expect(screen.getByText(/^Left out 30 files .* among them: 0\/.*4\/\.gitkeep$/)).toBeDefined();
    await press(user, 'Discard this version');
    await waitFor(async () => {
      expect(document.activeElement).toBe(await heading(CHOOSE));
    });
    expect(status()).toContain('discarded');
  });

  it('cannot publish what the server still works on, but look again and discard', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout'] });
    const busy = json(site(version({ state: 'receiving' })));
    const { user } = start((server) => {
      server.on(SITE, busy, busy, busy, busy, busy, json(site(version())));
    });
    await vi.advanceTimersByTimeAsync(LOOKS * LOOK_AGAIN_MS);
    vi.useRealTimers();
    await heading(WAITING);
    expect(screen.queryByRole('button', { name: 'Publish' })).toBeNull();
    expect(screen.queryByText(/Left out/)).toBeNull();
    expect(screen.getByText(/still working on this version/)).toBeDefined();
    expect(isDisabled(screen.getByRole('button', { name: 'Discard this version' }))).toBe(false);
    await press(user, 'Check again');
    await screen.findByRole('button', { name: 'Publish' });
  });

  it('says when a site does not answer, and when nobody knows what became of the publication', async () => {
    const { user, server } = start((fake) => {
      fake.on(SITE, 'lost', json(site(version())), json(site()));
      fake.on(PUBLISH, 'lost');
    });
    await heading('The state of garden.example.org is not known');
    await press(user, 'Check again');
    await heading(WAITING);
    await press(user, 'Publish');
    await heading('Published: garden.example.org');
    expect(alert()).toContain('most likely published');
    expect(screen.queryByText('The new version is online.')).toBeNull();
    expect(server.operations().filter((name) => name === PUBLISH)).toHaveLength(1);
  });

  it('lets somebody with several sites choose one, but not while something is on its way', async () => {
    const answer = later();
    const { user } = start((server) => {
      server.on('GET /sites', json({ sites: [site(), site(undefined, OTHER)] }));
      server.on('GET /sites/example.org/shop', json(site(undefined, OTHER)));
      server.on('POST /sites/example.org/shop/archive', answer.answer);
    });
    await ready();
    const select = screen.getByRole('combobox', { name: 'Site' });
    expect(
      within(select)
        .getAllByRole('option')
        .map(({ textContent }) => textContent),
    ).toEqual(['garden.example.org', 'shop.example.org']);
    await user.selectOptions(select, 'shop.example.org');
    await heading('New version for shop.example.org');
    await ready();
    await pickFolder();
    await heading('Upload to shop.example.org');
    expect(isDisabled(select)).toBe(true);
    answer.send(stored(0, [], site(version(), OTHER)));
    await heading('New version of shop.example.org, not published yet');
    expect(isDisabled(select)).toBe(false);
  });
});

describe('without a site to upload to', () => {
  it('says why', async () => {
    start((server) => {
      server.on('GET /sites', json({ sites: [] }));
    });
    expect(await screen.findByText('You have no site to upload to.')).toBeDefined();
    opened.unmount();
    start((server) => {
      server.on(HOSTING, json({ enabled: false, site_limits: MOST, archives: { ratio: 70 } }));
    });
    expect(await screen.findByText('This server hosts no sites at the moment.')).toBeDefined();
    opened.unmount();
    start((server) => {
      server.on(HOSTING, 'lost');
    });
    expect(await screen.findByText(/The server does not answer/)).toBeDefined();
    opened.unmount();
    start((server) => {
      server.on('GET /sites', problem(403, 'forbidden'));
    });
    expect(await screen.findByText(/The server refused the request/)).toBeDefined();
  });

  it('leads to the login, before and in between', async () => {
    const to = [['/login?next=%2Faccount%2Fupload', { replace: true }]];
    start((server) => {
      server.on('GET /auth/session', signedOut());
    });
    await waitFor(() => {
      expect(opened.navigations).toEqual(to);
    });
    opened.unmount();
    start((server) => {
      server.on('GET /auth/session', 'lost');
    });
    expect(await screen.findByText(/The server does not answer/)).toBeDefined();
    opened.unmount();
    start((server) => {
      server.on(SEND, problem(401, 'unauthenticated'));
    });
    await ready();
    await pickFolder();
    await waitFor(() => {
      expect(opened.navigations).toEqual(to);
    });
  });
});
