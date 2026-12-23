import { deflateSync } from 'node:zlib';
import {
  decodePDFRawStream,
  PDFArray,
  PDFDict,
  PDFDocument,
  PDFHexString,
  PDFName,
  PDFNumber,
  type PDFObject,
  PDFRawStream,
  PDFStream,
  PDFString,
  type PDFContext,
} from 'pdf-lib';
import { describe, expect, it, vi } from 'vitest';
import { resizeRaster } from '../../src/images/resample.ts';
import type { Raster } from '../../src/images/raster.ts';
import { compressPdf, surveyPdf } from '../../src/tools/pdf-compress/compress.ts';
import {
  candidateOf,
  MIN_STREAM_BYTES,
  type Candidate,
} from '../../src/tools/pdf-compress/images.ts';
import { inflate, TooMuchDataError } from '../../src/tools/pdf-compress/inflate.ts';
import { iccProfile, WIDE } from '../metadata-builders.ts';
import { PRESET_IDS, PRESETS } from '../../src/tools/pdf-compress/presets.ts';
import { psnr } from '../../src/tools/pdf-compress/quality.ts';
import {
  indexedRaster,
  joinInks,
  MAX_PALETTE_BYTES,
  rasterOf,
  rawRaster,
  readInks,
} from '../../src/tools/pdf-compress/samples.ts';
import { nodeCodec } from '../pdf-compress-codec.ts';
import { jpegOf, placeImage, rawRgb, scanPicture } from '../pdf-compress-fixtures.ts';
import { encodeG4, encodeJbig2, encodeJpeg2000 } from '../picture-encoders.ts';
import {
  drawing,
  evenPalette,
  flate,
  greyPalette,
  ownPalette,
  packSamples,
  threshold,
  toCmyk,
  toIndexed,
} from '../picture-kinds.ts';
import { item, random, whole } from '../raster-helpers.ts';

/** The picture kinds of issue #294: JPEG 2000, indexed and CMYK are read, CCITT and JBIG2 stay. */

type Entries = Readonly<Record<string, PDFObject | string | number | undefined>>;

const hex = (bytes: Uint8Array): PDFHexString =>
  PDFHexString.of(Buffer.from(bytes).toString('hex'));

function dictOf(context: PDFContext, entries: Entries): PDFDict {
  const dict = PDFDict.withContext(context);
  for (const [key, value] of Object.entries(entries)) {
    if (value !== undefined) {
      const object =
        typeof value === 'string'
          ? PDFName.of(value)
          : typeof value === 'number'
            ? PDFNumber.of(value)
            : value;
      dict.set(PDFName.of(key), object);
    }
  }
  return dict;
}

const { context } = await PDFDocument.create();

/** What the compressor makes of a picture with these entries and this stream. */
function candidate(
  entries: Entries,
  body: Uint8Array = new Uint8Array(MIN_STREAM_BYTES),
): Candidate | undefined {
  const stream = PDFRawStream.of(
    dictOf(context, {
      Subtype: 'Image',
      Width: 64,
      Height: 64,
      BitsPerComponent: 8,
      Filter: 'FlateDecode',
      ...entries,
    }),
    body,
  );
  return candidateOf(context, context.register(stream), stream);
}

function must(found: Candidate | undefined): Candidate {
  if (found === undefined) {
    throw new Error('the test picture is not a candidate');
  }
  return found;
}

function noise(length: number, seed = 1, highest = 255): Uint8Array {
  const next = random(seed);
  return Uint8Array.from({ length }, () => whole(next, 0, highest));
}

const profile = (count: number): PDFArray =>
  context.obj(['ICCBased', context.register(context.stream(iccProfile(), { N: count }))]);

const indexed = (base: PDFObject, highest: PDFObject, lookup: PDFObject): PDFArray => {
  const space = PDFArray.withContext(context);
  for (const entry of [PDFName.of('Indexed'), base, highest, lookup]) {
    space.push(entry);
  }
  return space;
};
const RGB = PDFName.of('DeviceRGB');
const GREY = PDFName.of('DeviceGray');
const COLOURS = evenPalette(4, 8, 8);

