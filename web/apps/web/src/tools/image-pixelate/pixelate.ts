import { fitsPixels } from '../../images/limits.ts';
import { valueAt, type Raster } from '../../images/raster.ts';
import { resizeRaster } from '../../images/resample.ts';
import { applyPalette } from './dither.ts';
import { ALPHA_CUTOFF, type Scale } from './limits.ts';
import { buildPalette, histogramOf } from './palette.ts';
import type { PixelSettings } from './types.ts';

/**
 * The pixel-art filter on a `Raster`, in pure code so that every browser makes the same pixels
 * (ADR 0024): the picture is reduced to a grid of cells (each cell the average of the pixels it
 * covers), the cells are given a limited palette with or without dithering, and the grid is
 * enlarged again by repeating each cell. The same picture and the same settings always give the
 * same result.
 */

export interface GridSize {
  readonly columns: number;
  readonly rows: number;
}

/**
 * The grid for a picture of `width` x `height` pixels with `columns` cells across: the rows keep the
 * proportions of the picture (at least one), and a cell is never smaller than a pixel.
 */
export function gridSize(width: number, height: number, columns: number): GridSize {
  const across = Math.min(columns, width);
  return { columns: across, rows: Math.max(1, Math.round((height * across) / width)) };
}

/** The size of the result: the grid, each cell as a block of `scale` pixels, or as large as the picture was. */
export function outputSize(
  grid: GridSize,
  scale: Scale,
  width: number,
  height: number,
): { readonly width: number; readonly height: number } {
  return scale === 'original'
    ? { width, height }
    : { width: grid.columns * scale, height: grid.rows * scale };
}

/** Whether the result of `settings` for a picture of `width` x `height` pixels is within the memory guard. */
export function fitsOutput(settings: PixelSettings, width: number, height: number): boolean {
  const size = outputSize(gridSize(width, height, settings.columns), settings.scale, width, height);
  return fitsPixels(size.width, size.height);
}

/** The cells of `source`: the average colour of the pixels each one covers, opaque or (below the cut-off) transparent. */
function cells(source: Raster, grid: GridSize): Raster {
  const small = resizeRaster(source, grid.columns, grid.rows);
  const data = new Uint8ClampedArray(small.data);
  // Stryker disable next-line EqualityOperator: with `<=` the pass at `at === data.length` reads an opacity of 0 past the end and fills nothing.
  for (let at = 0; at < data.length; at += 4) {
    if (valueAt(data, at + 3) < ALPHA_CUTOFF) {
      data.fill(0, at, at + 4);
    } else {
      data[at + 3] = 255;
    }
  }
  return { width: grid.columns, height: grid.rows, data };
}

export interface Rendered {
  /** One pixel for each cell. */
  readonly grid: Raster;
  /** How many different colours the opaque cells use. */
  readonly colours: number;
}

/** The grid of cells of `source` for `settings`. */
export function renderGrid(source: Raster, settings: PixelSettings): Rendered {
  const reduced = cells(source, gridSize(source.width, source.height, settings.columns));
  const histogram = histogramOf(reduced);
  // Colours that fit within the limit are kept as they are: dithering only has something to do when colours go.
  const limited = settings.colours > 0 && histogram.size > settings.colours;
  const grid = limited
    ? applyPalette(reduced, buildPalette(histogram, settings.colours), settings.dither)
    : reduced;
  return { grid, colours: limited ? histogramOf(grid).size : histogram.size };
}

/** The grid enlarged to the size of the result by repeating cells (no smoothing: the edges stay hard). */
export function enlarge(grid: Raster, scale: Scale, width: number, height: number): Raster {
  const size = outputSize({ columns: grid.width, rows: grid.height }, scale, width, height);
  const data = new Uint8ClampedArray(size.width * size.height * 4);
  for (let y = 0; y < size.height; y += 1) {
    const row = Math.floor((y * grid.height) / size.height);
    // Stryker disable next-line EqualityOperator: with `<=` the pass at `x === size.width` writes the first cell of the next row, which that row writes again right after, or (in the last row) an empty list at the end.
    for (let x = 0; x < size.width; x += 1) {
      const from = (row * grid.width + Math.floor((x * grid.width) / size.width)) * 4;
      data.set(grid.data.subarray(from, from + 4), (y * size.width + x) * 4);
    }
  }
  return { width: size.width, height: size.height, data };
}
