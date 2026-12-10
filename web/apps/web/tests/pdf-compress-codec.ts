import { decode, encode } from 'jpeg-js';
import type { Raster } from '../src/images/raster.ts';
import type { PictureCodec } from '../src/tools/pdf-compress/codec.ts';

/**
 * A picture codec for the tests that runs in Node: the JPEG encoder and decoder of jpeg-js (pure
 * JavaScript, BSD-3-Clause, a development dependency only). The product uses the browser's own
 * (`browserCodec`); what the engine does around the codec is the same.
 */
export const nodeCodec: PictureCodec = {
  decodeJpeg: (bytes) => {
    const { width, height, data } = decode(bytes, { useTArray: true, formatAsRGBA: true });
    return Promise.resolve({ width, height, data: new Uint8ClampedArray(data) });
  },
  encodeJpeg: (raster: Raster, quality) => {
    const { data } = encode(
      { width: raster.width, height: raster.height, data: raster.data },
      quality,
    );
    return Promise.resolve(new Uint8Array(data));
  },
};
