import { describe, expect, it } from 'vitest';
import {
  FIT_DPIS,
  imageMatrix,
  isSideways,
  layoutImage,
  MAX_MARGIN_MM,
  MAX_PAGE_POINTS,
  MIN_PAGE_POINTS,
  mmToPoints,
  ORIENTATIONS,
  PAGE_SIZES,
  type LayoutOptions,
  type Matrix,
} from '../../src/tools/images-to-pdf/layout.ts';
import type { ExifOrientation } from '../../src/tools/images-to-pdf/sniff.ts';

const A4 = { width: (210 * 72) / 25.4, height: (297 * 72) / 25.4 };

function options(over: Partial<LayoutOptions> = {}): LayoutOptions {
  return { size: 'a4', orientation: 'auto', marginMm: 0, fitDpi: 72, ...over };
}

describe('the choices the tool offers', () => {
  it('lists them as the worker checks them', () => {
    expect(PAGE_SIZES).toEqual(['fit', 'a4', 'letter']);
    expect(ORIENTATIONS).toEqual(['auto', 'portrait', 'landscape']);
    expect(FIT_DPIS).toEqual([72, 96, 150, 300]);
    expect(MAX_MARGIN_MM).toBe(50);
    expect(MAX_PAGE_POINTS).toBe(14_400);
    expect(MIN_PAGE_POINTS).toBe(3);
  });

  it('converts millimetres to points', () => {
    expect(mmToPoints(0)).toBe(0);
    expect(mmToPoints(25.4)).toBeCloseTo(72, 10);
    expect(mmToPoints(10)).toBeCloseTo(28.346456692913385, 10);
  });
});

describe('layoutImage on a fixed page', () => {
  it('puts a tall image on a portrait A4 page, as large as the page allows, centred', () => {
    const placed = layoutImage(100, 200, options());
    expect(placed.pageWidth).toBeCloseTo(A4.width, 6);
    expect(placed.pageHeight).toBeCloseTo(A4.height, 6);
    // 100 x 200 scales to the page height (841.89 / 200), not its width (595.28 / 100 is larger).
    expect(placed.height).toBeCloseTo(A4.height, 6);
    expect(placed.width).toBeCloseTo((100 * A4.height) / 200, 6);
    expect(placed.x).toBeCloseTo((A4.width - placed.width) / 2, 6);
    expect(placed.y).toBeCloseTo(0, 6);
  });

  it('is limited by the width when the image is wider than the page in proportion', () => {
    const placed = layoutImage(300, 100, options({ orientation: 'portrait' }));
    expect(placed.width).toBeCloseTo(A4.width, 6);
    expect(placed.height).toBeCloseTo(A4.width / 3, 6);
    expect(placed.x).toBeCloseTo(0, 6);
    expect(placed.y).toBeCloseTo((A4.height - A4.width / 3) / 2, 6);
  });

  it('scales a small image up to the page and a large one down', () => {
    expect(layoutImage(10, 10, options()).width).toBeCloseTo(A4.width, 6);
    expect(layoutImage(10000, 10000, options()).width).toBeCloseTo(A4.width, 6);
  });

  it('turns the page for a wide image only when the orientation is automatic', () => {
    const auto = layoutImage(200, 100, options());
    expect(auto.pageWidth).toBeCloseTo(A4.height, 6);
    expect(auto.pageHeight).toBeCloseTo(A4.width, 6);
    const square = layoutImage(100, 100, options());
    expect(square.pageWidth).toBeCloseTo(A4.width, 6);
    const portrait = layoutImage(200, 100, options({ orientation: 'portrait' }));
    expect(portrait.pageWidth).toBeCloseTo(A4.width, 6);
    const landscape = layoutImage(100, 200, options({ orientation: 'landscape' }));
    expect(landscape.pageWidth).toBeCloseTo(A4.height, 6);
    expect(landscape.pageHeight).toBeCloseTo(A4.width, 6);
    const tallAuto = layoutImage(100, 200, options({ orientation: 'auto' }));
    expect(tallAuto.pageWidth).toBeCloseTo(A4.width, 6);
  });

  it('knows US Letter', () => {
    const placed = layoutImage(100, 200, options({ size: 'letter' }));
    expect(placed.pageWidth).toBe(612);
    expect(placed.pageHeight).toBe(792);
    const wide = layoutImage(200, 100, options({ size: 'letter' }));
    expect(wide.pageWidth).toBe(792);
    expect(wide.pageHeight).toBe(612);
  });

  it('keeps the margin free on every side and keeps the proportions', () => {
    const margin = mmToPoints(20);
    const placed = layoutImage(100, 100, options({ marginMm: 20, size: 'letter' }));
    expect(placed.width).toBeCloseTo(612 - 2 * margin, 6);
    expect(placed.height).toBeCloseTo(placed.width, 6);
    expect(placed.x).toBeCloseTo(margin, 6);
    expect(placed.y).toBeCloseTo((792 - placed.height) / 2, 6);
    const tall = layoutImage(100, 400, options({ marginMm: 20, size: 'letter' }));
    expect(tall.height).toBeCloseTo(792 - 2 * margin, 6);
    expect(tall.width).toBeCloseTo(tall.height / 4, 6);
    expect(tall.y).toBeCloseTo(margin, 6);
  });

  it('keeps the largest margin the tool offers inside the page', () => {
    const placed = layoutImage(100, 100, options({ marginMm: MAX_MARGIN_MM }));
    expect(placed.width).toBeGreaterThan(0);
    expect(placed.x).toBeGreaterThan(0);
  });
});

