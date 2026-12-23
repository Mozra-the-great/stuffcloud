import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { type PDFContext, PDFDocument, PDFHexString, PDFRawStream, type PDFObject } from 'pdf-lib';
import { getDocument, OPS } from 'pdfjs-dist/legacy/build/pdf.mjs';
import * as pdfjsWorker from 'pdfjs-dist/legacy/build/pdf.worker.mjs';
import { encodeGreyJpeg } from '../src/tools/pdf-compress/grey-jpeg.ts';
import { bytes, segment, u16, u32 } from './image-fixtures.ts';
import { iccProfile } from './metadata-builders.ts';
import { jpegOf, placeImage, random, rawRgb, type Pixels } from './pdf-compress-fixtures.ts';
import { encodeJpeg2000 } from './picture-encoders.ts';
import { flate, ownPalette, toIndexed } from './picture-kinds.ts';

/**
 * Pictures with colour profiles for the PDF compressor (issue #345), and a reader that says which
 * colours a page shows: pdf.js with its colour engine (qcms, the one of Firefox), which uses the
 * profile the PDF names, as every PDF reader does. It shares no code with the tool.
 */

export type Colour = readonly [number, number, number];

/** The four colours of a test picture, one in each quarter: strong enough to tell colour spaces apart, and inside sRGB in all of them. */
const QUARTERS: readonly Colour[] = [
  [200, 80, 60],
  [110, 170, 110],
  [80, 100, 190],
  [180, 170, 100],
];
const SIDE = 240;

/** Four colours with grain (a flat picture would be too small to be worth a new one). */
export const PATCHES: Pixels = (() => {
  const next = random(345);
  const data = new Uint8Array(SIDE * SIDE * 4);
  for (let n = 0; n < SIDE * SIDE; n += 1) {
    const quarter = (n % SIDE < SIDE / 2 ? 0 : 1) + (n < (SIDE * SIDE) / 2 ? 0 : 2);
    const colour = QUARTERS[quarter] ?? [0, 0, 0];
    data.set([...colour.map((level) => level + Math.round((next() - 0.5) * 20)), 255], n * 4);
  }
  return { width: SIDE, height: SIDE, data };
})();

/** The red samples of `PATCHES` alone, as a grey picture. */
export const GREY_PATCHES: Uint8Array = PATCHES.data.filter((_, at) => at % 4 === 0);

/** A small profile for a grey picture with gamma 1.5: far from what a device grey is shown as. */
export function greyProfile(): Uint8Array<ArrayBuffer> {
  const rgb = iccProfile();
  const tag = (name: string, at: number, length: number): Uint8Array =>
    bytes(name, u32(at), u32(length));
  const white = bytes('XYZ ', u32(0), u32(63190), u32(65536), u32(54061));
  const curve = bytes('curv', u32(0), u32(1), u16(0x0180), [0, 0]);
  const start = 128 + 4 + 2 * 12;
  return bytes(
    u32(start + white.length + curve.length),
    rgb.subarray(4, 16),
    'GRAY',
    rgb.subarray(20, 128),
    u32(2),
    tag('wtpt', start, white.length),
    tag('kTRC', start + white.length, 14),
    white,
    curve,
  );
}

/** `jpeg` with a colour profile of its own, as a camera writes it. */
function withProfile(jpeg: Uint8Array, profile: Uint8Array): Uint8Array<ArrayBuffer> {
  const own = segment(0xe2, bytes('ICC_PROFILE\0', [1, 1], profile));
  return bytes(jpeg.subarray(0, 2), own, jpeg.subarray(2));
}

/** The picture in every coding the tool saves again as a JPEG. */
export type Coding = 'jpeg' | 'raw' | 'jpeg2000' | 'indexed';

export interface ColourPicture {
  readonly coding: Coding;
  /** The profile the PDF names; without one the picture is in device colours. */
  readonly profile?: Uint8Array;
  /** The profile inside the JPEG file. */
  readonly own?: Uint8Array;
  /** The number of components the PDF says the profile has (3); with 1 the picture is grey. */
  readonly components?: 1 | 3;
  /** A grey picture in `CalGray` with this gamma, instead of a profile. */
  readonly gamma?: number;
}

