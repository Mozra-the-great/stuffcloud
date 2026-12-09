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

/**
 * What one job of the image tools may take on (memory guard, ADR 0019). Every picture is decoded,
 * changed and saved in a worker, and its result stays in memory until the visitor saves it.
 */

const MIB = 1024 * 1024;

/** Pictures in one job (one result each; the ZIP holds at most 1000 entries like the other tools'). */
export const MAX_FILES = 100;

/** One file the visitor adds. */
export const MAX_FILE_BYTES = 128 * MIB;

/** All files together. */
export const MAX_TOTAL_BYTES = 512 * MIB;

/** All results of a job together. */
export const MAX_OUTPUT_BYTES = 1024 * MIB;

/** The longest side of the picture shown while the visitor works on it. */
export const PREVIEW_SIDE = 1024;

/** The most of a file the worker reads to find out what it is: a JPEG with a large profile or thumbnail has a long header. */
export const HEADER_BYTES = 4 * MIB;

/** Whether `bytes` (all files of the job together) fit within the memory guard. */
export function fitsTotalBytes(bytes: number): boolean {
  return bytes <= MAX_TOTAL_BYTES;
}
