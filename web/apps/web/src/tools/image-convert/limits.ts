/**
 * What the converter adds to the limits all image tools share (`src/images/limits.ts`, ADR 0020).
 * The two WebAssembly codecs hold a picture in their own memory, besides the pixels the page has
 * (libaom needs about 30 bytes a pixel, oxipng about the same), and a browser tab has a few GB.
 */

/** Pictures of at most this many pixels can be saved as AVIF (25 MP took about 10 s and 0.7 GB in the measurement). */
export const MAX_AVIF_PIXELS = 25_000_000;

/** Pictures of at most this many pixels get the PNG optimiser (25 MP took about 11 s and 1.4 GB). */
export const MAX_OPTIMISE_PIXELS = 25_000_000;

/** How many times stronger than it is a difference between the original and the result is drawn, so that it can be seen. */
export const DIFFERENCE_GAIN = 8;

/** Whether a picture of `width` x `height` pixels can be saved as AVIF. */
export function fitsAvif(width: number, height: number): boolean {
  return width * height <= MAX_AVIF_PIXELS;
}

/** Whether a picture of `width` x `height` pixels can go through the PNG optimiser. */
export function fitsOptimiser(width: number, height: number): boolean {
  return width * height <= MAX_OPTIMISE_PIXELS;
}

/** What a visitor downloads for the AVIF encoder, gzip, the first time it is used (the module and its glue, ADR 0020). */
export const AVIF_DOWNLOAD_BYTES = 1_127_120;

/** What a visitor downloads for the PNG optimiser, gzip, the first time it is used (ADR 0020). */
export const OPTIMISER_DOWNLOAD_BYTES = 78_147;

/** How long after the last change of a setting the live conversion of the compared picture starts (a slider sends many). */
export const LIVE_DELAY_MS = 350;