describe('layoutImage on a fitted page', () => {
  it('makes the page as large as the image at the resolution', () => {
    const at72 = layoutImage(200, 100, options({ size: 'fit', fitDpi: 72 }));
    expect([at72.pageWidth, at72.pageHeight]).toEqual([200, 100]);
    expect([at72.x, at72.y, at72.width, at72.height]).toEqual([0, 0, 200, 100]);
    const at150 = layoutImage(1500, 750, options({ size: 'fit', fitDpi: 150 }));
    expect(at150.pageWidth).toBeCloseTo(720, 9);
    expect(at150.pageHeight).toBeCloseTo(360, 9);
    const at300 = layoutImage(3000, 1500, options({ size: 'fit', fitDpi: 300 }));
    expect(at300.pageWidth).toBeCloseTo(720, 9);
    const at96 = layoutImage(960, 480, options({ size: 'fit', fitDpi: 96 }));
    expect(at96.pageWidth).toBeCloseTo(720, 9);
  });

  it("ignores the orientation: the page has the image's shape", () => {
    for (const orientation of ORIENTATIONS) {
      const placed = layoutImage(100, 300, options({ size: 'fit', orientation }));
      expect([placed.pageWidth, placed.pageHeight]).toEqual([100, 300]);
    }
  });

  it('adds the margin around the image', () => {
    const margin = mmToPoints(10);
    const placed = layoutImage(200, 100, options({ size: 'fit', marginMm: 10 }));
    expect(placed.pageWidth).toBeCloseTo(200 + 2 * margin, 9);
    expect(placed.pageHeight).toBeCloseTo(100 + 2 * margin, 9);
    expect(placed.x).toBeCloseTo(margin, 9);
    expect(placed.y).toBeCloseTo(margin, 9);
    expect(placed.width).toBe(200);
    expect(placed.height).toBe(100);
  });

  it('shrinks page and image together to the size viewers handle, margins included', () => {
    const huge = layoutImage(40000, 20000, options({ size: 'fit', fitDpi: 72 }));
    expect(huge.pageWidth).toBeCloseTo(MAX_PAGE_POINTS, 6);
    expect(huge.pageHeight).toBeCloseTo(MAX_PAGE_POINTS / 2, 6);
    expect(huge.width / huge.height).toBeCloseTo(2, 9);
    const tall = layoutImage(20000, 40000, options({ size: 'fit', fitDpi: 72 }));
    expect(tall.pageHeight).toBeCloseTo(MAX_PAGE_POINTS, 6);
    const margin = mmToPoints(20);
    const padded = layoutImage(40000, 20000, options({ size: 'fit', fitDpi: 72, marginMm: 20 }));
    expect(padded.pageWidth).toBeCloseTo(MAX_PAGE_POINTS, 6);
    expect(padded.width).toBeCloseTo(MAX_PAGE_POINTS - 2 * margin, 6);
    // An image that just fits is not changed.
    const exact = layoutImage(MAX_PAGE_POINTS, 10, options({ size: 'fit', fitDpi: 72 }));
    expect(exact.pageWidth).toBe(MAX_PAGE_POINTS);
    expect(exact.width).toBe(MAX_PAGE_POINTS);
  });

  it('never makes a page smaller than viewers accept, and keeps the image centred on it', () => {
    const tiny = layoutImage(1, 1, options({ size: 'fit', fitDpi: 300 }));
    expect(tiny.pageWidth).toBe(MIN_PAGE_POINTS);
    expect(tiny.pageHeight).toBe(MIN_PAGE_POINTS);
    expect(tiny.x).toBeCloseTo((MIN_PAGE_POINTS - 0.24) / 2, 9);
    expect(tiny.width).toBeCloseTo(0.24, 9);
    const sliver = layoutImage(1000, 1, options({ size: 'fit', fitDpi: 300 }));
    expect(sliver.pageWidth).toBeCloseTo(240, 9);
    expect(sliver.pageHeight).toBe(MIN_PAGE_POINTS);
  });
});

