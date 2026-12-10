import { valueAt, type Raster } from '../../images/raster.ts';
import type { Dither } from './limits.ts';
import { nearest, pack, unpack } from './palette.ts';

/**
 * Puts the colours of a grid of cells onto a palette, with or without dithering. Both kinds of
 * dithering are deterministic: the ordered one is a fixed pattern laid over the picture, the error
 * diffusion visits the cells in one fixed order with exact binary fractions (sixteenths), so the same
 * grid always gives the same result (ADR 0024). Cells that are not opaque are left alone.
 */

/** The 4 x 4 Bayer matrix: the order in which a block of cells gets its thresholds. */
const BAYER: readonly number[] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/** How far the ordered pattern may move a colour: about the distance between two colours of a palette of `size` colours. */
export function orderedSpread(size: number): number {
  // The smallest whole number whose cube is at least `size` (a cube root without floating point).
  let steps = 1;
  while (steps ** 3 < size) {
    steps += 1;
  }
  return Math.floor(255 / steps);
}

function clamp(value: number): number {
  return Math.min(255, Math.max(0, value));
}

function copyOf(grid: Raster): Raster {
  return { width: grid.width, height: grid.height, data: new Uint8ClampedArray(grid.data) };
}

function put(out: Raster, at: number, colour: number): void {
  const [red, green, blue] = unpack(colour);
  out.data[at] = red;
  out.data[at + 1] = green;
  out.data[at + 2] = blue;
}

function paletteColour(palette: readonly number[], index: number): number {
  return palette[index] ?? 0;
}

/** Every opaque cell takes the closest palette colour. */
function plain(grid: Raster, palette: readonly number[]): Raster {
  const out = copyOf(grid);
  // Stryker disable next-line EqualityOperator: with `<=` the pass at `at === out.data.length` reads an opacity of 0 (past the end), which is not 255, and does nothing.
  for (let at = 0; at < out.data.length; at += 4) {
    if (valueAt(out.data, at + 3) === 255) {
      const index = nearest(
        palette,
        valueAt(out.data, at),
        valueAt(out.data, at + 1),
        valueAt(out.data, at + 2),
      );
      put(out, at, paletteColour(palette, index));
    }
  }
  return out;
}

/** The Bayer threshold of the cell at (`x`, `y`) moves each colour channel before the closest palette colour is chosen. */
function ordered(grid: Raster, palette: readonly number[]): Raster {
  const out = copyOf(grid);
  const spread = orderedSpread(palette.length);
  // Stryker disable next-line EqualityOperator: with `<=` the row at `y === out.height` is past the end, where every opacity reads 0 and the cell is skipped.
  for (let y = 0; y < out.height; y += 1) {
    for (let x = 0; x < out.width; x += 1) {
      const at = (y * out.width + x) * 4;
      if (valueAt(out.data, at + 3) !== 255) {
        continue;
      }
      // From -15/32 to +15/32 of the spread.
      const offset = Math.trunc(((2 * valueAt(BAYER, (y % 4) * 4 + (x % 4)) - 15) * spread) / 32);
      const index = nearest(
        palette,
        clamp(valueAt(out.data, at) + offset),
        clamp(valueAt(out.data, at + 1) + offset),
        clamp(valueAt(out.data, at + 2) + offset),
      );
      put(out, at, paletteColour(palette, index));
    }
  }
  return out;
}

/** Floyd and Steinberg: the error of a cell is handed on to the four cells right and below it, left to right, top to bottom. */
function diffusion(grid: Raster, palette: readonly number[]): Raster {
  const out = copyOf(grid);
  const { width, height } = out;
  // The error still to be added to each cell, one plane for each channel.
  const error = [0, 1, 2].map(() => new Float64Array(width * height));
  const share = (x: number, y: number, weight: number, spill: readonly number[]): void => {
    if (x < 0 || x >= width) {
      return;
    }
    // Stryker disable next-line ConditionalExpression,EqualityOperator,BlockStatement: a cell below the last row has an index past the end of its plane, and a typed array drops a write there, so with `y > height` or without the check nothing changes.
    if (y >= height) {
      return;
    }
    error.forEach((plane, channel) => {
      plane[y * width + x] =
        valueAt(plane, y * width + x) + (valueAt(spill, channel) * weight) / 16;
    });
  };
  // Stryker disable next-line EqualityOperator: with `<=` the row at `y === height` is past the end, where every opacity reads 0 and the cell is skipped.
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const at = (y * width + x) * 4;
      if (valueAt(out.data, at + 3) !== 255) {
        continue;
      }
      const wanted = error.map((plane, channel) =>
        clamp(valueAt(out.data, at + channel) + valueAt(plane, y * width + x)),
      );
      const index = nearest(palette, valueAt(wanted, 0), valueAt(wanted, 1), valueAt(wanted, 2));
      const chosen = unpack(paletteColour(palette, index));
      put(out, at, pack(...chosen));
      const spill = wanted.map((value, channel) => value - valueAt(chosen, channel));
      share(x + 1, y, 7, spill);
      share(x - 1, y + 1, 3, spill);
      share(x, y + 1, 5, spill);
      share(x + 1, y + 1, 1, spill);
    }
  }
  return out;
}

/** `grid` with every opaque cell moved onto `palette` (a new picture; `grid` is not changed). */
export function applyPalette(grid: Raster, palette: readonly number[], dither: Dither): Raster {
  if (palette.length === 0) {
    return copyOf(grid);
  }
  switch (dither) {
    case 'none':
      return plain(grid, palette);
    case 'ordered':
      return ordered(grid, palette);
    case 'diffusion':
      return diffusion(grid, palette);
  }
}
