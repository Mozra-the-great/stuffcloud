import { describe, expect, it } from 'vitest';
import { MAX_PIXELS } from '../../src/images/limits.ts';
import { ALPHA_CUTOFF, type Scale } from '../../src/tools/image-pixelate/limits.ts';
import { pack } from '../../src/tools/image-pixelate/palette.ts';
import {
  enlarge,
  fitsOutput,
  gridSize,
  outputSize,
  renderGrid,
} from '../../src/tools/image-pixelate/pixelate.ts';
import type { PixelSettings } from '../../src/tools/image-pixelate/types.ts';
import { flat, pixelAt, rasterOf, rows } from '../raster-helpers.ts';

const PLAIN: PixelSettings = { columns: 64, colours: 0, dither: 'none', scale: 'original' };

describe('gridSize', () => {
  it('keeps the proportions of the picture', () => {
    expect(gridSize(200, 100, 50)).toEqual({ columns: 50, rows: 25 });
    expect(gridSize(100, 200, 10)).toEqual({ columns: 10, rows: 20 });
    expect(gridSize(100, 100, 64)).toEqual({ columns: 64, rows: 64 });
  });

  it('rounds the rows to the nearest whole number, half up', () => {
    expect(gridSize(10, 5, 5)).toEqual({ columns: 5, rows: 3 });
    expect(gridSize(7, 5, 3)).toEqual({ columns: 3, rows: 2 });
    expect(gridSize(7, 5, 4)).toEqual({ columns: 4, rows: 3 });
  });

  it('never makes a cell smaller than a pixel', () => {
    expect(gridSize(10, 10, 64)).toEqual({ columns: 10, rows: 10 });
    expect(gridSize(10, 10, 10)).toEqual({ columns: 10, rows: 10 });
    expect(gridSize(10, 10, 9)).toEqual({ columns: 9, rows: 9 });
  });

  it('has at least one row', () => {
    expect(gridSize(1000, 1, 10)).toEqual({ columns: 10, rows: 1 });
  });
});

describe('outputSize', () => {
  const grid = { columns: 20, rows: 15 };

  it('is the grid with each cell as a block of the scale', () => {
    expect(outputSize(grid, 1, 400, 300)).toEqual({ width: 20, height: 15 });
    expect(outputSize(grid, 4, 400, 300)).toEqual({ width: 80, height: 60 });
    expect(outputSize(grid, 16, 400, 300)).toEqual({ width: 320, height: 240 });
  });

  it('is the size of the picture for "original"', () => {
    expect(outputSize(grid, 'original', 401, 299)).toEqual({ width: 401, height: 299 });
  });
});

describe('fitsOutput', () => {
  it('is the memory guard applied to the size of the result', () => {
    const settings = (columns: number, scale: Scale): PixelSettings => ({
      ...PLAIN,
      columns,
      scale,
    });
    // 512 cells a side at 16 pixels each is 67 million pixels; at 8 pixels it is 16.7 million.
    expect(fitsOutput(settings(512, 16), 1000, 1000)).toBe(false);
    expect(fitsOutput(settings(512, 8), 1000, 1000)).toBe(true);
    // The size of the picture itself counts for "original".
    expect(fitsOutput(settings(8, 'original'), 10_000, 5_000)).toBe(true);
    expect(fitsOutput(settings(8, 'original'), 10_001, 5_000)).toBe(false);
    expect(fitsOutput(settings(8, 'original'), 16_385, 2)).toBe(false);
    expect(10_000 * 5_000).toBe(MAX_PIXELS);
  });
});

describe('renderGrid: the cells', () => {
  it('averages the pixels each cell covers', () => {
    const source = rasterOf(4, 2, (x) => [x * 60, 100, 0, 255]);
    const { grid } = renderGrid(source, { ...PLAIN, columns: 2 });
    expect([grid.width, grid.height]).toEqual([2, 1]);
    expect(rows(grid)).toEqual(['30,100,0,255 150,100,0,255']);
  });

  it('is exact when each cell is a pixel', () => {
    const source = rasterOf(3, 2, (x, y) => [x * 40, y * 90, 7, 255]);
    const { grid } = renderGrid(source, { ...PLAIN, columns: 64 });
    expect(rows(grid)).toEqual(rows(source));
    expect(grid.data).not.toBe(source.data);
  });

  it('makes a cell transparent below the cut-off and opaque from it', () => {
    expect(ALPHA_CUTOFF).toBe(128);
    const source = rasterOf(
      3,
      1,
      (x) =>
        (
          [
            [10, 20, 30, 127],
            [40, 50, 60, 128],
            [70, 80, 90, 255],
          ] satisfies readonly (readonly [number, number, number, number])[]
        )[x] ?? [0, 0, 0, 0],
    );
    const { grid, colours } = renderGrid(source, { ...PLAIN, columns: 3 });
    expect(rows(grid)).toEqual(['0,0,0,0 40,50,60,255 70,80,90,255']);
    expect(colours).toBe(2);
  });

  it('does not change the picture it is given', () => {
    const source = rasterOf(2, 1, () => [1, 2, 3, 100]);
    const before = [...source.data];
    renderGrid(source, { ...PLAIN, columns: 2 });
    expect([...source.data]).toEqual(before);
  });
});

