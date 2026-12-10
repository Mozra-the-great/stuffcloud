import { describe, expect, it } from 'vitest';
import { applyPalette, orderedSpread } from '../../src/tools/image-pixelate/dither.ts';
import { nearest, pack, unpack } from '../../src/tools/image-pixelate/palette.ts';
import type { Raster } from '../../src/images/raster.ts';
import { flat, pixelAt, random, rasterOf, rows, whole } from '../raster-helpers.ts';

const BLACK = pack(0, 0, 0);
const WHITE = pack(255, 255, 255);
const BW = [BLACK, WHITE];

/** The picture as one letter for each cell: `#` white, `.` black, `_` transparent, `?` any other colour. */
function picture(raster: ReturnType<typeof flat>): string[] {
  return rows(raster).map((line) =>
    line
      .split(' ')
      .map((cell) => {
        switch (cell) {
          case '255,255,255,255':
            return '#';
          case '0,0,0,255':
            return '.';
          case '0,0,0,0':
            return '_';
          default:
            return '?';
        }
      })
      .join(''),
  );
}

describe('orderedSpread', () => {
  it('is the width of one colour step of a palette: 255 over the smallest whole cube root of the size', () => {
    expect(orderedSpread(0)).toBe(255);
    expect(orderedSpread(1)).toBe(255);
    expect(orderedSpread(2)).toBe(127);
    expect(orderedSpread(8)).toBe(127);
    expect(orderedSpread(9)).toBe(85);
    expect(orderedSpread(27)).toBe(85);
    expect(orderedSpread(28)).toBe(63);
    expect(orderedSpread(64)).toBe(63);
    expect(orderedSpread(65)).toBe(51);
    expect(orderedSpread(256)).toBe(36);
  });
});

describe('applyPalette without dithering', () => {
  it('gives each opaque cell the closest colour and leaves the others alone', () => {
    const grid = rasterOf(
      4,
      1,
      (x) =>
        (
          [
            [10, 20, 30, 255],
            [240, 250, 245, 255],
            [200, 200, 200, 0],
            [0, 0, 0, 0],
          ] satisfies readonly (readonly [number, number, number, number])[]
        )[x] ?? [0, 0, 0, 0],
    );
    const out = applyPalette(grid, BW, 'none');
    expect(rows(out)).toEqual(['0,0,0,255 255,255,255,255 200,200,200,0 0,0,0,0']);
  });

  it('never changes its input', () => {
    const grid = flat(2, 2, [100, 100, 100, 255]);
    const before = [...grid.data];
    applyPalette(grid, BW, 'none');
    applyPalette(grid, BW, 'ordered');
    applyPalette(grid, BW, 'diffusion');
    expect([...grid.data]).toEqual(before);
  });

  it('returns a copy of the grid for an empty palette, whatever the dithering', () => {
    const grid = rasterOf(2, 1, (x) => [x * 100, 5, 6, 255]);
    for (const dither of ['none', 'ordered', 'diffusion'] as const) {
      const out = applyPalette(grid, [], dither);
      expect([...out.data]).toEqual([...grid.data]);
      expect(out).not.toBe(grid);
      expect(out.data).not.toBe(grid.data);
    }
  });

  it('keeps the size of the grid', () => {
    const out = applyPalette(flat(3, 2, [9, 9, 9, 255]), BW, 'none');
    expect([out.width, out.height]).toEqual([3, 2]);
  });
});