describe('indexed pictures: what is taken on', () => {
  const space = indexed(RGB, PDFNumber.of(255), hex(COLOURS));

  it('takes 2, 4 and 8 bits, and leaves one bit (black and white), 16 bits and none alone', () => {
    for (const bits of [2, 4, 8]) {
      expect(candidate({ ColorSpace: space, BitsPerComponent: bits })).toMatchObject({
        coding: 'indexed',
        components: 1,
        bits,
        space: RGB,
        palette: { components: 3, count: 256 },
      });
    }
    for (const bits of [1, 3, 16, undefined]) {
      expect(candidate({ ColorSpace: space, BitsPerComponent: bits })).toBeUndefined();
    }
  });

  it('takes the numbers in a Flate stream only', () => {
    for (const filter of ['DCTDecode', 'LZWDecode', 'CCITTFaxDecode']) {
      expect(candidate({ ColorSpace: space, Filter: filter }), filter).toBeUndefined();
    }
  });

  it('takes the straight Decode of its depth, and no other', () => {
    const decode = (bits: number, ...values: number[]): Candidate | undefined =>
      candidate({ ColorSpace: space, BitsPerComponent: bits, Decode: context.obj(values) });
    expect(decode(8, 0, 255)).toBeDefined();
    expect(decode(4, 0, 15)).toBeDefined();
    expect(decode(2, 0, 3)).toBeDefined();
    expect(decode(4, 0, 255)).toBeUndefined();
    expect(decode(8, 0, 1)).toBeUndefined();
    expect(decode(8, 255, 0)).toBeUndefined();
  });

  it('leaves a colour key mask and a matte alone, and takes a soft mask', () => {
    expect(candidate({ ColorSpace: space, Mask: context.obj([3, 3]) })).toBeUndefined();
    const mask = (entries: Record<string, number[]>): PDFObject =>
      context.register(context.stream(new Uint8Array(4), entries));
    expect(candidate({ ColorSpace: space, SMask: mask({ Matte: [0, 0, 0] }) })).toBeUndefined();
    expect(candidate({ ColorSpace: space, SMask: mask({}) })).toBeDefined();
  });

  it('gives the new picture the space of the colours: as it is, but device grey as device RGB', () => {
    const over = (base: PDFObject): Candidate | undefined =>
      candidate({ ColorSpace: indexed(base, PDFNumber.of(1), hex(COLOURS)) });
    const icc = profile(3);
    const calibrated = context.obj([PDFName.of('CalRGB'), {}]);
    expect(over(icc)).toMatchObject({ space: icc, palette: { components: 3, count: 2 } });
    // A reference stays one: nothing of the colour space is copied.
    const shared = context.register(icc);
    expect(over(shared)?.space).toBe(shared);
    expect(over(context.register(GREY))?.space).toBe(RGB);
    expect(over(calibrated)?.space).toBe(calibrated);
    expect(over(GREY)).toMatchObject({ space: RGB, palette: { components: 1 } });
    const grey = context.obj([PDFName.of('CalGray'), {}]);
    expect(over(grey)).toMatchObject({ grey: true, palette: { components: 1 } });
    expect(over(grey)?.space).toBe(grey);
    for (const found of [over(icc), over(calibrated), over(GREY)]) {
      expect(found?.grey).toBe(false);
    }
    for (const base of [
      // (The profile of `profile` is one for red, green and blue.)
      profile(1),
      profile(4),
      context.obj([PDFName.of('Lab'), {}]),
      PDFName.of('DeviceCMYK'),
      PDFName.of('Pattern'),
      PDFNumber.of(3),
    ]) {
      expect(over(base), base.toString()).toBeUndefined();
    }
  });

  it('leaves a palette alone whose size is no whole number from 0 to 255, or whose colours are neither a string nor a plain stream', () => {
    const sized = (highest: PDFObject): Candidate | undefined =>
      candidate({ ColorSpace: indexed(RGB, highest, hex(COLOURS)) });
    expect(sized(PDFNumber.of(0))?.palette?.count).toBe(1);
    expect(sized(PDFNumber.of(255))?.palette?.count).toBe(256);
    for (const highest of [-1, 256, 1.5].map((value) => PDFNumber.of(value))) {
      expect(sized(highest), highest.toString()).toBeUndefined();
    }
    expect(sized(PDFName.of('many'))).toBeUndefined();

    const table = (lookup: PDFObject): Candidate | undefined =>
      candidate({ ColorSpace: indexed(RGB, PDFNumber.of(1), lookup) });
    const stream = (entries: Entries): PDFObject =>
      context.register(PDFRawStream.of(dictOf(context, entries), new Uint8Array(6)));
    expect(table(PDFString.of('abcdef'))?.palette?.lookup).toEqual(
      Uint8Array.from(Buffer.from('abcdef')),
    );
    expect(table(stream({}))?.palette?.lookup).toEqual(new Uint8Array(6));
    expect(table(stream({ Filter: 'FlateDecode' }))?.palette?.lookup).toBeInstanceOf(PDFRawStream);
    expect(table(stream({ Filter: 'LZWDecode' }))).toBeUndefined();
    expect(table(stream({ Filter: context.obj(['FlateDecode', 'FlateDecode']) }))).toBeUndefined();
    expect(
      table(stream({ Filter: 'FlateDecode', DecodeParms: context.obj({ Predictor: 12 }) })),
    ).toBeUndefined();
    expect(table(PDFNumber.of(7))).toBeUndefined();
    // Another space written the same way is none with a palette.
    const other = context.obj([PDFName.of('Separation'), RGB, 1, hex(COLOURS)]);
    expect(candidate({ ColorSpace: other })).toBeUndefined();
  });
});

