import { decodeRaster, encodeRaster } from '../../images/codec.ts';
import type { Raster } from '../../images/raster.ts';
import { stripMetadata } from '../../images/strip.ts';
import { decodeJpeg2000 } from './openjpeg.ts';

/**
 * The only part of the compressor that needs a browser: reading a JPEG into pixels, saving pixels as
 * a JPEG, and loading the reader for JPEG 2000, which browsers do not have. The tests bring a codec of their own (pure code), the worker uses
 * {@link browserCodec}: the browser's own decoder and encoder, as in the image tools (ADR 0021),
 * and the file the encoder writes goes through the JPEG filter that keeps only the picture.
 */
export interface PictureCodec {
  /**
   * The pixels of a JPEG file, as they are stored. Inside a PDF neither the EXIF turn nor a colour profile of the
   * file counts: what the numbers mean is said by the PDF (ADR 0022, addendum on issue #345).
   */
  readonly decodeJpeg: (bytes: Uint8Array<ArrayBuffer>) => Promise<Raster>;
  /** The samples of a JPEG 2000 picture, `components` bytes a pixel, in the colour space they are stored in. */
  readonly decodeJpeg2000: (
    bytes: Uint8Array,
    components: number,
  ) => Promise<Uint8ClampedArray<ArrayBuffer>>;
  /** A JPEG file of `raster` at `quality` (1 to 100), baseline, without profile, EXIF or comment. */
  readonly encodeJpeg: (raster: Raster, quality: number) => Promise<Uint8Array<ArrayBuffer>>;
}

export const browserCodec: PictureCodec = {
  // A browser converts the colours of a file with a profile to sRGB while it decodes; without one it has nothing to convert with.
  decodeJpeg: async (bytes) =>
    decodeRaster(new Blob([stripMetadata(bytes, 'jpeg')], { type: 'image/jpeg' }), 'none'),
  decodeJpeg2000,
  encodeJpeg: async (raster, quality) => {
    const blob = await encodeRaster(raster, 'jpeg', quality);
    return stripMetadata(new Uint8Array(await blob.arrayBuffer()), 'jpeg');
  },
};