describe('applyPalette with the ordered pattern', () => {
  it('turns a flat grey into the fixed Bayer pattern of black and white cells', () => {
    const out = applyPalette(flat(4, 4, [128, 128, 128, 255]), BW, 'ordered');
    expect(picture(out)).toEqual(['.#.#', '#.#.', '.#.#', '#.#.']);
  });

  it('puts dark greys mostly to black and light greys mostly to white', () => {
    const count = (grey: number): number =>
      picture(applyPalette(flat(4, 4, [grey, grey, grey, 255]), BW, 'ordered'))
        .join('')
        .split('#').length - 1;
    expect(count(0)).toBe(0);
    expect(count(255)).toBe(16);
    expect(count(40)).toBeLessThan(count(128));
    expect(count(128)).toBeLessThan(count(215));
    expect(count(128)).toBe(8);
  });

  it('repeats every four cells in both directions', () => {
    const out = applyPalette(flat(9, 9, [90, 90, 90, 255]), BW, 'ordered');
    for (let y = 0; y < 5; y += 1) {
      for (let x = 0; x < 5; x += 1) {
        expect(pixelAt(out, x + 4, y)).toEqual(pixelAt(out, x, y));
        expect(pixelAt(out, x, y + 4)).toEqual(pixelAt(out, x, y));
      }
    }
  });

  it('moves the three channels together and always lands on a colour of the palette', () => {
    const palette = [BLACK, pack(255, 0, 0)];
    const out = applyPalette(flat(4, 4, [128, 0, 0, 255]), palette, 'ordered');
    const cells = rows(out).flatMap((line) => line.split(' '));
    expect(new Set(cells)).toEqual(new Set(['0,0,0,255', '255,0,0,255']));
    expect(cells.filter((cell) => cell === '255,0,0,255')).toHaveLength(8);
  });

  it('leaves transparent cells alone and does not let them shift the pattern', () => {
    const grid = rasterOf(4, 1, (x) => (x === 1 ? [7, 7, 7, 0] : [128, 128, 128, 255]));
    const out = applyPalette(grid, BW, 'ordered');
    expect(pixelAt(out, 1, 0)).toEqual([7, 7, 7, 0]);
    // The row is the first row of the pattern: black, (skipped), black, white.
    expect([0, 2, 3].map((x) => pixelAt(out, x, 0).join(','))).toEqual([
      '0,0,0,255',
      '0,0,0,255',
      '255,255,255,255',
    ]);
  });
});

describe('applyPalette with error diffusion', () => {
  it('hands the error of a cell on to the cell to its right, left to right', () => {
    const out = applyPalette(flat(4, 1, [128, 128, 128, 255]), BW, 'diffusion');
    expect(picture(out)).toEqual(['#.#.']);
  });

  it('hands the error on to the three cells below as well', () => {
    const out = applyPalette(flat(2, 2, [128, 128, 128, 255]), BW, 'diffusion');
    expect(picture(out)).toEqual(['#.', '.#']);
  });

  it('keeps the average brightness of an area close to the original', () => {
    const out = applyPalette(flat(8, 8, [64, 64, 64, 255]), BW, 'diffusion');
    const white = picture(out).join('').split('#').length - 1;
    // 64 of 255 is a quarter of the cells.
    expect(white).toBeGreaterThanOrEqual(15);
    expect(white).toBeLessThanOrEqual(17);
  });

  it('does not touch transparent cells and gives them no error', () => {
    const grid = rasterOf(3, 1, (x) => (x === 1 ? [200, 0, 0, 0] : [128, 128, 128, 255]));
    const out = applyPalette(grid, BW, 'diffusion');
    expect(pixelAt(out, 1, 0)).toEqual([200, 0, 0, 0]);
    expect([0, 2].map((x) => pixelAt(out, x, 0).join(','))).toEqual([
      '255,255,255,255',
      '255,255,255,255',
    ]);
  });

  it('works on each channel on its own', () => {
    const palette = [pack(0, 0, 0), pack(255, 0, 0), pack(0, 255, 0), pack(255, 255, 0)];
    const out = applyPalette(flat(4, 1, [128, 0, 0, 255]), palette, 'diffusion');
    expect(rows(out)).toEqual(['255,0,0,255 0,0,0,255 255,0,0,255 0,0,0,255']);
  });
});

/** Floyd and Steinberg written out the long way: one error list for each cell, every neighbour checked on its own. */
function diffused(grid: Raster, palette: readonly number[]): Raster {
  const { width, height } = grid;
  const data = new Uint8ClampedArray(grid.data);
  const error = Array.from({ length: height }, () =>
    Array.from({ length: width }, () => [0, 0, 0]),
  );
  const clamp = (value: number): number => Math.min(255, Math.max(0, value));
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const at = (y * width + x) * 4;
      if (data[at + 3] !== 255) {
        continue;
      }
      const carried = error[y]?.[x] ?? [0, 0, 0];
      const wanted = [0, 1, 2].map((channel) =>
        clamp((data[at + channel] ?? 0) + (carried[channel] ?? 0)),
      );
      const chosen = unpack(
        palette[nearest(palette, wanted[0] ?? 0, wanted[1] ?? 0, wanted[2] ?? 0)] ?? 0,
      );
      data.set(chosen, at);
      for (const [dx, dy, weight] of [
        [1, 0, 7],
        [-1, 1, 3],
        [0, 1, 5],
        [1, 1, 1],
      ] as const) {
        const target = error[y + dy]?.[x + dx];
        if (x + dx >= 0 && x + dx < width && target !== undefined) {
          for (let channel = 0; channel < 3; channel += 1) {
            target[channel] =
              (target[channel] ?? 0) +
              (((wanted[channel] ?? 0) - (chosen[channel] ?? 0)) * weight) / 16;
          }
        }
      }
    }
  }
  return { width, height, data };
}

