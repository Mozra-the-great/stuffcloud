import type * as ZipModule from '../../src/pdf/zip.ts';
import { screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PdfRunner } from '../../src/pdf/types.ts';
import manifest from '../../src/tools/pdf-to-images/manifest.ts';
import type { RenderInput, RenderOutput } from '../../src/tools/pdf-to-images/types.ts';
import { crc32 } from '../../src/pdf/crc32.ts';
import { makeEncryptedPdf, makePdf, pdfFile } from '../pdf-fixtures.ts';
import {
  inProcessOps,
  stubObjectUrls,
  stubWorkerCapability,
  type OpsRunner,
} from '../pdf-helpers.ts';
import { openTool } from '../tool-helpers.ts';

interface Renderer extends PdfRunner<RenderInput, RenderOutput> {
  run: PdfRunner<RenderInput, RenderOutput>['run'];
  readonly calls: RenderInput[];
}

const runners = vi.hoisted((): { ops: unknown; render: unknown } => ({
  ops: undefined,
  render: undefined,
}));

vi.mock('../../src/pdf/runners.ts', () => ({
  createOpsRunner: () => runners.ops,
  createThumbRunner: () => {
    throw new Error('the converter draws no page pictures');
  },
}));

const zip = vi.hoisted(() => ({ fail: false }));

// The archive is the real writer, except when a test says it runs over its limit.
vi.mock('../../src/pdf/zip.ts', async (original) => {
  const real = await original<typeof ZipModule>();
  return {
    ...real,
    buildZip: (...args: Parameters<typeof real.buildZip>): Blob => {
      if (zip.fail) {
        throw new real.ZipLimitError('too large');
      }
      return real.buildZip(...args);
    },
  };
});

vi.mock('../../src/tools/pdf-to-images/pool.ts', () => ({
  createRenderPool: () => runners.render,
}));

/** A renderer that answers with one small picture per page, 10 x 20 pixels per 72 dpi. */
function scripted(): Renderer {
  const calls: RenderInput[] = [];
  return {
    calls,
    run: (input, options) => {
      calls.push(input);
      if (options?.signal?.aborted === true) {
        return Promise.reject(new DOMException('aborted', 'AbortError'));
      }
      options?.onProgress?.({ completed: input.pages.length, total: input.pages.length });
      const bytes = new Uint8Array([1, 2, 3, 4, 5]);
      return Promise.resolve({
        ok: true,
        images: input.pages.map((page) => ({
          page,
          width: 10,
          height: 20,
          blob: new Blob([bytes], { type: `image/${input.format}` }),
          crc32: crc32(bytes),
        })),
      });
    },
    terminate: vi.fn(),
  };
}

let urls: ReturnType<typeof stubObjectUrls>;