describe('indexedRaster', () => {
  const WIDTH = 217;
  const HEIGHT = 200;

  function read(
    numbers: Uint8Array,
    bits: number,
    lookup: PDFObject,
    count: number,
    options: {
      readonly base?: PDFObject;
      readonly body?: Uint8Array;
      readonly entries?: Entries;
    } = {},
  ): Raster | undefined {
    const body = options.body ?? packSamples(numbers, WIDTH, HEIGHT, bits);
    const found = must(
      candidate(
        {
          ColorSpace: indexed(options.base ?? RGB, PDFNumber.of(count - 1), lookup),
          BitsPerComponent: bits,
          Width: WIDTH,
          Height: HEIGHT,
          ...options.entries,
        },
        // Large enough to be taken on, whatever it inflates to.
        new Uint8Array(deflateSync(body, { level: 0 })),
      ),
    );
    return indexedRaster(found, context);
  }

  /** Whether every pixel has the colour of its number. */
  function shows(
    raster: Raster | undefined,
    numbers: Uint8Array,
    colours: Uint8Array,
    components: 1 | 3,
  ): boolean {
    return (
      raster?.data.length === numbers.length * 4 &&
      numbers.every(
        (number, pixel) =>
          [0, 1, 2].every(
            (channel) =>
              raster.data[pixel * 4 + channel] ===
              colours[number * components + (components === 3 ? channel : 0)],
          ) && raster.data[pixel * 4 + 3] === 255,
      )
    );
  }

  it('gives every pixel the colour of its number, at every depth, for grey and RGB colours', () => {
    for (const bits of [4, 8] as const) {
      const count = 2 ** bits;
      const numbers = noise(WIDTH * HEIGHT, bits, count - 1);
      for (const [components, base] of [
        [3, RGB],
        [1, GREY],
      ] as const) {
        const colours = noise(count * components, bits + components);
        const raster = read(numbers, bits, hex(colours), count, { base });
        expect(shows(raster, numbers, colours, components), String(bits)).toBe(true);
      }
    }
  });

  it('reads two bits a pixel, and rows that do not end with a whole byte', () => {
    const [width, height] = [401, 400];
    const numbers = noise(width * height, 5, 3);
    const colours = noise(12, 6);
    const found = must(
      candidate(
        {
          ColorSpace: indexed(RGB, PDFNumber.of(3), hex(colours)),
          BitsPerComponent: 2,
          Width: width,
          Height: height,
        },
        new Uint8Array(deflateSync(packSamples(numbers, width, height, 2), { level: 0 })),
      ),
    );
    expect(shows(indexedRaster(found, context), numbers, colours, 3)).toBe(true);
  });

  it('undoes the PNG predictor on whole bytes at four bits, and leaves the TIFF one of four bits alone', () => {
    const numbers = noise(WIDTH * HEIGHT, 7, 15);
    const colours = noise(48, 8);
    const packed = packSamples(numbers, WIDTH, HEIGHT, 4);
    const row = Math.ceil(WIDTH / 2);
    const rows = new Uint8Array((row + 1) * HEIGHT);
    for (let y = 0; y < HEIGHT; y += 1) {
      rows[y * (row + 1)] = 1;
      for (let x = 0; x < row; x += 1) {
        const left = x === 0 ? 0 : (packed[y * row + x - 1] ?? 0);
        rows[y * (row + 1) + 1 + x] = (packed[y * row + x] ?? 0) - left;
      }
    }
    const parameters = { Predictor: 15, Columns: WIDTH, Colors: 1, BitsPerComponent: 4 };
    const png = read(numbers, 4, hex(colours), 16, {
      body: rows,
      entries: { DecodeParms: context.obj(parameters) },
    });
    expect(shows(png, numbers, colours, 3)).toBe(true);
    for (const wrong of [{ Predictor: 2 }, { BitsPerComponent: 8 }]) {
      expect(
        read(numbers, 4, hex(colours), 16, {
          entries: { DecodeParms: context.obj({ ...parameters, ...wrong }) },
        }),
      ).toBeUndefined();
    }
  });

  it('reads colours from a stream, coded or not', () => {
    const numbers = noise(WIDTH * HEIGHT, 9);
    const colours = noise(768, 10);
    const plain = context.register(PDFRawStream.of(dictOf(context, {}), colours));
    const packed = context.register(
      PDFRawStream.of(dictOf(context, { Filter: 'FlateDecode' }), flate(colours)),
    );
    expect(shows(read(numbers, 8, plain, 256), numbers, colours, 3)).toBe(true);
    expect(shows(read(numbers, 8, packed, 256), numbers, colours, 3)).toBe(true);
  });

  it('gives nothing when a pixel has a number without a colour, or colours are missing', () => {
    const numbers = noise(WIDTH * HEIGHT, 11, 9);
    const colours = noise(48, 12);
    expect(read(numbers, 8, hex(colours), 10)).toBeDefined();
    expect(read(numbers, 8, hex(colours), 9)).toBeUndefined();
    expect(read(numbers, 8, hex(colours.subarray(0, 30)), 10)).toBeDefined();
    expect(read(numbers, 8, hex(colours.subarray(0, 29)), 10)).toBeUndefined();
  });

  it('gives nothing when the numbers are not as many as the picture has pixels', () => {
    const numbers = noise(WIDTH * HEIGHT + 1, 13, 9);
    const colours = hex(noise(48, 12));
    for (const length of [WIDTH * HEIGHT - 1, WIDTH * HEIGHT + 1]) {
      expect(
        read(numbers, 8, colours, 10, { body: numbers.subarray(0, length) }),
        String(length),
      ).toBeUndefined();
    }
  });

  it('is nothing for a picture without colours', () => {
    const grey = must(
      candidate(
        { ColorSpace: 'DeviceGray', Width: WIDTH, Height: HEIGHT },
        new Uint8Array(deflateSync(noise(WIDTH * HEIGHT))),
      ),
    );
    expect(rawRaster(grey, context)).toBeDefined();
    expect(indexedRaster(grey, context)).toBeUndefined();
  });
});

