import { previewSize } from '../../images/header.ts';
import { createRaster, valueAt, type Raster } from '../../images/raster.ts';
import { resizeRaster } from '../../images/resample.ts';
import { DIFFERENCE_GAIN } from './limits.ts';
import type { Comparison } from './types.ts';

/**
 * How a result differs from the picture it came from, in pure code: the two pictures made small
 * enough for the page, a picture of where they differ, and one number for how much (PSNR). The
 * comparison is of what the eye sees: colours count by their opacity, so the colour under a
 * transparent pixel (a lossy format may change it) is no difference.
 */

/** One colour channel of a pixel as it shows: weighted by its opacity, 0 to 255. */
function shown(data: Uint8ClampedArray, at: number, channel: number): number {
  return (valueAt(data, at + channel) * valueAt(data, at + 3)) / 255;
}

/** PSNR in dB for a mean squared error on the 0 to 255 scale; `null` when there is no error. */
export function psnrOf(meanSquaredError: number): number | null {
  return meanSquaredError === 0 ? null : 10 * Math.log10((255 * 255) / meanSquaredError);
}

/**
 * Compares two pictures of the same size. `maxSide` is the longest side of the pictures made for
 * the page (never larger than the pictures). Throws a `RangeError` when the sizes differ.
 */
export function compareRasters(original: Raster, result: Raster, maxSide: number): Comparison {
  const { width, height } = original;
  if (result.width !== width || result.height !== height) {
    throw new RangeError('the two pictures differ in size');
  }
  const small = previewSize(width, height, maxSide);
  const sums = new Float64Array(small.width * small.height);
  const counts = new Uint32Array(small.width * small.height);
  const a = original.data;
  const b = result.data;
  let squares = 0;
  // Stryker disable next-line EqualityOperator: the extra row `y === height` reads past the pixels (`valueAt` gives 0 for both pictures, so no difference) and writes to a cell past the grid, which a typed array ignores.
  for (let y = 0; y < height; y += 1) {
    const row = Math.floor((y * small.height) / height) * small.width;
    for (let x = 0; x < width; x += 1) {
      const at = (y * width + x) * 4;
      let largest = Math.abs(valueAt(a, at + 3) - valueAt(b, at + 3));
      for (let channel = 0; channel < 3; channel += 1) {
        const delta = shown(a, at, channel) - shown(b, at, channel);
        squares += delta * delta;
        largest = Math.max(largest, Math.abs(delta));
      }
      const cell = row + Math.floor((x * small.width) / width);
      sums[cell] = valueAt(sums, cell) + largest;
      counts[cell] = valueAt(counts, cell) + 1;
    }
  }
  const difference = createRaster(small.width, small.height);
  for (let cell = 0; cell < sums.length; cell += 1) {
    // Every cell holds at least one pixel: the page-sized grid is never larger than the picture.
    const mean = valueAt(sums, cell) / valueAt(counts, cell);
    const level = Math.min(255, Math.round(mean * DIFFERENCE_GAIN));
    difference.data.set([level, level, level, 255], cell * 4);
  }
  return {
    original: resizeRaster(original, small.width, small.height),
    result: resizeRaster(result, small.width, small.height),
    difference,
    psnr: psnrOf(squares / (width * height * 3)),
  };
}
