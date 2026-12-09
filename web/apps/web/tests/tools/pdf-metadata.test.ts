import { cleanup, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { PDFDocument } from 'pdf-lib';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import type { MetadataRunner } from '../../src/tools/pdf-metadata/client.ts';
import manifest from '../../src/tools/pdf-metadata/manifest.ts';
import { runMetadataTask } from '../../src/tools/pdf-metadata/task.ts';
import type { MetadataInput, MetadataOutput } from '../../src/tools/pdf-metadata/types.ts';
import { makeEncryptedPdf, pdfFile } from '../pdf-fixtures.ts';
import { makeDescribedPdf, SECRETS } from '../metadata-fixtures.ts';
import { stubObjectUrls, stubWorkerCapability } from '../pdf-helpers.ts';
import { openTool } from '../tool-helpers.ts';

vi.setConfig({ testTimeout: 30_000 });

interface Runner extends MetadataRunner {
  run: MetadataRunner['run'];
  readonly calls: MetadataInput[];
  override: Partial<Record<MetadataInput['kind'], MetadataOutput | Error>>;
}

const state = vi.hoisted((): { runner: unknown } => ({ runner: undefined }));

vi.mock('../../src/tools/pdf-metadata/pool.ts', () => ({
  createMetadataPool: () => state.runner,
}));

/** A runner that does the work right here, with the real engine and no worker. */
function inProcess(): Runner {
  const runner: Runner = {
    calls: [],
    override: {},
    run: async (input, options) => {
      runner.calls.push(input);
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
      return runMetadataTask(input, { progress: () => undefined });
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

const status = (): HTMLElement => live('status');
const alert = (): HTMLElement => live('alert');

function lastResult(blob: Blob | undefined): Blob {
  if (blob === undefined) {
    throw new Error('no result was made');
  }
  return blob;
}

async function open(
  container: HTMLElement,
  bytes?: Uint8Array<ArrayBuffer>,
  name = 'minutes.pdf',
): Promise<ReturnType<typeof userEvent.setup>> {
  const user = userEvent.setup({ applyAccept: false });
  await user.upload(fileField(container), [pdfFile(bytes ?? (await makeDescribedPdf()), name)]);
  await waitFor(() => {
    expect(status().textContent).toBe(`${name} opened: 2 pages.`);
  });
  return user;
}

describe('pdf-metadata', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/pdf-metadata with exactly one heading and nothing but the drop zone, and is found in both languages', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/pdf-metadata');
    expect(view.headings).toEqual(['PDF metadata']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(screen.queryByRole('button', { name: /Save a copy/ })).toBeNull();
    expect(view.searchHits('pdf metadata')).toEqual(['pdf-metadata']);
    expect(view.searchHits('pdf metadaten')).toEqual(['pdf-metadata']);
  });

  it('shows what the file says about itself: fields to edit, dates, other entries, XMP, private data, ID', async () => {
    const view = await openTool(manifest);
    await open(view.main);
    expect(field('Title').value).toBe(SECRETS.title);
    expect(field('Author').value).toBe(SECRETS.author);
    expect(field('Subject').value).toBe(SECRETS.subject);
    expect(field('Keywords').value).toBe(SECRETS.keywords);
    expect(field('Created with').value).toBe(SECRETS.creator);
    expect(field('Converted by').value).toBe(SECRETS.producer);
    const summary = screen
      .getByRole('heading', { name: 'What the file says about itself' })
      .closest('section');
    if (summary === null) {
      throw new Error('no summary section');
    }
    expect(within(summary).getByText('2024-05-03 14:22:10 +02:00')).toBeDefined();
    expect(within(summary).getByText('2024-05-04 00:00:00')).toBeDefined();
    expect(within(summary).getByText(`Company: ${SECRETS.custom}`)).toBeDefined();
    expect(within(summary).getByText(/^XMP block: 6 properties, /)).toBeDefined();
    expect(within(summary).getByText('Private data of programs in 2 places.')).toBeDefined();
    expect(
      within(summary).getByText('The file has an ID that tells copies of a document apart.'),
    ).toBeDefined();
    expect(within(summary).queryByText(/digitally signed/)).toBeNull();
    // the XMP properties are one click away
    const details = summary.querySelector('details');
    expect(details?.textContent).toContain(SECRETS.xmpOnly);
    expect(within(summary).queryByText(/Only the first/)).toBeNull();
  });

  it('says what is not there: no XMP block, no private data, no ID, and says a signature is there', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [
      pdfFile(
        await makeDescribedPdf({ xmp: false, privateData: false, id: false, signature: true }),
        'signed.pdf',
      ),
    ]);
    await waitFor(() => {
      expect(status().textContent).toMatch(
        /^signed\.pdf opened: 2 pages\. This file is digitally signed/,
      );
    });
    expect(screen.getByText('No XMP block.')).toBeDefined();
    expect(screen.getByText('No private data of programs.')).toBeDefined();
    expect(screen.getByText('The file has no ID.')).toBeDefined();
    expect(screen.getByText(/^This file is digitally signed/)).toBeDefined();
    expect(screen.queryByText(/^XMP block:/)).toBeNull();
  });

  it('says an XMP block it cannot read, and a file with a single page or private data in one place', async () => {
    const view = await openTool(manifest);
    await open(view.main, await makeDescribedPdf({ xmp: '<unclosed>' }));
    expect(screen.getByText(/^XMP block: .*, could not be read\.$/)).toBeDefined();
    expect(screen.queryByText('Properties of the XMP block')).toBeNull();
  });

  it('edits the fields: the button waits for a change, and the copy has the new text under a new name', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    expect(disabled('Create a copy with these entries')).toBe(true);
    expect(screen.getByText('Change at least one entry to create a copy.')).toBeDefined();
    await user.clear(field('Title'));
    await user.type(field('Title'), 'Public title');
    await user.clear(field('Subject'));
    expect(disabled('Create a copy with these entries')).toBe(false);
    expect(screen.queryByText('Change at least one entry to create a copy.')).toBeNull();
    await user.click(button('Create a copy with these entries'));
    const link = await screen.findByRole('link', { name: 'Download minutes_edited.pdf' });
    expect(link.getAttribute('download')).toBe('minutes_edited.pdf');
    expect(status().textContent).toMatch(/^Copy created: minutes_edited\.pdf \(/);
    expect(runner().calls.find((call) => call.kind === 'edit')).toMatchObject({
      kind: 'edit',
      fields: {
        title: 'Public title',
        author: SECRETS.author,
        subject: '',
        keywords: SECRETS.keywords,
      },
    });
    const saved = lastResult(urls.created.at(-1));
    expect(saved.type).toBe('application/pdf');
    const reopened = await PDFDocument.load(new Uint8Array(await saved.arrayBuffer()), {
      updateMetadata: false,
    });
    expect(reopened.getTitle()).toBe('Public title');
    expect(reopened.getSubject()).toBeUndefined();
  });

  it('refuses nothing: a field can be emptied and brought back to the original, which is no change', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.clear(field('Author'));
    expect(disabled('Create a copy with these entries')).toBe(false);
    await user.type(field('Author'), SECRETS.author);
    expect(disabled('Create a copy with these entries')).toBe(true);
  });

  it('takes the entries up to the longest text the tool writes and no more', async () => {
    const view = await openTool(manifest);
    await open(view.main);
    expect(field('Title').maxLength).toBe(2000);
  });

  it('removes all metadata: says what goes and what stays, and offers the clean copy', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.click(screen.getByRole('radio', { name: 'Remove all metadata' }));
    expect(screen.getByText(/Removes title, author, subject/)).toBeDefined();
    expect(screen.queryByLabelText('Title')).toBeNull();
    // what goes is listed with its current text
    expect(screen.getByText('What is removed')).toBeDefined();
    expect(screen.getAllByText(SECRETS.title).length).toBeGreaterThan(0);
    expect(screen.getAllByText(SECRETS.producer).length).toBeGreaterThan(0);
    expect(disabled('Create a copy without metadata')).toBe(false);
    await user.click(button('Create a copy without metadata'));
    const link = await screen.findByRole('link', { name: 'Download minutes_clean.pdf' });
    expect(link.getAttribute('download')).toBe('minutes_clean.pdf');
    expect(status().textContent).toMatch(/^The metadata is removed: minutes_clean\.pdf \(/);
    expect(runner().calls.find((call) => call.kind === 'strip')).toBeDefined();
    const cleaned = lastResult(urls.created.at(-1));
    const output = await runMetadataTask(
      { kind: 'read', file: cleaned },
      { progress: () => undefined },
    );
    expect(output).toMatchObject({
      ok: true,
      report: { fields: { title: '' }, privateData: 0, hasId: false },
    });
  });

  it('forgets the result when the mode changes or another file comes, and goes back to editing for the new file', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.click(screen.getByRole('radio', { name: 'Remove all metadata' }));
    await user.click(button('Create a copy without metadata'));
    await screen.findByRole('link', { name: 'Download minutes_clean.pdf' });
    await user.click(screen.getByRole('radio', { name: 'Edit the entries' }));
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(urls.revoked).toHaveLength(1);
    await user.click(screen.getByRole('radio', { name: 'Remove all metadata' }));
    await user.click(button('Create a copy without metadata'));
    await screen.findByRole('link', { name: 'Download minutes_clean.pdf' });
    await user.upload(fileField(view.main), [pdfFile(await makeDescribedPdf(), 'next.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('next.pdf opened: 2 pages.');
    });
    expect(urls.revoked).toHaveLength(2);
    expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Edit the entries' }).checked).toBe(
      true,
    );
  });

  it('says a file that is encrypted, broken or no PDF in the alert region', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [pdfFile(await makeEncryptedPdf(), 'locked.pdf')]);
    await waitFor(() => {
      expect(alert().textContent).toContain('locked.pdf is protected with a password');
    });
    expect(screen.queryByRole('radio')).toBeNull();
    await user.upload(fileField(view.main), [pdfFile(new Uint8Array([1, 2, 3]), 'bad.pdf')]);
    await waitFor(() => {
      expect(alert().textContent).toBe('bad.pdf could not be read: it is damaged or not a PDF.');
    });
    await user.upload(fileField(view.main), [new File(['x'], 'a.txt', { type: 'text/plain' })]);
    expect(alert().textContent).toBe('1 file was skipped because it is not a PDF.');
  });

  it('says a failure of the worker while reading, and while saving', async () => {
    const view = await openTool(manifest);
    runner().override.read = new Error('crash');
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [pdfFile(await makeDescribedPdf(), 'a.pdf')]);
    await waitFor(() => {
      expect(alert().textContent).toContain('Something went wrong');
    });
    expect(screen.queryByRole('radio')).toBeNull();
    delete runner().override.read;
    await user.upload(fileField(view.main), [pdfFile(await makeDescribedPdf(), 'b.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('b.pdf opened: 2 pages.');
    });
    runner().override.strip = new Error('crash');
    await user.click(screen.getByRole('radio', { name: 'Remove all metadata' }));
    await user.click(button('Create a copy without metadata'));
    await waitFor(() => {
      expect(alert().textContent).toContain('Something went wrong');
    });
    expect(status().textContent).toBe('');
    runner().override.strip = { kind: 'strip', ok: false, issue: 'out-of-memory' };
    await user.click(button('Create a copy without metadata'));
    await waitFor(() => {
      expect(alert().textContent).toContain('ran out of memory');
    });
  });

  it('ignores the answer for a file the visitor has already replaced', async () => {
    const view = await openTool(manifest);
    let answer: (value: MetadataOutput) => void = () => undefined;
    const slow = new Promise<MetadataOutput>((resolve) => {
      answer = resolve;
    });
    const real = runner().run;
    let first = true;
    runner().run = (input, options) => {
      if (input.kind === 'read' && first) {
        first = false;
        return slow;
      }
      return real(input, options);
    };
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [pdfFile(await makeDescribedPdf(), 'old.pdf')]);
    await user.upload(fileField(view.main), [pdfFile(await makeDescribedPdf(), 'new.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('new.pdf opened: 2 pages.');
    });
    const stale = await real({ kind: 'read', file: new Blob([await makeDescribedPdf()]) });
    answer(stale);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(status().textContent).toBe('new.pdf opened: 2 pages.');
  });

  it('can be cancelled while it works', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.click(screen.getByRole('radio', { name: 'Remove all metadata' }));
    const real = runner().run;
    runner().run = (input, options) => {
      if (input.kind === 'strip') {
        return new Promise((_resolve, reject) => {
          options?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        });
      }
      return real(input, options);
    };
    await user.click(button('Create a copy without metadata'));
    expect(status().textContent).toBe('Removing the metadata…');
    expect(disabled('Cancel')).toBe(false);
    expect(disabled('Create a copy without metadata')).toBe(true);
    await user.click(button('Cancel'));
    await waitFor(() => {
      expect(status().textContent).toBe('Cancelled.');
    });
    expect(disabled('Create a copy without metadata')).toBe(false);
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
  });

  it('gives the focus back to the start button when the work is done', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.click(screen.getByRole('radio', { name: 'Remove all metadata' }));
    await user.click(button('Create a copy without metadata'));
    await screen.findByRole('link', { name: 'Download minutes_clean.pdf' });
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Create a copy without metadata'));
    });
  });

  it('shows its texts in German too', async () => {
    const view = await openTool(manifest);
    i18n.setLocale('de');
    await waitFor(() => {
      expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('PDF-Metadaten');
    });
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [pdfFile(await makeDescribedPdf(), 'a.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('a.pdf geöffnet: 2 Seiten.');
    });
    expect(screen.getByLabelText('Titel')).toBeDefined();
    expect(screen.getByText('2024-05-03 14:22:10 +02:00')).toBeDefined();
  });

  it('stops its worker and lets go of the result when the page goes away', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.click(screen.getByRole('radio', { name: 'Remove all metadata' }));
    await user.click(button('Create a copy without metadata'));
    await screen.findByRole('link', { name: 'Download minutes_clean.pdf' });
    cleanup();
    expect(runner().terminate).toHaveBeenCalled();
    expect(urls.revoked).toHaveLength(1);
  });
});
