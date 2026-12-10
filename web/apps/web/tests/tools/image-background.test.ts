import { cleanup, fireEvent, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { sniffAnyImage } from '../../src/images/avif.ts';
import { MAX_FILE_BYTES } from '../../src/images/limits.ts';
import type { PdfRunner } from '../../src/pdf/types.ts';
import { AssetError } from '../../src/wasm/load.ts';
import { DOWNLOAD_BYTES, MODEL_SIDE, STEPS } from '../../src/tools/image-background/limits.ts';
import manifest from '../../src/tools/image-background/manifest.ts';
import type { Segmenter } from '../../src/tools/image-background/segmenter.ts';
import { createCutTask, transferOf } from '../../src/tools/image-background/task.ts';
import type { CutJob, CutResult } from '../../src/tools/image-background/types.ts';
import { png } from '../image-fixtures.ts';
import { pngOf } from '../metadata-builders.ts';
import { stubObjectUrls, stubWorkerCapability } from '../pdf-helpers.ts';
import { flat } from '../raster-helpers.ts';
import { openTool } from '../tool-helpers.ts';

interface Runner extends PdfRunner<CutJob, CutResult> {
  readonly calls: CutJob[];
}

const runners = vi.hoisted((): { pool: unknown } => ({ pool: undefined }));

vi.mock('../../src/tools/image-background/pool.ts', () => ({
  createCutPool: () => runners.pool,
  POOL_SIZE: 2,
}));

const behaviour = { rejectRun: '', modelFails: false, encodeFails: false, loaded: false };

/** The model is a stand-in that finds the left half of the picture: the page is what is tested here. */
function standInModel(): Segmenter {
  return {
    ready: () => behaviour.loaded,
    load: (onProgress) => {
      if (behaviour.modelFails) {
        return Promise.reject(new AssetError('the file could not be loaded (status 404)'));
      }
      onProgress(DOWNLOAD_BYTES / 2);
      onProgress(DOWNLOAD_BYTES);
      behaviour.loaded = true;
      return Promise.resolve();
    },
    run: () => {
      const matte = new Float32Array(MODEL_SIDE * MODEL_SIDE);
      for (let at = 0; at < matte.length; at += 1) {
        matte[at] = at % MODEL_SIDE < MODEL_SIDE / 2 ? 1 : 0;
      }
      return Promise.resolve(matte);
    },
  };
}

function inProcess(): Runner {
  const calls: CutJob[] = [];
  const task = createCutTask({
    decode: async (file) => {
      const header = new Uint8Array(await file.slice(0, 4096).arrayBuffer());
      const info = sniffAnyImage(header);
      if (info === undefined) {
        throw new Error('not an image');
      }
      return flat(info.width, info.height, [200, 40, 40, 255]);
    },
    encode: (raster) =>
      behaviour.encodeFails
        ? Promise.reject(new Error('encoder broke'))
        : Promise.resolve(new Blob([pngOf(raster)], { type: 'image/png' })),
    segmenter: standInModel(),
  });
  return {
    calls,
    run: async (input, options) => {
      calls.push(input);
      if (behaviour.rejectRun === input.kind) {
        throw new Error('the worker died');
      }
      if (input.kind === 'cut') {
        // What `postMessage` does to the settings: a reactive proxy of the page cannot be cloned.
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
  behaviour.rejectRun = '';
  behaviour.modelFails = false;
  behaviour.encodeFails = false;
  behaviour.loaded = false;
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

const HALF = Math.floor(DOWNLOAD_BYTES / 2);

const jobs = (kind: CutJob['kind']): CutJob[] =>
  (runners.pool as Runner).calls.filter((call) => call.kind === kind);

function select(label: string): HTMLSelectElement {
  const found = screen.getByLabelText(label);
  if (!(found instanceof HTMLSelectElement)) {
    throw new Error(`${label} is not a select`);
  }
  return found;
}

const cutButton = (): HTMLElement => screen.getByRole('button', { name: 'Remove background' });

describe('image-background', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/image-background with exactly one heading: its name', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/image-background');
    expect(view.headings).toEqual(['Remove image background']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(cutButton()).toHaveProperty('disabled', true);
    expect(screen.getByText('Add an image to begin.')).toBeDefined();
  });

  it('is found by search', async () => {
    const view = await openTool(manifest);
    expect(view.searchHits('remove image background')).toEqual(['image-background']);
    expect(view.searchHits('transparent png')).toContain('image-background');
  });

  it('reads the picture, shows it, and says what the first cut downloads', async () => {
    await open();
    expect(status().textContent).toBe('a.png added.');
    expect(screen.getByText(/^64 × 32 px · /)).toBeDefined();
    expect(select('Edges').value).toBe('soft');
    expect(screen.getByText(/Works best when one subject stands out/)).toBeDefined();
    expect(
      screen.getByText(/The first cut downloads the model once, about [\d.]+MB\./),
    ).toBeDefined();
    await waitFor(() => {
      expect(screen.getByRole('img', { name: 'The original picture a.png' })).toBeDefined();
    }, LONG);
    expect(put).toHaveBeenCalled();
    expect(cutButton()).toHaveProperty('disabled', false);
  });

  it('downloads the model, cuts, offers the PNG and moves the focus', async () => {
    const { user } = await open();
    await user.click(cutButton());
    const link = await screen.findByRole('link', { name: 'Download a_cutout.png' }, LONG);
    expect(link.getAttribute('download')).toBe('a_cutout.png');
    expect(status().textContent).toMatch(/^Done: a_cutout\.png is ready, 64 × 32 px, /);
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(
      screen.getByRole('img', {
        name: 'The picture a.png with the background removed, on a chequered backdrop',
      }),
    ).toBeDefined();
    expect(jobs('cut')).toHaveLength(1);
    expect(urls.created).toHaveLength(1);
    expect(cutButton()).toBe(document.activeElement);
    // The model is in the browser now: the page says so and promises no download.
    expect(
      screen.getByText('The model is already in this browser. Nothing is downloaded.'),
    ).toBeDefined();
  });

  it('shows each phase in the bar, with the bytes of the download, and speaks a phase once', async () => {
    const { user } = await open();
    const runner = runners.pool as Runner;
    const total = STEPS + DOWNLOAD_BYTES;
    let step: (completed: number) => void = () => undefined;
    let finish: () => void = () => undefined;
    vi.spyOn(runner, 'run').mockImplementation(async (job, options) => {
      if (job.kind !== 'cut') {
        return { kind: 'inspect', ok: true, format: 'png', width: 1, height: 1 };
      }
      step = (completed) => {
        options?.onProgress?.({ completed, total });
      };
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
      return { kind: 'cut', ok: false, issue: 'failed' };
    });
    await user.click(cutButton());
    const bar = await screen.findByRole('progressbar');
    const text = (): string => bar.getAttribute('aria-valuetext') ?? '';
    step(1);
    await waitFor(() => {
      expect(text()).toMatch(/^Downloading the model: 0B of /);
    });
    const spoken = status().textContent;
    expect(spoken).toMatch(/^Downloading the model: 0B of /);
    step(1 + HALF);
    await waitFor(() => {
      expect(text()).not.toMatch(/^Downloading the model: 0B of /);
    });
    expect(text()).toMatch(/^Downloading the model: /);
    expect(bar.getAttribute('aria-valuenow')).toBe(String(HALF));
    // The status is not repeated for every piece of the download.
    expect(status().textContent).toBe(spoken);
    step(1 + DOWNLOAD_BYTES);
    await waitFor(() => {
      expect(text()).toBe('Finding the subject…');
    });
    expect(status().textContent).toBe('Finding the subject…');
    expect(bar.getAttribute('aria-valuenow')).toBe('1');
    step(2 + DOWNLOAD_BYTES);
    await waitFor(() => {
      expect(text()).toBe('Cutting the background out…');
    });
    step(3 + DOWNLOAD_BYTES);
    await waitFor(() => {
      expect(text()).toBe('Saving the PNG…');
    });
    step(4 + DOWNLOAD_BYTES);
    await waitFor(() => {
      expect(text()).toBe('Almost done…');
    });
    finish();
    await waitFor(() => {
      expect(screen.queryByRole('progressbar')).toBeNull();
    });
  });

  it('sends the edges of the choice', async () => {
    const { user } = await open();
    await user.selectOptions(select('Edges'), 'sharp');
    await user.click(cutButton());
    await screen.findByRole('link', { name: 'Download a_cutout.png' }, LONG);
    const sent = jobs('cut')[0];
    expect(sent?.kind === 'cut' && sent.settings).toEqual({ edges: 'sharp' });
  });

  it('calls the result out of date when the edges change, and drops its link', async () => {
    const { user } = await open();
    await user.click(cutButton());
    await screen.findByRole('link', { name: 'Download a_cutout.png' }, LONG);
    await user.selectOptions(select('Edges'), 'sharp');
    await waitFor(() => {
      expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    });
    expect(status().textContent).toBe(
      'The picture or the settings changed, so the result is out of date. Cut it again.',
    );
    expect(urls.revoked).toEqual(['blob:test/1']);
    expect(screen.queryByRole('img', { name: /chequered/ })).toBeNull();
  });

  it('shows the progress while it works, locks the page and cancels on request', async () => {
    const { user } = await open();
    const runner = runners.pool as Runner;
    vi.spyOn(runner, 'run').mockImplementation(async (job, options) => {
      if (job.kind === 'cut') {
        options?.onProgress?.({ completed: 2, total: 4 });
        await new Promise<void>((_resolve, reject) => {
          options?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        });
      }
      return { kind: 'inspect', ok: true, format: 'png', width: 1, height: 1 };
    });
    await user.click(cutButton());
    const bar = await screen.findByRole('progressbar');
    expect(bar.getAttribute('aria-valuetext')).toBe('Cutting the background out…');
    expect(cutButton()).toHaveProperty('disabled', true);
    expect(screen.getByRole('button', { name: 'Remove a.png' })).toHaveProperty('disabled', true);
    expect(select('Edges').disabled).toBe(true);
    expect(screen.getByRole('button', { name: 'Cancel' })).toBe(document.activeElement);
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(status().textContent).toBe('Cancelled.');
    });
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(screen.getByText(/The first cut downloads the model once/)).toBeDefined();
    expect(cutButton()).toBe(document.activeElement);
  });

  it('names a model that could not be downloaded, and lets the visitor try again', async () => {
    behaviour.modelFails = true;
    const { user } = await open();
    await user.click(cutButton());
    await waitFor(() => {
      expect(alert().textContent).toBe(
        'The model could not be loaded. Check your connection and try again. Your picture was not uploaded.',
      );
    }, LONG);
    expect(screen.queryByRole('progressbar')).toBeNull();
    behaviour.modelFails = false;
    await user.click(cutButton());
    await screen.findByRole('link', { name: 'Download a_cutout.png' }, LONG);
  });

  it('says so when the worker fails while cutting', async () => {
    behaviour.rejectRun = 'cut';
    const { user } = await open();
    await user.click(cutButton());
    await waitFor(() => {
      expect(alert().textContent).toBe(
        'Something went wrong while cutting out the background. Nothing was uploaded. Please try again.',
      );
    }, LONG);
    expect(cutButton()).toBe(document.activeElement);
  });

  it('says so when the picture cannot be saved', async () => {
    behaviour.encodeFails = true;
    const { user } = await open();
    await user.click(cutButton());
    await waitFor(() => {
      expect(alert().textContent).toBe(
        'Your browser could not read or cut a.png. Try another picture. Nothing was uploaded.',
      );
    }, LONG);
  });

  it('names a picture it cannot read, with the reason, and offers nothing to cut', async () => {
    await open([image(new Uint8Array([1, 2, 3, 4]), 'x.png')]);
    expect(alert().textContent).toMatch(/^x\.png is not an image this tool can read/);
    expect(cutButton()).toHaveProperty('disabled', true);
    expect(screen.queryByText('Settings')).toBeNull();
  });

  it('says so when the worker fails while reading, and when only the copy for the page fails', async () => {
    behaviour.rejectRun = 'inspect';
    await open();
    expect(alert().textContent).toMatch(/^Your browser could not read or cut a\.png/);
    cleanup();
    behaviour.rejectRun = 'preview';
    const { user } = await open([image(png(8, 8), 'b.png')]);
    expect(screen.getByText(/^8 × 8 px · /)).toBeDefined();
    expect(screen.queryByRole('img', { name: /original/ })).toBeNull();
    behaviour.rejectRun = '';
    await user.click(cutButton());
    await screen.findByRole('link', { name: 'Download b_cutout.png' }, LONG);
  });

  it('refuses a file over the size limit without reading it', async () => {
    const big = new File([new Uint8Array(MAX_FILE_BYTES + 1)], 'big.png', { type: 'image/png' });
    await open([big]);
    expect(alert().textContent).toMatch(/^big\.png is larger than /);
    expect(jobs('inspect')).toHaveLength(0);
  });

  it('takes one picture: a second pick replaces the first and a second dropped file is said', async () => {
    const { main, user } = await open();
    await user.upload(input(main), [image(png(16, 16), 'b.png')]);
    await waitFor(() => {
      expect(screen.getByText(/^16 × 16 px · /)).toBeDefined();
    });
    expect(screen.queryByText('a.png')).toBeNull();
    await fireEvent.change(input(main), {
      target: { files: [image(png(8, 8), 'c.png'), image(png(8, 8), 'd.png')] },
    });
    await waitFor(() => {
      expect(alert().textContent).toBe(
        '1 file was skipped: this tool takes one image (JPEG, PNG, WebP, GIF or BMP) at a time.',
      );
    });
    expect(screen.getByText('c.png')).toBeDefined();
  });

  it('removes the picture, announces it and gives the focus back to the picker', async () => {
    const { user } = await open();
    await user.click(screen.getByRole('button', { name: 'Remove a.png' }));
    expect(status().textContent).toBe('a.png removed.');
    expect(screen.getByText('Add an image to begin.')).toBeDefined();
    expect(screen.queryByText('Settings')).toBeNull();
    await waitFor(() => {
      expect(document.activeElement?.hasAttribute('data-pick')).toBe(true);
    });
  });

  it('answers in German', async () => {
    const view = await openTool(manifest);
    const { i18n } = await import('../../src/i18n/index.ts');
    i18n.setLocale('de');
    expect(await screen.findByRole('button', { name: 'Hintergrund entfernen' })).toBeDefined();
    expect(view.main.textContent).toContain('Füge ein Bild hinzu, um zu beginnen.');
    i18n.setLocale('en');
  });
});
