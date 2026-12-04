/**
 * What one "PDF to images" job may take on (memory guard, ADR 0013). A page is drawn into a
 * canvas of four bytes a pixel, then encoded, so one page needs several times its pixels; the
 * pictures stay in memory until the visitor saves them.
 */

const MIB = 1024 * 1024;

/** Pages of one job (one picture each; the ZIP holds at most 1000 entries like the split tool's). */
export const MAX_RENDER_PAGES = 1000;

/** Pixels of one picture. */
export const MAX_RENDER_PIXELS = 50_000_000;

/** The longest side of one picture (browsers refuse canvases beyond 32767 pixels). */
export const MAX_RENDER_SIDE = 16_384;

/** All pictures of one job together. */
export const MAX_OUTPUT_BYTES = 1024 * MIB;

/** Resolutions offered, in pixels per inch (a PDF page is measured in 1/72 inch). */
export const DPIS: readonly number[] = [72, 96, 150, 200, 300, 600];

export const DEFAULT_DPI = 150;

/** The highest resolution (whole pixels per inch) at which a page of `widthPt` x `heightPt` points stays within the limits. */
export function maxDpiFor(widthPt: number, heightPt: number): number {
  const byArea = Math.sqrt(MAX_RENDER_PIXELS / (widthPt * heightPt));
  const bySide = MAX_RENDER_SIDE / Math.max(widthPt, heightPt);
  return Math.floor(72 * Math.min(byArea, bySide));
}

/** Whether a picture of `width` x `height` pixels is within the limits. */
export function fitsRenderLimits(width: number, height: number): boolean {
  return width * height <= MAX_RENDER_PIXELS && Math.max(width, height) <= MAX_RENDER_SIDE;
}
