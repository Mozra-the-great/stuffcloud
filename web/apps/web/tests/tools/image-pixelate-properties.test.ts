import { describe, expect, it } from 'vitest';
import type { Raster } from '../../src/images/raster.ts';
import { applyPalette } from '../../src/tools/image-pixelate/dither.ts';
import {
  COLOUR_LIMITS,
  DITHERS,
  MAX_COLUMNS,
  MIN_COLUMNS,
  SCALES,
} from '../../src/tools/image-pixelate/limits.ts';
import { buildPalette, histogramOf } from '../../src/tools/image-pixelate/palette.ts';
import {
  enlarge,
  gridSize,
  outputSize,
  renderGrid,
} from '../../src/tools/image-pixelate/pixelate.ts';
import type { PixelSettings } from '../../src/tools/image-pixelate/types.ts';
import { noise, random, whole } from '../raster-helpers.ts';

/** Seeded property tests: the same numbers on every run, so a failure can be reproduced. */
const RUNS = 120;

function pick<T>(next: () => number, list: readonly T[]): T {
  const found = list[whole(next, 0, list.length - 1)];
  if (found === undefined) {
    throw new Error('empty list');
  }
  return found;
}

function settingsFrom(next: () => number): PixelSettings {
  return {
    columns: whole(next, MIN_COLUMNS, 40),
    colours: pick(next, COLOUR_LIMITS),
    dither: pick(next, DITHERS),
    scale: pick(next, SCALES),
  };
}

function pictureFrom(next: () => number): Raster {
  return noise(next, whole(next, 1, 48), whole(next, 1, 48), next() < 0.4);
}

function copy(raster: Raster): Raster {
  return { ...raster, data: new Uint8ClampedArray(raster.data) };
}

