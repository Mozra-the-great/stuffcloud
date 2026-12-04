import { ImageTooLargeError, MAX_DECODED_PIXELS, MAX_DECODED_SIDE } from './limits.ts';
import type { DecodedImage } from './types.ts';

/** Rows are read from the canvas in strips of about this many pixels, so no second full-size copy exists. */
export const STRIP_PIXELS = 1 << 20;

/**
 * Decodes an image the way the browser shows it: EXIF orientation applied, colours converted to
 * sRGB, animations reduced to their first frame. Runs in a worker (`createImageBitmap` and
 * `OffscreenCanvas` are available there). The result is 8-bit RGB plus an opacity row set that is
 * dropped when every pixel is opaque. Throws when the browser cannot read the file.
 */
export async function decodeInBrowser(file: Blob): Promise<DecodedImage> {
  const bitmap = await createImageBitmap(file, { imageOrientation: 'from-image' });
  try {
    const { width, height } = bitmap;
    // The header was checked before; what the browser made of the file is what counts.
    if (width * height > MAX_DECODED_PIXELS || Math.max(width, height) > MAX_DECODED_SIDE) {
      throw new ImageTooLargeError();
    }
    // A width is at most MAX_DECODED_SIDE, so a strip always holds at least 64 rows.
    const rows = Math.min(height, Math.floor(STRIP_PIXELS / width));
    const canvas = new OffscreenCanvas(width, rows);
    const context = canvas.getContext('2d', { willReadFrequently: true });
    if (context === null) {
      throw new Error('no 2D drawing context');
    }
    const rgb = new Uint8Array(width * height * 3);
    // The opacity is only made once a pixel is not opaque: most pictures have none.
    let alpha: Uint8Array | undefined;
    for (let top = 0; top < height; top += rows) {
      const count = Math.min(rows, height - top);
      context.clearRect(0, 0, width, rows);
      context.drawImage(bitmap, 0, top, width, count, 0, 0, width, count);
      // `ImageData` is `count * width` pixels of four bytes (red, green, blue, opacity).
      const { data } = context.getImageData(0, 0, width, count);
      const pixels = new DataView(data.buffer, data.byteOffset, data.byteLength);
      for (let pixel = 0; pixel < width * count; pixel += 1) {
        const to = top * width + pixel;
        rgb[to * 3] = pixels.getUint8(pixel * 4);
        rgb[to * 3 + 1] = pixels.getUint8(pixel * 4 + 1);
        rgb[to * 3 + 2] = pixels.getUint8(pixel * 4 + 2);
        const opacity = pixels.getUint8(pixel * 4 + 3);
        if (opacity !== 255 && alpha === undefined) {
          alpha = new Uint8Array(width * height).fill(255);
        }
        if (alpha !== undefined) {
          alpha[to] = opacity;
        }
      }
    }
    return { width, height, rgb, alpha };
  } finally {
    bitmap.close();
  }
}
