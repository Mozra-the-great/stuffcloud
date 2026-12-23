import { cleanup, fireEvent, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { sniffAnyImage } from '../../src/images/avif.ts';
import { MAX_FILE_BYTES } from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import type { PdfRunner } from '../../src/pdf/types.ts';
import manifest from '../../src/tools/image-pixelate/manifest.ts';
import { createPixelTask, transferOf } from '../../src/tools/image-pixelate/task.ts';
import type { PixelJob, PixelResult } from '../../src/tools/image-pixelate/types.ts';
import { png } from '../image-fixtures.ts';
import { pngOf } from '../metadata-builders.ts';
import { stubObjectUrls, stubWorkerCapability } from '../pdf-helpers.ts';
import { flat } from '../raster-helpers.ts';
import { openTool } from '../tool-helpers.ts';

interface Runner extends PdfRunner<PixelJob, PixelResult> {
  readonly calls: PixelJob[];
}

const runners = vi.hoisted((): { pool: unknown } => ({ pool: undefined }));

vi.mock('../../src/tools/image-pixelate/pool.ts', () => ({
  createPixelPool: () => runners.pool,
  POOL_SIZE: 2,
}));

const behaviour = { failEncode: false, failRender: false, rejectRun: '' };

/** A runner that does the work right here: the decoder makes a two-tone picture of the size the header says. */
function inProcess(): Runner {
  const calls: PixelJob[] = [];
  const task = createPixelTask({
    decode: async (file) => {
      const header = new Uint8Array(await file.slice(0, 4096).arrayBuffer());
      const info = sniffAnyImage(header);
      if (info === undefined) {
        throw new Error('not an image');
      }
      const raster: Raster = flat(info.width, info.height, [200, 40, 40, 255]);
      for (let at = 0; at < raster.data.length; at += 8) {
        raster.data.set([40, 40, 200, 255], at);
      }
      return raster;
    },
    encode: (raster) => {
      if (behaviour.failEncode) {
        return Promise.reject(new Error('encoder broke'));
      }
      return Promise.resolve(new Blob([pngOf(raster)], { type: 'image/png' }));
    },
  });
  return {
    calls,
    run: async (input, options) => {
      calls.push(input);
      if (behaviour.rejectRun === input.kind) {
        throw new Error('the worker died');
      }
      // What `postMessage` does to the settings: a reactive proxy of the page cannot be cloned.
      if (input.kind !== 'inspect') {
        structuredClone(input.settings);
      }
      if (options?.signal?.aborted === true) {
        throw new DOMException('aborted', 'AbortError');
      }
      if (behaviour.failRender && input.kind === 'render') {
        return { kind: 'render', ok: false, issue: 'failed' };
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
  behaviour.failEncode = false;
  behaviour.failRender = false;
  behaviour.rejectRun = '';
});

afterEach(() => {
  cleanup();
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

function live(role: 'status' | 'alert'): HTMLElement {
  const found = document.querySelector<HTMLElement>(`.live [role="${role}"]`);
  if (found === null) {
    throw new Error(`no ${role} region`);
  }
  return found;
}

const status = (): HTMLElement => live('status');
const alert = (): HTMLElement => live('alert');
const LONG = { timeout: 4000 } as const;

function select(label: string): HTMLSelectElement {
  const found = screen.getByLabelText(label);
  if (!(found instanceof HTMLSelectElement)) {
    throw new Error(`${label} is not a select`);
  }
  return found;
}

async function open(
  files: readonly File[] = [image(png(64, 32), 'a.png')],
): Promise<{ main: HTMLElement; user: ReturnType<typeof userEvent.setup> }> {
  const view = await openTool(manifest);
  const user = userEvent.setup({ applyAccept: false });
  await user.upload(input(view.main), [...files]);
  await waitFor(() => {
    expect(screen.queryByText('Reading file…')).toBeNull();
  });
  return { main: view.main, user };
}

const jobs = (kind: PixelJob['kind']): PixelJob[] =>
  (runners.pool as Runner).calls.filter((call) => call.kind === kind);

async function previewed(): Promise<void> {
  await waitFor(() => {
    expect(status().textContent).toMatch(/^Preview updated/);
  }, LONG);
}

const OUTDATED = 'The settings or the picture changed, so the PNG is out of date. Make it again.';

interface Held {
  held: () => number;
  release: () => void;
}

/** Lets the previews and the PNGs start only when the test says so: what is shown between two answers has all the time it needs. */
function hold(): Record<'render' | 'save', Held> {
  const runner = runners.pool as Runner;
  const run = runner.run.bind(runner);
  const waiting: Record<'render' | 'save', (() => void)[]> = { render: [], save: [] };
  vi.spyOn(runner, 'run').mockImplementation(async (job, options) => {
    const { kind } = job;
    if (kind !== 'inspect') {
      await new Promise<void>((resolve) => waiting[kind].push(resolve));
    }
    return run(job, options);
  });
  const of = (kind: 'render' | 'save'): Held => ({
    held: () => waiting[kind].length,
    release: () => {
      for (const go of waiting[kind].splice(0)) {
        go();
      }
    },
  });
  return { render: of('render'), save: of('save') };
}

describe('image-pixelate', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/image-pixelate with exactly one heading: its name', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/image-pixelate');
    expect(view.headings).toEqual(['Pixel art filter']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(screen.getByRole('button', { name: 'Make PNG' })).toHaveProperty('disabled', true);
    expect(screen.getByText('Add an image to begin.')).toBeDefined();
    expect(screen.queryByText('Settings')).toBeNull();
  });

  it('is found by search', async () => {
    const view = await openTool(manifest);
    expect(view.searchHits('pixel art')).toEqual(['image-pixelate']);
    expect(view.searchHits('dithering')).toContain('image-pixelate');
  });

  it('reads the picture, shows the settings with their defaults and draws the preview', async () => {
    await open();
    expect(status().textContent).toBe('a.png added.');
    expect(screen.getByText(/^64 × 32 px · /)).toBeDefined();
    expect(screen.getByRole('heading', { level: 2, name: 'Settings' })).toBeDefined();
    expect(select('Colours').value).toBe('16');
    expect(select('Dithering').value).toBe('none');
    expect(select('Size of the PNG').value).toBe('original');
    expect(screen.getByText('The PNG will be 64 × 32 px.')).toBeDefined();
    await previewed();
    expect(status().textContent).toBe('Preview updated: 64 × 32 cells, 2 colours.');
    expect(
      screen.getByRole('img', { name: 'Pixel art of a.png: 64 × 32 cells, 2 colours' }),
    ).toBeDefined();
    expect(put).toHaveBeenCalled();
    expect(jobs('render')).toHaveLength(1);
  });

  it('redraws once after the last of several changes, and says how large the PNG will be', async () => {
    const { user } = await open([image(png(200, 100), 'wide.png')]);
    await previewed();
    const before = jobs('render').length;
    const slider = screen.getByRole('slider', { name: /Cells across/ });
    await fireEvent.input(slider, { target: { value: '20' } });
    await fireEvent.input(slider, { target: { value: '25' } });
    await user.selectOptions(select('Size of the PNG'), '8');
    expect(screen.getByText('The PNG will be 200 × 104 px.')).toBeDefined();
    await waitFor(() => {
      expect(jobs('render').length).toBe(before + 1);
    }, LONG);
    const last = jobs('render').at(-1);
    expect(last?.kind === 'render' && last.settings).toEqual({
      columns: 25,
      colours: 16,
      dither: 'none',
      scale: 8,
    });
    await waitFor(() => {
      expect(status().textContent).toBe('Preview updated: 25 × 13 cells, 1 colour.');
    }, LONG);
  });

  it('offers dithering only while the colours are limited, and sends the choice', async () => {
    const { user } = await open();
    await previewed();
    expect(select('Dithering').disabled).toBe(false);
    expect(screen.getByText(/Mixes the colours of the palette/)).toBeDefined();
    await user.selectOptions(select('Dithering'), 'diffusion');
    await user.selectOptions(select('Colours'), '0');
    expect(select('Dithering').disabled).toBe(true);
    expect(
      screen.getByText('Dithering only does something when the colours are limited.'),
    ).toBeDefined();
    await waitFor(() => {
      const last = jobs('render').at(-1);
      expect(last?.kind === 'render' && last.settings.colours).toBe(0);
    }, LONG);
    const last = jobs('render').at(-1);
    expect(last?.kind === 'render' && last.settings.dither).toBe('diffusion');
  });

  it('makes the PNG with progress, offers the download and moves the focus', async () => {
    const { user } = await open();
    await previewed();
    await user.click(screen.getByRole('button', { name: 'Make PNG' }));
    const link = await screen.findByRole('link', { name: 'Download a_pixel.png' }, LONG);
    expect(link.getAttribute('href')).toBe('blob:test/1');
    expect(link.getAttribute('download')).toBe('a_pixel.png');
    expect(status().textContent).toMatch(/^Done: a_pixel\.png is ready, 64 × 32 px, /);
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(urls.created).toHaveLength(1);
    expect(jobs('save')).toHaveLength(1);
    expect(screen.getByRole('button', { name: 'Make PNG' })).toBe(document.activeElement);
  });

  it('shows the progress while the PNG is made and cancels on request', async () => {
    const { user } = await open();
    await previewed();
    const runner = runners.pool as Runner;
    const run = runner.run.bind(runner);
    let release: () => void = () => undefined;
    vi.spyOn(runner, 'run').mockImplementation(async (job, options) => {
      if (job.kind === 'save') {
        options?.onProgress?.({ completed: 1, total: 3 });
        await new Promise<void>((resolve, reject) => {
          release = resolve;
          options?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        });
      }
      return run(job, options);
    });
    await user.click(screen.getByRole('button', { name: 'Make PNG' }));
    const bar = await screen.findByRole('progressbar');
    expect(bar.getAttribute('aria-valuetext')).toBe('1 of 3 steps');
    expect(status().textContent).toBe('Making the PNG…');
    expect(screen.getByRole('button', { name: 'Make PNG' })).toHaveProperty('disabled', true);
    expect(screen.getByRole('button', { name: 'Cancel' })).toBe(document.activeElement);
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(status().textContent).toBe('Cancelled.');
    });
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    release();
  });

  it('calls the PNG out of date when the settings change, and drops its link', async () => {
    const { user } = await open();
    await previewed();
    await user.click(screen.getByRole('button', { name: 'Make PNG' }));
    await screen.findByRole('link', { name: 'Download a_pixel.png' }, LONG);
    const { render: previews, save: saves } = hold();
    await user.selectOptions(select('Colours'), '8');
    await waitFor(() => {
      expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    });
    expect(status().textContent).toBe(OUTDATED);
    expect(urls.revoked).toEqual(['blob:test/1']);
    // The preview of the same change comes by itself: it does not take the news about the PNG away (#365).
    await waitFor(() => {
      expect(previews.held()).toBe(1);
    }, LONG);
    previews.release();
    await waitFor(() => {
      expect(status().textContent).toMatch(/Preview updated/);
    });
    expect(status().textContent.startsWith(`${OUTDATED} Preview updated: `)).toBe(true);
    // A new PNG settles it: the next change of the picture has nothing to call out of date.
    await user.click(screen.getByRole('button', { name: 'Make PNG' }));
    await waitFor(() => {
      expect(saves.held()).toBe(1);
    });
    saves.release();
    await screen.findByRole('link', { name: 'Download a_pixel.png' }, LONG);
    expect(status().textContent).toMatch(/^Done: a_pixel\.png is ready/);
  });

  it('forgets that a PNG was out of date with its picture', async () => {
    const { main, user } = await open();
    await previewed();
    await user.click(screen.getByRole('button', { name: 'Make PNG' }));
    await screen.findByRole('link', { name: 'Download a_pixel.png' }, LONG);
    await user.selectOptions(select('Colours'), '8');
    await waitFor(() => {
      expect(status().textContent).toMatch(/out of date.*Preview updated/);
    }, LONG);
    await user.upload(input(main), image(png(32, 32), 'b.png'));
    await previewed();
  });

  it.each(['while it is made', 'once it is ready'] as const)(
    'says nothing about a late preview that would hide the news about the PNG: %s',
    async (when) => {
      const { render: previews, save: saves } = hold();
      const { user } = await open();
      await waitFor(() => {
        expect(previews.held()).toBe(1);
      }, LONG);
      await user.click(screen.getByRole('button', { name: 'Make PNG' }));
      expect(status().textContent).toBe('Making the PNG…');
      // The canvas is drawn when the preview is on the page.
      const drawn = async (): Promise<void> => {
        expect(put).not.toHaveBeenCalled();
        previews.release();
        await waitFor(() => {
          expect(put).toHaveBeenCalled();
        }, LONG);
      };
      if (when === 'while it is made') {
        await drawn();
        expect(status().textContent).toBe('Making the PNG…');
        await waitFor(() => {
          expect(saves.held()).toBe(1);
        });
        saves.release();
      } else {
        await waitFor(() => {
          expect(saves.held()).toBe(1);
        });
        saves.release();
        await screen.findByRole('link', { name: 'Download a_pixel.png' }, LONG);
        await drawn();
      }
      await screen.findByRole('link', { name: 'Download a_pixel.png' }, LONG);
      expect(status().textContent).toMatch(/^Done: a_pixel\.png is ready/);
    },
  );

  it('locks the settings, the picture and the picker while the PNG is made', async () => {
    const { user } = await open();
    await previewed();
    const runner = runners.pool as Runner;
    const run = runner.run.bind(runner);
    let release: () => void = () => undefined;
    vi.spyOn(runner, 'run').mockImplementation(async (job, options) => {
      if (job.kind === 'save') {
        await new Promise<void>((resolve) => {
          release = resolve;
        });
      }
      return run(job, options);
    });
    await user.click(screen.getByRole('button', { name: 'Make PNG' }));
    await screen.findByRole('progressbar');
    expect(select('Colours').disabled).toBe(true);
    expect(select('Dithering').disabled).toBe(true);
    expect(select('Size of the PNG').disabled).toBe(true);
    expect(screen.getByRole('button', { name: 'Remove a.png' })).toHaveProperty('disabled', true);
    release();
    await screen.findByRole('link', { name: 'Download a_pixel.png' }, LONG);
    expect(select('Colours').disabled).toBe(false);
  });

  it('refuses a size that is too large, and says why instead of making it', async () => {
    const { user } = await open([image(png(4000, 4000), 'huge.png')]);
    await fireEvent.input(screen.getByRole('slider', { name: /Cells across/ }), {
      target: { value: '512' },
    });
    await user.selectOptions(select('Size of the PNG'), '16');
    expect(screen.getByText(/This size is too large: at most 50 megapixels/)).toBeDefined();
    expect(screen.getByRole('button', { name: 'Make PNG' })).toHaveProperty('disabled', true);
    await user.selectOptions(select('Size of the PNG'), '1');
    expect(screen.getByRole('button', { name: 'Make PNG' })).toHaveProperty('disabled', false);
  });

  it('names a picture it cannot read, with the reason, and offers no settings', async () => {
    await open([image(new Uint8Array([1, 2, 3, 4]), 'x.png')]);
    expect(alert().textContent).toMatch(/^x\.png is not an image this tool can read/);
    expect(screen.queryByText('Settings')).toBeNull();
    expect(screen.getByRole('button', { name: 'Make PNG' })).toHaveProperty('disabled', true);
  });

  it('refuses a file over the size limit without reading it', async () => {
    const big = new File([new Uint8Array(MAX_FILE_BYTES + 1)], 'big.png', { type: 'image/png' });
    await open([big]);
    expect(alert().textContent).toMatch(/^big\.png is larger than /);
    expect(jobs('inspect')).toHaveLength(0);
  });

  it('keeps one picture: a second pick replaces the first, and a skipped file is said', async () => {
    const { main, user } = await open();
    await user.upload(input(main), [image(png(16, 16), 'b.png')]);
    await waitFor(() => {
      expect(screen.getByText(/^16 × 16 px · /)).toBeDefined();
    });
    expect(screen.queryByText('a.png')).toBeNull();
  });

  it('says that it takes one picture when more are dropped, and keeps the first', async () => {
    const view = await openTool(manifest);
    await fireEvent.change(input(view.main), {
      target: { files: [image(png(8, 8), 'a.png'), image(png(8, 8), 'b.png')] },
    });
    await waitFor(() => {
      expect(alert().textContent).toBe(
        '1 file was skipped: this tool takes one image (JPEG, PNG, WebP, GIF or BMP) at a time.',
      );
    });
    expect(screen.getByText('a.png')).toBeDefined();
    expect(screen.queryByText('b.png')).toBeNull();
  });

  it('removes the picture, announces it and gives the focus back to the picker', async () => {
    const { user } = await open();
    await previewed();
    await user.click(screen.getByRole('button', { name: 'Remove a.png' }));
    expect(status().textContent).toBe('a.png removed.');
    expect(screen.queryByText('Settings')).toBeNull();
    expect(screen.getByText('Add an image to begin.')).toBeDefined();
    await waitFor(() => {
      expect(document.activeElement?.hasAttribute('data-pick')).toBe(true);
    });
  });

  it('says so when the worker fails while reading, drawing or saving', async () => {
    behaviour.rejectRun = 'inspect';
    await open();
    expect(alert().textContent).toMatch(/^Your browser could not read or save a\.png/);
    cleanup();

    behaviour.rejectRun = 'render';
    const { user } = await open([image(png(8, 8), 'b.png')]);
    await waitFor(() => {
      expect(
        screen.getByText('The preview could not be drawn. The picture itself is fine.'),
      ).toBeDefined();
    }, LONG);
    behaviour.rejectRun = 'save';
    await user.click(screen.getByRole('button', { name: 'Make PNG' }));
    await waitFor(() => {
      expect(alert().textContent).toMatch(/^Something went wrong while making the pixel art/);
    }, LONG);
  });

  it('shows the reason a preview failed, and a failed save', async () => {
    behaviour.failRender = true;
    const { user } = await open();
    await waitFor(() => {
      expect(alert().textContent).toMatch(/^Your browser could not read or save a\.png/);
    }, LONG);
    behaviour.failRender = false;
    behaviour.failEncode = true;
    await user.click(screen.getByRole('button', { name: 'Make PNG' }));
    await waitFor(() => {
      expect(alert().textContent).toMatch(/^Your browser could not read or save a\.png/);
    }, LONG);
    expect(screen.queryByRole('progressbar')).toBeNull();
  });

  it('answers in German and keeps the controls named', async () => {
    const view = await openTool(manifest);
    const { i18n } = await import('../../src/i18n/index.ts');
    i18n.setLocale('de');
    expect(await screen.findByRole('button', { name: 'PNG erstellen' })).toBeDefined();
    expect(view.main.textContent).toContain('Füge ein Bild hinzu, um zu beginnen.');
    i18n.setLocale('en');
  });
});
