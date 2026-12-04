import { screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MAX_IMAGE_BYTES, MAX_IMAGES } from '../../src/tools/images-to-pdf/limits.ts';
import manifest from '../../src/tools/images-to-pdf/manifest.ts';
import { createImagesTask, transferOf } from '../../src/tools/images-to-pdf/task.ts';
import type { ImagesInput, ImagesOutput } from '../../src/tools/images-to-pdf/types.ts';
import type { PdfRunner } from '../../src/pdf/types.ts';
import { jpeg, jpegTurned, png } from '../image-fixtures.ts';
import { stubObjectUrls, stubWorkerCapability } from '../pdf-helpers.ts';
import { openTool } from '../tool-helpers.ts';

interface Runner extends PdfRunner<ImagesInput, ImagesOutput> {
  run: PdfRunner<ImagesInput, ImagesOutput>['run'];
  readonly calls: ImagesInput[];
}

const runners = vi.hoisted((): { pool: unknown } => ({ pool: undefined }));

vi.mock('../../src/tools/images-to-pdf/pool.ts', () => ({
  createImagesPool: () => runners.pool,
}));

/** A runner that does the work right here, with a decoder that returns a 2 x 2 picture. */
function inProcess(): Runner {
  const calls: ImagesInput[] = [];
  const task = createImagesTask({
    decode: () =>
      Promise.resolve({ width: 2, height: 2, rgb: new Uint8Array(12), alpha: undefined }),
  });
  return {
    calls,
    run: async (input, options) => {
      calls.push(input);
      if (options?.signal?.aborted === true) {
        throw new DOMException('aborted', 'AbortError');
      }
      const output = await task(input, {
        progress: (completed, total) => {
          options?.onProgress?.({ completed, total });
        },
      });
      void transferOf(output);
      return output;
    },
    terminate: vi.fn(),
  };
}

let urls: ReturnType<typeof stubObjectUrls>;