/** Where a point of the image's unit square lands on the page. */
function apply(matrix: Matrix, s: number, t: number): [number, number] {
  const [a, b, c, d, e, f] = matrix;
  return [a * s + c * t + e, b * s + d * t + f];
}

describe('imageMatrix', () => {
  const placement = { pageWidth: 500, pageHeight: 400, x: 10, y: 20, width: 200, height: 100 };

  /** Corners of the stored picture: top-left, top-right, bottom-left. */
  const TL: [number, number] = [0, 1];
  const TR: [number, number] = [1, 1];
  const BL: [number, number] = [0, 0];

  // Where the first row and the first column of the stored picture are shown (EXIF tag 0x0112),
  // as the corner of the shown picture the stored top-left and top-right corners land on.
  const EXPECTED: Record<ExifOrientation, { tl: string; tr: string }> = {
    1: { tl: 'top-left', tr: 'top-right' },
    2: { tl: 'top-right', tr: 'top-left' },
    3: { tl: 'bottom-right', tr: 'bottom-left' },
    4: { tl: 'bottom-left', tr: 'bottom-right' },
    5: { tl: 'top-left', tr: 'bottom-left' },
    6: { tl: 'top-right', tr: 'bottom-right' },
    7: { tl: 'bottom-right', tr: 'top-right' },
    8: { tl: 'bottom-left', tr: 'top-left' },
  };

  function corner(point: [number, number]): string {
    const [x, y] = point;
    const horizontal =
      x === placement.x ? 'left' : x === placement.x + placement.width ? 'right' : `x=${String(x)}`;
    const vertical =
      y === placement.y
        ? 'bottom'
        : y === placement.y + placement.height
          ? 'top'
          : `y=${String(y)}`;
    return `${vertical}-${horizontal}`;
  }

  it('shows every stored corner where the EXIF orientation says', () => {
    for (const value of [1, 2, 3, 4, 5, 6, 7, 8] as const) {
      const matrix = imageMatrix(placement, value);
      expect(corner(apply(matrix, ...TL)), `orientation ${String(value)}: top-left`).toBe(
        EXPECTED[value].tl,
      );
      expect(corner(apply(matrix, ...TR)), `orientation ${String(value)}: top-right`).toBe(
        EXPECTED[value].tr,
      );
      // The matrix is a proper mapping of the square onto the rectangle: the third corner follows.
      const bottomLeft = apply(matrix, ...BL);
      expect(corner(bottomLeft)).toMatch(/^(top|bottom)-(left|right)$/);
    }
  });

  it('maps the whole square onto the placement rectangle', () => {
    for (const value of [1, 2, 3, 4, 5, 6, 7, 8] as const) {
      const matrix = imageMatrix(placement, value);
      const xs: number[] = [];
      const ys: number[] = [];
      for (const [s, t] of [
        [0, 0],
        [1, 0],
        [0, 1],
        [1, 1],
      ] as const) {
        const [x, y] = apply(matrix, s, t);
        xs.push(x);
        ys.push(y);
      }
      expect(Math.min(...xs)).toBe(placement.x);
      expect(Math.max(...xs)).toBe(placement.x + placement.width);
      expect(Math.min(...ys)).toBe(placement.y);
      expect(Math.max(...ys)).toBe(placement.y + placement.height);
    }
  });

  it('is the plain placement for orientation 1', () => {
    expect(imageMatrix(placement, 1)).toEqual([200, 0, 0, 100, 10, 20]);
  });

  it('knows which orientations show the picture on its side', () => {
    expect([1, 2, 3, 4, 5, 6, 7, 8].map((value) => isSideways(value as ExifOrientation))).toEqual([
      false,
      false,
      false,
      false,
      true,
      true,
      true,
      true,
    ]);
  });
});

describe('layoutImage: a fitted page that is too large at a resolution other than 72', () => {
  it('shrinks by the size of the page in points, not in pixels', () => {
    // 40 000 x 20 000 pixels at 150 dpi are 19 200 x 9 600 points: the page is held to 14 400.
    const placed = layoutImage(40_000, 20_000, options({ size: 'fit', fitDpi: 150 }));
    expect(placed.pageWidth).toBeCloseTo(MAX_PAGE_POINTS, 6);
    expect(placed.pageHeight).toBeCloseTo(MAX_PAGE_POINTS / 2, 6);
    // 20 000 pixels at 150 dpi are 9 600 points: nothing to shrink.
    const fine = layoutImage(20_000, 10_000, options({ size: 'fit', fitDpi: 150 }));
    expect(fine.pageWidth).toBeCloseTo(9600, 6);
  });
});
