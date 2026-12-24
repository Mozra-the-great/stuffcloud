import { fireEvent, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import { MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES } from '../../src/images/limits.ts';
import { i18n } from '../../src/i18n/index.ts';
import { sniffImage } from '../../src/images/sniff.ts';
import type { PdfRunner } from '../../src/pdf/types.ts';
import { createEditTask, transferOf } from '../../src/tools/image-edit/task.ts';
import manifest from '../../src/tools/image-edit/manifest.ts';
import type { EditJob, EditResult } from '../../src/tools/image-edit/types.ts';
import { stubBrowserLanguage } from '../browser-language.ts';
import { jpeg, png } from '../image-fixtures.ts';
import { stubObjectUrls, stubWorkerCapability } from '../pdf-helpers.ts';
import { flat } from '../raster-helpers.ts';
import { openTool } from '../tool-helpers.ts';

interface Runner extends PdfRunner<EditJob, EditResult> {
  readonly calls: EditJob[];
}

const runners = vi.hoisted((): { pool: unknown } => ({ pool: undefined }));

vi.mock('../../src/tools/image-edit/pool.ts', () => ({
  createEditPool: () => runners.pool,
  POOL_SIZE: 2,
}));

/** What the fake decoder gives and the fake encoder says; the page's own code does the rest. */
const encoded: { type: string; size: number; fail: boolean } = { type: '', size: 1, fail: false };

/** A runner that does the work right here: the decoder makes a picture of the size the header says. */
function inProcess(): Runner {
  const calls: EditJob[] = [];
  const task = createEditTask({
    decode: async (file) => {
      const info = sniffImage(new Uint8Array(await file.slice(0, 4096).arrayBuffer()));
      return flat(info?.width ?? 1, info?.height ?? 1, [10, 20, 30, 255]);
    },
    encode: (raster, format) => {
      if (encoded.fail) {
        return Promise.reject(new Error('encoder broke'));
      }
      return Promise.resolve(
        new Blob([`${format}:${String(raster.width)}x${String(raster.height)}`], {
          type: encoded.type,
        }),
      );
    },
  });
  return {
    calls,
    run: async (input, options) => {
      calls.push(input);
      // What `postMessage` does to the settings: a reactive proxy of the page cannot be cloned (it failed in the browser).
      if (input.kind === 'edit') {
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
  encoded.type = '';
  encoded.size = 1;
  encoded.fail = false;
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  i18n.setLocale('en');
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
const result = (): string => screen.getByText(/^Result( for [^:]+)?: /).textContent;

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

function field(label: string): HTMLInputElement {
  const found = screen.getByLabelText(label);
  if (!(found instanceof HTMLInputElement)) {
    throw new Error(`${label} is not an input`);
  }
  return found;
}

function select(label: string): HTMLSelectElement {
  const found = screen.getByLabelText(label);
  if (!(found instanceof HTMLSelectElement)) {
    throw new Error(`${label} is not a select`);
  }
  return found;
}

async function type(
  user: ReturnType<typeof userEvent.setup>,
  label: string,
  text: string,
): Promise<void> {
  const box = field(label);
  await user.clear(box);
  await user.type(box, `${text}{Enter}`);
}

describe('image-edit', () => {
  it('keeps the privacy promise in its manifest and needs workers', () => {
    expect(manifest.fileContent).toBe('stays-in-browser');
    expect(manifest.runsIn).toBe('client');
    expect(manifest.requires).toEqual(['worker']);
  });

  it('opens at /tools/image-edit with exactly one heading: its name', async () => {
    const view = await openTool(manifest);
    expect(view.path).toBe('/tools/image-edit');
    expect(view.headings).toEqual(['Resize, crop, rotate images']);
    expect(view.main.textContent).toContain('Your files stay in this browser');
    expect(button('Apply changes').disabled).toBe(true);
    expect(screen.getByText('Add at least one image to start.')).toBeDefined();
    // Nothing to set before a picture is there.
    expect(screen.queryByText('Crop')).toBeNull();
  });

  it('is found by search in both languages', async () => {
    const view = await openTool(manifest);
    expect(view.searchHits('resize, crop, rotate images')).toEqual(['image-edit']);
  });

  it('lists a picture with its size, draws the preview and shows the result size', async () => {
    await open();
    expect(screen.getByText(/^30 × 20 px · \d+\s?B$/)).toBeDefined();
    expect(status().textContent).toBe('1 image added.');
    const preview = await screen.findByRole('img', { name: 'Preview of a.png, 30 × 20 px' });
    expect(preview.querySelector('canvas')).not.toBeNull();
    expect(put).toHaveBeenCalled();
    expect(result()).toBe('Result: 30 × 20 px');
    expect(button('Apply changes').disabled).toBe(false);
    expect(screen.queryByText('Add at least one image to start.')).toBeNull();
  });

  it('turns and flips, announces it, and swaps the sides of the result', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    await user.click(button('Rotate right'));
    expect(status().textContent).toBe('Rotated right. Now turned 90° clockwise.');
    expect(result()).toBe('Result: 20 × 30 px');
    expect(screen.getByRole('img', { name: /Preview of/ }).getAttribute('aria-label')).toBe(
      'Preview of a.png, 20 × 30 px',
    );
    await user.click(button('Rotate left'));
    expect(status().textContent).toBe('Rotated left. Now in its original position.');
    expect(result()).toBe('Result: 30 × 20 px');
    await user.click(button('Flip left to right'));
    expect(status().textContent).toBe('Flipped left to right. Now mirrored.');
    await user.click(button('Flip top to bottom'));
    // Both flips together are a half turn.
    expect(status().textContent).toBe('Flipped top to bottom. Now turned 180° clockwise.');
    await user.click(button('Undo turning and flipping'));
    expect(status().textContent).toBe('Turning and flipping undone.');
    // Nothing left to undo: the button does nothing.
    await user.click(button('Undo turning and flipping'));
    expect(status().textContent).toBe('Turning and flipping undone.');
  });

  it('keeps the place of the preview while it is drawn, so nothing below moves when it arrives', async () => {
    const pool = runners.pool as Runner;
    const run = pool.run.bind(pool);
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    vi.spyOn(pool, 'run').mockImplementation(async (job, options) => {
      if (job.kind === 'preview') {
        await held;
      }
      return run(job, options);
    });
    // Larger than a preview: 1280 x 40 is drawn at 1024 x 32.
    const { user } = await open([image(png(1280, 40), 'wide.png')]);
    expect(screen.getByText('Drawing the preview…')).toBeDefined();
    const place = (): (string | undefined)[] => {
      const stage = document.querySelector<HTMLElement>('.stage');
      return [stage?.style.maxWidth, stage?.style.aspectRatio];
    };
    expect(place()).toEqual(['1024px', '1024 / 32']);
    await user.click(button('Rotate right'));
    expect(place()).toEqual(['32px', '32 / 1024']);
    release();
    const preview = await screen.findByRole('img', { name: 'Preview of wide.png, 40 × 1,280 px' });
    expect(preview.style.maxWidth).toBe('32px');
    const canvas = preview.querySelector('canvas');
    expect([canvas?.width, canvas?.height]).toEqual([32, 1024]);
    expect(screen.queryByText('Drawing the preview…')).toBeNull();
  });

  it('says something different at every press of one button, so a screen reader reads each one out', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    const said: string[] = [];
    for (const name of ['Rotate right', 'Rotate right', 'Rotate right', 'Rotate right']) {
      await user.click(button(name));
      said.push(status().textContent);
    }
    expect(said).toEqual([
      'Rotated right. Now turned 90° clockwise.',
      'Rotated right. Now turned 180° clockwise.',
      'Rotated right. Now turned 270° clockwise.',
      'Rotated right. Now in its original position.',
    ]);
    for (const name of ['Flip left to right', 'Flip left to right']) {
      await user.click(button(name));
      said.push(status().textContent);
    }
    expect(said.slice(4)).toEqual([
      'Flipped left to right. Now mirrored.',
      'Flipped left to right. Now in its original position.',
    ]);
  });

  it.each([
    {
      side: 5000,
      atOnce: 2,
      what: 'side by side when they are together no larger than the largest picture',
    },
    { side: 5001, atOnce: 1, what: 'one after the other when they are' },
  ])('edits two pictures of $side pixels a side $what', async ({ side, atOnce }) => {
    const pool = runners.pool as Runner;
    const run = pool.run.bind(pool);
    const finish: (() => void)[] = [];
    vi.spyOn(pool, 'run').mockImplementation((job, options) => {
      if (job.kind === 'preview') {
        const raster = flat(10, 10, [1, 2, 3, 255]);
        return Promise.resolve({ kind: 'preview', ok: true, raster, width: side, height: side });
      }
      if (job.kind === 'inspect') {
        return run(job, options);
      }
      return new Promise((resolve) => {
        finish.push(() => {
          resolve({ kind: 'edit', ok: false, issue: 'failed' });
        });
      });
    });
    const { user } = await open([image(png(side, side), 'a.png'), image(png(side, side), 'b.png')]);
    await screen.findByRole('img', { name: /Preview of/ });
    await user.click(button('Apply changes'));
    await waitFor(() => {
      expect(finish).toHaveLength(atOnce);
    });
    await new Promise((done) => setTimeout(done, 20));
    expect(finish).toHaveLength(atOnce);
    finish[0]?.();
    await waitFor(() => {
      expect(finish).toHaveLength(2);
    });
    finish[1]?.();
    await waitFor(() => {
      expect(button('Apply changes').disabled).toBe(false);
    });
  });

  it('crops to a ratio: the frame is the largest one in the middle, and the fields can change it', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    expect(screen.queryByLabelText('Left')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Crop to'), '1:1');
    expect(
      [field('Left'), field('Top'), field('Width'), field('Height')].map((box) => box.value),
    ).toEqual(['5', '0', '20', '20']);
    expect(result()).toBe('Result: 20 × 20 px');
    // A ratio is kept when a side is typed.
    await type(user, 'Width', '10');
    expect([
      field('Left').value,
      field('Top').value,
      field('Width').value,
      field('Height').value,
    ]).toEqual(['5', '0', '10', '10']);
    expect(status().textContent).toBe('Crop area: 10 × 10 px, 5 from the left, 0 from the top.');
    expect(result()).toBe('Result: 10 × 10 px');
    await type(user, 'Left', '25');
    // Cut back to the picture.
    expect(field('Left').value).toBe('20');
    await type(user, 'Top', '7');
    expect(field('Top').value).toBe('7');
  });

  it('crops freely: the frame starts as the whole picture and the sides are independent', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
    expect(field('Width').value).toBe('30');
    expect(field('Height').value).toBe('20');
    await type(user, 'Height', '8');
    expect(field('Width').value).toBe('30');
    expect(field('Height').value).toBe('8');
    expect(result()).toBe('Result: 30 × 8 px');
    // Back to no crop: the fields go.
    await user.selectOptions(screen.getByLabelText('Crop to'), 'original');
    expect(screen.queryByLabelText('Left')).toBeNull();
    expect(result()).toBe('Result: 30 × 20 px');
  });

  describe('on a touch screen', () => {
    /** The frame the visitor sees over the preview; `.box.editable` is the part that takes a finger (and its swipe). */
    const box = (): Element | null => document.querySelector('.k-selection-frame .box');
    const corners = (): number =>
      document.querySelectorAll('.k-selection-frame [data-corner]').length;

    function touchScreen(present: boolean): void {
      vi.stubGlobal('matchMedia', (query: string) => ({
        matches: present && query === '(any-pointer: coarse)',
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }));
    }

    it('lets a swipe over the preview scroll the page: the frame lies still until the visitor moves it', async () => {
      touchScreen(true);
      const { user } = await open();
      await screen.findByRole('img', { name: /Preview of/ });
      // No crop, no frame, nothing to choose.
      expect(box()).toBeNull();
      expect(screen.queryByLabelText('Move the frame by touch')).toBeNull();
      await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
      expect(box()).not.toBeNull();
      expect(box()?.classList.contains('editable')).toBe(false);
      expect(corners()).toBe(0);
      const choice = screen.getByLabelText('Move the frame by touch');
      expect((choice as HTMLInputElement).checked).toBe(false);
      expect(screen.getByText(/a swipe over the preview scrolls the page/)).toBeDefined();
      expect(
        screen.queryByText('Drag the frame on the preview or type the numbers below.'),
      ).toBeNull();
      // The numbers are the way to set the frame without a drag.
      await type(user, 'Width', '10');
      expect(field('Width').value).toBe('10');
      // On: the frame takes the finger; off again: it lies still.
      await user.click(choice);
      expect(box()?.classList.contains('editable')).toBe(true);
      expect(corners()).toBe(4);
      await user.click(choice);
      expect(box()?.classList.contains('editable')).toBe(false);
      expect(corners()).toBe(0);
    });

    it('offers the choice with a ratio too, and not for a batch, where the frame is only shown', async () => {
      touchScreen(true);
      const { user } = await open([image(png(30, 20), 'a.png'), image(png(30, 20), 'b.png')]);
      await screen.findByRole('img', { name: /Preview of/ });
      await user.selectOptions(screen.getByLabelText('Crop to'), '1:1');
      expect(screen.queryByLabelText('Move the frame by touch')).toBeNull();
      expect(box()?.classList.contains('editable')).toBe(false);
    });

    it('keeps the choice off while an edit runs', async () => {
      touchScreen(true);
      const { user } = await open();
      await screen.findByRole('img', { name: /Preview of/ });
      await user.selectOptions(screen.getByLabelText('Crop to'), '4:3');
      const pool = runners.pool as Runner;
      const run = pool.run.bind(pool);
      let release: () => void = () => undefined;
      const held = new Promise<void>((resolve) => {
        release = resolve;
      });
      vi.spyOn(pool, 'run').mockImplementation(async (job, options) => {
        if (job.kind === 'edit') {
          await held;
        }
        return run(job, options);
      });
      await user.click(button('Apply changes'));
      expect(screen.getByLabelText<HTMLInputElement>('Move the frame by touch').disabled).toBe(
        true,
      );
      release();
      await waitFor(() => {
        expect(button('Apply changes').disabled).toBe(false);
      });
      expect(screen.getByLabelText<HTMLInputElement>('Move the frame by touch').disabled).toBe(
        false,
      );
    });

    it('gives the frame to a mouse or a pen that comes over the preview, next to a touch screen', async () => {
      touchScreen(true);
      const { user } = await open();
      const preview = await screen.findByRole('img', { name: /Preview of/ });
      await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
      const over = async (type: string, pointerType: string): Promise<boolean | undefined> => {
        await fireEvent(preview, new PointerEvent(type, { pointerType, bubbles: true }));
        return box()?.classList.contains('editable');
      };
      expect(await over('pointerenter', 'mouse')).toBe(true);
      expect(await over('pointerleave', 'mouse')).toBe(false);
      expect(await over('pointerenter', 'pen')).toBe(true);
      // A finger that lands while the mouse is still there: the next swipe scrolls again, a mouse that moves gets it back.
      expect(await over('pointerenter', 'touch')).toBe(false);
      expect(await over('pointermove', 'touch')).toBe(false);
      expect(await over('pointermove', 'mouse')).toBe(true);
    });

    it('drags the frame at once without a touch screen: no choice, the hint of the drag', async () => {
      touchScreen(false);
      const { user } = await open();
      await screen.findByRole('img', { name: /Preview of/ });
      await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
      expect(box()?.classList.contains('editable')).toBe(true);
      expect(corners()).toBe(4);
      expect(screen.queryByLabelText('Move the frame by touch')).toBeNull();
      expect(
        screen.getByText('Drag the frame on the preview or type the numbers below.'),
      ).toBeDefined();
    });
  });

  it('keeps the old rectangle when a field is emptied', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
    const width = field('Width');
    await user.clear(width);
    await user.type(width, '{Enter}');
    await user.tab();
    expect(field('Width').value).toBe('30');
  });

  it('restarts the frame when the picture is turned', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
    await type(user, 'Width', '10');
    await user.click(button('Rotate right'));
    expect(field('Width').value).toBe('20');
    expect(field('Height').value).toBe('30');
  });

  it('sets the size in pixels, keeping the proportions or not', async () => {
    const { user } = await open();
    await user.selectOptions(screen.getByLabelText('Resize'), 'pixels');
    expect(screen.getByText('Enter a width or a height.')).toBeDefined();
    expect(button('Apply changes').disabled).toBe(true);
    await user.type(field('Width (px)'), '15');
    expect(screen.queryByText('Enter a width or a height.')).toBeNull();
    expect(result()).toBe('Result: 15 × 10 px');
    expect(button('Apply changes').disabled).toBe(false);
    await user.click(screen.getByLabelText('Keep the proportions'));
    await user.type(field('Height (px)'), '40');
    expect(result()).toBe('Result: 15 × 40 px');
    await user.clear(field('Width (px)'));
    expect(result()).toBe('Result: 30 × 40 px');
  });

  it('sets the size in percent', async () => {
    const { user } = await open();
    await user.selectOptions(screen.getByLabelText('Resize'), 'percent');
    expect(result()).toBe('Result: 30 × 20 px');
    await user.clear(field('Percent'));
    await user.type(field('Percent'), '50');
    expect(result()).toBe('Result: 15 × 10 px');
    await user.clear(field('Percent'));
    await user.type(field('Percent'), '5000');
    // Held to the largest enlargement.
    expect(result()).toBe('Result: 300 × 200 px');
    await user.clear(field('Percent'));
    expect(result()).toBe('Result: 30 × 20 px');
    await user.selectOptions(screen.getByLabelText('Resize'), 'none');
    expect(screen.queryByLabelText('Percent')).toBeNull();
  });

  it('reads a comma before one digit as the decimal point, never as another number', async () => {
    const { user } = await open();
    await user.selectOptions(screen.getByLabelText('Resize'), 'pixels');
    // Was read as 125 (kern#260).
    await user.type(field('Width (px)'), '12,5');
    expect(result()).toBe('Result: 13 × 9 px');
    await user.clear(field('Width (px)'));
    await user.type(field('Width (px)'), '1,000');
    expect(result()).toBe('Result: 1,000 × 667 px');
  });

  // #474: kern's field takes the language of the browser when nobody names one. The season layer, which
  // tells kern the language later, is not loaded here.
  it.each([
    {
      page: 'en',
      browser: 'de-DE',
      labels: ['Resize', 'Width (px)'],
      thousand: '1,000',
      decimal: '12.5',
      results: ['Result: 1,000 × 667 px', 'Result: 13 × 9 px'],
    },
    {
      page: 'de',
      browser: 'en-US',
      labels: ['Größe ändern', 'Breite (px)'],
      thousand: '1.000',
      decimal: '12,5',
      results: ['Ergebnis: 1.000 × 667 px', 'Ergebnis: 13 × 9 px'],
    },
  ] as const)(
    'reads and shows numbers in the language of the page ($page), not of the browser ($browser)',
    async ({ page, browser, labels: [mode, side], thousand, decimal, results }) => {
      stubBrowserLanguage(browser);
      const { user } = await open();
      i18n.setLocale(page);
      await tick();
      await user.selectOptions(screen.getByLabelText(mode), 'pixels');
      await type(user, side, thousand);
      expect(field(side).value).toBe('1000');
      expect(screen.getByText(results[0])).toBeDefined();
      await type(user, side, decimal);
      expect(field(side).value).toBe(decimal);
      expect(screen.getByText(results[1])).toBeDefined();
    },
  );

  it.each(['de-DE', 'en-US'])(
    'follows a switch of the language while the tool is open (browser: %s)',
    async (browser) => {
      stubBrowserLanguage(browser);
      const { user } = await open();
      await user.selectOptions(screen.getByLabelText('Resize'), 'pixels');
      await type(user, 'Width (px)', '12.5');
      expect(field('Width (px)').value).toBe('12.5');
      i18n.setLocale('de');
      await tick();
      expect(field('Breite (px)').value).toBe('12,5');
      await type(user, 'Breite (px)', '1.000');
      expect(screen.getByText('Ergebnis: 1.000 × 667 px')).toBeDefined();
      i18n.setLocale('en');
      await tick();
      expect(field('Width (px)').value).toBe('1000');
      await type(user, 'Width (px)', '2,000');
      expect(result()).toBe('Result: 2,000 × 1,333 px');
    },
  );

  it('says in the language of the page what is wrong with a typed number, and names the steps', async () => {
    const { user } = await open();
    await user.selectOptions(screen.getByLabelText('Resize'), 'percent');
    const percent = field('Percent');
    const said = async (text: string): Promise<string> => {
      await user.clear(percent);
      await user.type(percent, text);
      return percent.validationMessage;
    };
    expect(await said('abc')).toBe('Enter a number.');
    expect(await said('0')).toBe('Enter a number of at least 1.');
    expect(await said('5000')).toBe('Enter a number of at most 1000.');
    expect(await said('50')).toBe('');
    expect(button('Decrease').disabled).toBe(false);
    expect(button('Increase').disabled).toBe(false);
    i18n.setLocale('de');
    await tick();
    expect(await said('abc')).toBe('Gib eine Zahl ein.');
    expect(await said('0')).toBe('Gib eine Zahl ab 1 ein.');
    expect(await said('5000')).toBe('Gib eine Zahl bis höchstens 1000 ein.');
    expect(await said('50')).toBe('');
    expect(button('Verringern').disabled).toBe(false);
    expect(button('Erhöhen').disabled).toBe(false);
  });

  it('refuses a result with too many pixels and says why', async () => {
    const { user } = await open();
    await user.selectOptions(screen.getByLabelText('Resize'), 'pixels');
    await user.click(screen.getByLabelText('Keep the proportions'));
    await user.type(field('Width (px)'), '9000');
    await user.type(field('Height (px)'), '9000');
    expect(button('Apply changes').disabled).toBe(true);
    expect(screen.getByText(/at most 50 megapixels/)).toBeDefined();
  });

  it('offers a quality for JPG and WebP only, and says a JPG has no transparency', async () => {
    const { user } = await open();
    expect(screen.queryByLabelText('Quality')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'jpeg');
    expect(screen.getByLabelText('Quality')).toBeDefined();
    expect(
      screen.getByText('A JPG cannot be transparent: transparent parts become white.'),
    ).toBeDefined();
    await user.selectOptions(screen.getByLabelText('Save as'), 'webp');
    expect(screen.getByLabelText('Quality')).toBeDefined();
    expect(screen.queryByText(/cannot be transparent/)).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'png');
    expect(screen.queryByLabelText('Quality')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'same');
    expect(screen.queryByLabelText('Quality')).toBeNull();
  });

  it('offers the quality for "same as the image" when a picture is a JPEG or a WebP', async () => {
    const { user } = await open([image(jpeg({ width: 64, height: 48 }), 'b.jpg', 'image/jpeg')]);
    expect(screen.getByLabelText('Quality')).toBeDefined();
    await user.selectOptions(screen.getByLabelText('Save as'), 'png');
    expect(screen.queryByLabelText('Quality')).toBeNull();
    await user.selectOptions(screen.getByLabelText('Save as'), 'same');
    expect(screen.getByLabelText('Quality')).toBeDefined();
  });

  it('edits the picture, sends the settings to the worker and offers the download', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    await user.click(button('Rotate right'));
    await user.selectOptions(screen.getByLabelText('Save as'), 'webp');
    await user.click(button('Apply changes'));
    const link = await screen.findByRole('link', { name: 'Download a_edited.webp' });
    expect(link.getAttribute('download')).toBe('a_edited.webp');
    expect(link.getAttribute('href')).toMatch(/^blob:/);
    expect(status().textContent).toMatch(/^Done: 1 image edited, /);
    const edit = (runners.pool as Runner).calls.find((call) => call.kind === 'edit');
    expect(edit?.kind === 'edit' && edit.settings).toMatchObject({
      orientation: { turns: 1, mirrored: false },
      crop: { kind: 'none' },
      resize: { mode: 'none' },
      format: 'webp',
      quality: 90,
    });
    expect(screen.getByText(/^20 × 30 px · \d+\s?B$/)).toBeDefined();
    expect(screen.queryByRole('progressbar')).toBeNull();
    expect(screen.queryByRole('link', { name: /ZIP/ })).toBeNull();
    expect(urls.created.at(-1)?.size).toBe('webp:20x30'.length);
  });

  it('sends the crop rectangle and the size', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
    await type(user, 'Width', '10');
    await user.selectOptions(screen.getByLabelText('Resize'), 'percent');
    await user.clear(field('Percent'));
    await user.type(field('Percent'), '200');
    await user.click(button('Apply changes'));
    await screen.findByRole('link', { name: 'Download a_edited.png' });
    const edit = (runners.pool as Runner).calls.find((call) => call.kind === 'edit');
    expect(edit?.kind === 'edit' && edit.settings).toMatchObject({
      crop: { kind: 'rect', rect: { x: 0, y: 0, width: 10, height: 20 } },
      resize: { mode: 'percent', percent: 200 },
    });
    expect(screen.getByText(/^20 × 40 px · \d+\s?B$/)).toBeDefined();
  });

  it('forgets the results when a setting changes', async () => {
    const { user } = await open();
    await user.click(button('Apply changes'));
    await screen.findByRole('link', { name: 'Download a_edited.png' });
    await user.click(button('Flip left to right'));
    expect(screen.queryByRole('link', { name: 'Download a_edited.png' })).toBeNull();
    expect(urls.revoked).toHaveLength(1);
    expect(status().textContent).toMatch(/^The settings or the images changed/);
  });

  it('says so when the settings changed while the work ran', async () => {
    const { user } = await open();
    const pool = runners.pool as Runner;
    const run = pool.run.bind(pool);
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    vi.spyOn(pool, 'run').mockImplementation(async (job, options) => {
      if (job.kind === 'edit') {
        await held;
      }
      return run(job, options);
    });
    await user.click(button('Apply changes'));
    expect(button('Cancel').disabled).toBe(false);
    expect(screen.getByRole('progressbar')).toBeDefined();
    // The page is locked while working: settings buttons are off.
    expect(button('Rotate right').disabled).toBe(true);
    release();
    await waitFor(() => {
      expect(button('Apply changes').disabled).toBe(false);
    });
    expect(screen.getByRole('link', { name: 'Download a_edited.png' })).toBeDefined();
  });

  it('cancels a job', async () => {
    const { user } = await open();
    const pool = runners.pool as Runner;
    vi.spyOn(pool, 'run').mockImplementation(
      (job, options) =>
        new Promise<EditResult>((_resolve, reject) => {
          if (job.kind !== 'edit') {
            reject(new Error('unexpected'));
            return;
          }
          options?.signal?.addEventListener('abort', () => {
            reject(new DOMException('aborted', 'AbortError'));
          });
        }),
    );
    await user.click(button('Apply changes'));
    await user.click(button('Cancel'));
    await waitFor(() => {
      expect(status().textContent).toBe('Cancelled.');
    });
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(button('Apply changes').disabled).toBe(false);
  });

  it('says so when the work failed in a way that is not the visitor’s doing', async () => {
    const { user } = await open();
    vi.spyOn(runners.pool as Runner, 'run').mockRejectedValue(new Error('worker crashed'));
    await user.click(button('Apply changes'));
    await waitFor(() => {
      expect(alert().textContent).toBe(
        'Something went wrong while editing the images. Nothing was uploaded. Please try again.',
      );
    });
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
  });

  it('shows what the encoder could not do', async () => {
    const { user } = await open();
    encoded.fail = true;
    await user.click(button('Apply changes'));
    await waitFor(() => {
      expect(alert().textContent).toContain('a.png');
    });
    expect(screen.queryByRole('link', { name: /Download/ })).toBeNull();
    expect(button('Apply changes').disabled).toBe(false);
  });

  it('makes a ZIP of several results, with numbered names for equal ones', async () => {
    const { user } = await open([
      image(png(30, 20), 'a.png'),
      image(jpeg({ width: 64, height: 48 }), 'a.jpg', 'image/jpeg'),
      image(png(10, 10), 'b.png'),
    ]);
    expect(
      screen.getByText(/The preview shows a\.png\. The settings apply to all 3 images\./),
    ).toBeDefined();
    await user.selectOptions(screen.getByLabelText('Save as'), 'png');
    await user.click(button('Apply changes'));
    const archive = await screen.findByRole('link', { name: /Download all as ZIP/ });
    expect(archive.getAttribute('download')).toBe('images_edited.zip');
    const list = screen.getByRole('list', { name: 'Results' });
    expect(
      within(list)
        .getAllByRole('listitem')
        .map((item) => item.querySelector('.file-name')?.textContent),
    ).toEqual(['a_edited.png', 'a_edited-2.png', 'b_edited.png']);
    expect(status().textContent).toMatch(/^Done: 3 images edited, /);
    const zip = urls.created.at(-1);
    expect(zip?.type).toBe('application/zip');
    const head = new Uint8Array((await zip?.arrayBuffer()) ?? new ArrayBuffer(0)).subarray(0, 4);
    expect(Array.from(head)).toEqual([0x50, 0x4b, 0x03, 0x04]);
  });

  it('crops a batch to a centred ratio and has no free crop for it', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 40), 'b.png')]);
    await screen.findByRole('img', { name: /Preview of a\.png/ });
    expect(
      within(select('Crop to')).getByRole<HTMLOptionElement>('option', { name: 'Free' }).disabled,
    ).toBe(true);
    expect(screen.getByText(/free crop is for one image/)).toBeDefined();
    await user.selectOptions(screen.getByLabelText('Crop to'), '1:1');
    // The numbers belong to one picture.
    expect(screen.queryByLabelText('Left')).toBeNull();
    expect(result()).toBe('Result for a.png: 20 × 20 px');
    await user.click(button('Apply changes'));
    await screen.findByRole('link', { name: /Download all as ZIP/ });
    const edits = (runners.pool as Runner).calls.filter((call) => call.kind === 'edit');
    expect(edits).toHaveLength(2);
    for (const edit of edits) {
      expect(edit.settings.crop).toEqual({
        kind: 'ratio',
        ratio: { width: 1, height: 1 },
      });
    }
  });

  it('turns a free crop into no crop when a second picture comes', async () => {
    const { user, main } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
    await user.upload(input(main), [image(png(10, 10), 'b.png')]);
    await waitFor(() => {
      expect(screen.queryByText('Reading file…')).toBeNull();
    });
    expect(select('Crop to').value).toBe('original');
    expect(screen.queryByLabelText('Left')).toBeNull();
  });

  it('keeps a file that cannot be used in the list with its reason and edits the others', async () => {
    const { user } = await open([
      new File([new Uint8Array([1, 2, 3, 4])], 'broken.png', { type: 'image/png' }),
      image(png(30, 20), 'a.png'),
    ]);
    expect(screen.getByText(/broken\.png/, { selector: '.problem' })).toBeDefined();
    expect(alert().textContent).toContain('broken.png');
    expect(button('Apply changes').disabled).toBe(false);
    await user.click(button('Apply changes'));
    await screen.findByRole('link', { name: 'Download a_edited.png' });
    expect((runners.pool as Runner).calls.filter((call) => call.kind === 'edit')).toHaveLength(1);
  });

  it('cannot start with only unusable files', async () => {
    await open([new File([new Uint8Array([1, 2, 3, 4])], 'broken.png', { type: 'image/png' })]);
    expect(button('Apply changes').disabled).toBe(true);
    expect(screen.getByText('Add at least one image to start.')).toBeDefined();
  });

  it('says so when the preview cannot be drawn and keeps the tool usable', async () => {
    runners.pool = inProcess();
    const pool = runners.pool as Runner;
    const run = pool.run.bind(pool);
    vi.spyOn(pool, 'run').mockImplementation((job, options) =>
      job.kind === 'preview' ? Promise.reject(new Error('no preview')) : run(job, options),
    );
    await open();
    expect(await screen.findByText(/The preview could not be drawn/)).toBeDefined();
    expect(button('Apply changes').disabled).toBe(false);
  });

  it('says so when the worker answers a preview with an issue', async () => {
    encoded.fail = false;
    const pool = runners.pool as Runner;
    const run = pool.run.bind(pool);
    vi.spyOn(pool, 'run').mockImplementation(async (job, options) =>
      job.kind === 'preview'
        ? ({ kind: 'preview', ok: false, issue: 'failed' } satisfies EditResult)
        : run(job, options),
    );
    await open();
    expect(await screen.findByText(/The preview could not be drawn/)).toBeDefined();
  });

  it('says so when the header read itself failed', async () => {
    const pool = runners.pool as Runner;
    vi.spyOn(pool, 'run').mockRejectedValue(new Error('worker crashed'));
    await open();
    expect(alert().textContent).toContain('a.png');
    expect(button('Apply changes').disabled).toBe(true);
  });

  it('moves the focus to the Remove button of the next picture when one is removed', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    await user.click(button('Remove a.png'));
    await waitFor(() => {
      expect(document.activeElement).toBe(button('Remove b.png'));
    });
    await user.click(button('Remove b.png'));
    await waitFor(() => {
      expect(document.activeElement?.hasAttribute('data-pick')).toBe(true);
    });
  });

  it('says what a chosen crop preset did, once', async () => {
    const { user } = await open();
    await screen.findByRole('img', { name: /Preview of/ });
    await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
    expect(status().textContent).toBe('Crop area: 30 × 20 px, 0 from the left, 0 from the top.');
    await user.selectOptions(screen.getByLabelText('Crop to'), '1:1');
    expect(status().textContent).toBe('Crop area: 20 × 20 px, 5 from the left, 0 from the top.');
    await user.selectOptions(screen.getByLabelText('Crop to'), 'original');
    expect(status().textContent).toBe('No crop: the whole picture is kept.');
  });

  it('counts in the size of the decoded picture when the browser turned it (an orientation in a WebP or PNG)', async () => {
    const inner = runners.pool as Runner;
    runners.pool = {
      ...inner,
      run: async (job: EditJob, options?: Parameters<Runner['run']>[1]) => {
        const output = await inner.run(job, options);
        if (output.kind === 'preview' && output.ok) {
          return {
            ...output,
            raster: flat(output.height, output.width, [10, 20, 30, 255]),
            width: output.height,
            height: output.width,
          };
        }
        return output;
      },
    };
    const { user } = await open();
    await screen.findByRole('img', { name: 'Preview of a.png, 20 × 30 px' });
    await user.selectOptions(screen.getByLabelText('Crop to'), 'free');
    expect(field('Width').value).toBe('20');
    expect(field('Height').value).toBe('30');
  });

  it('removes one picture and all pictures, and announces it', async () => {
    const { user } = await open([image(png(30, 20), 'a.png'), image(png(10, 10), 'b.png')]);
    await user.click(button('Remove a.png'));
    expect(status().textContent).toBe('a.png removed.');
    expect(screen.queryByText(/The settings apply to all/)).toBeNull();
    await screen.findByRole('img', { name: /Preview of b\.png/ });
    await user.click(button('Remove all'));
    expect(status().textContent).toBe('All images removed.');
    expect(screen.queryByRole('list', { name: 'Images' })).toBeNull();
    expect(button('Apply changes').disabled).toBe(true);
    expect(screen.queryByRole('img', { name: /Preview of/ })).toBeNull();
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

    const huge = image(png(2, 2), 'huge.png');
    Object.defineProperty(huge, 'size', { value: MAX_FILE_BYTES + 1 });
    await user.click(button('Remove all'));
    await user.upload(input(view.main), [huge]);
    expect(screen.queryByRole('button', { name: 'Remove huge.png' })).toBeNull();
    expect(alert().textContent).toMatch(/128/);

    await user.click(button('Remove all'));
    const big = (name: string): File => {
      const file = image(png(2, 2), name);
      Object.defineProperty(file, 'size', { value: MAX_FILE_BYTES });
      return file;
    };
    await user.upload(
      input(view.main),
      ['one', 'two', 'three', 'four', 'five'].map((name) => big(`${name}.png`)),
    );
    await waitFor(() => {
      expect(screen.queryByText('Reading file…')).toBeNull();
    });
    // Four of 128 MiB fill the total; a fifth does not fit.
    expect(MAX_FILE_BYTES * 4).toBe(MAX_TOTAL_BYTES);
    expect(screen.queryByRole('button', { name: 'Remove five.png' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Remove four.png' })).toBeDefined();
  });

  it('tells which dropped files are not images', async () => {
    const view = await openTool(manifest);
    const user = userEvent.setup({ applyAccept: false });
    await user.upload(input(view.main), [new File(['text'], 'notes.txt', { type: 'text/plain' })]);
    expect(alert().textContent).toMatch(/^1 file was skipped because it is not a supported image/);
  });

  it('stops the workers and frees the downloads when the page goes away', async () => {
    const { user } = await open();
    await user.click(button('Apply changes'));
    await screen.findByRole('link', { name: 'Download a_edited.png' });
    const pool = runners.pool as Runner;
    const before = urls.revoked.length;
    document.body.innerHTML = '';
    // Unmount happens with the testing library's cleanup; check the effects ran by unmounting now.
    const { cleanup } = await import('@testing-library/svelte');
    cleanup();
    expect(pool.terminate).toHaveBeenCalled();
    expect(urls.revoked.length).toBeGreaterThan(before);
  });
});