describe('the pixel-art filter (properties)', () => {
  it('gives the same grid for the same picture and settings, however often it runs, and never changes the picture', () => {
    const next = random(2_001);
    for (let run = 0; run < RUNS; run += 1) {
      const picture = pictureFrom(next);
      const settings = settingsFrom(next);
      const before = copy(picture);
      const first = renderGrid(picture, settings);
      const second = renderGrid(copy(picture), settings);
      // Byte by byte in one call: `toEqual` on lists of numbers took most of the time of this test (#381).
      expect(Buffer.from(second.grid.data).equals(Buffer.from(first.grid.data))).toBe(true);
      expect(second.colours).toBe(first.colours);
      expect(Buffer.from(picture.data).equals(Buffer.from(before.data))).toBe(true);
    }
  });

  it('makes a grid of the size the plan says, with opaque or fully transparent cells only', () => {
    const next = random(2_002);
    for (let run = 0; run < RUNS; run += 1) {
      const picture = pictureFrom(next);
      const settings = settingsFrom(next);
      const { grid } = renderGrid(picture, settings);
      const size = gridSize(picture.width, picture.height, settings.columns);
      expect([grid.width, grid.height]).toEqual([size.columns, size.rows]);
      expect(size.columns).toBeLessThanOrEqual(picture.width);
      expect(size.rows).toBeGreaterThanOrEqual(1);
      expect(grid.data).toHaveLength(size.columns * size.rows * 4);
      for (let at = 0; at < grid.data.length; at += 4) {
        const alpha = grid.data[at + 3];
        expect(alpha === 0 || alpha === 255).toBe(true);
        if (alpha === 0) {
          expect(Array.from(grid.data.subarray(at, at + 3))).toEqual([0, 0, 0]);
        }
      }
    }
  });

  it('never uses more colours than the limit, and counts them right', () => {
    const next = random(2_003);
    for (let run = 0; run < RUNS; run += 1) {
      const picture = pictureFrom(next);
      const settings = settingsFrom(next);
      const { grid, colours } = renderGrid(picture, settings);
      const used = histogramOf(grid).size;
      expect(colours).toBe(used);
      if (settings.colours > 0) {
        expect(used).toBeLessThanOrEqual(settings.colours);
      }
    }
  });

  it('keeps every colour when there is no limit, whatever the dithering', () => {
    const next = random(2_004);
    for (let run = 0; run < RUNS / 2; run += 1) {
      const picture = pictureFrom(next);
      const base: PixelSettings = {
        columns: whole(next, MIN_COLUMNS, 40),
        colours: 0,
        dither: 'none',
        scale: 1,
      };
      const reference = renderGrid(picture, base).grid;
      for (const dither of DITHERS) {
        const { grid } = renderGrid(picture, { ...base, dither });
        expect(Array.from(grid.data)).toEqual(Array.from(reference.data));
      }
    }
  });

  it('is its own fixed point: a grid pixelated at its own size and limit does not change', () => {
    const next = random(2_005);
    for (let run = 0; run < RUNS; run += 1) {
      const picture = pictureFrom(next);
      const settings = settingsFrom(next);
      const { grid } = renderGrid(picture, settings);
      const again = renderGrid(grid, { ...settings, columns: grid.width });
      expect(again.grid.width).toBe(grid.width);
      expect(Array.from(again.grid.data)).toEqual(Array.from(grid.data));
    }
  });

  it('puts every opaque cell on the palette, whatever the dithering', () => {
    const next = random(2_006);
    for (let run = 0; run < RUNS; run += 1) {
      const grid = renderGrid(pictureFrom(next), {
        columns: 64,
        colours: 0,
        dither: 'none',
        scale: 1,
      }).grid;
      const palette = buildPalette(histogramOf(grid), whole(next, 1, 12));
      const allowed = new Set(palette);
      for (const dither of DITHERS) {
        const out = applyPalette(grid, palette, dither);
        for (const colour of histogramOf(out).keys()) {
          expect(allowed.has(colour)).toBe(true);
        }
        // The cells that were transparent stay as they were.
        for (let at = 3; at < grid.data.length; at += 4) {
          if (grid.data[at] === 0) {
            expect(out.data[at]).toBe(0);
          }
        }
      }
    }
  });

  it('enlarges to the planned size with blocks that are one colour each', () => {
    const next = random(2_007);
    for (let run = 0; run < RUNS / 3; run += 1) {
      const picture = pictureFrom(next);
      const settings = settingsFrom(next);
      const { grid } = renderGrid(picture, settings);
      const out = enlarge(grid, settings.scale, picture.width, picture.height);
      const planned = outputSize(
        { columns: grid.width, rows: grid.height },
        settings.scale,
        picture.width,
        picture.height,
      );
      expect([out.width, out.height]).toEqual([planned.width, planned.height]);
      expect(out.data).toHaveLength(planned.width * planned.height * 4);
      // Every pixel is the pixel of the cell it lies in.
      const expected = new Uint8ClampedArray(out.data.length);
      for (let y = 0; y < out.height; y += 1) {
        for (let x = 0; x < out.width; x += 1) {
          const column = Math.floor((x * grid.width) / out.width);
          const row = Math.floor((y * grid.height) / out.height);
          const cell = (row * grid.width + column) * 4;
          expected.set(grid.data.subarray(cell, cell + 4), (y * out.width + x) * 4);
        }
      }
      expect(out.data).toEqual(expected);
      // The palette of the result is the palette of the grid.
      expect(new Set(histogramOf(out).keys())).toEqual(new Set(histogramOf(grid).keys()));
    }
  });

  it('gives a grid that fits the columns asked for, up to the width of the picture', () => {
    const next = random(2_008);
    for (let run = 0; run < RUNS; run += 1) {
      const width = whole(next, 1, 3_000);
      const height = whole(next, 1, 3_000);
      const columns = whole(next, MIN_COLUMNS, MAX_COLUMNS);
      const size = gridSize(width, height, columns);
      expect(size.columns).toBe(Math.min(columns, width));
      expect(size.rows).toBeGreaterThanOrEqual(1);
      expect(size.rows).toBeLessThanOrEqual(height);
      // The cells are about as tall as they are wide.
      const cellWidth = width / size.columns;
      const cellHeight = height / size.rows;
      expect(Math.abs(cellHeight - cellWidth)).toBeLessThanOrEqual(
        Math.max(cellWidth, cellHeight) * (size.rows < 4 ? 1 : 0.5),
      );
    }
  });
});