const JPEG = jpegOf(PATCHES, 95);
const PALETTE = ownPalette(PATCHES, 256);
let jpeg2000: Uint8Array<ArrayBuffer> | undefined;
let indexed: Uint8Array<ArrayBuffer> | undefined;

/** The test picture as a JPEG file, with the profile `own` inside it. */
export function jpegWithOwn(own: Uint8Array | undefined): Uint8Array<ArrayBuffer> {
  return own === undefined ? JPEG : withProfile(JPEG, own);
}

/** The grey picture in the coding asked for: an indexed one has the number of each grey as its sample. */
function greyBodyOf({ coding, own }: ColourPicture): Uint8Array<ArrayBuffer> {
  if (coding === 'jpeg') {
    const data = new Uint8ClampedArray(PATCHES.data);
    const jpeg = encodeGreyJpeg({ width: SIDE, height: SIDE, data }, 95);
    return own === undefined ? jpeg : withProfile(jpeg, own);
  }
  return coding === 'jpeg2000'
    ? encodeJpeg2000(GREY_PATCHES, SIDE, SIDE, { components: 1, loss: 1 })
    : flate(GREY_PATCHES);
}

function bodyOf(picture: ColourPicture): Uint8Array<ArrayBuffer> {
  const { coding, own, components } = picture;
  if (components === 1) {
    return greyBodyOf(picture);
  }
  switch (coding) {
    case 'jpeg':
      return jpegWithOwn(own);
    case 'raw':
      return flate(rawRgb(PATCHES));
    case 'jpeg2000':
      jpeg2000 ??= encodeJpeg2000(rawRgb(PATCHES), SIDE, SIDE, { components: 3, loss: 1 });
      return jpeg2000;
    case 'indexed':
      // The same for every profile, and the search for the nearest colours is slow.
      indexed ??= flate(toIndexed(PATCHES, PALETTE, false));
      return indexed;
  }
}

function baseOf(context: PDFContext, { profile, gamma, components = 3 }: ColourPicture): PDFObject {
  const device = components === 1 ? 'DeviceGray' : 'DeviceRGB';
  if (gamma !== undefined) {
    return context.obj(['CalGray', { WhitePoint: [0.9505, 1, 1.089], Gamma: gamma }]);
  }
  return profile === undefined
    ? context.obj(device)
    : context.obj([
        'ICCBased',
        context.register(context.stream(profile, { N: components, Alternate: device })),
      ]);
}

function spaceOf(context: PDFContext, picture: ColourPicture): PDFObject {
  const { coding, components = 3 } = picture;
  const palette = components === 1 ? Uint8Array.from({ length: 256 }, (_, at) => at) : PALETTE;
  const base = baseOf(context, picture);
  return coding === 'indexed'
    ? context.obj([
        'Indexed',
        base,
        palette.length / components - 1,
        PDFHexString.of(Buffer.from(palette).toString('hex')),
      ])
    : base;
}

const FILTERS = {
  jpeg: 'DCTDecode',
  raw: 'FlateDecode',
  jpeg2000: 'JPXDecode',
  indexed: 'FlateDecode',
} as const;

/** One page with the pictures at 300 dpi, in the order given. */
export async function colourPdf(
  pictures: readonly ColourPicture[],
): Promise<Uint8Array<ArrayBuffer>> {
  const document = await PDFDocument.create();
  document.addPage([595, 842]);
  const { context } = document;
  const points = (SIDE * 72) / 300;
  for (const [index, picture] of pictures.entries()) {
    const dict = context.obj({
      Type: 'XObject',
      Subtype: 'Image',
      Width: SIDE,
      Height: SIDE,
      BitsPerComponent: 8,
      Filter: FILTERS[picture.coding],
      ColorSpace: spaceOf(context, picture),
    });
    const ref = context.register(PDFRawStream.of(dict, bodyOf(picture)));
    placeImage(document, 0, `Im${String(index)}`, ref, {
      x: 20 + (index % 4) * 80,
      y: 20 + Math.floor(index / 4) * 80,
      width: points,
      height: points,
    });
  }
  return new Uint8Array(await document.save({ useObjectStreams: false }));
}

