import { describe, expect, it } from 'vitest';
import { MAX_PIXELS, MAX_SIDE } from '../../src/images/limits.ts';
import {
  editPixels,
  fitsResult,
  isResizeReady,
  resolveCrop,
  resolveSize,
  resultSize,
} from '../../src/tools/image-edit/plan.ts';
import type { ResizeSetting } from '../../src/tools/image-edit/types.ts';
import { random, whole } from '../raster-helpers.ts';

const pixels = (width: number | null, height: number | null, lock: boolean): ResizeSetting => ({
  mode: 'pixels',
  width,
  height,
  lock,
});

describe('resolveCrop', () => {
  it('keeps the whole picture for no crop', () => {
    expect(resolveCrop({ kind: 'none' }, 40, 30)).toEqual({ x: 0, y: 0, width: 40, height: 30 });
  });

  it('centres a ratio on the picture', () => {
    expect(resolveCrop({ kind: 'ratio', ratio: { width: 1, height: 1 } }, 40, 30)).toEqual({
      x: 5,
      y: 0,
      width: 30,
      height: 30,
    });
  });

  it('cuts a rectangle back to the picture', () => {
    expect(
      resolveCrop({ kind: 'rect', rect: { x: 30, y: 25, width: 20, height: 20 } }, 40, 30),
    ).toEqual({ x: 20, y: 10, width: 20, height: 20 });
    expect(
      resolveCrop({ kind: 'rect', rect: { x: 1, y: 2, width: 3, height: 4 } }, 40, 30),
    ).toEqual({ x: 1, y: 2, width: 3, height: 4 });
  });
});

describe('resolveSize', () => {
  it('keeps the size', () => {
    expect(resolveSize({ mode: 'none' }, 400, 300)).toEqual({ width: 400, height: 300 });
    // A stored setting may still carry the fields of the mode it was in before.
    const leftovers = {
      mode: 'none',
      width: 10,
      height: 20,
      lock: false,
    } as unknown as ResizeSetting;
    expect(resolveSize(leftovers, 400, 300)).toEqual({ width: 400, height: 300 });
  });

  it('takes a share of each side, rounded, and never less than a pixel', () => {
    expect(resolveSize({ mode: 'percent', percent: 50 }, 401, 300)).toEqual({
      width: 201,
      height: 150,
    });
    expect(resolveSize({ mode: 'percent', percent: 200 }, 400, 300)).toEqual({
      width: 800,
      height: 600,
    });
    expect(resolveSize({ mode: 'percent', percent: 1 }, 40, 30)).toEqual({ width: 1, height: 1 });
    expect(resolveSize({ mode: 'percent', percent: 100 }, 40, 30)).toEqual({
      width: 40,
      height: 30,
    });
  });

  it('with the proportions kept, one given side decides and the other follows', () => {
    expect(resolveSize(pixels(200, null, true), 400, 300)).toEqual({ width: 200, height: 150 });
    expect(resolveSize(pixels(null, 150, true), 400, 300)).toEqual({ width: 200, height: 150 });
    expect(resolveSize(pixels(null, 100, true), 401, 300)).toEqual({ width: 134, height: 100 });
  });

  it('with the proportions kept and both sides given, fits the picture inside them', () => {
    // 400 x 300 into 200 x 200: the width is the limit.
    expect(resolveSize(pixels(200, 200, true), 400, 300)).toEqual({ width: 200, height: 150 });
    // Into 500 x 150: the height is the limit.
    expect(resolveSize(pixels(500, 150, true), 400, 300)).toEqual({ width: 200, height: 150 });
    // Larger boxes enlarge it.
    expect(resolveSize(pixels(800, 800, true), 400, 300)).toEqual({ width: 800, height: 600 });
  });

  it('with the proportions kept and no side given, keeps the size', () => {
    expect(resolveSize(pixels(null, null, true), 400, 300)).toEqual({ width: 400, height: 300 });
  });

  it('never gives a side less than a pixel when the proportions are kept', () => {
    expect(resolveSize(pixels(1, null, true), 1000, 3)).toEqual({ width: 1, height: 1 });
  });

  it('without the proportions kept, uses the given sides and leaves the others', () => {
    expect(resolveSize(pixels(100, 200, false), 400, 300)).toEqual({ width: 100, height: 200 });
    expect(resolveSize(pixels(100, null, false), 400, 300)).toEqual({ width: 100, height: 300 });
    expect(resolveSize(pixels(null, 200, false), 400, 300)).toEqual({ width: 400, height: 200 });
    expect(resolveSize(pixels(null, null, false), 400, 300)).toEqual({ width: 400, height: 300 });
  });

  it('never goes beyond a given side with the proportions kept, to within the rounding (seeded random sizes)', () => {
    const next = random(41);
    for (let n = 0; n < 500; n += 1) {
      const width = whole(next, 1, 6000);
      const height = whole(next, 1, 6000);
      const boxWidth = whole(next, 1, 8000);
      const boxHeight = whole(next, 1, 8000);
      const result = resolveSize(pixels(boxWidth, boxHeight, true), width, height);
      expect(result.width).toBeLessThanOrEqual(Math.max(1, boxWidth));
      expect(result.height).toBeLessThanOrEqual(Math.max(1, boxHeight));
      // One side touches its box, unless the other side's rounding up to a pixel took over.
      expect(result.width === boxWidth || result.height === boxHeight).toBe(true);
      // The proportions hold to within a pixel of each side.
      expect(Math.abs(result.width * height - result.height * width)).toBeLessThanOrEqual(
        Math.max(width, height),
      );
    }
  });
});

