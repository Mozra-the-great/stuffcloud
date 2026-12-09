import { cleanup, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import type { ProtectRunner } from '../../src/tools/pdf-protect/client.ts';
import manifest from '../../src/tools/pdf-protect/manifest.ts';
import { createProtectTask } from '../../src/tools/pdf-protect/task.ts';
import type {
  ProtectInputMessage,
  ProtectOutputMessage,
} from '../../src/tools/pdf-protect/types.ts';
import { makePdf, pdfFile } from '../pdf-fixtures.ts';
import { stubObjectUrls, stubWorkerCapability } from '../pdf-helpers.ts';
import { realEngine } from '../qpdf-helpers.ts';
import { openTool } from '../tool-helpers.ts';

// Every test starts its own copy of the 1.3 MB engine: a slow runner needs more than the default 5 s.
vi.setConfig({ testTimeout: 30_000 });

interface Runner extends ProtectRunner {
  run: ProtectRunner['run'];
  readonly calls: ProtectInputMessage[];
  /** When set, a `prepare` job waits for it (the engine is "downloading"). */
  gate: Promise<void> | undefined;
  /** When set, the next jobs of that kind answer with this instead. */
  override: Partial<Record<ProtectInputMessage['kind'], ProtectOutputMessage | Error>>;
  /** Progress reported by a prepare job: [completed, total]. */
  prepareProgress: [number, number][];
}

const state = vi.hoisted((): { runner: unknown } => ({ runner: undefined }));

vi.mock('../../src/tools/pdf-protect/pool.ts', () => ({
  createProtectPool: () => state.runner,
}));

/** A runner that does the work right here, with the real engine and no worker. */
function inProcess(): Runner {
  const task = createProtectTask(realEngine());
  const runner: Runner = {
    calls: [],
    gate: undefined,
    override: {},
    prepareProgress: [],
    run: async (input, options) => {
      runner.calls.push(input);
      if (input.kind === 'prepare') {
        for (const [done, total] of runner.prepareProgress) {
          options?.onProgress?.({ completed: done, total });
        }
        await runner.gate;
      }
      const forced = runner.override[input.kind];
      if (forced instanceof Error) {
        throw forced;
      }
      if (forced !== undefined) {
        return forced;
      }
      if (options?.signal?.aborted === true) {
        throw new DOMException('aborted', 'AbortError');
      }
      return task(input, {
        progress: (completed, total) => {
          options?.onProgress?.({ completed, total });
        },
      });
    },
    terminate: vi.fn(),
  };
  return runner;
}

let urls: ReturnType<typeof stubObjectUrls>;

beforeEach(() => {
  state.runner = inProcess();
  urls = stubObjectUrls();
  stubWorkerCapability();
  i18n.setLocale('en');
});

afterEach(() => {
  vi.unstubAllGlobals();
});

const runner = (): Runner => state.runner as Runner;

function fileField(container: HTMLElement): HTMLInputElement {
  const found = container.querySelector('input[type="file"]');
  if (!(found instanceof HTMLInputElement)) {
    throw new Error('no file input');
  }
  return found;
}

function button(name: string | RegExp): HTMLButtonElement {
  return screen.getByRole('button', { name });
}

function disabled(name: string): boolean {
  return button(name).getAttribute('disabled') !== null;
}

function field(label: string): HTMLInputElement {
  return screen.getByLabelText(label);
}

function live(role: 'status' | 'alert'): HTMLElement {
  const found = document.querySelector<HTMLElement>(`.live [role="${role}"]`);
  if (found === null) {
    throw new Error(`no ${role} region`);
  }
  return found;
}

/** The blob of the last result link, or a failure that says there was none. */
function lastResult(blob: Blob | undefined): Blob {
  if (blob === undefined) {
    throw new Error('no result was made');
  }
  return blob;
}

const status = (): HTMLElement => live('status');
const alert = (): HTMLElement => live('alert');

async function plainFile(name = 'book.pdf'): Promise<File> {
  return pdfFile(await makePdf(2), name);
}

async function open(
  container: HTMLElement,
  file: File,
  expected: RegExp,
): Promise<ReturnType<typeof userEvent.setup>> {
  const user = userEvent.setup({ applyAccept: false });
  await user.upload(fileField(container), [file]);
  await waitFor(() => {
    expect(status().textContent).toMatch(expected);
  });
  return user;
}

/** A protected copy of a plain file, made by the tool's own engine. */
async function lockedFile(name: string, openPassword: string, ownerPassword = ''): Promise<File> {
  const task = createProtectTask(realEngine());
  const output = await task(
    {
      kind: 'protect',
      file: new Blob([await makePdf(2)]),
      options: {
        openPassword,
        ownerPassword,
        permissions: {
          print: 'full',
          copy: ownerPassword === '',
          edit: true,
          annotate: true,
          assemble: true,
        },
      },
    },
    { progress: () => undefined },
  );
  if (output.kind !== 'protect' || !output.ok) {
    throw new Error('setup');
  }
  return pdfFile(output.bytes, name);
}

const OPEN = 'Password to open the file';
const OPEN_AGAIN = 'Repeat the password to open the file';
const OWNER = 'Owner password (optional)';
const OWNER_AGAIN = 'Repeat the owner password';

async function fillOpen(user: ReturnType<typeof userEvent.setup>, password: string): Promise<void> {
  await user.type(field(OPEN), password);
  await user.type(field(OPEN_AGAIN), password);
}

describe('pdf-protect', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/pdf-protect with exactly one heading and no form before a file, and is found in both languages', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/pdf-protect');
    expect(view.headings).toEqual(['Protect PDF']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(screen.queryByRole('button', { name: 'Protect PDF' })).toBeNull();
    expect(view.searchHits('protect pdf')).toEqual(['pdf-protect']);
    expect(view.searchHits('pdf passwort')).toEqual(['pdf-protect']);
  });

  it('starts loading the engine at once, shows the share while it comes in and says when it is there', async () => {
    let release: () => void = () => undefined;
    runner().gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    runner().prepareProgress = [[0.25, 1]];
    await openTool(manifest);
    const bar = await screen.findByRole('progressbar', { name: 'Loading the PDF engine' });
    expect(bar.getAttribute('aria-valuenow')).toBe('25');
    expect(bar.getAttribute('aria-valuetext')).toBe('25 %');
    expect(status().textContent).toBe('Loading the PDF engine…');
    release();
    await waitFor(() => {
      expect(status().textContent).toBe('The PDF engine is ready.');
    });
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(runner().calls[0]).toEqual({ kind: 'prepare' });
  });

  it('does not let a late engine overwrite what the status line says about the chosen file', async () => {
    let release: () => void = () => undefined;
    runner().gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const view = await openTool(manifest);
    await screen.findByRole('progressbar', { name: 'Loading the PDF engine' });
    await open(view.main, await plainFile('early.pdf'), /early\.pdf has no password/);
    release();
    await waitFor(() => {
      expect(screen.queryByRole('progressbar')).toBeNull();
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(status().textContent).toBe('early.pdf has no password. You can protect it.');
  });

  it('says so when the engine cannot be loaded, in the alert region', async () => {
    runner().override.prepare = { kind: 'prepare', ok: false, issue: 'engine' };
    await openTool(manifest);
    await waitFor(() => {
      expect(alert().textContent).toContain('The PDF engine could not be loaded');
    });
    expect(status().textContent).toBe('');
    expect(screen.queryByRole('progressbar')).toBeNull();
  });

  it('says a failure of the worker itself in the alert region too', async () => {
    runner().override.prepare = new Error('crash');
    await openTool(manifest);
    await waitFor(() => {
      expect(alert().textContent).toContain('Something went wrong');
    });
  });

  it('adds a password: the repeat must match, then the file is made and downloads under a new name', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    expect(disabled('Protect PDF')).toBe(true);
    expect(
      screen.getByText('Enter a password to open the file, an owner password, or both.'),
    ).toBeDefined();
    await user.type(field(OPEN), 'sesame');
    // the repeat is needed: a typo would lock the file for good
    expect(disabled('Protect PDF')).toBe(true);
    // an unfinished repeat is not wrong yet: no alert, but the button waits and the page says why
    await user.type(field(OPEN_AGAIN), 'sesam');
    expect(screen.queryByText('The two entries do not match.')).toBeNull();
    expect(screen.getByText('Repeat the passwords to make sure they are right.')).toBeDefined();
    expect(disabled('Protect PDF')).toBe(true);
    await user.type(field(OPEN_AGAIN), 'x');
    expect(screen.getByText('The two entries do not match.')).toBeDefined();
    expect(disabled('Protect PDF')).toBe(true);
    await user.clear(field(OPEN_AGAIN));
    await user.type(field(OPEN_AGAIN), 'sesame');
    expect(screen.queryByText('The two entries do not match.')).toBeNull();
    expect(screen.queryByText('Repeat the passwords to make sure they are right.')).toBeNull();
    await user.click(button('Protect PDF'));
    const link = await screen.findByRole('link', { name: 'Download book_protected.pdf' });
    expect(link.getAttribute('download')).toBe('book_protected.pdf');
    expect(status().textContent).toMatch(/^Protected: book_protected\.pdf \(\d/);
    expect(status().textContent).toContain('cannot be recovered');
    expect(runner().calls.find((call) => call.kind === 'protect')).toMatchObject({
      kind: 'protect',
      options: {
        openPassword: 'sesame',
        ownerPassword: '',
        permissions: { print: 'full', copy: true },
      },
    });
    const result = urls.created.at(-1);
    expect(result?.type).toBe('application/pdf');
    const inspected = await runner().run({ kind: 'inspect', file: lastResult(result) });
    expect(inspected).toEqual({ kind: 'inspect', ok: true, protection: 'password' });
  });

  it('keeps the rights out of reach until there is an owner password, then sends them', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    const rights = screen.getByRole<HTMLFieldSetElement>('group', {
      name: 'What others may do with the file',
    });
    expect(rights.disabled).toBe(true);
    expect(within(rights).getByText('Enter an owner password to set restrictions.')).toBeDefined();
    await user.type(field(OWNER), 'boss');
    expect(rights.disabled).toBe(false);
    expect(within(rights).getByText(/Viewers follow these rules/)).toBeDefined();
    await user.selectOptions(screen.getByLabelText('Printing'), 'low');
    await user.click(screen.getByLabelText('Copy text and pictures'));
    await user.click(screen.getByLabelText('Edit the content'));
    await user.click(screen.getByLabelText('Add comments and fill in forms'));
    await user.click(screen.getByLabelText('Insert, delete and rotate pages'));
    expect(disabled('Protect PDF')).toBe(true);
    await user.type(field(OWNER_AGAIN), 'boss');
    // an owner password alone is enough: the file then opens freely, with the restrictions
    await user.click(button('Protect PDF'));
    await screen.findByRole('link', { name: 'Download book_protected.pdf' });
    expect(runner().calls.find((call) => call.kind === 'protect')).toMatchObject({
      options: {
        openPassword: '',
        ownerPassword: 'boss',
        permissions: { print: 'low', copy: false, edit: false, annotate: false, assemble: false },
      },
    });
  });

  it('sends every right as allowed when the owner password is taken away again (nothing could lift them)', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await fillOpen(user, 'sesame');
    await user.type(field(OWNER), 'boss');
    await user.click(screen.getByLabelText('Copy text and pictures'));
    await user.type(field(OWNER_AGAIN), 'boss');
    await user.clear(field(OWNER));
    await user.clear(field(OWNER_AGAIN));
    expect(disabled('Protect PDF')).toBe(false);
    await user.click(button('Protect PDF'));
    await screen.findByRole('link', { name: 'Download book_protected.pdf' });
    expect(runner().calls.find((call) => call.kind === 'protect')).toMatchObject({
      options: { ownerPassword: '', permissions: { copy: true } },
    });
  });

  it('names the problems of the passwords: the same twice, too long', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await fillOpen(user, 'same');
    await user.type(field(OWNER), 'same');
    await user.type(field(OWNER_AGAIN), 'same');
    expect(
      screen.getByText('The owner password must differ from the password to open the file.'),
    ).toBeDefined();
    expect(disabled('Protect PDF')).toBe(true);
    await user.clear(field(OWNER));
    await user.clear(field(OWNER_AGAIN));
    await user.clear(field(OPEN));
    await user.clear(field(OPEN_AGAIN));
    await user.type(field(OPEN), 'x'.repeat(128));
    await user.type(field(OPEN_AGAIN), 'x'.repeat(128));
    expect(screen.getAllByText(/at most 127 bytes/).length).toBeGreaterThan(0);
    expect(disabled('Protect PDF')).toBe(true);
  });

  it('says an owner password with every right granted protects nothing, and waits for a right to be withheld or a password to open', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await user.type(field(OWNER), 'boss');
    await user.type(field(OWNER_AGAIN), 'boss');
    expect(
      screen.getByText(
        'Without a password to open the file, withhold at least one right, or the file is not protected.',
      ),
    ).toBeDefined();
    expect(disabled('Protect PDF')).toBe(true);
    await user.click(screen.getByLabelText('Copy text and pictures'));
    expect(screen.queryByText(/withhold at least one right/)).toBeNull();
    expect(disabled('Protect PDF')).toBe(false);
  });

  it('forgets the passwords once the work is done', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await user.click(screen.getByLabelText('Show passwords'));
    await fillOpen(user, 'sesame');
    await user.click(button('Protect PDF'));
    await screen.findByRole('link', { name: 'Download book_protected.pdf' });
    expect(field(OPEN).value).toBe('');
    expect(field(OPEN_AGAIN).value).toBe('');
    expect(field(OPEN).type).toBe('password');
  });

  it('shows the passwords only when asked', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    const labels = [OPEN, OPEN_AGAIN, OWNER, OWNER_AGAIN];
    for (const label of labels) {
      expect(field(label).type).toBe('password');
      expect(field(label).autocomplete).toBe('new-password');
    }
    await user.click(screen.getByLabelText('Show passwords'));
    for (const label of labels) {
      expect(field(label).type).toBe('text');
    }
    await user.click(screen.getByLabelText('Show passwords'));
    expect(field(OPEN).type).toBe('password');
  });

  it('removes a password: opens in remove mode by itself, says what it found, and offers the file', async () => {
    const view = await openTool(manifest);
    const locked = await lockedFile('secret.pdf', 'sesame');
    const user = await open(
      view.main,
      locked,
      /is protected by a password\. Enter it to remove it\./,
    );
    expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Remove a password' }).checked).toBe(
      true,
    );
    expect(screen.queryByLabelText(OPEN)).toBeNull();
    expect(disabled('Remove password')).toBe(true);
    await user.type(field('Password'), 'sesame');
    await user.click(button('Remove password'));
    const link = await screen.findByRole('link', { name: 'Download secret_unlocked.pdf' });
    expect(link.getAttribute('download')).toBe('secret_unlocked.pdf');
    expect(status().textContent).toMatch(
      /^The password and the restrictions are removed: secret_unlocked\.pdf \(/,
    );
    expect(runner().calls.find((call) => call.kind === 'unlock')).toMatchObject({
      password: 'sesame',
    });
    expect(
      await runner().run({ kind: 'inspect', file: lastResult(urls.created.at(-1)) }),
    ).toMatchObject({ protection: 'plain' });
  });

  it('says a wrong password in the alert region and lets the visitor try again', async () => {
    const view = await openTool(manifest);
    const user = await open(
      view.main,
      await lockedFile('secret.pdf', 'sesame'),
      /protected by a password/,
    );
    await user.type(field('Password'), 'nope');
    await user.click(button('Remove password'));
    await waitFor(() => {
      expect(alert().textContent).toBe('That password does not open secret.pdf.');
    });
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    await user.clear(field('Password'));
    await user.type(field('Password'), 'sesame');
    await user.click(button('Remove password'));
    await screen.findByRole('link', { name: 'Download secret_unlocked.pdf' });
    expect(alert().textContent).toBe('');
  });

  it('takes the restrictions off with the open password as well as with the owner password, and says a wrong one is wrong', async () => {
    const view = await openTool(manifest);
    const restricted = await lockedFile('limited.pdf', 'sesame', 'boss');
    const user = await open(view.main, restricted, /protected by a password/);
    await user.type(field('Password'), 'x');
    await user.click(button('Remove password'));
    await waitFor(() => {
      expect(alert().textContent).toBe('That password does not open limited.pdf.');
    });
    await user.clear(field('Password'));
    await user.type(field('Password'), 'sesame');
    await user.click(button('Remove password'));
    await screen.findByRole('link', { name: 'Download limited_unlocked.pdf' });
    expect(alert().textContent).toBe('');
    expect(status().textContent).toMatch(/^The password and the restrictions are removed: /);
    expect(
      await runner().run({ kind: 'inspect', file: lastResult(urls.created.at(-1)) }),
    ).toMatchObject({ protection: 'plain' });
    // the owner password works too
    await user.upload(fileField(view.main), [await lockedFile('limited.pdf', 'sesame', 'boss')]);
    await waitFor(() => {
      expect(status().textContent).toMatch(/protected by a password/);
    });
    await user.type(field('Password'), 'boss');
    await user.click(button('Remove password'));
    await screen.findByRole('link', { name: 'Download limited_unlocked.pdf' });
  });

  it('removes the restrictions of a file that opens freely without asking for anything', async () => {
    const view = await openTool(manifest);
    const restricted = await lockedFile('free.pdf', '', 'boss');
    const user = await open(view.main, restricted, /opens without a password but has restrictions/);
    expect(status().textContent).toBe(
      'free.pdf opens without a password but has restrictions. You can remove them without typing anything.',
    );
    expect(screen.queryByLabelText('Password', { exact: true })).toBeNull();
    expect(
      screen.getByText(/^This file opens without a password, so none is needed\./),
    ).toBeDefined();
    expect(disabled('Remove password')).toBe(false);
    await user.click(button('Remove password'));
    await screen.findByRole('link', { name: 'Download free_unlocked.pdf' });
    expect(runner().calls.find((call) => call.kind === 'unlock')).toMatchObject({ password: '' });
    expect(
      await runner().run({ kind: 'inspect', file: lastResult(urls.created.at(-1)) }),
    ).toMatchObject({ protection: 'plain' });
  });

  it('says at once that the other mode has nothing to do for this file', async () => {
    const view = await openTool(manifest);
    const user = await open(
      view.main,
      await lockedFile('secret.pdf', 'sesame'),
      /protected by a password/,
    );
    await user.click(screen.getByRole('radio', { name: 'Add a password' }));
    expect(alert().textContent).toMatch(/^secret\.pdf already has a password or restrictions/);
    expect(disabled('Protect PDF')).toBe(true);
    expect(screen.queryByLabelText(OPEN)).toBeNull();
    await user.click(screen.getByRole('radio', { name: 'Remove a password' }));
    expect(alert().textContent).toBe('');
    // and the other way round for a plain file
    await user.upload(fileField(view.main), [await plainFile('plain.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toMatch(/plain\.pdf has no password/);
    });
    await user.click(screen.getByRole('radio', { name: 'Remove a password' }));
    expect(alert().textContent).toBe('plain.pdf has no password and no restrictions.');
    expect(disabled('Remove password')).toBe(true);
  });

  it('forgets the passwords and the result when another file is chosen', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile('one.pdf'), /one\.pdf has no password/);
    await fillOpen(user, 'sesame');
    await user.click(button('Protect PDF'));
    await screen.findByRole('link', { name: 'Download one_protected.pdf' });
    await user.upload(fileField(view.main), [await plainFile('two.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toMatch(/two\.pdf has no password/);
    });
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(urls.revoked).toHaveLength(1);
    expect(field(OPEN).value).toBe('');
    expect(field(OPEN).type).toBe('password');
  });

  it('forgets the result when the mode changes', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await fillOpen(user, 'sesame');
    await user.click(button('Protect PDF'));
    await screen.findByRole('link', { name: 'Download book_protected.pdf' });
    await user.click(screen.getByRole('radio', { name: 'Remove a password' }));
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(urls.revoked).toHaveLength(1);
  });

  it('refuses a file that is no PDF and a broken one, in the alert region', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [new File(['x'], 'a.txt', { type: 'text/plain' })]);
    expect(alert().textContent).toBe('1 file was skipped because it is not a PDF.');
    await user.upload(fileField(view.main), [pdfFile(new Uint8Array([1, 2, 3]), 'bad.pdf')]);
    await waitFor(() => {
      expect(alert().textContent).toBe('bad.pdf could not be read: it is damaged or not a PDF.');
    });
    expect(status().textContent).toBe('');
    expect(screen.queryByRole('radio')).toBeNull();
  });

  it('says a failure of the worker while reading the file', async () => {
    const view = await openTool(manifest);
    runner().override.inspect = new Error('crash');
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [await plainFile()]);
    await waitFor(() => {
      expect(alert().textContent).toContain('Something went wrong');
    });
    expect(screen.queryByRole('radio')).toBeNull();
  });

  it('ignores the answer for a file the visitor has already replaced', async () => {
    const view = await openTool(manifest);
    let answer: (value: ProtectOutputMessage) => void = () => undefined;
    const slow = new Promise<ProtectOutputMessage>((resolve) => {
      answer = resolve;
    });
    const real = runner().run;
    let first = true;
    runner().run = (input, options) => {
      if (input.kind === 'inspect' && first) {
        first = false;
        return slow;
      }
      return real(input, options);
    };
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [await plainFile('old.pdf')]);
    await user.upload(fileField(view.main), [await plainFile('new.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toMatch(/new\.pdf has no password/);
    });
    answer({ kind: 'inspect', ok: true, protection: 'password' });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(status().textContent).toMatch(/new\.pdf has no password/);
    expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Add a password' }).checked).toBe(
      true,
    );
  });

  it('can be cancelled while it works: the engine is fetched again afterwards', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await fillOpen(user, 'sesame');
    const real = runner().run;
    runner().run = (input, options) => {
      if (input.kind === 'protect') {
        return new Promise((_resolve, reject) => {
          options?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        });
      }
      return real(input, options);
    };
    await user.click(button('Protect PDF'));
    expect(screen.getByRole('progressbar', { name: 'Progress' })).toBeDefined();
    expect(disabled('Cancel')).toBe(false);
    const before = runner().calls.filter((call) => call.kind === 'prepare').length;
    await user.click(button('Cancel'));
    await waitFor(() => {
      expect(status().textContent).toBe('Cancelled.');
    });
    expect(runner().calls.filter((call) => call.kind === 'prepare').length).toBe(before + 1);
    expect(screen.queryByRole('progressbar', { name: 'Progress' })).toBeNull();
    expect(disabled('Protect PDF')).toBe(false);
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
  });

  it('says the issue of a job and a crash of the worker', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await fillOpen(user, 'sesame');
    runner().override.protect = { kind: 'protect', ok: false, issue: 'unverified' };
    await user.click(button('Protect PDF'));
    await waitFor(() => {
      expect(alert().textContent).toContain('did not pass the check');
    });
    expect(status().textContent).toBe('');
    runner().override.protect = new Error('crash');
    await user.click(button('Protect PDF'));
    await waitFor(() => {
      expect(alert().textContent).toContain('Something went wrong');
    });
  });

  it('keeps the focus on the page when the work is done: on the start button, or on choosing a file when the passwords are forgotten and the button waits', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await fillOpen(user, 'sesame');
    await user.click(button('Protect PDF'));
    await screen.findByRole('link', { name: 'Download book_protected.pdf' });
    await waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Choose a PDF' }));
    });
  });

  it('puts the focus back on the start button after a job that failed', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await fillOpen(user, 'sesame');
    runner().override.protect = { kind: 'protect', ok: false, issue: 'unverified' };
    await user.click(button('Protect PDF'));
    await waitFor(() => {
      expect(alert().textContent).toContain('did not pass the check');
    });
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Protect PDF'));
    });
  });

  it('shows its texts in German too', async () => {
    const view = await openTool(manifest);
    i18n.setLocale('de');
    await waitFor(() => {
      expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('PDF schützen');
    });
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [await plainFile()]);
    await waitFor(() => {
      expect(status().textContent).toBe('book.pdf hat kein Passwort. Du kannst es schützen.');
    });
    expect(screen.getByLabelText('Passwort zum Öffnen der Datei')).toBeDefined();
  });

  it('stops its worker and lets go of the result when the page goes away', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await plainFile(), /has no password/);
    await fillOpen(user, 'sesame');
    await user.click(button('Protect PDF'));
    await screen.findByRole('link', { name: 'Download book_protected.pdf' });
    cleanup();
    expect(runner().terminate).toHaveBeenCalled();
    expect(urls.revoked).toHaveLength(1);
  });
});