beforeEach(() => {
  zip.fail = false;
  runners.ops = inProcessOps();
  runners.render = scripted();
  urls = stubObjectUrls();
  stubWorkerCapability();
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function input(container: HTMLElement): HTMLInputElement {
  const found = container.querySelector('input[type="file"]');
  if (!(found instanceof HTMLInputElement)) {
    throw new Error('no file input');
  }
  return found;
}

function button(name: string): HTMLButtonElement {
  return screen.getByRole('button', { name });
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

async function open(
  container: HTMLElement,
  pages = 12,
  name = 'book.pdf',
): Promise<ReturnType<typeof userEvent.setup>> {
  const user = userEvent.setup({ applyAccept: false });
  await user.upload(input(container), [pdfFile(await makePdf(pages), name)]);
  await waitFor(() => {
    expect(status().textContent).toBe(`${name} opened: ${pages.toLocaleString('en-US')} pages.`);
  });
  return user;
}

describe('pdf-to-images', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/pdf-to-images with exactly one heading: its name, and no options before a file', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/pdf-to-images');
    expect(view.headings).toEqual(['PDF to images']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(screen.queryByRole('button', { name: 'Convert' })).toBeNull();
  });

  it('is found by search in both languages of its keywords', async () => {
    const view = await openTool(manifest);
    expect(view.searchHits('pdf to images')).toEqual(['pdf-to-images']);
    expect(view.searchHits('pdf zu bildern')).toEqual(['pdf-to-images']);
  });

  it('converts every page with the defaults: PNG at 150 dpi, as one ZIP and single files', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    expect(screen.getByText('This makes 12 images.')).toBeDefined();
    await user.click(button('Convert'));
    await screen.findByRole('link', { name: /^Download all as ZIP/ });
    const call = (runners.render as Renderer).calls[0];
    expect(call).toMatchObject({ dpi: 150, format: 'png', quality: 90 });
    expect(call?.pages).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    expect((call?.file as File).name).toBe('book.pdf');
    expect(status().textContent).toMatch(/^Created 12 images, /);
    const list = screen.getByRole('list', { name: 'Images' });
    const items = within(list).getAllByRole('listitem');
    expect(items).toHaveLength(12);
    expect(items[0]?.textContent).toContain('book_page-01.png');
    expect(items[0]?.textContent).toContain('10 × 20 px · 5B');
    expect(items[11]?.textContent).toContain('book_page-12.png');
    expect(
      screen.getByRole('link', { name: 'Download book_page-03.png' }).getAttribute('download'),
    ).toBe('book_page-03.png');
    const zip = screen.getByRole('link', { name: /^Download all as ZIP/ });
    expect(zip.getAttribute('download')).toBe('book_images.zip');
    // The archive holds the pictures with the checksums the worker made.
    const archive = urls.created.find((blob) => blob.type === 'application/zip');
    const bytes = new Uint8Array((await archive?.arrayBuffer()) ?? new ArrayBuffer(0));
    expect(new TextDecoder().decode(bytes.subarray(0, 4))).toBe('PK\u0003\u0004');
    expect(new TextDecoder().decode(bytes)).toContain('book_page-07.png');
  });

  it('sends the format, the quality, the resolution and the page range as chosen', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.selectOptions(screen.getByLabelText('Image format'), 'jpeg');
    const quality = screen.getByLabelText('Quality');
    await user.clear(quality);
    await user.type(quality, '70');
    await user.selectOptions(screen.getByLabelText('Resolution'), '300');
    await user.selectOptions(screen.getByLabelText('Pages'), 'range');
    await user.type(screen.getByLabelText('Page ranges'), '2-3, 7');
    expect(screen.getByText('This makes 3 images.')).toBeDefined();
    await user.click(button('Convert'));
    await screen.findByRole('link', { name: /^Download all as ZIP/ });
    expect((runners.render as Renderer).calls[0]).toMatchObject({
      dpi: 300,
      format: 'jpeg',
      quality: 70,
      pages: [1, 2, 6],
    });
    expect(screen.getByRole('link', { name: 'Download book_page-02.jpg' })).toBeDefined();
  });

  it('offers a quality for JPG and WebP only, and a PNG job carries the default', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    expect(screen.queryByLabelText('Quality')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Image format'), 'webp');
    expect(screen.getByLabelText('Quality')).toBeDefined();
    await user.click(button('Convert'));
    await screen.findByRole('link', { name: /^Download all as ZIP/ });
    expect((runners.render as Renderer).calls[0]).toMatchObject({ format: 'webp', quality: 90 });
    await user.selectOptions(screen.getByLabelText('Image format'), 'png');
    expect(screen.queryByLabelText('Quality')).toBeNull();
  });

  it('accepts qualities from 1 to 100 and says what is wrong with the rest', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.selectOptions(screen.getByLabelText('Image format'), 'jpeg');
    const quality = screen.getByLabelText('Quality');
    for (const [text, valid] of [
      ['1', true],
      ['100', true],
      ['0', false],
      ['101', false],
      ['9.5', false],
      ['abc', false],
      ['-5', false],
      ['1000', false],
    ] as const) {
      await user.clear(quality);
      await user.type(quality, text);
      expect(button('Convert').disabled, text).toBe(!valid);
      expect(screen.queryByText('Enter a whole number from 1 to 100.') !== null, text).toBe(!valid);
    }
    await user.clear(quality);
    expect(button('Convert').disabled).toBe(true);
    expect(screen.queryByText('Enter a whole number from 1 to 100.')).not.toBeNull();
    // PNG has no quality: whatever is typed there does not hold the button back.
    await user.selectOptions(screen.getByLabelText('Image format'), 'png');
    expect(button('Convert').disabled).toBe(false);
  });

  it('says what is wrong with the page range and waits for one', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main);
    await user.selectOptions(screen.getByLabelText('Pages'), 'range');
    expect(button('Convert').disabled).toBe(true);
    expect(screen.queryByText('Enter at least one page or range.')).toBeNull();
    const ranges = screen.getByLabelText('Page ranges');
    await user.type(ranges, '1-99');
    expect(screen.getByText('Page 99 does not exist: this PDF has 12 pages.')).toBeDefined();
    expect(button('Convert').disabled).toBe(true);
    await user.clear(ranges);
    await user.type(ranges, '3');
    expect(button('Convert').disabled).toBe(false);
    expect(screen.getByText('This makes 1 image.')).toBeDefined();
  });

  it('offers a single page as one file, without a ZIP', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, 3);
    await user.selectOptions(screen.getByLabelText('Pages'), 'range');
    await user.type(screen.getByLabelText('Page ranges'), '2');
    await user.click(button('Convert'));
    await screen.findByRole('link', { name: 'Download book_page-2.png' });
    expect(screen.queryByRole('link', { name: /ZIP/ })).toBeNull();
    expect(status().textContent).toMatch(/^Created 1 image, /);
  });

  it('forgets earlier pictures when a new file is opened or a new job starts', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, 2);
    await user.click(button('Convert'));
    await screen.findByRole('link', { name: 'Download book_page-1.png' });
    const before = urls.revoked.length;
    await user.click(button('Convert'));
    await screen.findByRole('link', { name: 'Download book_page-1.png' });
    expect(urls.revoked.length).toBeGreaterThan(before);
    await user.upload(input(view.main), [pdfFile(await makePdf(1), 'other.pdf')]);
    await waitFor(() => {
      expect(screen.queryByRole('link', { name: 'Download book_page-1.png' })).toBeNull();
    });
  });

  it('shows what is wrong with a file', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [pdfFile(await makeEncryptedPdf(), 'locked.pdf')]);
    await waitFor(() => {
      expect(alert().textContent).toMatch(/^locked\.pdf is protected with a password/);
    });
    expect(screen.queryByRole('button', { name: 'Convert' })).toBeNull();
    await user.upload(input(view.main), [pdfFile(new Uint8Array([1, 2, 3]), 'broken.pdf')]);
    await waitFor(() => {
      expect(alert().textContent).toBe('broken.pdf could not be read: it is damaged or not a PDF.');
    });
  });

  it('treats a page worker that fails while reading as a crash', async () => {
    runners.ops = { run: () => Promise.reject(new Error('worker crashed')), terminate: vi.fn() };
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [pdfFile(await makePdf(1), 'x.pdf')]);
    await waitFor(() => {
      expect(alert().textContent).toContain('Nothing was uploaded');
    });
  });

  it('reports files that are not PDFs', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [new File(['x'], 'a.txt', { type: 'text/plain' })]);
    expect(alert().textContent).toBe('1 file was skipped because it is not a PDF.');
  });

  it('refuses a document with more pages than one job takes until a range is chosen', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, 1001);
    expect(
      screen.getByText(
        'That is 1,001 pages; at most 1,000 can be converted at once. Choose “Page range” to convert a part.',
      ),
    ).toBeDefined();
    expect(button('Convert').disabled).toBe(true);
    await user.selectOptions(screen.getByLabelText('Pages'), 'range');
    await user.type(screen.getByLabelText('Page ranges'), '1-10');
    expect(button('Convert').disabled).toBe(false);
  }, 60_000);

  it('says why the worker could not convert, naming the file, the page and the resolution', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, 3);
    (runners.render as Renderer).run = () =>
      Promise.resolve({ ok: false, issue: 'page-too-large', page: 1, maxDpi: 120 });
    await user.selectOptions(screen.getByLabelText('Resolution'), '600');
    await user.click(button('Convert'));
    await waitFor(() => {
      expect(alert().textContent).toBe(
        'Page 2 would be too large at 600 dpi. At most 120 dpi works for it: choose a lower resolution or leave the page out.',
      );
    });
    expect(status().textContent).toBe('');
    (runners.render as Renderer).run = () =>
      Promise.resolve({ ok: false, issue: 'format-unsupported' });
    await user.selectOptions(screen.getByLabelText('Image format'), 'webp');
    await user.click(button('Convert'));
    await waitFor(() => {
      expect(alert().textContent).toBe('This browser cannot save WEBP images. Choose PNG or JPG.');
    });
  });

  it('says so when the worker itself fails', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, 2);
    (runners.render as Renderer).run = () => Promise.reject(new Error('worker died'));
    await user.click(button('Convert'));
    await waitFor(() => {
      expect(alert().textContent).toContain('Nothing was uploaded');
    });
    expect(status().textContent).toBe('');
    expect(button('Convert').disabled).toBe(false);
  });

  it('shows progress while it works and stops when Cancel is pressed', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, 4);
    (runners.render as Renderer).run = (_input, options) => {
      options?.onProgress?.({ completed: 1, total: 4 });
      return new Promise((_resolve, reject) => {
        options?.signal?.addEventListener('abort', () => {
          reject(new DOMException('aborted', 'AbortError'));
        });
      });
    };
    expect(button('Cancel').disabled).toBe(true);
    await user.click(button('Convert'));
    const bar = await screen.findByRole('progressbar', { name: 'Progress' });
    expect(bar.getAttribute('aria-valuetext')).toBe('1 of 4 steps');
    expect(status().textContent).toBe('Converting…');
    expect(button('Convert').disabled).toBe(true);
    await user.click(button('Cancel'));
    await waitFor(() => {
      expect(status().textContent).toBe('Conversion cancelled.');
    });
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(button('Convert').disabled).toBe(false);
  });

  it('says so when the images are too large for one ZIP, and still offers each of them', async () => {
    zip.fail = true;
    const view = await openTool(manifest);
    const user = await open(view.main, 3);
    await user.click(button('Convert'));
    await screen.findByRole('link', { name: 'Download book_page-1.png' });
    expect(screen.queryByRole('link', { name: /ZIP/ })).toBeNull();
    expect(status().textContent).toMatch(
      /^Created 3 images, .*The images are too large together for one ZIP file\. Download them one by one\.$/,
    );
  });

  it('keeps the focus where the next step is', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, 2);
    const render = runners.render as Renderer;
    const real = render.run;
    let finish: (() => void) | undefined;
    render.run = (input, options) =>
      new Promise((resolve) => {
        finish = (): void => {
          void real(input, options).then(resolve);
        };
      });
    await user.click(button('Convert'));
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Cancel'));
    });
    finish?.();
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Convert'));
    });
  });

  it('works in German', async () => {
    const view = await openTool(manifest);
    const { i18n } = await import('../../src/i18n/index.ts');
    i18n.setLocale('de');
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [pdfFile(await makePdf(2), 'buch.pdf')]);
    await screen.findByRole('button', { name: 'In Bilder umwandeln' });
    expect(screen.getByText('Das ergibt 2 Bilder.')).toBeDefined();
    await user.click(button('In Bilder umwandeln'));
    await screen.findByRole('link', { name: /^Alle als ZIP herunterladen/ });
    expect(screen.getByRole('link', { name: 'buch_page-1.png herunterladen' })).toBeDefined();
    i18n.setLocale('en');
  });

  it('stops its workers and frees its pictures when the page goes away', async () => {
    const view = await openTool(manifest);
    const user = await open(view.main, 2);
    await user.click(button('Convert'));
    await screen.findByRole('link', { name: 'Download book_page-1.png' });
    const render = runners.render as Renderer;
    const ops = runners.ops as OpsRunner;
    await user.click(screen.getByRole('link', { name: 'Tools' }));
    await waitFor(() => {
      expect(render.terminate).toHaveBeenCalled();
      expect(ops.terminate).toHaveBeenCalled();
    });
    expect(urls.revoked.length).toBeGreaterThan(0);
  });
});
