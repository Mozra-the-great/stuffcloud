import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { decode, encode } from 'jpeg-js';
import type { Raster } from '../src/images/raster.ts';
import type { PictureCodec } from '../src/tools/pdf-compress/codec.ts';
import { decodeWithOpenJpeg } from '../src/tools/pdf-compress/openjpeg-instance.ts';

/** The JPEG 2000 reader of the product, as the installed package ships it. */
export const OPENJPEG_WASM_PATH = createRequire(import.meta.url).resolve(
  'pdfjs-dist/wasm/openjpeg.wasm',
);

const openJpeg = WebAssembly.compile(readFileSync(OPENJPEG_WASM_PATH));

/**
 * A picture codec for the tests that runs in Node: the JPEG encoder and decoder of jpeg-js (pure
 * JavaScript, BSD-3-Clause, a development dependency only). The product uses the browser's own
 * (`browserCodec`), and for JPEG 2000 the same WebAssembly file as here; what the engine does around the codec is the same.
 */
export const nodeCodec: PictureCodec = {
  decodeJpeg: (bytes) => {
    const { width, height, data } = decode(bytes, { useTArray: true, formatAsRGBA: true });
    return Promise.resolve({ width, height, data: new Uint8ClampedArray(data) });
  },
  decodeJpeg2000: async (bytes, components) =>
    decodeWithOpenJpeg(await openJpeg, bytes, components),
  encodeJpeg: (raster: Raster, quality) => {
    const { data } = encode(
      { width: raster.width, height: raster.height, data: raster.data },
      quality,
    );
    return Promise.resolve(new Uint8Array(data));
  },
};
