import { cleanup, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FORMAT_INFO } from '../../src/images/formats.ts';
import {
  MAX_FILE_BYTES,
  MAX_FILES,
  MAX_OUTPUT_BYTES,
  MAX_TOTAL_BYTES,
} from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import { sniffAnyImage } from '../../src/images/avif.ts';
import type { PdfRunner } from '../../src/pdf/types.ts';
import { createConvertTask, transferOf } from '../../src/tools/image-convert/task.ts';
import { LIVE_DELAY_MS } from '../../src/tools/image-convert/limits.ts';
import manifest from '../../src/tools/image-convert/manifest.ts';
import type { ConvertJob, ConvertResult } from '../../src/tools/image-convert/types.ts';
import { exifWith, jpegBlocks, type Names } from '../credit-builders.ts';
import { bmp, gif, jpeg, png, webp } from '../image-fixtures.ts';
import { avifFile, plainWebp, pngOf } from '../metadata-builders.ts';
import { stubObjectUrls, stubWorkerCapability } from '../pdf-helpers.ts';
import { flat } from '../raster-helpers.ts';
import { openTool } from '../tool-helpers.ts';

interface Runner extends PdfRunner<ConvertJob, ConvertResult> {
  readonly calls: ConvertJob[];
}

const runners = vi.hoisted((): { pool: unknown } => ({ pool: undefined }));

vi.mock('../../src/tools/image-convert/pool.ts', () => ({
  createConvertPool: () => runners.pool,
  POOL_SIZE: 2,
}));

/** What the fake codecs do: they can be made to fail, and the result of a lossy format can be made larger or smaller. */
const behaviour = { fail: false, failAvif: false, failFormat: '' };