describe('inflate', () => {
  const flateStream = (bytes: Uint8Array): PDFRawStream =>
    PDFRawStream.of(dictOf(context, { Filter: 'FlateDecode' }), flate(bytes));

  it('gives all of a stream up to the limit', () => {
    // Exactly the size at which the buffer of the decoder would have to grow next.
    for (const length of [1024, 65_536]) {
      const bytes = noise(length);
      expect(Buffer.from(inflate(flateStream(bytes), length)).equals(bytes)).toBe(true);
    }
  });

  it('stops a stream that grows past the limit: a bomb never gets its memory', () => {
    const bomb = flateStream(new Uint8Array(200_000_000));
    expect(bomb.getContentsSize()).toBeLessThan(200_000);
    const started = performance.now();
    expect(() => inflate(bomb, 65_536)).toThrow(TooMuchDataError);
    expect(performance.now() - started).toBeLessThan(5_000);
    expect(() => inflate(flateStream(noise(65_536)), 65_535)).toThrow(
      'the stream holds more than the picture needs',
    );
  });

  it('reads only the start when asked to', () => {
    const bytes = noise(65_536);
    const start = inflate(flateStream(bytes), 65_536, 20);
    expect(Buffer.from(start).equals(bytes.subarray(0, 20))).toBe(true);
    expect(inflate(flateStream(bytes.subarray(0, 5)), 65_536, 20)).toHaveLength(5);
  });

  it('names its error', () => {
    expect(new TooMuchDataError().name).toBe('TooMuchDataError');
  });

  it('is what stands before a table of colours', () => {
    const table = (length: number): Raster | undefined =>
      indexedRaster(
        must(
          candidate(
            {
              ColorSpace: indexed(
                RGB,
                PDFNumber.of(255),
                context.register(flateStream(noise(length))),
              ),
              Width: 200,
              Height: 200,
            },
            new Uint8Array(deflateSync(noise(40_000))),
          ),
        ),
        context,
      );
    expect(MAX_PALETTE_BYTES).toBe(1024);
    expect(table(1024)).toBeDefined();
    expect(() => table(1025)).toThrow(TooMuchDataError);
  });
});

describe('rasterOf', () => {
  it('gives nothing when there are more or fewer samples than the picture has', () => {
    const size = { width: 2, height: 1 };
    expect(Array.from(rasterOf(size, [1, 2, 3, 4, 5, 6], 3)?.data ?? [])).toEqual([
      1, 2, 3, 255, 4, 5, 6, 255,
    ]);
    expect(Array.from(rasterOf(size, [7, 8], 1)?.data ?? [])).toEqual([7, 7, 7, 255, 8, 8, 8, 255]);
    expect(rasterOf(size, [1, 2, 3, 4, 5], 3)).toBeUndefined();
    expect(rasterOf(size, [1, 2, 3], 1)).toBeUndefined();
  });
});

describe('CMYK pictures', () => {
  it('are taken on as samples, with the space they have, and left alone as a JPEG or with another Decode', () => {
    expect(candidate({ ColorSpace: 'DeviceCMYK' })).toMatchObject({
      coding: 'cmyk',
      components: 4,
      bits: 8,
      space: PDFName.of('DeviceCMYK'),
      grey: false,
    });
    const icc = profile(4);
    expect(candidate({ ColorSpace: icc })).toMatchObject({ coding: 'cmyk', space: icc });
    expect(candidate({ ColorSpace: 'DeviceCMYK', Filter: 'DCTDecode' })).toBeUndefined();
    expect(candidate({ ColorSpace: icc, Filter: 'DCTDecode' })).toBeUndefined();
    const straight = context.obj([0, 1, 0, 1, 0, 1, 0, 1]);
    const inverted = context.obj([1, 0, 1, 0, 1, 0, 1, 0]);
    expect(candidate({ ColorSpace: 'DeviceCMYK', Decode: straight })).toBeDefined();
    expect(candidate({ ColorSpace: 'DeviceCMYK', Decode: inverted })).toBeUndefined();
    expect(candidate({ ColorSpace: 'DeviceCMYK', BitsPerComponent: 16 })).toBeUndefined();
  });

  it('come back from their two rasters sample for sample, and are nothing when samples are missing', () => {
    const samples = noise(90 * 80 * 4, 20);
    const read = (length: number): ReturnType<typeof readInks> =>
      readInks(
        must(
          candidate(
            { ColorSpace: 'DeviceCMYK', Width: 90, Height: 80 },
            new Uint8Array(deflateSync(samples.subarray(0, length))),
          ),
        ),
        context,
      );
    const inks = read(samples.length);
    expect(inks?.colours.data.slice(0, 4)).toEqual(
      Uint8ClampedArray.of(
        item([...samples], 0),
        item([...samples], 1),
        item([...samples], 2),
        255,
      ),
    );
    expect(inks && Buffer.from(joinInks(inks)).equals(samples)).toBe(true);
    expect(read(samples.length - 1)).toBeUndefined();
  });
});