const WASM_FOLDER = join(
  dirname(createRequire(import.meta.url).resolve('pdfjs-dist/package.json')),
  'wasm',
);

/** A WebAssembly file of the installed pdf.js, by the address pdf.js asks for: nothing is fetched from anywhere. */
function wasmFile(url: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(readFileSync(join(WASM_FOLDER, url.slice(url.lastIndexOf('/') + 1))));
}

/** What pdf.js needs of `XMLHttpRequest` to load its colour engine. */
class FileRequest {
  response: ArrayBuffer | undefined;
  responseType = '';
  #url = '';

  open(_method: string, url: string): void {
    this.#url = url;
  }

  send(): void {
    this.response = wasmFile(this.#url).buffer;
  }
}

interface Decoded {
  readonly width: number;
  readonly height: number;
  readonly data: Uint8Array;
}

/** The mean colour of each quarter of a picture, without its edges. */
function quartersOf({ width, height, data }: Decoded): readonly Colour[] {
  const channels = data.length / (width * height);
  return QUARTERS.map((_, quarter) => {
    const left = quarter % 2 === 0 ? 0 : width / 2;
    const top = quarter < 2 ? 0 : height / 2;
    const sum = [0, 0, 0];
    let count = 0;
    for (let y = Math.ceil(top + height / 8); y < top + (height * 3) / 8; y += 1) {
      for (let x = Math.ceil(left + width / 8); x < left + (width * 3) / 8; x += 1) {
        for (const channel of [0, 1, 2]) {
          const at = (y * width + x) * channels + (channels < 3 ? 0 : channel);
          sum[channel] = (sum[channel] ?? 0) + (data[at] ?? 0);
        }
        count += 1;
      }
    }
    const [red = 0, green = 0, blue = 0] = sum.map((total) => total / count);
    return [red, green, blue];
  });
}

/** The colours (sRGB) the pictures of the first page are shown in, four for each, in the order they are drawn. */
export async function shownColours(pdf: Uint8Array): Promise<readonly (readonly Colour[])[]> {
  const scope = globalThis as {
    pdfjsWorker?: unknown;
    XMLHttpRequest?: unknown;
    fetch?: unknown;
  };
  const { XMLHttpRequest, fetch } = scope;
  scope.pdfjsWorker = pdfjsWorker;
  scope.XMLHttpRequest = FileRequest;
  // The reader for JPEG 2000 is loaded this way.
  scope.fetch = (url: string) => Promise.resolve(new Response(wasmFile(url)));
  const task = getDocument({
    data: Uint8Array.from(pdf),
    useWasm: true,
    useWorkerFetch: true,
    wasmUrl: 'https://pdfjs.test/',
    isOffscreenCanvasSupported: false,
    isImageDecoderSupported: false,
    verbosity: 0,
  });
  try {
    const page = await (await task.promise).getPage(1);
    const { fnArray, argsArray } = await page.getOperatorList();
    const names = fnArray.flatMap((operator, at) =>
      operator === OPS.paintImageXObject ? [String((argsArray[at] as unknown[])[0])] : [],
    );
    return await Promise.all(
      names.map(
        (name) =>
          new Promise<readonly Colour[]>((resolve) => {
            const objects = name.startsWith('g_') ? page.commonObjs : page.objs;
            objects.get(name, (picture: Decoded) => {
              resolve(quartersOf(picture));
            });
          }),
      ),
    );
  } finally {
    await task.destroy();
    scope.XMLHttpRequest = XMLHttpRequest;
    scope.fetch = fetch;
  }
}

/** The largest difference in one channel of one of the colours. */
export function distance(one: readonly Colour[] = [], other: readonly Colour[] = []): number {
  if (one.length !== QUARTERS.length || other.length !== QUARTERS.length) {
    return Number.POSITIVE_INFINITY;
  }
  return Math.max(
    ...one.flatMap((colour, at) =>
      colour.map((level, channel) => Math.abs(level - (other[at]?.[channel] ?? 0))),
    ),
  );
}
