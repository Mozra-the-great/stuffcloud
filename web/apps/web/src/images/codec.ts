import { FORMAT_INFO, type OutputFormat } from './formats.ts';
import { fitsPixels, ImageTooLargeError } from './limits.ts';
import { flattenOntoWhite, hasTransparency, type Raster } from './raster.ts';

/**
 * The only place the image tools need a browser: the browser decodes a file into pixels and saves
 * pixels as a file (`createImageBitmap`, `OffscreenCanvas`, both available in a worker). Nothing
 * else in `src/images` and the tools on top of it touches a canvas, so the pixel work is the same
 * in every browser. A codec of another kind (WASM, issue #20) replaces these two functions.
 */

/** The browser cannot save pictures in this format (it hands back another one, usually PNG). */
export class FormatUnsupportedError extends Error {
  constructor(readonly format: OutputFormat) {
    super(`this browser cannot save ${format} images`);
    this.name = 'FormatUnsupportedError';
  }
}

/**
 * Decodes an image the way the browser shows it: the EXIF turn applied, colours converted to sRGB,
 * an animation reduced to its first frame. `orientation: 'none'` leaves the EXIF turn alone: the
 * picture as its pixels are stored, which is how a PDF reader shows an image inside a PDF (the PDF
 * compressor, ADR 0022). Throws `ImageTooLargeError` when the picture is larger than the memory
 * guard says (the header was checked before; what the browser made of the file is what counts)
 * and an `Error` when the browser cannot read the file.
 */
export async function decodeRaster(
  file: Blob,
  orientation: 'from-image' | 'none' = 'from-image',
): Promise<Raster> {
  const bitmap = await createImageBitmap(file, { imageOrientation: orientation });
  try {
    const { width, height } = bitmap;
    if (!fitsPixels(width, height)) {
      throw new ImageTooLargeError();
    }
    const canvas = new OffscreenCanvas(width, height);
    const context = canvas.getContext('2d', { willReadFrequently: true });
    if (context === null) {
      throw new Error('no 2D drawing context');
    }
    context.drawImage(bitmap, 0, 0);
    const { data } = context.getImageData(0, 0, width, height);
    // The canvas keeps its own copy of the pixels until it is collected: give it back at once.
    canvas.width = 0;
    canvas.height = 0;
    return { width, height, data };
  } finally {
    bitmap.close();
  }
}

/**
 * Saves `raster` as a file of `format` (`quality` 1 to 100 for the lossy formats). A format
 * without transparency gets the picture laid on white, in place. Throws `FormatUnsupportedError`
 * when the browser answers with another format than the one asked for.
 */
export async function encodeRaster(
  raster: Raster,
  format: OutputFormat,
  quality: number,
): Promise<Blob> {
  const { mime, lossy, alpha } = FORMAT_INFO[format];
  if (!alpha && hasTransparency(raster)) {
    flattenOntoWhite(raster);
  }
  const canvas = new OffscreenCanvas(raster.width, raster.height);
  const context = canvas.getContext('2d');
  if (context === null) {
    throw new Error('no 2D drawing context');
  }
  context.putImageData(new ImageData(raster.data, raster.width, raster.height), 0, 0);
  const blob = await canvas.convertToBlob(
    lossy ? { type: mime, quality: quality / 100 } : { type: mime },
  );
  canvas.width = 0;
  canvas.height = 0;
  if (blob.type !== mime) {
    throw new FormatUnsupportedError(format);
  }
  return blob;
}
