import type { Raster } from '../../images/raster.ts';

/**
 * PSNR, the peak signal-to-noise ratio, of two pictures of the same size: 10 log10(255^2 / MSE) over
 * the red, green and blue values, in decibels (a mean squared error of 0 divides to `Infinity`). A JPEG saved at quality 90 of a photograph is above
 * 40 dB, a visible blur is below 28 dB. Equal pictures are `Infinity`; pictures of different sizes
 * are `NaN` (they cannot be compared pixel by pixel).
 */
export function psnr(first: Raster, second: Raster): number {
  if (first.width !== second.width || first.height !== second.height) {
    return Number.NaN;
  }
  let squares = 0;
  const { data: a } = first;
  const { data: b } = second;
  // Stryker disable next-line EqualityOperator: at `a.length` both reads are `undefined`, taken as 0, so the difference added is 0.
  for (let at = 0; at < a.length; at += 4) {
    const red = (a[at] ?? 0) - (b[at] ?? 0);
    const green = (a[at + 1] ?? 0) - (b[at + 1] ?? 0);
    const blue = (a[at + 2] ?? 0) - (b[at + 2] ?? 0);
    squares += red * red + green * green + blue * blue;
  }
  const mean = squares / (first.width * first.height * 3);
  return 10 * Math.log10((255 * 255) / mean);
}
