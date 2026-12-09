/**
 * What the image tools that decode a picture into pixels may take on (memory guard, ADR 0019). A
 * decoded picture needs four bytes a pixel, and an edit holds the source, the changed copy and the
 * encoder's own copy at the same time.
 */

/** Pixels of one picture, in or out (50 MP: 200 MB as RGBA). */
export const MAX_PIXELS = 50_000_000;

/** The longest side of one picture (browsers refuse canvases beyond 32767 pixels; 16384 is what all of them take). */
export const MAX_SIDE = 16_384;

/** Whether a picture of `width` x `height` pixels is within the limits. */
export function fitsPixels(width: number, height: number): boolean {
  return width * height <= MAX_PIXELS && Math.max(width, height) <= MAX_SIDE;
}

/** A decoded picture has more pixels than its header said (or than the memory guard allows). */
export class ImageTooLargeError extends Error {
  constructor() {
    super('the image has too many pixels to decode');
    this.name = 'ImageTooLargeError';
  }
}
