import { decodeRaster, encodeRaster } from '../../images/codec.ts';
import type { Raster } from '../../images/raster.ts';
import { stripMetadata } from '../../images/strip.ts';

/**
 * The only part of the compressor that needs a browser: reading a JPEG into pixels and saving
 * pixels as a JPEG. The tests bring a codec of their own (pure code), the worker uses
 * {@link browserCodec}: the browser's own decoder and encoder, as in the image tools (ADR 0021),
 * and the file the encoder writes goes through the JPEG filter that keeps only the picture.
 */
export interface PictureCodec {
  /** The pixels of a JPEG file, as they are stored: the EXIF turn of a picture inside a PDF is not applied by any reader. */
  readonly decodeJpeg: (bytes: Uint8Array<ArrayBuffer>) => Promise<Raster>;
  /** A JPEG file of `raster` at `quality` (1 to 100), baseline, without profile, EXIF or comment. */
  readonly encodeJpeg: (raster: Raster, quality: number) => Promise<Uint8Array<ArrayBuffer>>;
}

export const browserCodec: PictureCodec = {
  decodeJpeg: (bytes) => decodeRaster(new Blob([bytes], { type: 'image/jpeg' }), 'none'),
  encodeJpeg: async (raster, quality) => {
    const blob = await encodeRaster(raster, 'jpeg', quality);
    return stripMetadata(new Uint8Array(await blob.arrayBuffer()), 'jpeg');
  },
};