/** A runner that does the work right here: the decoder makes a flat picture of the size the header says, the encoders make files of their own. */
function inProcess(): Runner {
  const calls: ConvertJob[] = [];
  let last: Raster = flat(1, 1, [0, 0, 0, 255]);
  const task = createConvertTask({
    decode: async (file) => {
      const header = new Uint8Array(await file.slice(0, 4096).arrayBuffer());
      const info = sniffAnyImage(header);
      if (info !== undefined) {
        const turned = info.orientation >= 5;
        last = flat(
          turned ? info.height : info.width,
          turned ? info.width : info.height,
          [10, 20, 30, 255],
        );
      }
      return last;
    },
    encode: (raster, format) => {
      if (behaviour.fail || behaviour.failFormat === format) {
        return Promise.reject(new Error('encoder broke'));
      }
      const mime = FORMAT_INFO[format].mime;
      const bytes =
        format === 'png'
          ? pngOf(raster)
          : format === 'jpeg'
            ? jpeg({ width: raster.width, height: raster.height })
            : plainWebp();
      return Promise.resolve(new Blob([bytes], { type: mime }));
    },
    encodeAvif: (raster) =>
      behaviour.failAvif
        ? Promise.reject(new Error('avif broke'))
        : Promise.resolve(
            new TextEncoder().encode(`avif:${String(raster.width)}x${String(raster.height)}`),
          ),
    optimisePng: (bytes) => Promise.resolve(new Uint8Array(bytes)),
  });
  return {
    calls,
    run: async (input, options) => {
      calls.push(input);
      // What `postMessage` does to the settings: a reactive proxy of the page cannot be cloned.
      if (input.kind === 'convert') {
        structuredClone(input.settings);
      }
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

class FakeImageData {
  constructor(
    readonly data: Uint8ClampedArray,
    readonly width: number,
    readonly height: number,
  ) {}
}

let urls: ReturnType<typeof stubObjectUrls>;
let put: ReturnType<typeof vi.fn>;

beforeEach(() => {
  runners.pool = inProcess();
  urls = stubObjectUrls();
  stubWorkerCapability();
  vi.stubGlobal('ImageData', FakeImageData);
  put = vi.fn();
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(
    (): never => ({ putImageData: put }) as never,
  );
  behaviour.fail = false;
  behaviour.failAvif = false;
  behaviour.failFormat = '';
});

afterEach(() => {
  vi.restoreAllMocks();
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

function button(name: string | RegExp): HTMLButtonElement {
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

function select(label: string): HTMLSelectElement {
  const found = screen.getByLabelText(label);
  if (!(found instanceof HTMLSelectElement)) {
    throw new Error(`${label} is not a select`);
  }
  return found;
}

const LONG = { timeout: 4000 } as const;

/** The first picture of the page is converted live (after a short delay); this waits for that. */
async function converted(name: string): Promise<HTMLElement> {
  return screen.findByRole('link', { name: `Download ${name}` }, LONG);
}

async function open(
  files: readonly File[] = [image(png(30, 20), 'a.png')],
): Promise<{ main: HTMLElement; user: ReturnType<typeof userEvent.setup> }> {
  const view = await openTool(manifest);
  const user = userEvent.setup({ applyAccept: false });
  await user.upload(input(view.main), [...files]);
  await waitFor(() => {
    expect(screen.queryByText('Reading file…')).toBeNull();
  });
  return { main: view.main, user };
}

const jobs = (kind: ConvertJob['kind']): ConvertJob[] =>
  (runners.pool as Runner).calls.filter((call) => call.kind === kind);

describe('image-convert', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/image-convert with exactly one heading: its name', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/image-convert');
    expect(view.headings).toEqual(['Convert and compress images']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(button('Convert all').disabled).toBe(true);
    expect(screen.getByText('Add at least one image to start.')).toBeDefined();
    // Nothing to compare before a picture is there.
    expect(screen.queryByText('Before and after')).toBeNull();
  });

  it('is found by search', async () => {
    const view = await openTool(manifest);
    expect(view.searchHits('convert and compress images')).toEqual(['image-convert']);
    expect(view.searchHits('exif')).toContain('image-convert');
  });

  it('says what happens to metadata and colour profiles, and keeps nothing by itself', async () => {
    await open();
    expect(screen.getByRole('heading', { level: 2, name: 'Metadata' })).toBeDefined();
    expect(
      screen.getByText(/The new files carry no metadata: no camera or phone data \(EXIF\)/),
    ).toBeDefined();
    expect(screen.getByText(/Only what you tick here is kept/)).toBeDefined();
    expect(screen.getByText(/Colours are converted to sRGB/)).toBeDefined();
    expect(screen.getByText(/does not name a profile/)).toBeDefined();
    expect(screen.getByText(/The old profile cannot be kept/)).toBeDefined();
    const group = screen.getByRole('group', { name: 'Keep from the original' });
    expect(within(group).getAllByRole<HTMLInputElement>('checkbox')).toHaveLength(2);
    for (const name of ['Author', 'Copyright notice']) {
      expect(within(group).getByLabelText<HTMLInputElement>(name).checked).toBe(false);
    }
    await converted('a_compressed.png');
    const job = jobs('convert').at(-1);
    expect(job?.kind === 'convert' && job.settings.keep).toEqual({
      author: false,
      copyright: false,
    });
    expect(document.querySelector('.kept')).toBeNull();
    expect(status().textContent).not.toMatch(/Kept|original names/);
  });

  describe('with something to keep', () => {
    const named = (names: Names, name: string): File =>
      image(jpegBlocks(jpeg({ width: 64, height: 48 }), { exif: exifWith(names) }), name);

    it('converts again when a box is ticked, and says in the row and in the live region what was kept', async () => {
      const { user } = await open([named({ author: 'Jane Example' }, 'a.jpg')]);
      await converted('a_compressed.jpg');
      await user.click(screen.getByLabelText('Author'));
      expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
      await converted('a_compressed.jpg');
      expect(screen.getByText('Kept: author “Jane Example”.')).toBeDefined();
      expect(status().textContent).toMatch(/^Original .* Kept: author “Jane Example”\.$/);
      await user.click(screen.getByLabelText('Copyright notice'));
      await converted('a_compressed.jpg');
      expect(
        screen.getByText('Kept: author “Jane Example”. The original has no copyright notice.'),
      ).toBeDefined();
      await user.click(screen.getByLabelText('Author'));
      await converted('a_compressed.jpg');
      expect(screen.getByText('The original has no copyright notice.')).toBeDefined();
    });

    it('shows a text that looks like markup as text', async () => {
      const { user } = await open([named({ author: '<img src=x>' }, 'a.jpg')]);
      await user.click(screen.getByLabelText('Author'));
      await converted('a_compressed.jpg');
      expect(screen.getByText('Kept: author “<img src=x>”.')).toBeDefined();
      expect(document.querySelector('.kept img')).toBeNull();
    });

    it('counts in the report how many files carry it', async () => {
      const files = [
        named({ author: 'Jane Example' }, 'a.jpg'),
        named({ copyright: 'Mine' }, 'b.jpg'),
        named({}, 'c.jpg'),
      ];
      const { user } = await open(files);
      await user.click(screen.getByLabelText('Author'));
      await user.click(button('Convert all'));
      await waitFor(() => {
        expect(status().textContent).toMatch(
          /^Done: 3 images converted, .* 1 file carries the author or copyright notice you wanted to keep\.$/,
        );
      }, LONG);
      await user.click(screen.getByLabelText('Copyright notice'));
      await user.click(button('Convert all'));
      await waitFor(() => {
        expect(status().textContent).toMatch(/ 2 files carry the author or copyright notice/);
      }, LONG);
      await user.click(button('Remove a.jpg'));
      await user.click(button('Remove b.jpg'));
      await user.click(button('Convert all'));
      await waitFor(() => {
        expect(status().textContent).toMatch(/No original names what you wanted to keep\.$/);
      }, LONG);
    });
  });

  it('keeps the place of the comparison while it is made, so the settings below do not move', async () => {
    const { user } = await open([image(png(2048, 64), 'wide.png')]);
    const place = (): string | undefined =>
      document.querySelector<HTMLElement>('.stage')?.getAttribute('style') ?? undefined;
    expect(screen.getByText('Converting for the preview…')).toBeDefined();
    const before = place();
    expect(before).toContain('1024px');
    expect(before).toContain('1024 / 32');
    expect(document.querySelector('.stage canvas')).toBeNull();
    const lines = document.querySelectorAll('.group .hint').length;
    await converted('wide_compressed.png');
    expect(document.querySelector('.stage canvas')).not.toBeNull();
    expect(place()).toBe(before);
    expect(document.querySelectorAll('.group .hint')).toHaveLength(lines);
    await user.click(screen.getByLabelText('Author'));
    expect(document.querySelector('.stage canvas')).toBeNull();
    expect(place()).toBe(before);
  });

  it('shows no result while something is pressed: it could move away from under the pointer', async () => {
    const { user } = await open();
    const box = screen.getByLabelText('Author');
    await user.pointer({ keys: '[MouseLeft>]', target: box });
    await waitFor(() => {
      expect(jobs('convert')).toHaveLength(1);
    }, LONG);
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    await user.pointer({ keys: '[/MouseLeft]', target: box });
    expect(await converted('a_compressed.png')).toBeDefined();
  });

  it('lists a picture with its size, converts it live and shows the sizes, the similarity and the picture', async () => {
    await open();
    expect(status().textContent).toBe('1 image added.');
    await converted('a_compressed.png');
    expect(
      screen.getByText(/^Original \d+\s?B, result \d+\s?B: /, { selector: 'p.hint' }),
    ).toBeDefined();
    expect(status().textContent).toMatch(/^Original /);
    expect(
      screen.getByText('The result has exactly the same pixels as the original.'),
    ).toBeDefined();
    expect(
      screen
        .getByRole('img', { name: 'Result for a.png, 30 × 20 px, PNG (lossless)' })
        .querySelector('canvas'),
    ).not.toBeNull();
    expect(put).toHaveBeenCalled();
    // The live job asked for the comparison on a picture of the preview size.
    const live = jobs('convert')[0];
    expect(live?.kind === 'convert' && live.compare).toBe(1024);
    expect(screen.getByText(/The size is that of the real result/)).toBeDefined();
  });

  it('shows the original, the result and the difference, and says how the difference is drawn', async () => {
    const { user } = await open();
    await converted('a_compressed.png');
    await user.click(screen.getByRole('radio', { name: 'Original' }));
    expect(screen.getByRole('img', { name: 'Original of a.png, 30 × 20 px' })).toBeDefined();
    expect(screen.queryByText(/every difference 8 times stronger/)).toBeNull();
    await user.click(screen.getByRole('radio', { name: 'Difference' }));
    expect(
      screen.getByRole('img', {
        name: /Difference between the original and the result for a\.png/,
      }),
    ).toBeDefined();
    expect(screen.getByText(/every difference 8 times stronger than it is/)).toBeDefined();
    await user.click(screen.getByRole('radio', { name: 'Result' }));
    expect(screen.getByRole('img', { name: /^Result for a\.png/ })).toBeDefined();
  });

  it('shows the PSNR in the language of the page when the result differs, and warns when the result is larger than the original', async () => {
    const runner = runners.pool as Runner;
    const run = runner.run.bind(runner);
    vi.spyOn(runner, 'run').mockImplementation(async (job, options) => {
      const output = await run(job, options);
      if (output.kind === 'convert' && output.ok && output.comparison !== undefined) {
        const noisy = flat(
          output.comparison.result.width,
          output.comparison.result.height,
          [14, 20, 30, 255],
        );
        return { ...output, comparison: { ...output.comparison, result: noisy, psnr: 41.96 } };
      }
      return output;
    });
    await open();
    await converted('a_compressed.png');
    expect(screen.getByText(/^Similarity \(PSNR\): 42\.0 dB/)).toBeDefined();
    const { i18n } = await import('../../src/i18n/index.ts');
    i18n.setLocale('de');
    expect(await screen.findByText(/\(PSNR\): 42,0 dB/)).toBeDefined();
    i18n.setLocale('en');
    expect(await screen.findByText(/^Similarity \(PSNR\): 42\.0 dB/)).toBeDefined();
    // The fake PNG of a flat picture is larger than the 33-byte header the test uses as the original.
    expect(screen.getByText(/The result is larger than the original/)).toBeDefined();
    expect(screen.getByText(/% larger\.$/, { selector: 'p.hint' })).toBeDefined();
  });

  it('says "smaller" with the percentage when the result is smaller', async () => {
    const file = new File([new Uint8Array([...png(30, 20), ...new Uint8Array(4000)])], 'big.png', {
      type: 'image/png',
    });
    await open([file]);
    await converted('big_compressed.png');
    expect(screen.getByText(/% smaller\.$/, { selector: 'p.hint' })).toBeDefined();
    expect(screen.queryByText(/The result is larger than the original/)).toBeNull();
  });

  it('says "the same size" within half a percent', async () => {
    const original = pngOf(flat(30, 20, [10, 20, 30, 255]));
    await open([image(original, 'same.png')]);
    await converted('same_compressed.png');
    expect(screen.getByText(/the same size\.$/, { selector: 'p.hint' })).toBeDefined();
    expect(original.length).toBeGreaterThan(0);
  });

  it('offers a quality for JPG, WebP and AVIF only, each starting at its own value', async () => {
    const { user } = await open();
    expect(screen.queryByLabelText('Quality')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'jpeg');
    expect(screen.getByLabelText<HTMLInputElement>('Quality').value).toBe('80');
    expect(
      screen.getByText('A JPG cannot be transparent: transparent parts become white.'),
    ).toBeDefined();
    await user.selectOptions(screen.getByLabelText('Save as'), 'webp');
    expect(screen.getByLabelText<HTMLInputElement>('Quality').value).toBe('80');
    expect(screen.queryByText(/cannot be transparent/)).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'avif');
    expect(screen.getByLabelText<HTMLInputElement>('Quality').value).toBe('60');
    expect(
      screen.getByText(/AVIF files are the smallest, but saving one takes a while/),
    ).toBeDefined();
    expect(screen.getByText(/Pictures above 25 megapixels cannot be saved as AVIF/)).toBeDefined();
    expect(screen.queryByLabelText('Smaller PNG files')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'png');
    expect(screen.queryByLabelText('Quality')).toBeNull();
    expect(screen.getByLabelText('Smaller PNG files')).toBeDefined();
    expect(screen.queryByText(/AVIF files are the smallest/)).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'same');
    expect(screen.queryByLabelText('Quality')).toBeNull();
  });

  it('offers the settings "same as the image" has for the pictures that are there', async () => {
    const { user } = await open([
      image(jpeg({ width: 64, height: 48 }), 'b.jpg', 'image/jpeg'),
      image(avifFile({ width: 8, height: 8 }), 'c.avif', 'image/avif'),
    ]);
    expect(screen.getByLabelText('Quality')).toBeDefined();
    expect(screen.getByText(/AVIF files are the smallest/)).toBeDefined();
    expect(screen.queryByLabelText('Smaller PNG files')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'png');
    expect(screen.queryByLabelText('Quality')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'same');
    expect(screen.getByLabelText('Quality')).toBeDefined();
  });

  it('converts a live picture again, with the new settings, after a short pause', async () => {
    const { user } = await open();
    await converted('a_compressed.png');
    const before = jobs('convert').length;
    await user.selectOptions(screen.getByLabelText('Save as'), 'jpeg');
    expect(status().textContent).toBe(
      'The settings changed, so the converted images were discarded.',
    );
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    await converted('a_converted.jpg');
    const jobsNow = jobs('convert');
    expect(jobsNow.length).toBe(before + 1);
    const last = jobsNow.at(-1);
    expect(last?.kind === 'convert' && last.settings).toEqual({
      format: 'jpeg',
      quality: 80,
      optimisePng: true,
      keep: { author: false, copyright: false },
    });
    expect(screen.getByRole('img', { name: 'Result for a.png, 30 × 20 px, JPG' })).toBeDefined();
    expect(LIVE_DELAY_MS).toBeGreaterThan(0);
  });

  it('sends the quality and the optimiser choice to the worker', async () => {
    const { user } = await open();
    await converted('a_compressed.png');
    await user.click(screen.getByLabelText('Smaller PNG files'));
    await user.selectOptions(screen.getByLabelText('Save as'), 'avif');
    await converted('a_converted.avif');
    const last = jobs('convert').at(-1);
    expect(last?.kind === 'convert' && last.settings).toEqual({
      format: 'avif',
      quality: 60,
      optimisePng: false,
      keep: { author: false, copyright: false },
    });
  });

  it('keeps the optimiser choice the visitor made and sends it with PNG', async () => {
    const { user } = await open();
    await converted('a_compressed.png');
    await user.click(screen.getByLabelText('Smaller PNG files'));
    await converted('a_compressed.png');
    const last = jobs('convert').at(-1);
    expect(last?.kind === 'convert' && last.settings.optimisePng).toBe(false);
  });

  it('converts all pictures, shows each result as it comes and reports before and after', async () => {
    const { user } = await open([
      image(png(30, 20), 'a.png'),
      image(jpeg({ width: 64, height: 48 }), 'b.jpg', 'image/jpeg'),
      image(webp('lossy', 9, 10), 'c.webp', 'image/webp'),
    ]);
    await user.click(button('Convert all'));
    await waitFor(() => {
      expect(status().textContent).toMatch(/^Done: 3 images converted, /);
    }, LONG);
    for (const name of ['a_compressed.png', 'b_compressed.jpg', 'c_compressed.webp']) {
      const link = screen.getByRole('link', { name: `Download ${name}` });
      expect(link.getAttribute('download')).toBe(name);
      expect(link.getAttribute('href')).toMatch(/^blob:/);
    }
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(button('Convert all').disabled).toBe(false);
    // The picture that is compared asked for a comparison, the others did not.
    const asks = jobs('convert').map((job) => job.kind === 'convert' && job.compare);
    expect(asks.filter((compare) => compare === 1024).length).toBeGreaterThanOrEqual(1);
    expect(asks).toContain(null);
  });

  it('makes a ZIP of several results with numbered names for equal ones, and a ZIP only for two or more', async () => {
    const { user } = await open([
      image(png(30, 20), 'a.png'),
      image(jpeg({ width: 64, height: 48 }), 'a.jpg', 'image/jpeg'),
      image(png(10, 10), 'b.png'),
    ]);
    expect(screen.queryByRole('link', { name: /ZIP/ })).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'webp');
    await user.click(button('Convert all'));
    const archive = await screen.findByRole('link', { name: /Download all as ZIP/ }, LONG);
    expect(archive.getAttribute('download')).toBe('images_converted.zip');
    await waitFor(() => {
      expect(status().textContent).toMatch(/^Done: 3 images converted, /);
    });
    for (const name of ['a_converted.webp', 'a_converted-2.webp', 'b_converted.webp']) {
      expect(screen.getByRole('link', { name: `Download ${name}` })).toBeDefined();
    }
    const zip = urls.created.at(-1);
    expect(zip?.type).toBe('application/zip');
    const head = new Uint8Array((await zip?.arrayBuffer()) ?? new ArrayBuffer(0)).subarray(0, 4);
    expect(Array.from(head)).toEqual([0x50, 0x4b, 0x03, 0x04]);
  });

  it('names GIF and BMP results as conversions and lets AVIF input stay AVIF', async () => {
    const { user } = await open([
      image(gif(5, 6), 'anim.gif', 'image/gif'),
      image(bmp(7, 8), 'scan.bmp', 'image/bmp'),
      image(avifFile({ width: 6, height: 6 }), 'photo.avif', 'image/avif'),
    ]);
    await user.click(button('Convert all'));
    await waitFor(() => {
      expect(status().textContent).toMatch(/^Done: 3 images converted, /);
    }, LONG);
    expect(screen.getByRole('link', { name: 'Download anim_converted.png' })).toBeDefined();
    expect(screen.getByRole('link', { name: 'Download scan_converted.png' })).toBeDefined();
    expect(screen.getByRole('link', { name: 'Download photo_compressed.avif' })).toBeDefined();
  });

  it('keeps a file that cannot be used in the list with its reason and converts the others', async () => {
    const { user } = await open([
      new File([new Uint8Array([1, 2, 3, 4])], 'broken.png', { type: 'image/png' }),
      image(png(30, 20), 'a.png'),
    ]);
    expect(
      screen.getByText(/broken\.png is not an image this tool can read/, { selector: '.problem' }),
    ).toBeDefined();
    expect(alert().textContent).toContain('broken.png');
    expect(button('Convert all').disabled).toBe(false);
    await user.click(button('Convert all'));
    await converted('a_compressed.png');
    expect(jobs('convert')).not.toHaveLength(0);
    expect(jobs('convert').every((job) => job.kind === 'convert' && job.file instanceof Blob)).toBe(
      true,
    );
  });

  it('cannot start with only unusable files', async () => {
    await open([new File([new Uint8Array([1, 2, 3, 4])], 'broken.png', { type: 'image/png' })]);
    expect(button('Convert all').disabled).toBe(true);
    expect(screen.getByText('Add at least one image to start.')).toBeDefined();
    expect(screen.queryByText('Before and after')).toBeNull();
  });

  it('says which picture failed and why, and counts it in the report', async () => {
    const { user } = await open([
      image(png(30, 20), 'a.png'),
      image(jpeg({ width: 64, height: 48 }), 'b.jpg', 'image/jpeg'),
    ]);
    await converted('a_compressed.png');
    behaviour.failFormat = 'jpeg';
    await user.click(button('Convert all'));
    await waitFor(() => {
      expect(status().textContent).toMatch(
        /^Done: 1 image converted, .* 1 could not be converted\.$/,
      );
    }, LONG);
    expect(
      screen.getByText(/Your browser could not read or save b\.jpg/, { selector: '.problem' }),
    ).toBeDefined();
    expect(screen.queryByRole('link', { name: 'Download b_compressed.jpg' })).toBeNull();
  });

  it('shows what the AVIF encoder could not do for the compared picture', async () => {
    behaviour.failAvif = true;
    const { user } = await open();
    await user.selectOptions(screen.getByLabelText('Save as'), 'avif');
    await waitFor(() => {
      expect(alert().textContent).toContain('a.png');
    }, LONG);
    expect(
      screen.getByText('The preview could not be drawn. The conversion itself may still work.'),
    ).toBeDefined();
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(button('Convert all').disabled).toBe(false);
  });

  it('refuses a picture too large for AVIF, and tells so with the limit', async () => {
    const { user } = await open([image(png(5000, 5001), 'huge.png')]);
    await user.selectOptions(screen.getByLabelText('Save as'), 'avif');
    await waitFor(() => {
      expect(alert().textContent).toBe(
        'huge.png has more than 25 megapixels, which is too many to save as AVIF. Choose another format.',
      );
    }, LONG);
  });

  it('says so when the comparison is unavailable but the file is fine', async () => {
    const runner = runners.pool as Runner;
    const run = runner.run.bind(runner);
    vi.spyOn(runner, 'run').mockImplementation(async (job, options) => {
      const output = await run(job, options);
      return output.kind === 'convert' && output.ok ? { ...output, comparison: undefined } : output;
    });
    await open();
    await converted('a_compressed.png');
    expect(screen.getByText(/The result could not be read back for the comparison/)).toBeDefined();
  });

  it('says so when the live conversion crashed', async () => {
    const runner = runners.pool as Runner;
    const run = runner.run.bind(runner);
    vi.spyOn(runner, 'run').mockImplementation((job, options) =>
      job.kind === 'convert' ? Promise.reject(new Error('worker crashed')) : run(job, options),
    );
    await open();
    await waitFor(() => {
      expect(alert().textContent).toContain('Your browser could not read or save a.png');
    }, LONG);
    expect(screen.getByText(/The preview could not be drawn/)).toBeDefined();
  });

  it('says so when the header read itself failed', async () => {
    vi.spyOn(runners.pool as Runner, 'run').mockRejectedValue(new Error('worker crashed'));
    await open();
    expect(alert().textContent).toContain('a.png');
    expect(button('Convert all').disabled).toBe(true);
  });

  it('shows a progress bar while converting, locks the settings, and cancels', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    const runner = runners.pool as Runner;
    vi.spyOn(runner, 'run').mockImplementation(
      (job, options) =>
        new Promise<ConvertResult>((_resolve, reject) => {
          if (job.kind !== 'convert') {
            reject(new Error('unexpected'));
            return;
          }
          options?.onProgress?.({ completed: 1, total: 3 });
          options?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        }),
    );
    await user.click(button('Convert all'));
    expect(status().textContent).toBe('Converting…');
    expect(screen.getByRole('progressbar')).toBeDefined();
    expect(button('Cancel').disabled).toBe(false);
    expect(select('Save as').disabled).toBe(true);
    expect(button('Remove all').disabled).toBe(true);
    expect(button('Remove a.png').disabled).toBe(true);
    expect(button('Convert all').disabled).toBe(true);
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Cancel'));
    });
    await user.click(button('Cancel'));
    await waitFor(() => {
      expect(status().textContent).toBe('Cancelled.');
    });
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(button('Convert all').disabled).toBe(false);
    expect(screen.queryByText('Converting…', { selector: '.meta' })).toBeNull();
  });

  it('moves the focus to the Convert button after a batch', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    await user.click(button('Convert all'));
    await waitFor(() => {
      expect(status().textContent).toMatch(/^Done: 2 images converted/);
    }, LONG);
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Convert all'));
    });
  });

  it('lets the visitor choose which picture to compare when there are several', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    await converted('a_compressed.png');
    expect(screen.getByRole('img', { name: /^Result for a\.png/ })).toBeDefined();
    await user.selectOptions(screen.getByLabelText('Picture to compare'), 'b.png');
    await screen.findByRole('img', { name: /^Result for b\.png, 10 × 10 px/ }, LONG);
    // Nothing to choose with one picture.
    await user.click(button('Remove b.png'));
    expect(screen.queryByLabelText('Picture to compare')).toBeNull();
  });

  it('gives a picture back what it had when its live conversion is aborted by choosing another one, and keeps a finished file', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    await converted('a_compressed.png');
    const runner = runners.pool as Runner;
    // From here on a conversion only ends by being aborted.
    vi.spyOn(runner, 'run').mockImplementation(
      (_job, options) =>
        new Promise<ConvertResult>((_resolve, reject) => {
          options?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        }),
    );
    const converting = (): HTMLElement | null =>
      screen.queryByText('Converting…', { selector: '.meta' });
    await user.selectOptions(screen.getByLabelText('Picture to compare'), 'b.png');
    await waitFor(() => {
      expect(converting()).not.toBeNull();
    });
    // The finished file of a stays while b is being converted.
    expect(screen.getByRole('link', { name: 'Download a_compressed.png' })).toBeDefined();
    // Back to a: b's conversion is aborted, and b is not left "converting".
    await user.selectOptions(screen.getByLabelText('Picture to compare'), 'a.png');
    await waitFor(() => {
      expect(converting()).toBeNull();
    });
    expect(screen.getByRole('link', { name: 'Download a_compressed.png' })).toBeDefined();
    expect(screen.queryByRole('link', { name: 'Download b_compressed.png' })).toBeNull();
    // And b can be compared again (nothing is stuck).
    vi.mocked(runner.run).mockRestore();
    await user.selectOptions(screen.getByLabelText('Picture to compare'), 'b.png');
    await screen.findByRole('img', { name: /^Result for b\.png, 10 × 10 px/ }, LONG);
  });

  it('moves the focus to the Remove button of the next picture when one is removed, and to the picker after the last', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    await user.click(button('Remove a.png'));
    expect(status().textContent).toBe('a.png removed.');
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Remove b.png'));
    });
    await user.click(button('Remove b.png'));
    await waitFor(() => {
      expect(document.activeElement?.hasAttribute('data-pick')).toBe(true);
    });
    expect(screen.queryByText('Before and after')).toBeNull();
  });

  it('removes all pictures, frees the downloads and announces it', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    await user.click(button('Convert all'));
    await screen.findByRole('link', { name: /Download all as ZIP/ }, LONG);
    const before = urls.revoked.length;
    await user.click(button('Remove all'));
    expect(status().textContent).toBe('All images removed.');
    expect(screen.queryByRole('list', { name: 'Images' })).toBeNull();
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(urls.revoked.length).toBeGreaterThan(before);
    expect(button('Convert all').disabled).toBe(true);
  });

  it('refuses files beyond the count, size and total limits, and says so', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    const many = Array.from({ length: MAX_FILES + 1 }, (_, n) =>
      image(png(2, 2), `p${String(n)}.png`),
    );
    await user.upload(input(view.main), many);
    await waitFor(() => {
      expect(screen.queryByText('Reading file…')).toBeNull();
    });
    expect(screen.getAllByRole('button', { name: /^Remove p/ })).toHaveLength(MAX_FILES);
    expect(alert().textContent).toMatch(/at most 100 images/);

    await user.click(button('Remove all'));
    const sized = (name: string, size: number): File => {
      const file = image(png(2, 2), name);
      Object.defineProperty(file, 'size', { value: size });
      return file;
    };
    await user.upload(input(view.main), [sized('huge.png', MAX_FILE_BYTES + 1)]);
    expect(screen.queryByRole('button', { name: 'Remove huge.png' })).toBeNull();
    expect(alert().textContent).toMatch(/128/);

    await user.upload(
      input(view.main),
      ['one', 'two', 'three', 'four', 'five'].map((name) => sized(`${name}.png`, MAX_FILE_BYTES)),
    );
    await waitFor(() => {
      expect(screen.queryByText('Reading file…')).toBeNull();
    });
    // Four of 128 MiB fill the total; a fifth does not fit.
    expect(MAX_FILE_BYTES * 4).toBe(MAX_TOTAL_BYTES);
    expect(screen.queryByRole('button', { name: 'Remove five.png' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Remove four.png' })).toBeDefined();
    expect(MAX_OUTPUT_BYTES).toBeGreaterThan(MAX_TOTAL_BYTES);
  });

  it('tells which dropped files are not images', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [new File(['text'], 'notes.txt', { type: 'text/plain' })]);
    expect(alert().textContent).toMatch(/^1 file was skipped because it is not a supported image/);
    expect(alert().textContent).toContain('AVIF');
  });

  it('fails the results that together pass the output limit, and says so', async () => {
    const { user } = await open([
      image(png(30, 20), 'a.png'),
      image(png(10, 10), 'b.png'),
      image(png(8, 8), 'c.png'),
    ]);
    const runner = runners.pool as Runner;
    const run = runner.run.bind(runner);
    let seen = 0;
    vi.spyOn(runner, 'run').mockImplementation(async (job, options) => {
      const output = await run(job, options);
      if (
        job.kind === 'convert' &&
        output.kind === 'convert' &&
        output.ok &&
        job.compare === null
      ) {
        seen += 1;
        if (seen === 2) {
          const big = new Blob([]);
          Object.defineProperty(big, 'size', { value: MAX_OUTPUT_BYTES });
          return { ...output, blob: big };
        }
      }
      return output;
    });
    await converted('a_compressed.png');
    await user.click(button('Convert all'));
    await waitFor(() => {
      expect(status().textContent).toMatch(/1 could not be converted\.$/);
    }, LONG);
    expect(screen.getByText(/The results are too large together: the limit is 1GB/)).toBeDefined();
  });

  it('stops the workers and frees the downloads when the page goes away', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    await user.click(button('Convert all'));
    await screen.findByRole('link', { name: /Download all as ZIP/ }, LONG);
    const pool = runners.pool as Runner;
    const before = urls.revoked.length;
    cleanup();
    expect(pool.terminate).toHaveBeenCalled();
    expect(urls.revoked.length).toBeGreaterThan(before);
  });

  it('has the German texts for what it shows', async () => {
    await open();
    await converted('a_compressed.png');
    const { i18n } = await import('../../src/i18n/index.ts');
    i18n.setLocale('de');
    expect(await screen.findByText('Vorher und nachher')).toBeDefined();
    expect(screen.getByRole('heading', { level: 2, name: 'Metadaten' })).toBeDefined();
    i18n.setLocale('en');
    within(document.body);
  });
});