describe('every channel counts', () => {
  const RED = pack(255, 0, 0);
  const GREEN = pack(0, 255, 0);
  const BLUE = pack(0, 0, 255);

  it('is read from the cell itself, not from the cells next to it, without dithering', () => {
    const grid = rasterOf(
      4,
      1,
      (x) =>
        (
          [
            [200, 30, 20, 255],
            [20, 200, 30, 255],
            [30, 20, 200, 255],
            [10, 250, 10, 255],
          ] satisfies readonly (readonly [number, number, number, number])[]
        )[x] ?? [0, 0, 0, 0],
    );
    const out = applyPalette(grid, [RED, GREEN, BLUE], 'none');
    expect(rows(out)).toEqual(['255,0,0,255 0,255,0,255 0,0,255,255 0,255,0,255']);
  });

  it.each([
    ['red', RED, 0],
    ['green', GREEN, 1],
    ['blue', BLUE, 2],
  ] as const)(
    'moves %s up with the dark cells of the pattern and down with the light ones',
    (_name, colour, channel) => {
      const level: [number, number, number, number] = [0, 0, 0, 255];
      level[channel] = 128;
      const out = applyPalette(
        rasterOf(4, 4, () => level),
        [BLACK, colour],
        'ordered',
      );
      const [red, green, blue] = unpack(colour);
      const lit = [red, green, blue].findIndex((value) => value === 255);
      const cells = rows(out).map((line) =>
        line
          .split(' ')
          .map((cell) => (cell.split(',')[lit] === '255' ? '#' : '.'))
          .join(''),
      );
      // The cells with a threshold of 8 or more in the Bayer matrix become the colour (128 + the offset is above the middle there).
      expect(cells).toEqual(['.#.#', '#.#.', '.#.#', '#.#.']);
    },
  );
});

describe('error diffusion against the long way', () => {
  const PALETTES: readonly (readonly number[])[] = [
    [BLACK, WHITE],
    [BLACK, pack(255, 0, 0), pack(0, 255, 0), pack(0, 0, 255)],
    [
      pack(20, 40, 60),
      pack(200, 180, 40),
      pack(240, 240, 240),
      pack(90, 10, 200),
      pack(0, 120, 80),
    ],
  ];

  it('hands the error on exactly to the cells right and below, and never over the edge of the grid', () => {
    const next = random(1234);
    for (const [width, height] of [
      [1, 1],
      [1, 5],
      [2, 2],
      [2, 6],
      [5, 1],
      [7, 4],
      [9, 9],
    ] as const) {
      for (const palette of PALETTES) {
        const grid = rasterOf(width, height, () => [
          whole(next, 0, 255),
          whole(next, 0, 255),
          whole(next, 0, 255),
          whole(next, 0, 6) === 0 ? 0 : 255,
        ]);
        expect(
          rows(applyPalette(grid, palette, 'diffusion')),
          `${String(width)}x${String(height)}`,
        ).toEqual(rows(diffused(grid, palette)));
      }
    }
  });

  it('keeps the error of the last cell of a row out of the first cell of the next row', () => {
    // A grid of dark grey: what a row hands on stops at its last cell, so the first cell of the next row only gets what the row above gives.
    const grid = flat(3, 3, [100, 100, 100, 255]);
    expect(rows(applyPalette(grid, BW, 'diffusion'))).toEqual(rows(diffused(grid, BW)));
    expect(picture(applyPalette(grid, BW, 'diffusion'))).toEqual(['.#.', '.#.', '..#']);
  });
});

describe('determinism', () => {
  it('gives the same picture for the same input every time', () => {
    const grid = rasterOf(13, 7, (x, y) => [
      (x * 37 + y * 11) % 256,
      (x * 5) % 256,
      (y * 91) % 256,
      255,
    ]);
    const palette = [pack(0, 0, 0), pack(255, 0, 0), pack(0, 255, 0), pack(0, 0, 255), WHITE];
    for (const dither of ['none', 'ordered', 'diffusion'] as const) {
      const first = applyPalette(grid, palette, dither);
      const second = applyPalette(grid, palette, dither);
      expect([...second.data]).toEqual([...first.data]);
    }
  });
});