describe('resultSize', () => {
  it('turns, crops and resizes, in that order', () => {
    const size = resultSize(
      {
        orientation: { turns: 1, mirrored: false },
        crop: { kind: 'ratio', ratio: { width: 2, height: 1 } },
        resize: { mode: 'percent', percent: 50 },
      },
      300,
      600,
    );
    // Turned: 600 x 300. Cropped to 2:1: the same. Halved.
    expect(size).toEqual({ width: 300, height: 150 });
  });

  it('keeps the size of a picture with nothing to do', () => {
    expect(
      resultSize(
        {
          orientation: { turns: 0, mirrored: true },
          crop: { kind: 'none' },
          resize: { mode: 'none' },
        },
        64,
        48,
      ),
    ).toEqual({ width: 64, height: 48 });
  });
});

describe('fitsResult', () => {
  it('accepts a result up to the pixel and side limits, both sides of each', () => {
    expect(fitsResult({ width: 10_000, height: MAX_PIXELS / 10_000 })).toBe(true);
    expect(fitsResult({ width: 10_000, height: MAX_PIXELS / 10_000 + 1 })).toBe(false);
    expect(fitsResult({ width: MAX_SIDE, height: 1 })).toBe(true);
    expect(fitsResult({ width: MAX_SIDE + 1, height: 1 })).toBe(false);
    expect(fitsResult({ width: 1, height: MAX_SIDE + 1 })).toBe(false);
  });
});

describe('editPixels', () => {
  const same = {
    orientation: { turns: 0 as const, mirrored: false },
    crop: { kind: 'none' as const },
  };

  it('is the pixels of the picture when it is edited without a change of size', () => {
    expect(editPixels({ ...same, resize: { mode: 'none' } }, 300, 200)).toBe(60_000);
    expect(
      editPixels(
        {
          orientation: { turns: 1, mirrored: true },
          crop: { kind: 'none' },
          resize: { mode: 'none' },
        },
        300,
        200,
      ),
    ).toBe(60_000);
  });

  it('is the pixels of the picture when the result is smaller, because the picture is decoded whole', () => {
    expect(editPixels({ ...same, resize: { mode: 'percent', percent: 50 } }, 300, 200)).toBe(
      60_000,
    );
    expect(
      editPixels(
        {
          ...same,
          crop: { kind: 'rect', rect: { x: 0, y: 0, width: 10, height: 10 } },
          resize: { mode: 'none' },
        },
        300,
        200,
      ),
    ).toBe(60_000);
  });

  it('is the pixels of the result when that is larger', () => {
    expect(editPixels({ ...same, resize: { mode: 'percent', percent: 200 } }, 300, 200)).toBe(
      240_000,
    );
    expect(
      editPixels(
        { ...same, resize: { mode: 'pixels', width: 1000, height: null, lock: true } },
        300,
        200,
      ),
    ).toBe(1000 * 667);
  });

  it('is exactly the limit for a picture of the largest size', () => {
    expect(editPixels({ ...same, resize: { mode: 'none' } }, 10_000, 5000)).toBe(MAX_PIXELS);
  });
});

describe('isResizeReady', () => {
  it('needs a side when the size is set in pixels, and nothing otherwise', () => {
    expect(isResizeReady({ mode: 'none' })).toBe(true);
    expect(isResizeReady({ mode: 'percent', percent: 50 })).toBe(true);
    // A setting that still carries the empty sides of the pixel mode is ready all the same.
    for (const mode of ['none', 'percent']) {
      const leftovers = {
        mode,
        percent: 50,
        width: null,
        height: null,
      } as unknown as ResizeSetting;
      expect(isResizeReady(leftovers), mode).toBe(true);
    }
    expect(isResizeReady(pixels(null, null, true))).toBe(false);
    expect(isResizeReady(pixels(10, null, true))).toBe(true);
    expect(isResizeReady(pixels(null, 10, false))).toBe(true);
  });
});