describe('renderGrid: the palette', () => {
  const four = rasterOf(
    4,
    1,
    (x) =>
      (
        [
          [250, 0, 0, 255],
          [240, 10, 10, 255],
          [0, 0, 250, 255],
          [10, 10, 240, 255],
        ] satisfies readonly (readonly [number, number, number, number])[]
      )[x] ?? [0, 0, 0, 0],
  );

  it('keeps every colour when there is no limit, and counts them', () => {
    const { grid, colours } = renderGrid(four, { ...PLAIN, columns: 4, dither: 'ordered' });
    expect(rows(grid)).toEqual(rows(four));
    expect(colours).toBe(4);
  });

  it('reduces to the limit by median cut', () => {
    const { grid, colours } = renderGrid(four, { ...PLAIN, columns: 4, colours: 2 });
    expect(rows(grid)).toEqual(['245,5,5,255 245,5,5,255 5,5,245,255 5,5,245,255']);
    expect(colours).toBe(2);
  });

  it('keeps colours that already fit within the limit, and does not dither them', () => {
    for (const dither of ['none', 'ordered', 'diffusion'] as const) {
      const { grid, colours } = renderGrid(four, { ...PLAIN, columns: 4, colours: 4, dither });
      expect(rows(grid)).toEqual(rows(four));
      expect(colours).toBe(4);
    }
    const { colours } = renderGrid(four, { ...PLAIN, columns: 4, colours: 256 });
    expect(colours).toBe(4);
  });

  it('counts the colours that are really in the result, not the size of the palette', () => {
    const grey = flat(4, 4, [100, 100, 100, 255]);
    const { colours } = renderGrid(
      rasterOf(4, 4, (x, y) => (x === 0 && y === 0 ? [200, 200, 200, 255] : [100, 100, 100, 255])),
      { ...PLAIN, columns: 4, colours: 2 },
    );
    expect(colours).toBe(2);
    expect(renderGrid(grey, { ...PLAIN, columns: 4, colours: 2 }).colours).toBe(1);
  });

  it('counts no transparent cell as a colour', () => {
    const source = rasterOf(2, 1, (x) => (x === 0 ? [1, 2, 3, 255] : [9, 9, 9, 0]));
    expect(renderGrid(source, { ...PLAIN, columns: 2 }).colours).toBe(1);
    expect(renderGrid(source, { ...PLAIN, columns: 2, colours: 2 }).colours).toBe(1);
  });

  it('dithers when colours go, and gives other settings other cells', () => {
    const ramp = rasterOf(32, 1, (x) => [x * 8, x * 8, x * 8, 255]);
    const settings: PixelSettings = { ...PLAIN, columns: 32, colours: 2 };
    const none = renderGrid(ramp, { ...settings, dither: 'none' }).grid;
    const ordered = renderGrid(ramp, { ...settings, dither: 'ordered' }).grid;
    const diffusion = renderGrid(ramp, { ...settings, dither: 'diffusion' }).grid;
    expect(rows(ordered)).not.toEqual(rows(none));
    expect(rows(diffusion)).not.toEqual(rows(none));
    expect(rows(diffusion)).not.toEqual(rows(ordered));
  });

  it('uses the colours of the picture in the palette', () => {
    const source = rasterOf(2, 2, (x, y) => [x === 0 ? 10 : 200, y === 0 ? 20 : 220, 30, 255]);
    const { grid } = renderGrid(source, { ...PLAIN, columns: 2, colours: 2 });
    const colours = new Set(rows(grid).flatMap((line) => line.split(' ')));
    expect(colours.size).toBe(2);
    for (const cell of colours) {
      expect(cell.endsWith(',255')).toBe(true);
    }
    expect(pack(...([10, 20, 30] as const))).toBe(0x0a141e);
  });
});

describe('enlarge', () => {
  const grid = rasterOf(2, 1, (x) => (x === 0 ? [255, 0, 0, 255] : [0, 0, 255, 255]));

  it('repeats each cell as a block of the scale, hard edged', () => {
    const out = enlarge(grid, 2, 99, 99);
    expect([out.width, out.height]).toEqual([4, 2]);
    expect(rows(out)).toEqual([
      '255,0,0,255 255,0,0,255 0,0,255,255 0,0,255,255',
      '255,0,0,255 255,0,0,255 0,0,255,255 0,0,255,255',
    ]);
  });

  it('is the grid itself at scale 1', () => {
    const out = enlarge(grid, 1, 99, 99);
    expect(rows(out)).toEqual(rows(grid));
  });

  it('stretches to the size of the picture for "original", on both axes', () => {
    const out = enlarge(grid, 'original', 5, 3);
    expect([out.width, out.height]).toEqual([5, 3]);
    // Cell 0 covers the first three columns (0, 1, 2), cell 1 the last two: x * 2 / 5 reaches 1 at x = 3.
    const red = '255,0,0,255';
    const blue = '0,0,255,255';
    expect(rows(out)).toEqual(
      Array.from({ length: 3 }, () => [red, red, red, blue, blue].join(' ')),
    );
  });

  it('maps rows as it maps columns', () => {
    const tall = rasterOf(1, 2, (_x, y) => (y === 0 ? [1, 1, 1, 255] : [2, 2, 2, 255]));
    const out = enlarge(tall, 'original', 1, 5);
    expect(out.data.filter((_, at) => at % 4 === 0)).toEqual(
      new Uint8ClampedArray([1, 1, 1, 2, 2]),
    );
  });

  it('keeps transparent cells transparent', () => {
    const out = enlarge(
      rasterOf(1, 1, () => [0, 0, 0, 0]),
      4,
      1,
      1,
    );
    expect(pixelAt(out, 3, 3)).toEqual([0, 0, 0, 0]);
  });
});
