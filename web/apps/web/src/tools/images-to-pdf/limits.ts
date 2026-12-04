/**
 * What one "images to PDF" job may take on (memory guard, ADR 0013). The PDF is built in memory,
 * so the bytes of the images are held once while the file is made and once more while it is
 * written; a picture that is decoded needs four bytes per pixel and more while it is converted.
 */

const MIB = 1024 * 1024;

/** Images in one PDF. */
export const MAX_IMAGES = 500;

/** All image files together. */
export const MAX_IMAGE_BYTES = 256 * MIB;

/** Pixels of a JPEG: it goes into the PDF as it is and is never decoded here. */
export const MAX_JPEG_PIXELS = 100_000_000;

/** Pixels of every other image: the browser decodes it (4 bytes a pixel) and it is stored again as RGB. */
export const MAX_DECODED_PIXELS = 36_000_000;

/** The pixels of all images that are decoded, together (each of them lives on as 3 bytes a pixel until the file is written). */
export const MAX_TOTAL_DECODED_PIXELS = 300_000_000;

/** What the images may add to the PDF in memory, together: JPEGs without their metadata, decoded pictures deflated. */
export const MAX_EMBEDDED_BYTES = 512 * MIB;

/** The longest side of a decoded image (browsers refuse canvases beyond 32767 pixels). */
export const MAX_DECODED_SIDE = 16_384;

/** Whether `bytes` (all images of the job together) fit within the memory guard. */
export function fitsImageBytes(bytes: number): boolean {
  return bytes <= MAX_IMAGE_BYTES;
}

/** A decoded picture has more pixels than its header said (or than the memory guard allows). */
export class ImageTooLargeError extends Error {
  constructor() {
    super('the image has too many pixels to decode');
    this.name = 'ImageTooLargeError';
  }
}
