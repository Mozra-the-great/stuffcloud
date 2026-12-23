import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import {
  Jbig2Image,
  JpegImage,
  JpxImage,
} from 'pdfjs-dist/legacy/image_decoders/pdf.image_decoders.mjs';

/**
 * The picture decoders of pdf.js in Node: an independent reader for what tests/picture-encoders.ts
 * writes. The app itself does not load this module (it uses only the OpenJPEG file, ADR 0022).
 */

const FOLDER = join(
  dirname(createRequire(import.meta.url).resolve('pdfjs-dist/package.json')),
  'wasm',
);

JpxImage.setOptions({
  useWasm: true,
  useWorkerFetch: false,
  wasmUrl: 'node:',
  getHandler: () => ({
    sendWithPromise: (_action, { filename }) =>
      Promise.resolve(new Uint8Array(readFileSync(join(FOLDER, filename)))),
  }),
});

/** The samples of a JPEG 2000 picture, `components` bytes a pixel. */
export async function decodeJpeg2000(bytes: Uint8Array, components: number): Promise<Uint8Array> {
  return Uint8Array.from(await JpxImage.instance.decode(bytes, { numComponents: components }));
}

/** A JPEG as it is stored: its size, its components and their samples. */
export function decodeJpeg(bytes: Uint8Array): {
  readonly width: number;
  readonly height: number;
  readonly components: number;
  readonly samples: Uint8ClampedArray;
} {
  const image = new JpegImage();
  image.parse(bytes);
  const { width, height, numComponents: components } = image;
  return { width, height, components, samples: image.getData({ width, height }) };
}

/** The rows of a CCITT group 4 picture, one bit a pixel, 1 is black. */
export async function decodeG4(
  bytes: Uint8Array,
  width: number,
  height: number,
): Promise<Uint8Array> {
  return Uint8Array.from(
    await Jbig2Image.instance.decode(bytes, width, height, null, {
      K: -1,
      EndOfLine: false,
      EncodedByteAlign: false,
      BlackIs1: true,
      Columns: width,
      Rows: height,
    }),
  );
}

/** The rows of a JBIG2 picture, one bit a pixel, 0 is black (as pdf.js hands them on). */
export async function decodeJbig2(
  bytes: Uint8Array,
  width: number,
  height: number,
): Promise<Uint8Array> {
  return Uint8Array.from(await Jbig2Image.instance.decode(bytes, width, height, null));
}
