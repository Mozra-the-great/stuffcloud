import { cleanup, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { PDFDocument } from 'pdf-lib';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import type { CompressRunner } from '../../src/tools/pdf-compress/client.ts';
import manifest from '../../src/tools/pdf-compress/manifest.ts';
import { createCompressTask } from '../../src/tools/pdf-compress/task.ts';
import type { CompressJob, CompressResult } from '../../src/tools/pdf-compress/types.ts';
import { makeEncryptedPdf, pdfFile } from '../pdf-fixtures.ts';
import { nodeCodec } from '../pdf-compress-codec.ts';
import { makePhotoPdf, makeTextPdf } from '../pdf-compress-fixtures.ts';
import { stubObjectUrls, stubWorkerCapability } from '../pdf-helpers.ts';
import { openTool } from '../tool-helpers.ts';

vi.setConfig({ testTimeout: 60_000 });

interface Runner extends CompressRunner {
  run: CompressRunner['run'];
  readonly calls: CompressJob[];
  override: Partial<Record<CompressJob['kind'], CompressResult | Error>>;
}

const state = vi.hoisted((): { runner: unknown } => ({ runner: undefined }));

vi.mock('../../src/tools/pdf-compress/pool.ts', () => ({
  createCompressPool: () => state.runner,
}));

/** A runner that does the work right here, with the real engine, a codec in Node and no worker. */
function inProcess(): Runner {
  const task = createCompressTask({ codec: nodeCodec });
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
      return task(input, {
        progress: (completed, total) => options?.onProgress?.({ completed, total }),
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

function live(role: 'status' | 'alert'): HTMLElement {
  const found = document.querySelector<HTMLElement>(`.live [role="${role}"]`);
  if (found === null) {
    throw new Error(`no ${role} region`);
  }
  return found;
}

const status = (): HTMLElement => live('status');
const alert = (): HTMLElement => live('alert');

function lastBlob(): Blob {
  const blob = urls.created.at(-1);
  if (blob === undefined) {
    throw new Error('no result was made');
  }
  return blob;
}

async function open(
  container: HTMLElement,
  bytes?: Uint8Array<ArrayBuffer>,
  name = 'scan.pdf',
): Promise<ReturnType<typeof userEvent.setup>> {
  const user = userEvent.setup({ applyAccept: false });
  await user.upload(fileField(container), [pdfFile(bytes ?? (await makePhotoPdf(2)), name)]);
  await waitFor(() => {
    expect(status().textContent).toMatch(new RegExp(`^${name} opened: \\d+ pages?\\.`));
  });
  return user;
}

describe('pdf-compress', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/pdf-compress with exactly one heading and only the drop zone, and is found in both languages', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/pdf-compress');
    expect(view.headings).toEqual(['Compress PDF']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(screen.queryByRole('radio')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Compress' })).toBeNull();
    expect(view.searchHits('compress pdf')).toEqual(['pdf-compress']);
    expect(view.searchHits('pdf komprimieren')).toEqual(['pdf-compress']);
  });

  it('opens a file: says what is in it and offers the three strengths, the medium one chosen', async () => {
    const view = await openTool(manifest);
    await open(view.main);
    expect(status().textContent).toBe('scan.pdf opened: 1 page.');
    expect(screen.getByText(/^2 pictures can be made smaller\. Together they take /)).toBeDefined();
    expect(
      screen.getByRole<HTMLInputElement>('radio', { name: /^Medium compression/ }).checked,
    ).toBe(true);
    expect(screen.getByRole('radio', { name: /^Low compression/ })).toBeDefined();
    expect(screen.getByRole('radio', { name: /^High compression/ })).toBeDefined();
    expect(screen.getByText(/reduced to 150 dpi and saved with JPEG quality 75/)).toBeDefined();
    expect(screen.getByText(/keep up to 220 dpi/)).toBeDefined();
    expect(screen.getByText(/reduced to 100 dpi and saved with JPEG quality 60/)).toBeDefined();
    expect(disabled('Cancel')).toBe(true);
    expect(disabled('Compress')).toBe(false);
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
  });

  it('says one picture in the singular, and a file without pictures it can read', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await makePhotoPdf(1));
    expect(screen.getByText(/^1 picture can be made smaller\. Together it takes /)).toBeDefined();
    await user.upload(fileField(view.main), [pdfFile(await makeTextPdf(3), 'text.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('text.pdf opened: 3 pages.');
    });
    expect(
      screen.getByText(/^This file has no pictures that this tool can make smaller/),
    ).toBeDefined();
  });

  it('compresses: the copy is smaller, a PDF, under a new name, with a report and the focus back on the button', async () => {
    const view = await openTool(manifest);
    const original = await makePhotoPdf(2);
    const user = await open(view.main, original);
    await user.click(button('Compress'));
    const link = await screen.findByRole('link', { name: 'Download scan_compressed.pdf' });
    expect(link.getAttribute('download')).toBe('scan_compressed.pdf');
    expect(runner().calls.find((call) => call.kind === 'compress')).toMatchObject({
      kind: 'compress',
      preset: 'medium',
    });
    expect(status().textContent).toMatch(
      /^Compressed: scan_compressed\.pdf, .* to .* \(\d+ % smaller\)\.$/,
    );
    const saved = lastBlob();
    expect(saved.type).toBe('application/pdf');
    expect(saved.size).toBeLessThan(original.length);
    expect((await PDFDocument.load(new Uint8Array(await saved.arrayBuffer()))).getPageCount()).toBe(
      1,
    );
    expect(screen.getByRole('heading', { level: 2, name: 'Result' })).toBeDefined();
    expect(screen.getByRole('heading', { level: 3, name: 'What was done' })).toBeDefined();
    expect(screen.getByText(/^2 pictures were made smaller: /)).toBeDefined();
    expect(disabled('Cancel')).toBe(true);
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Compress'));
    });
  });

  it('hands the chosen strength to the worker', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.click(screen.getByRole('radio', { name: /^High compression/ }));
    await user.click(button('Compress'));
    await screen.findByRole('link', { name: /Download/ });
    await user.click(screen.getByRole('radio', { name: /^Low compression/ }));
    await user.click(button('Compress'));
    await screen.findByRole('link', { name: /Download/ });
    expect(
      runner().calls.flatMap((call) => (call.kind === 'compress' ? [call.preset] : [])),
    ).toEqual(['high', 'low']);
  });

  it('forgets the result when the strength changes or another file comes', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.click(button('Compress'));
    await screen.findByRole('link', { name: /Download/ });
    await user.click(screen.getByRole('radio', { name: /^High compression/ }));
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(screen.queryByRole('heading', { name: 'Result' })).toBeNull();
    expect(urls.revoked).toHaveLength(1);
    expect(status().textContent).toBe('');
    await user.click(button('Compress'));
    await screen.findByRole('link', { name: /Download/ });
    await user.upload(fileField(view.main), [pdfFile(await makePhotoPdf(1), 'next.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('next.pdf opened: 1 page.');
    });
    expect(urls.revoked).toHaveLength(2);
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
  });

  it('offers no file when the copy would not be smaller, and says why and what was done', async () => {
    const view = await openTool(manifest);
    const original = await makePhotoPdf(1);
    const user = await open(view.main, original);
    runner().override.compress = {
      kind: 'compress',
      ok: true,
      bytes: new Uint8Array(original.length + 10),
      report: {
        pageCount: 1,
        pictures: 3,
        recompressed: 0,
        kept: 1,
        untouched: 2,
        picturesBefore: 0,
        picturesAfter: 0,
        worstPsnr: Number.POSITIVE_INFINITY,
        signed: false,
      },
    };
    await user.click(button('Compress'));
    await waitFor(() => {
      expect(status().textContent).toMatch(
        /^scan\.pdf is already about as small as this setting can make it: /,
      );
    });
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(urls.created).toHaveLength(0);
    expect(screen.getByText(/^1 picture was kept as it was/)).toBeDefined();
    expect(screen.getByText(/^2 pictures were left alone/)).toBeDefined();
    expect(screen.queryByText(/were made smaller/)).toBeNull();
    expect(urls.revoked).toEqual([]);
  });

  it('reports a file without pictures as packed more tightly', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, await makeTextPdf(2), 'text.pdf');
    await user.click(button('Compress'));
    await screen.findByRole('link', { name: 'Download text_compressed.pdf' });
    expect(
      screen.getByText('The file has no pictures. Its objects were packed more tightly.'),
    ).toBeDefined();
    expect(screen.queryByText(/kept as it was|left alone|made smaller/)).toBeNull();
  });

  it('says that a signed file loses its signature, before and after the open', async () => {
    const view = await openTool(manifest);
    await open(view.main, await makePhotoPdf(1, true), 'signed.pdf');
    expect(status().textContent).toBe(
      'signed.pdf opened: 1 page. This file is digitally signed. A compressed copy no longer carries a valid signature.',
    );
    expect(
      screen.getByText(
        'This file is digitally signed. A compressed copy no longer carries a valid signature.',
      ),
    ).toBeDefined();
  });

  it('shows the progress while it works and the cancel button, and cancels', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    const real = runner().run;
    let report: (completed: number, total: number) => void = () => undefined;
    runner().run = (input, options) => {
      if (input.kind === 'compress') {
        report = (completed, total) => options?.onProgress?.({ completed, total });
        return new Promise((_resolve, reject) => {
          options?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        });
      }
      return real(input, options);
    };
    await user.click(button('Compress'));
    expect(status().textContent).toBe('Compressing…');
    expect(disabled('Cancel')).toBe(false);
    expect(disabled('Compress')).toBe(true);
    // The strength cannot change under a running job.
    expect(screen.getAllByRole<HTMLInputElement>('radio').map((radio) => radio.disabled)).toEqual([
      true,
      true,
      true,
    ]);
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Cancel'));
    });
    report(1, 3);
    const bar = await screen.findByRole('progressbar');
    await waitFor(() => {
      expect(bar.getAttribute('aria-valuetext')).toBe('1 of 3 steps');
    });
    await user.click(button('Cancel'));
    await waitFor(() => {
      expect(status().textContent).toBe('Cancelled.');
    });
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(disabled('Compress')).toBe(false);
    expect(screen.getByRole<HTMLInputElement>('radio', { name: /^Low/ }).disabled).toBe(false);
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
  });

  it('cannot be started twice at once', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    const real = runner().run;
    let started = 0;
    runner().run = (input, options) => {
      if (input.kind === 'compress') {
        started += 1;
        return new Promise(() => undefined);
      }
      return real(input, options);
    };
    await user.click(button('Compress'));
    await user.click(button('Compress'));
    expect(started).toBe(1);
  });

  it('says a file that is encrypted, damaged or no PDF in the alert region', async () => {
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
    expect(status().textContent).toBe('');
  });

  it('says a failure of the worker while reading, and while compressing, and an answer that is no success', async () => {
    const view = await openTool(manifest);
    runner().override.inspect = new Error('crash');
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [pdfFile(await makePhotoPdf(1), 'a.pdf')]);
    await waitFor(() => {
      expect(alert().textContent).toContain('Something went wrong');
    });
    expect(screen.queryByRole('radio')).toBeNull();
    delete runner().override.inspect;
    await user.upload(fileField(view.main), [pdfFile(await makePhotoPdf(1), 'b.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('b.pdf opened: 1 page.');
    });
    runner().override.compress = new Error('crash');
    await user.click(button('Compress'));
    await waitFor(() => {
      expect(alert().textContent).toContain('Something went wrong');
    });
    expect(status().textContent).toBe('');
    expect(disabled('Compress')).toBe(false);
    runner().override.compress = { kind: 'compress', ok: false, issue: 'out-of-memory' };
    await user.click(button('Compress'));
    await waitFor(() => {
      expect(alert().textContent).toContain('ran out of memory');
    });
  });

  it('ignores the answer for a file the visitor has already replaced', async () => {
    const view = await openTool(manifest);
    let answer: (value: CompressResult) => void = () => undefined;
    const slow = new Promise<CompressResult>((resolve) => {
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
    await user.upload(fileField(view.main), [pdfFile(await makePhotoPdf(1), 'old.pdf')]);
    await user.upload(fileField(view.main), [pdfFile(await makePhotoPdf(1), 'new.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('new.pdf opened: 1 page.');
    });
    answer({ kind: 'inspect', ok: false, issue: 'broken' });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(status().textContent).toBe('new.pdf opened: 1 page.');
    expect(alert().textContent).toBe('');
  });

  it('shows its texts in German too', async () => {
    const view = await openTool(manifest);
    i18n.setLocale('de');
    await waitFor(() => {
      expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('PDF komprimieren');
    });
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(fileField(view.main), [pdfFile(await makePhotoPdf(1), 'a.pdf')]);
    await waitFor(() => {
      expect(status().textContent).toBe('a.pdf geöffnet: 1 Seite.');
    });
    await user.click(button('Komprimieren'));
    await screen.findByRole('link', { name: 'a_compressed.pdf herunterladen' });
    expect(status().textContent).toMatch(
      /^Komprimiert: a_compressed\.pdf, .* auf .* \(\d+ % kleiner\)\.$/,
    );
    expect(screen.getByRole('heading', { level: 3, name: 'Was gemacht wurde' })).toBeDefined();
  });

  it('stops its worker and lets go of the result when the page goes away', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.click(button('Compress'));
    await screen.findByRole('link', { name: /Download/ });
    cleanup();
    expect(runner().terminate).toHaveBeenCalled();
    expect(urls.revoked).toHaveLength(1);
  });
});