describe('JPEG 2000 pictures: what is taken on', () => {
  const samples = (components: number): Uint8Array => noise(100 * 90 * components, 30 + components);
  const files = new Map<string, Uint8Array>();
  function file(components: number, colour?: number): Uint8Array {
    const key = `${String(components)} ${String(colour)}`;
    const found =
      files.get(key) ??
      encodeJpeg2000(samples(components), 100, 90, {
        components,
        ...(colour === undefined ? {} : { colour }),
      });
    files.set(key, found);
    // Bytes behind the picture change nothing, and make a small one large enough to be taken on.
    const padded = new Uint8Array(Math.max(found.length, MIN_STREAM_BYTES));
    padded.set(found);
    return padded;
  }
  const taken = (entries: Entries, body: Uint8Array): Candidate | undefined =>
    candidate({ Filter: 'JPXDecode', Width: 100, Height: 90, ...entries }, body);

  it('takes grey and RGB in the space the PDF names', () => {
    expect(taken({ ColorSpace: 'DeviceRGB' }, file(3))).toMatchObject({
      coding: 'jpeg2000',
      components: 3,
      bits: 8,
      space: RGB,
    });
    expect(taken({ ColorSpace: 'DeviceGray' }, file(1))).toMatchObject({
      components: 1,
      space: RGB,
    });
    const icc = profile(3);
    expect(taken({ ColorSpace: icc, BitsPerComponent: undefined }, file(3))?.space).toBe(icc);
    expect(taken({ ColorSpace: icc }, file(3, 16))?.space).toBe(icc);
  });

  it('takes the colours of the file when the PDF names none', () => {
    expect(taken({}, file(3, 16))).toMatchObject({ components: 3, space: RGB, grey: false });
    expect(taken({}, file(1, 17))).toMatchObject({ components: 1, space: RGB, grey: false });
    // Nothing says what the colours are, or the file has another number of components.
    expect(taken({}, file(3))).toBeUndefined();
    expect(taken({}, file(1))).toBeUndefined();
    expect(taken({}, file(1, 16))).toBeUndefined();
    expect(taken({}, file(3, 17))).toBeUndefined();
  });

  it('leaves the picture alone when the PDF and the file do not agree, or the colours are of another kind', () => {
    expect(taken({ ColorSpace: 'DeviceGray' }, file(3))).toBeUndefined();
    expect(taken({ ColorSpace: 'DeviceRGB' }, file(1))).toBeUndefined();
    expect(taken({ ColorSpace: 'DeviceRGB' }, file(3, 17))).toBeUndefined();
    // 18: luminance and two colour differences.
    expect(taken({ ColorSpace: 'DeviceRGB' }, file(3, 18))).toBeUndefined();
    expect(taken({}, file(3, 18))).toBeUndefined();
    expect(taken({ ColorSpace: 'DeviceCMYK' }, file(4))).toBeUndefined();
    expect(taken({ ColorSpace: profile(1) }, file(1))).toBeUndefined();
    expect(
      taken({ ColorSpace: indexed(RGB, PDFNumber.of(255), hex(COLOURS)) }, file(1)),
    ).toBeUndefined();
  });

  it('leaves the picture alone when its size is another one, or its opacity is inside', () => {
    expect(taken({ ColorSpace: 'DeviceRGB', Width: 99 }, file(3))).toBeUndefined();
    expect(taken({ ColorSpace: 'DeviceRGB', Height: 91 }, file(3))).toBeUndefined();
    expect(taken({ ColorSpace: 'DeviceRGB', SMaskInData: 1 }, file(3))).toBeUndefined();
    expect(taken({ ColorSpace: 'DeviceRGB', SMaskInData: 0 }, file(3))).toBeDefined();
    expect(
      taken({ ColorSpace: 'DeviceRGB', Decode: context.obj([1, 0, 1, 0, 1, 0]) }, file(3)),
    ).toBeUndefined();
    expect(taken({ ColorSpace: 'DeviceRGB' }, new Uint8Array(MIN_STREAM_BYTES))).toBeUndefined();
  });
});

// ---- whole documents ------------------------------------------------------------------------------------

interface Placed {
  readonly entries: (own: PDFContext) => Entries;
  readonly body: Uint8Array;
  readonly width: number;
  readonly height: number;
  /** Resolution on the page. */
  readonly dpi?: number;
}