beforeEach(() => {
  runners.pool = inProcess();
  urls = stubObjectUrls();
  stubWorkerCapability();
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function image(bytes: Uint8Array<ArrayBuffer>, name: string, type = 'image/png'): File {
  return new File([bytes], name, { type });
}

function input(container: HTMLElement): HTMLInputElement {
  const found = container.querySelector('input[type="file"]');
  if (!(found instanceof HTMLInputElement)) {
    throw new Error('no file input');
  }
  return found;
}

function names(): string[] {
  return within(screen.getByRole('list', { name: 'Images, one per page, in this order' }))
    .getAllByRole('listitem')
    .map((item) => item.querySelector('.name')?.textContent ?? '');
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

async function addTwo(container: HTMLElement): Promise<ReturnType<typeof userEvent.setup>> {
  const user = userEvent.setup({ applyAccept: false });
  await user.upload(input(container), [
    image(png(30, 20), 'a.png'),
    image(jpeg({ width: 64, height: 48 }), 'b.jpg', 'image/jpeg'),
  ]);
  await waitFor(() => {
    expect(screen.queryByText('Reading file…')).toBeNull();
  });
  return user;
}

describe('images-to-pdf', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/images-to-pdf with exactly one heading: its name', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/images-to-pdf');
    expect(view.headings).toEqual(['Images to PDF']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(button('Make PDF').disabled).toBe(true);
    expect(screen.getByText('Add at least one image to make a PDF.')).toBeDefined();
  });

  it('is found by search in both languages of its keywords', async () => {
    const view = await openTool(manifest);
    expect(view.searchHits('images to pdf')).toEqual(['images-to-pdf']);
    expect(view.searchHits('bilder zu pdf')).toEqual(['images-to-pdf']);
  });

  it('lists the images with their size, then makes the PDF in their order', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    expect(names()).toEqual(['a.png', 'b.jpg']);
    expect(screen.getByText(/^30 × 20 px · /)).toBeDefined();
    expect(screen.getByText(/^64 × 48 px · /)).toBeDefined();
    expect(status().textContent).toBe('2 images added.');

    await user.click(button('Move b.jpg up'));
    expect(names()).toEqual(['b.jpg', 'a.png']);
    expect(status().textContent).toBe('b.jpg is now number 1 of 2.');

    await user.click(button('Make PDF'));
    const link = await screen.findByRole('link', { name: 'Download images.pdf' });
    expect(link.getAttribute('download')).toBe('images.pdf');
    expect(link.getAttribute('href')).toMatch(/^blob:/);
    expect(status().textContent).toMatch(/^PDF made: 2 pages, /);
    const pool = runners.pool as Runner;
    const build = pool.calls.find((call) => call.kind === 'build');
    expect(build?.kind === 'build' && build.files.map((file) => (file as File).name)).toEqual([
      'b.jpg',
      'a.png',
    ]);
    expect(build?.kind === 'build' && build.options).toEqual({
      size: 'a4',
      orientation: 'auto',
      marginMm: 10,
      fitDpi: 150,
    });
    expect(screen.queryByRole('progressbar')).toBeNull();
    const blob = urls.created.at(-1);
    expect(blob?.type).toBe('application/pdf');
    const head = new Uint8Array((await blob?.arrayBuffer()) ?? new ArrayBuffer(0)).subarray(0, 5);
    expect(new TextDecoder().decode(head)).toBe('%PDF-');
  });

  it('names the PDF after a single image', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [image(png(30, 20), 'My Holiday.PNG')]);
    await user.click(await screen.findByRole('button', { name: 'Make PDF' }));
    await waitFor(() => {
      expect(button('Make PDF').disabled).toBe(false);
    });
    await user.click(button('Make PDF'));
    expect(await screen.findByRole('link', { name: 'Download My Holiday.pdf' })).toBeDefined();
    expect(status().textContent).toMatch(/^PDF made: 1 page, /);
  });

  it('sends the choices to the worker and forgets the result when one changes', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    await user.selectOptions(screen.getByLabelText('Page size'), 'letter');
    await user.selectOptions(screen.getByLabelText('Orientation'), 'landscape');
    const margin = screen.getByLabelText('Margin (mm)');
    await user.clear(margin);
    await user.type(margin, '0');
    await user.click(button('Make PDF'));
    await screen.findByRole('link', { name: 'Download images.pdf' });
    const build = (runners.pool as Runner).calls.find((call) => call.kind === 'build');
    expect(build?.kind === 'build' && build.options).toMatchObject({
      size: 'letter',
      orientation: 'landscape',
      marginMm: 0,
    });
    await user.selectOptions(screen.getByLabelText('Page size'), 'a4');
    expect(screen.queryByRole('link', { name: 'Download images.pdf' })).toBeNull();
    expect(urls.revoked).toHaveLength(1);
  });

  it('forgets the result when the order changes', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    await user.click(button('Make PDF'));
    await screen.findByRole('link', { name: 'Download images.pdf' });
    await user.click(button('Move a.png down'));
    expect(screen.queryByRole('link', { name: 'Download images.pdf' })).toBeNull();
  });

  it('fits the page to the image: the resolution is offered and the orientation is off', async () => {
    const view = await openTool(manifest);
    await addTwo(view.main);
    const user = userEvent.setup({ applyAccept: false });
    expect(screen.queryByLabelText('Resolution of a fitted page')).toBeNull();
    expect(screen.getByLabelText('Orientation')).toBeDefined();
    await user.selectOptions(screen.getByLabelText('Page size'), 'fit');
    // A fitted page has the shape of its image: there is no orientation to choose.
    expect(screen.queryByLabelText('Orientation')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Resolution of a fitted page'), '300');
    await user.click(button('Make PDF'));
    await screen.findByRole('link', { name: 'Download images.pdf' });
    const build = (runners.pool as Runner).calls.find((call) => call.kind === 'build');
    expect(build?.kind === 'build' && build.options).toMatchObject({ size: 'fit', fitDpi: 300 });
  });

  it('accepts margins from 0 to 50 and says what is wrong with the rest', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    const margin = screen.getByLabelText('Margin (mm)');
    for (const [text, ok] of [
      ['0', true],
      ['50', true],
      ['51', false],
      ['5.5', false],
      ['-1', false],
      ['abc', false],
      ['100', false],
      ['07', true],
      ['007', false],
    ] as const) {
      await user.clear(margin);
      await user.type(margin, text);
      expect(button('Make PDF').disabled, text).toBe(!ok);
      expect(screen.queryByText('Enter a whole number from 0 to 50.') !== null, text).toBe(!ok);
    }
    await user.clear(margin);
    // An empty field is a problem too, and the button says why it is off.
    expect(button('Make PDF').disabled).toBe(true);
    expect(screen.queryByText('Enter a whole number from 0 to 50.')).not.toBeNull();
  });

  it('removes one image and all images', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    await user.click(button('Remove a.png'));
    expect(names()).toEqual(['b.jpg']);
    expect(status().textContent).toBe('a.png removed.');
    await user.click(button('Remove all'));
    expect(screen.queryByRole('list', { name: 'Images, one per page, in this order' })).toBeNull();
    expect(status().textContent).toBe('All images removed.');
    expect(button('Remove all').disabled).toBe(true);
    expect(button('Make PDF').disabled).toBe(true);
  });

  it('shows what is wrong with a file and keeps the others', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [
      image(png(30, 20), 'good.png'),
      image(new Uint8Array([1, 2, 3]), 'broken.png'),
    ]);
    await screen.findAllByText(/^broken\.png is not an image this tool can read/);
    // The first unreadable file is announced, not only written into the list.
    expect(alert().textContent).toMatch(/^broken\.png is not an image this tool can read/);
    expect(button('Make PDF').disabled).toBe(false);
    expect(screen.getByText(/^30 × 20 px/)).toBeDefined();
  });

  it('shows a photo that is stored sideways the way it is shown', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [image(jpegTurned(30, 20, 6), 'tilted.jpg', 'image/jpeg')]);
    await screen.findByText(/^20 × 30 px/);
  });

  it('treats a worker that fails while reading as an unreadable file', async () => {
    runners.pool = { run: () => Promise.reject(new Error('worker crashed')), terminate: vi.fn() };
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [image(png(30, 20), 'x.png')]);
    await screen.findAllByText(/^Your browser could not read x\.png/);
  });

  it('reports files that are not images', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [new File(['x'], 'a.txt', { type: 'text/plain' })]);
    expect(alert().textContent).toBe(
      '1 file was skipped because it is not a supported image (JPEG, PNG, WebP, GIF or BMP).',
    );
    await user.upload(input(view.main), [
      new File(['x'], 'a.txt', { type: 'text/plain' }),
      new File(['x'], 'b.txt', { type: 'text/plain' }),
    ]);
    expect(alert().textContent).toBe(
      '2 files were skipped because they are not supported images (JPEG, PNG, WebP, GIF or BMP).',
    );
  });

  it('refuses more images than a PDF takes and files over the size limit', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    const bytes = png(2, 2);
    const many = Array.from({ length: MAX_IMAGES + 1 }, (_, n) =>
      image(bytes, `f${String(n)}.png`),
    );
    await user.upload(input(view.main), many);
    expect(alert().textContent).toMatch(
      /^Some files were not added: one PDF takes at most 500 images/,
    );
    expect(names()).toHaveLength(MAX_IMAGES);

    const huge = image(bytes, 'huge.png');
    Object.defineProperty(huge, 'size', { value: MAX_IMAGE_BYTES });
    await user.click(button('Remove all'));
    await user.upload(input(view.main), [image(bytes, 'one.png'), huge]);
    expect(alert().textContent).toMatch(/^Some files were not added/);
    expect(names()).toEqual(['one.png']);
  }, 30_000);

  it('names the image the build found unusable, or all images when it is none in particular', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    const pool = runners.pool as Runner;
    const real = pool.run;
    pool.run = (job, options) =>
      job.kind === 'build'
        ? Promise.resolve({ kind: 'build', ok: false, issue: 'unsupported', index: 1 })
        : real(job, options);
    await user.click(button('Make PDF'));
    await waitFor(() => {
      expect(alert().textContent).toMatch(/^b\.jpg is not an image this tool can read/);
    });
    pool.run = (job, options) =>
      job.kind === 'build'
        ? Promise.resolve({ kind: 'build', ok: false, issue: 'out-of-memory' })
        : real(job, options);
    await user.click(button('Make PDF'));
    await waitFor(() => {
      expect(alert().textContent).toBe(
        'The browser ran out of memory while working on the images. Close other tabs or use fewer or smaller images.',
      );
    });
  });

  it('says so when the worker itself fails', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    const pool = runners.pool as Runner;
    const real = pool.run;
    pool.run = (job, options) =>
      job.kind === 'build' ? Promise.reject(new Error('worker died')) : real(job, options);
    await user.click(button('Make PDF'));
    await waitFor(() => {
      expect(alert().textContent).toContain('Nothing was uploaded');
    });
    expect(status().textContent).toBe('');
    expect(button('Make PDF').disabled).toBe(false);
  });

  it('shows progress while it works and stops when Cancel is pressed', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    const pool = runners.pool as Runner;
    const real = pool.run;
    pool.run = (job, options) => {
      if (job.kind !== 'build') {
        return real(job, options);
      }
      options?.onProgress?.({ completed: 1, total: 3 });
      return new Promise((_resolve, reject) => {
        options?.signal?.addEventListener('abort', () => {
          reject(new DOMException('aborted', 'AbortError'));
        });
      });
    };
    expect(button('Cancel').disabled).toBe(true);
    await user.click(button('Make PDF'));
    const bar = await screen.findByRole('progressbar', { name: 'Progress' });
    expect(bar.getAttribute('aria-valuetext')).toBe('1 of 3 steps');
    expect(status().textContent).toBe('Making the PDF…');
    expect(button('Make PDF').disabled).toBe(true);
    await user.click(button('Cancel'));
    await waitFor(() => {
      expect(status().textContent).toBe('Cancelled.');
    });
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(button('Make PDF').disabled).toBe(false);
  });

  it('keeps the note about refused files when the same drop also adds images', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [
      image(png(30, 20), 'a.png'),
      new File(['x'], 'note.txt', { type: 'text/plain' }),
    ]);
    await waitFor(() => {
      expect(status().textContent).toBe('1 image added.');
    });
    expect(alert().textContent).toMatch(/^1 file was skipped because it is not a supported image/);
    // The next drop starts clean.
    await user.upload(input(view.main), [image(png(30, 20), 'b.png')]);
    await waitFor(() => {
      expect(alert().textContent).toBe('');
    });
  });

  it('says both what was added and what was refused', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    const bytes = png(2, 2);
    const many = Array.from({ length: MAX_IMAGES + 1 }, (_, n) =>
      image(bytes, `f${String(n)}.png`),
    );
    await user.upload(input(view.main), many);
    expect(status().textContent).toBe('500 images added.');
    expect(alert().textContent).toMatch(/^Some files were not added/);
  }, 30_000);

  it('does not offer a PDF that was made from other choices than the ones on the page', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    const pool = runners.pool as Runner;
    const real = pool.run;
    let finish: (() => void) | undefined;
    pool.run = (job, options) => {
      if (job.kind !== 'build') {
        return real(job, options);
      }
      return new Promise((resolve) => {
        finish = (): void => {
          void real(job, options).then(resolve);
        };
      });
    };
    await user.click(button('Make PDF'));
    await screen.findByRole('progressbar', { name: 'Progress' });
    // The page size changes while the PDF is made.
    await user.selectOptions(screen.getByLabelText('Page size'), 'letter');
    finish?.();
    await waitFor(() => {
      expect(status().textContent).toBe(
        'The choices or the images changed, so the PDF is not up to date. Make it again.',
      );
    });
    expect(screen.queryByRole('link', { name: 'Download images.pdf' })).toBeNull();
    expect(button('Make PDF').disabled).toBe(false);
  });

  it('says so when the choices change after the PDF was made', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    await user.click(button('Make PDF'));
    await screen.findByRole('link', { name: 'Download images.pdf' });
    await user.selectOptions(screen.getByLabelText('Page size'), 'letter');
    expect(screen.queryByRole('link', { name: 'Download images.pdf' })).toBeNull();
    expect(status().textContent).toBe(
      'The choices or the images changed, so the PDF is not up to date. Make it again.',
    );
  });

  it('keeps a PDF when only an image that could not be read is removed', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [
      image(png(30, 20), 'good.png'),
      image(new Uint8Array([1, 2, 3]), 'broken.png'),
    ]);
    await waitFor(() => {
      expect(screen.queryByText('Reading file…')).toBeNull();
    });
    await user.click(button('Make PDF'));
    await screen.findByRole('link', { name: 'Download good.pdf' });
    await user.click(button('Remove broken.png'));
    expect(screen.getByRole('link', { name: 'Download good.pdf' })).toBeDefined();
  });

  it('keeps the focus where the next step is', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    const pool = runners.pool as Runner;
    const real = pool.run;
    let finish: (() => void) | undefined;
    pool.run = (job, options) =>
      job.kind !== 'build'
        ? real(job, options)
        : new Promise((resolve) => {
            finish = (): void => {
              void real(job, options).then(resolve);
            };
          });
    await user.click(button('Make PDF'));
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Cancel'));
    });
    finish?.();
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Make PDF'));
    });
    await user.click(button('Remove all'));
    await waitFor(() => {
      expect(document.activeElement?.hasAttribute('data-pick')).toBe(true);
    });
    await user.upload(input(view.main), [image(png(30, 20), 'a.png')]);
    await waitFor(() => {
      expect(screen.queryByText('Reading file…')).toBeNull();
    });
    await user.click(button('Remove a.png'));
    await waitFor(() => {
      expect(document.activeElement?.hasAttribute('data-pick')).toBe(true);
    });
  });

  it('works in German', async () => {
    const view = await openTool(manifest);
    const { i18n } = await import('../../src/i18n/index.ts');
    i18n.setLocale('de');
    await waitFor(() => {
      expect(view.main.textContent).toContain('Füge mindestens ein Bild hinzu');
    });
    const user = await addTwo(view.main);
    await user.click(button('a.png nach unten'));
    expect(status().textContent).toBe('a.png steht jetzt an Stelle 2 von 2.');
    await user.click(button('PDF erstellen'));
    await screen.findByRole('link', { name: 'images.pdf herunterladen' });
    i18n.setLocale('en');
  });

  it('stops its workers and frees its result when the page goes away', async () => {
    const view = await openTool(manifest);
    const user = await addTwo(view.main);
    await user.click(button('Make PDF'));
    await screen.findByRole('link', { name: 'Download images.pdf' });
    const pool = runners.pool as Runner;
    await user.click(screen.getByRole('link', { name: 'Tools' }));
    await waitFor(() => {
      expect(pool.terminate).toHaveBeenCalled();
    });
    expect(urls.revoked.length).toBeGreaterThan(0);
  });
});
