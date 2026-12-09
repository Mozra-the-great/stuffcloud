import type { ExifOrientation } from '../../images/sniff.ts';

/** Where an image goes on its page, and how large the page is. All lengths are PDF points (1/72 inch). */

export type PageSize = 'fit' | 'a4' | 'letter';
export type OrientationChoice = 'auto' | 'portrait' | 'landscape';

export interface LayoutOptions {
  readonly size: PageSize;
  /** Of a fixed page size; "fit" pages take the shape of the image. */
  readonly orientation: OrientationChoice;
  /** Empty border on every side, in millimetres. */
  readonly marginMm: number;
  /** Pixels per inch that an image has on a "fit" page: 1 pixel is 72 / `fitDpi` points. */
  readonly fitDpi: number;
}

export interface Placement {
  readonly pageWidth: number;
  readonly pageHeight: number;
  /** Lower-left corner and size of the (displayed) image on the page. */
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

export const PAGE_SIZES: readonly PageSize[] = ['fit', 'a4', 'letter'];
export const ORIENTATIONS: readonly OrientationChoice[] = ['auto', 'portrait', 'landscape'];
/** Resolutions offered for a "fit" page. */
export const FIT_DPIS: readonly number[] = [72, 96, 150, 300];
export const MAX_MARGIN_MM = 50;

/** The page size PDF viewers handle (Acrobat's limit is 200 inches), and the smallest they accept. */
export const MAX_PAGE_POINTS = 14_400;
export const MIN_PAGE_POINTS = 3;

/** Portrait sizes of the fixed formats: ISO A4 (210 x 297 mm) and US Letter (8.5 x 11 in). */
const FIXED_PAGES = {
  a4: { width: (210 * 72) / 25.4, height: (297 * 72) / 25.4 },
  letter: { width: 612, height: 792 },
} as const;

export function mmToPoints(mm: number): number {
  return (mm * 72) / 25.4;
}

/**
 * The page and the placement of an image of `width` x `height` pixels (as it is shown, turned by its
 * EXIF orientation). A fixed page holds the image as large as fits inside the margins, centred, with
 * its proportions kept; a "fit" page is the size of the image at `fitDpi` plus the margins, at most
 * `MAX_PAGE_POINTS` (the image shrinks with it).
 */
export function layoutImage(width: number, height: number, options: LayoutOptions): Placement {
  const margin = mmToPoints(options.marginMm);
  if (options.size === 'fit') {
    const factor = 72 / options.fitDpi;
    const shrink = Math.min(1, (MAX_PAGE_POINTS - 2 * margin) / (Math.max(width, height) * factor));
    const imageWidth = width * factor * shrink;
    const imageHeight = height * factor * shrink;
    const pageWidth = Math.max(imageWidth + 2 * margin, MIN_PAGE_POINTS);
    const pageHeight = Math.max(imageHeight + 2 * margin, MIN_PAGE_POINTS);
    return centred(pageWidth, pageHeight, imageWidth, imageHeight);
  }
  const fixed = FIXED_PAGES[options.size];
  const landscape =
    options.orientation === 'landscape' || (options.orientation === 'auto' && width > height);
  const pageWidth = landscape ? fixed.height : fixed.width;
  const pageHeight = landscape ? fixed.width : fixed.height;
  const scale = Math.min((pageWidth - 2 * margin) / width, (pageHeight - 2 * margin) / height);
  return centred(pageWidth, pageHeight, width * scale, height * scale);
}

function centred(pageWidth: number, pageHeight: number, width: number, height: number): Placement {
  return {
    pageWidth,
    pageHeight,
    x: (pageWidth - width) / 2,
    y: (pageHeight - height) / 2,
    width,
    height,
  };
}

export type Matrix = readonly [a: number, b: number, c: number, d: number, e: number, f: number];

/**
 * How the unit square of an image (PDF draws an image into it, its first row at the top) turns into
 * the unit square of the picture as it is shown, for each EXIF orientation. `[a b c d e f]` maps
 * `(s, t)` to `(a*s + c*t + e, b*s + d*t + f)`.
 */
const ORIENTATION_MATRICES: Readonly<Record<ExifOrientation, Matrix>> = {
  1: [1, 0, 0, 1, 0, 0],
  2: [-1, 0, 0, 1, 1, 0],
  3: [-1, 0, 0, -1, 1, 1],
  4: [1, 0, 0, -1, 0, 1],
  5: [0, -1, -1, 0, 1, 1],
  6: [0, -1, 1, 0, 0, 1],
  7: [0, 1, 1, 0, 0, 0],
  8: [0, 1, -1, 0, 1, 0],
};

/** The matrix that draws an image stored with `orientation` into `placement`, shown the right way up. */
export function imageMatrix(placement: Placement, orientation: ExifOrientation): Matrix {
  const [a, b, c, d, e, f] = ORIENTATION_MATRICES[orientation];
  const { width, height, x, y } = placement;
  return [width * a, height * b, width * c, height * d, width * e + x, height * f + y];
}

/** Whether an image stored with `orientation` is shown on its side (width and height swap). */
export function isSideways(orientation: ExifOrientation): boolean {
  return orientation >= 5;
}