/** A one-page PDF with these pictures. */
async function pdfOf(pictures: readonly Placed[]): Promise<Uint8Array<ArrayBuffer>> {
  const document = await PDFDocument.create();
  document.addPage([600, 800]);
  for (const [index, { entries, body, width, height, dpi = 300 }] of pictures.entries()) {
    const dict = dictOf(document.context, {
      Type: 'XObject',
      Subtype: 'Image',
      Width: width,
      Height: height,
      BitsPerComponent: 8,
      ...entries(document.context),
    });
    const ref = document.context.register(PDFRawStream.of(dict, Uint8Array.from(body)));
    placeImage(document, 0, `Im${String(index)}`, ref, {
      x: 10,
      y: 10,
      width: (width * 72) / dpi,
      height: (height * 72) / dpi,
    });
  }
  return new Uint8Array(await document.save({ useObjectStreams: false }));
}

async function streamsOf(bytes: Uint8Array): Promise<{ streams: PDFRawStream[]; own: PDFContext }> {
  const document = await PDFDocument.load(bytes, { updateMetadata: false });
  const streams = document.context
    .enumerateIndirectObjects()
    .flatMap(([, object]) =>
      object instanceof PDFRawStream &&
      object.dict.get(PDFName.of('Subtype')) === PDFName.of('Image')
        ? [object]
        : [],
    );
  return { streams, own: document.context };
}

const SIDE = 400;
const photo = scanPicture({ width: SIDE, height: SIDE, seed: 50, photograph: true });
const photoRaster: Raster = { width: SIDE, height: SIDE, data: new Uint8ClampedArray(photo.data) };
const own = ownPalette(photo, 256);
const lookupIn =
  (colours: Uint8Array) =>
  (target: PDFContext): Entries => ({
    Filter: 'FlateDecode',
    ColorSpace: target.obj(['Indexed', 'DeviceRGB', colours.length / 3 - 1, hex(colours)]),
  });
const indexedPhoto: Placed = {
  width: SIDE,
  height: SIDE,
  body: flate(toIndexed(photo, own, false)),
  entries: lookupIn(own),
};
const jpxPhoto: Placed = {
  width: SIDE,
  height: SIDE,
  body: encodeJpeg2000(rawRgb(photo), SIDE, SIDE, { components: 3, loss: 2, colour: 16 }),
  entries: () => ({ Filter: 'JPXDecode', ColorSpace: 'DeviceRGB', SMaskInData: 0 }),
};
const cmykSamples = toCmyk(photo);
const cmykPhoto: Placed = {
  width: SIDE,
  height: SIDE,
  body: flate(cmykSamples),
  entries: () => ({ Filter: 'FlateDecode', ColorSpace: 'DeviceCMYK', Intent: 'Perceptual' }),
};

describe('compressPdf: the kinds of issue #294', () => {
  const run = async (
    bytes: Uint8Array<ArrayBuffer>,
    preset: (typeof PRESET_IDS)[number],
    codec = nodeCodec,
  ): Promise<Extract<Awaited<ReturnType<typeof compressPdf>>, { ok: true }>> => {
    const output = await compressPdf(new Blob([bytes]), preset, { codec }, vi.fn());
    if (!output.ok) {
      throw new Error(output.issue);
    }
    return output;
  };

  it.each([
    ['indexed', indexedPhoto],
    ['JPEG 2000', jpxPhoto],
  ] as const)(
    'makes an %s photograph smaller with every preset, and it shows the same picture',
    async (_name, picture) => {
      const original = await pdfOf([picture]);
      expect(await surveyPdf(new Blob([original]))).toMatchObject({
        survey: { pictures: 1, readable: 1, readableBytes: picture.body.length },
      });
      for (const id of PRESET_IDS) {
        const output = await run(original, id);
        expect(output.report, id).toMatchObject({ recompressed: 1, kept: 0, untouched: 0 });
        expect(output.report.picturesAfter).toBeLessThanOrEqual(
          picture.body.length * PRESETS[id].maxShare,
        );
        const { streams } = await streamsOf(output.bytes);
        const { dict, contents } = item(streams, 0);
        expect(dict.get(PDFName.of('Filter'))).toBe(PDFName.of('DCTDecode'));
        expect(dict.get(PDFName.of('ColorSpace'))).toBe(RGB);
        expect(dict.has(PDFName.of('SMaskInData'))).toBe(false);
        const after = await nodeCodec.decodeJpeg(Uint8Array.from(contents));
        expect(after.width).toBe(Math.round((SIDE * PRESETS[id].dpi) / 300));
        // Against the picture it was made of, before it was indexed or coded: that loss counts too.
        const reference = resizeRaster(photoRaster, after.width, after.height);
        expect(psnr(reference, after), id).toBeGreaterThanOrEqual(PRESETS[id].minPsnr - 2);
      }
    },
    120_000,
  );

  it('keeps the profile of the colours of an indexed picture: the new one means the same colours', async () => {
    const original = await pdfOf([
      {
        ...indexedPhoto,
        entries: (target) => ({
          Filter: 'FlateDecode',
          ColorSpace: target.obj([
            'Indexed',
            ['ICCBased', target.register(target.stream(iccProfile(WIDE), { N: 3 }))],
            255,
            hex(own),
          ]),
        }),
      },
    ]);
    const { bytes } = await run(original, 'medium');
    const { streams, own: written } = await streamsOf(bytes);
    const space = written.lookup(item(streams, 0).dict.get(PDFName.of('ColorSpace')), PDFArray);
    expect(space.get(0)).toBe(PDFName.of('ICCBased'));
    expect(
      Buffer.from(written.lookup(space.get(1), PDFStream).getContents()).equals(iccProfile(WIDE)),
    ).toBe(true);
  });

  it('leaves the colours of a replaced indexed picture out of the copy, and keeps those of one that stays', async () => {
    const small = own.slice(0, 48);
    const colours = (table: Uint8Array): Placed['entries'] => {
      return (target) => ({
        Filter: 'FlateDecode',
        ColorSpace: target.obj([
          'Indexed',
          'DeviceRGB',
          table.length / 3 - 1,
          target.register(target.stream(Uint8Array.from(table))),
        ]),
      });
    };
    const original = await pdfOf([
      { ...indexedPhoto, entries: colours(own) },
      // Too small to be worth it: it stays, and so do its colours.
      {
        width: 16,
        height: 1,
        body: flate(Uint8Array.from({ length: 16 }, (_, at) => at)),
        entries: colours(small),
      },
    ]);
    const tables = async (bytes: Uint8Array): Promise<number[]> => {
      const { context } = await PDFDocument.load(bytes, { updateMetadata: false });
      return context
        .enumerateIndirectObjects()
        .flatMap(([, object]) =>
          object instanceof PDFRawStream && !object.dict.has(PDFName.of('Subtype'))
            ? [object.contents.length]
            : [],
        )
        .filter((length) => length === own.length || length === small.length);
    };
    expect(await tables(original)).toEqual([own.length, small.length]);
    const { bytes, report } = await run(original, 'medium');
    expect(report).toMatchObject({ pictures: 2, recompressed: 1 });
    expect(await tables(bytes)).toEqual([small.length]);
  });

  it('shrinks a CMYK picture with its inks: the same space, no loss but the resolution', async () => {
    const original = await pdfOf([cmykPhoto]);
    const output = await run(original, 'medium');
    expect(output.report).toMatchObject({ recompressed: 1, worstPsnr: Number.POSITIVE_INFINITY });
    expect(output.report.picturesAfter).toBeLessThan(cmykPhoto.body.length * 0.4);
    const { streams } = await streamsOf(output.bytes);
    const stream = item(streams, 0);
    expect(stream.dict.get(PDFName.of('ColorSpace'))).toBe(PDFName.of('DeviceCMYK'));
    expect(stream.dict.get(PDFName.of('Filter'))).toBe(PDFName.of('FlateDecode'));
    expect(stream.dict.get(PDFName.of('Intent'))).toBe(PDFName.of('Perceptual'));
    // 300 dpi to 150: every new sample is the mean of four old ones of the same ink.
    const after = decodePDFRawStream(stream).decode();
    const half = SIDE / 2;
    expect(after).toHaveLength(half * half * 4);
    let off = 0;
    for (let y = 0; y < half; y += 1) {
      for (let x = 0; x < half; x += 1) {
        for (let ink = 0; ink < 4; ink += 1) {
          let sum = 0;
          for (const [dx, dy] of [
            [0, 0],
            [1, 0],
            [0, 1],
            [1, 1],
          ] as const) {
            sum += cmykSamples[((y * 2 + dy) * SIDE + x * 2 + dx) * 4 + ink] ?? 0;
          }
          off = Math.max(off, Math.abs(sum / 4 - (after[(y * half + x) * 4 + ink] ?? 0)));
        }
      }
    }
    // Two passes, each rounded once.
    expect(off).toBeLessThanOrEqual(1);
  });

  it('keeps a CMYK picture that has no more pixels than the preset wants', async () => {
    const output = await run(await pdfOf([{ ...cmykPhoto, dpi: 100 }]), 'medium');
    expect(output.report).toMatchObject({ recompressed: 0, kept: 1, untouched: 0 });
    expect(Buffer.from(item((await streamsOf(output.bytes)).streams, 0).contents)).toEqual(
      Buffer.from(cmykPhoto.body),
    );
  });

  it('never makes a JPEG of crisp lines and letters: drawings and black-and-white scans stay byte for byte', async () => {
    const [width, height] = [1240, 1240];
    const page = threshold(scanPicture({ width, height, seed: 60 }));
    const plan = drawing(width, height, 61);
    const greys = greyPalette(4);
    const pictures: Placed[] = [
      {
        width,
        height,
        body: encodeG4(page),
        entries: (target) => ({
          Filter: 'CCITTFaxDecode',
          DecodeParms: target.obj({ K: -1, Columns: width, Rows: height }),
          ColorSpace: 'DeviceGray',
          BitsPerComponent: 1,
        }),
      },
      {
        width,
        height,
        body: encodeJbig2(page),
        entries: () => ({ Filter: 'JBIG2Decode', ColorSpace: 'DeviceGray', BitsPerComponent: 1 }),
      },
      {
        width,
        height,
        // Without compression, so that its size would allow a JPEG: one bit is left alone all the same.
        body: deflateSync(packSamples(page.data, width, height, 1), { level: 0 }),
        entries: (target) => ({ ...lookupIn(evenPalette(2, 1, 1))(target), BitsPerComponent: 1 }),
      },
      {
        width,
        height,
        body: flate(toIndexed(plan, ownPalette(plan, 16), false)),
        entries: lookupIn(ownPalette(plan, 16)),
      },
      {
        width,
        height,
        body: flate(packSamples(toIndexed(plan, greys, false), width, height, 2)),
        entries: (target) => ({ ...lookupIn(greys)(target), BitsPerComponent: 2 }),
      },
    ];
    const original = await pdfOf(pictures);
    for (const id of PRESET_IDS) {
      const output = await run(original, id);
      expect(output.report, id).toMatchObject({ pictures: 5, recompressed: 0 });
      const { streams } = await streamsOf(output.bytes);
      for (const [index, stream] of streams.entries()) {
        expect(Buffer.from(stream.contents).equals(item(pictures, index).body), String(index)).toBe(
          true,
        );
      }
    }
  }, 120_000);

  it('loses only the bad pictures of a document: a bomb, a damaged one, one no reader was loaded for', async () => {
    const next = random(70);
    const bomb: Placed = {
      ...cmykPhoto,
      width: 64,
      height: 64,
      body: flate(new Uint8Array(100_000_000)),
    };
    const damaged: Placed = { ...jpxPhoto, body: jpxPhoto.body.slice().fill(255, 200) };
    const noFlate: Placed = {
      ...indexedPhoto,
      body: Uint8Array.from({ length: 20_000 }, () => whole(next, 0, 255)),
    };
    const good: Placed = {
      width: SIDE,
      height: SIDE,
      body: jpegOf(photo, 92),
      entries: () => ({ Filter: 'DCTDecode', ColorSpace: 'DeviceRGB' }),
    };
    const original = await pdfOf([bomb, damaged, noFlate, indexedPhoto, good]);
    const output = await run(original, 'medium');
    expect(output.report).toMatchObject({ pictures: 5, recompressed: 2, kept: 0, untouched: 3 });
    const { streams } = await streamsOf(output.bytes);
    for (const [index, picture] of [bomb, damaged, noFlate].entries()) {
      expect(Buffer.from(item(streams, index).contents).equals(picture.body)).toBe(true);
    }
    const offline = {
      ...nodeCodec,
      decodeJpeg2000: () => Promise.reject(new Error('the file could not be loaded')),
    };
    const without = await run(await pdfOf([jpxPhoto, good]), 'medium', offline);
    expect(without.report).toMatchObject({ recompressed: 1, untouched: 1 });
    const short = { ...nodeCodec, decodeJpeg2000: () => Promise.resolve(new Uint8ClampedArray(5)) };
    expect((await run(await pdfOf([jpxPhoto]), 'medium', short)).report.untouched).toBe(1);
  }, 60_000);

  it('never writes a larger picture and never changes how many there are, whatever is in the document', async () => {
    const next = random(80);
    for (let turn = 0; turn < 12; turn += 1) {
      const pictures = Array.from({ length: 3 }, (): Placed => {
        const width = whole(next, 32, 160);
        const height = whole(next, 32, 160);
        const bits = item([2, 4, 8], whole(next, 0, 2));
        const colours = evenPalette(2 ** (bits / 2), 2 ** (bits / 2), 1);
        const pixels = scanPicture({ width, height, seed: whole(next, 1, 999), photograph: true });
        const cmyk = next() < 0.4;
        return {
          width,
          height,
          dpi: whole(next, 60, 600),
          body: deflateSync(
            cmyk
              ? toCmyk(pixels)
              : packSamples(toIndexed(pixels, colours, next() < 0.5), width, height, bits),
            { level: whole(next, 0, 9) },
          ),
          entries: cmyk
            ? () => ({ Filter: 'FlateDecode', ColorSpace: 'DeviceCMYK' })
            : (target) => ({ ...lookupIn(colours)(target), BitsPerComponent: bits }),
        };
      });
      const output = await run(await pdfOf(pictures), item(PRESET_IDS, turn % 3));
      const { streams } = await streamsOf(output.bytes);
      expect(streams).toHaveLength(3);
      for (const [index, stream] of streams.entries()) {
        const before = item(pictures, index);
        const same = Buffer.from(stream.contents).equals(before.body);
        expect(same || stream.contents.length <= before.body.length * 0.9).toBe(true);
      }
      const { recompressed, kept, untouched } = output.report;
      expect(recompressed + kept + untouched).toBe(3);
    }
  }, 60_000);
});
