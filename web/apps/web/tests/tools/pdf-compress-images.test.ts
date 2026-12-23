import { deflateSync } from 'node:zlib';
import {
  type PDFContext,
  PDFDict,
  PDFDocument,
  PDFName,
  PDFNumber,
  PDFObject,
  PDFRawStream,
  type PDFRef,
} from 'pdf-lib';
import { describe, expect, it } from 'vitest';
import { MAX_PIXELS, MAX_SIDE } from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import {
  candidateOf,
  maskTargets,
  MIN_SIDE,
  MIN_STREAM_BYTES,
  type Candidate,
} from '../../src/tools/pdf-compress/images.ts';
import { rawRaster } from '../../src/tools/pdf-compress/samples.ts';
import { random, whole } from '../raster-helpers.ts';

/** What a test puts in the dictionary of a picture: names and numbers as plain values, anything else as an object of pdf-lib; `undefined` leaves the entry out. */
type Entry =
  PDFObject | string | number | boolean | Readonly<Record<string, number | undefined>> | undefined;
type Entries = Record<string, Entry>;

function objectOf(context: PDFContext, value: Exclude<Entry, undefined>): PDFObject {
  if (value instanceof PDFObject) {
    return value;
  }
  if (typeof value === 'string') {
    return context.obj(value);
  }
  if (typeof value === 'number') {
    return context.obj(value);
  }
  if (typeof value === 'boolean') {
    return context.obj(value);
  }
  return context.obj(value);
}

/** A document to put test pictures in, and the way to make one: the dictionary entries are the test's, the stream is large enough to matter. */
class Pictures {
  readonly document = PDFDocument.create();

  async make(
    entries: Entries,
    options: { readonly size?: number; readonly body?: Uint8Array } = {},
  ): Promise<{ readonly context: PDFContext; readonly ref: PDFRef; readonly object: PDFObject }> {
    const { context } = await this.document;
    const body = options.body ?? new Uint8Array(options.size ?? MIN_STREAM_BYTES);
    const merged: Entries = {
      Type: 'XObject',
      Subtype: 'Image',
      Width: 64,
      Height: 64,
      ColorSpace: 'DeviceRGB',
      BitsPerComponent: 8,
      Filter: 'DCTDecode',
      ...entries,
    };
    const dict = PDFDict.withContext(context);
    for (const [key, value] of Object.entries(merged)) {
      if (value !== undefined) {
        dict.set(PDFName.of(key), objectOf(context, value));
      }
    }
    const object = PDFRawStream.of(dict, body);
    const ref = context.register(object);
    return { context, ref, object };
  }

  async candidate(
    entries: Entries,
    options: { readonly size?: number; readonly body?: Uint8Array } = {},
  ): Promise<Candidate | undefined> {
    const { context, ref, object } = await this.make(entries, options);
    return candidateOf(context, ref, object);
  }
}

describe('candidateOf: what is taken on', () => {
  const pictures = new Pictures();

  it('takes a JPEG in RGB and in grey, with the numbers the dictionary gives', async () => {
    const rgb = await pictures.candidate({ Width: 120, Height: 80 });
    expect(rgb).toMatchObject({ width: 120, height: 80, coding: 'jpeg', components: 3 });
    const grey = await pictures.candidate({ ColorSpace: 'DeviceGray' });
    expect(grey).toMatchObject({ coding: 'jpeg', components: 1 });
  });

  it('takes raw samples in a Flate stream, written as a name or as an array of one', async () => {
    expect(await pictures.candidate({ Filter: 'FlateDecode' })).toMatchObject({
      coding: 'raw',
      components: 3,
    });
    const { context } = await pictures.document;
    const one = await pictures.candidate({ Filter: context.obj(['FlateDecode']) });
    expect(one).toMatchObject({ coding: 'raw' });
    const jpeg = await pictures.candidate({ Filter: context.obj(['DCTDecode']) });
    expect(jpeg).toMatchObject({ coding: 'jpeg' });
  });

  it('takes a Flate picture with a predictor in its parameters, but not a JPEG with parameters', async () => {
    const parameters = { Predictor: 15, Columns: 64, Colors: 3, BitsPerComponent: 8 };
    expect(
      await pictures.candidate({ Filter: 'FlateDecode', DecodeParms: parameters }),
    ).toMatchObject({ coding: 'raw' });
    expect(await pictures.candidate({ DecodeParms: { ColorTransform: 0 } })).toBeUndefined();
  });

  it('knows the colour spaces that are red-green-blue or grey in a profile or calibrated', async () => {
    const { context } = await pictures.document;
    const profile = (count: number): PDFRef =>
      context.register(context.stream(new Uint8Array(4), { N: count }));
    const cases: [Entry, 1 | 3 | undefined][] = [
      [context.obj(['CalRGB', {}]), 3],
      [context.obj(['CalGray', {}]), 1],
      [context.obj(['ICCBased', profile(3)]), 3],
      [context.obj(['ICCBased', profile(1)]), 1],
      [context.obj(['ICCBased', profile(4)]), undefined],
      [context.obj(['ICCBased', profile(2)]), undefined],
      [context.obj(['ICCBased']), undefined],
      [context.obj(['ICCBased', 7]), undefined],
      [context.obj(['ICCBased', context.register(context.stream(new Uint8Array(4)))]), undefined],
      [context.obj(['Indexed', 'DeviceRGB', 255, 'x']), undefined],
      [context.obj(['Indexed', profile(3)]), undefined],
      [context.obj(['Pattern', profile(1)]), undefined],
      [context.obj(['Lab', {}]), undefined],
      [context.obj([]), undefined],
      [context.obj([7]), undefined],
      ['DeviceCMYK', undefined],
      ['Pattern', undefined],
      ['DeviceRGB', 3],
      ['DeviceGray', 1],
      [undefined, undefined],
      [12, undefined],
    ];
    for (const [index, [space, components]] of cases.entries()) {
      const found = await pictures.candidate({ ColorSpace: space });
      expect(found === undefined, `case ${String(index)}`).toBe(components === undefined);
      expect(found?.components, `case ${String(index)}`).toBe(components);
    }
  });
});

describe('maskTargets', () => {
  it('finds the streams that are the SMask or the Mask of a stream, and only those', async () => {
    const document = await PDFDocument.create();
    const { context } = document;
    const soft = context.register(context.stream('soft'));
    const hard = context.register(context.stream('hard'));
    const other = context.register(context.stream('other'));
    context.register(context.stream('a', { SMask: soft }));
    context.register(context.stream('b', { Mask: hard }));
    context.register(context.stream('c', { Other: other, SMaskInData: 1 }));
    expect([...maskTargets(context)]).toEqual([soft, hard]);
  });

  it('takes no colour key mask (an array), no mask written in place and no mask of a dictionary that is no stream', async () => {
    const document = await PDFDocument.create();
    const { context } = document;
    const direct = context.stream('direct');
    context.register(context.stream('a', { Mask: context.obj([0, 1]), SMask: direct }));
    const group = context.register(context.obj({ SMask: context.register(context.stream('x')) }));
    expect(group).toBeDefined();
    expect(maskTargets(context).size).toBe(0);
    expect(maskTargets((await PDFDocument.create()).context).size).toBe(0);
  });
});

describe('candidateOf: what is left alone', () => {
  const pictures = new Pictures();

  it('leaves out what is not a picture or not a stream the compressor can read', async () => {
    expect(await pictures.candidate({ Subtype: 'Form' })).toBeUndefined();
    expect(await pictures.candidate({ Subtype: undefined })).toBeUndefined();
    const { context } = await pictures.document;
    expect(
      candidateOf(context, context.nextRef(), context.obj({ Subtype: 'Image' })),
    ).toBeUndefined();
    expect(candidateOf(context, context.nextRef(), PDFNumber.of(3))).toBeUndefined();
    // A stream made in memory is not a raw stream.
    expect(candidateOf(context, context.nextRef(), context.flateStream('x'))).toBeUndefined();
  });

  it('leaves out a picture of a size that is missing, not whole, below the smallest or above the limits', async () => {
    expect(await pictures.candidate({ Width: undefined })).toBeUndefined();
    expect(await pictures.candidate({ Height: undefined })).toBeUndefined();
    expect(await pictures.candidate({ Width: 64.5 })).toBeUndefined();
    expect(await pictures.candidate({ Height: 'tall' })).toBeUndefined();
    expect(await pictures.candidate({ Width: MIN_SIDE, Height: MIN_SIDE })).toBeDefined();
    expect(await pictures.candidate({ Width: MIN_SIDE - 1 })).toBeUndefined();
    expect(await pictures.candidate({ Height: MIN_SIDE - 1 })).toBeUndefined();
    expect(await pictures.candidate({ Width: MAX_SIDE, Height: 64 })).toBeDefined();
    expect(await pictures.candidate({ Width: MAX_SIDE + 1, Height: 64 })).toBeUndefined();
    expect(await pictures.candidate({ Width: MAX_PIXELS / 5000, Height: 5000 })).toBeDefined();
    expect(await pictures.candidate({ Width: MAX_PIXELS / 5000, Height: 5001 })).toBeUndefined();
  });

  it('leaves out a stream below the size that is worth the work, and takes one of exactly that size', async () => {
    expect(await pictures.candidate({}, { size: MIN_STREAM_BYTES - 1 })).toBeUndefined();
    expect(await pictures.candidate({}, { size: MIN_STREAM_BYTES })).toBeDefined();
  });

  it('leaves out stencils, masks and soft masks with a matte, and takes a soft mask without one', async () => {
    const { context } = await pictures.document;
    expect(await pictures.candidate({ ImageMask: true })).toBeUndefined();
    expect(await pictures.candidate({ ImageMask: false })).toBeDefined();
    expect(await pictures.candidate({ ImageMask: 3 })).toBeDefined();
    expect(await pictures.candidate({ Mask: context.obj([0, 1]) })).toBeUndefined();
    expect(
      await pictures.candidate({ Mask: context.register(context.stream('x')) }),
    ).toBeUndefined();
    const plain = context.register(context.stream(new Uint8Array(4), { Subtype: 'Image' }));
    const matted = context.register(
      context.stream(new Uint8Array(4), { Subtype: 'Image', Matte: [0, 0, 0] }),
    );
    expect(await pictures.candidate({ SMask: plain })).toBeDefined();
    expect(await pictures.candidate({ SMask: matted })).toBeUndefined();
    expect(await pictures.candidate({ SMask: 5 })).toBeDefined();
  });

  it('leaves out a depth other than eight bits, or none', async () => {
    for (const depth of [1, 2, 4, 16, undefined, 'eight']) {
      expect(await pictures.candidate({ BitsPerComponent: depth }), String(depth)).toBeUndefined();
    }
  });

  it('leaves out a Decode array that is not the straight one for the number of components', async () => {
    const { context } = await pictures.document;
    expect(await pictures.candidate({ Decode: context.obj([0, 1, 0, 1, 0, 1]) })).toBeDefined();
    expect(
      await pictures.candidate({ ColorSpace: 'DeviceGray', Decode: context.obj([0, 1]) }),
    ).toBeDefined();
    for (const decode of [
      context.obj([1, 0, 1, 0, 1, 0]),
      context.obj([0, 1, 0, 1, 0, 2]),
      context.obj([0, 1, 0, 1, 1, 1]),
      context.obj([0, 1]),
      context.obj([0, 1, 0, 1, 0, 1, 0]),
      context.obj([0, 'x', 0, 1, 0, 1]),
      7,
    ]) {
      expect(await pictures.candidate({ Decode: decode })).toBeUndefined();
    }
    expect(
      await pictures.candidate({ ColorSpace: 'DeviceGray', Decode: context.obj([1, 0]) }),
    ).toBeUndefined();
  });

  it('leaves out every other coding: none, several, or one the compressor does not read', async () => {
    const { context } = await pictures.document;
    expect(await pictures.candidate({ Filter: undefined })).toBeUndefined();
    for (const filter of [
      'LZWDecode',
      'JPXDecode',
      'CCITTFaxDecode',
      'JBIG2Decode',
      'RunLengthDecode',
    ]) {
      expect(await pictures.candidate({ Filter: filter }), filter).toBeUndefined();
    }
    expect(
      await pictures.candidate({ Filter: context.obj(['ASCII85Decode', 'DCTDecode']) }),
    ).toBeUndefined();
    expect(
      await pictures.candidate({ Filter: context.obj(['FlateDecode', 'FlateDecode']) }),
    ).toBeUndefined();
    expect(await pictures.candidate({ Filter: context.obj([]) })).toBeUndefined();
    expect(await pictures.candidate({ Filter: context.obj([7]) })).toBeUndefined();
  });
});

/** Bytes that do not compress, so that a stream of them is as large as the picture (and large enough to be taken on). */
function noise(length: number, seed = 1): Uint8Array {
  const next = random(seed);
  return Uint8Array.from({ length }, () => whole(next, 0, 255));
}

/** The pixels `rawRaster` reads from a Flate picture whose stream inflates to `samples`; `extra` are more dictionary entries. */
async function read(
  width: number,
  height: number,
  components: 1 | 3,
  samples: Uint8Array,
  extra: Entries = {},
): Promise<Raster | undefined> {
  const pictures = new Pictures();
  const { context, ref, object } = await pictures.make(
    {
      Filter: 'FlateDecode',
      Width: width,
      Height: height,
      ColorSpace: components === 3 ? 'DeviceRGB' : 'DeviceGray',
      ...extra,
    },
    { body: new Uint8Array(deflateSync(samples)) },
  );
  const candidate = candidateOf(context, ref, object);
  if (candidate === undefined) {
    throw new Error('the test picture is not a candidate');
  }
  return rawRaster(candidate, context);
}

/** Whether a raster is `pixels` (`components` samples a pixel) with full opacity, checked in one pass. */
function shows(raster: Raster | undefined, pixels: Uint8Array, components: 1 | 3): boolean {
  if (raster?.data.length !== (pixels.length / components) * 4) {
    return false;
  }
  for (let at = 0; at < pixels.length / components; at += 1) {
    for (let channel = 0; channel < 3; channel += 1) {
      if (
        raster.data[at * 4 + channel] !== pixels[at * components + (components === 3 ? channel : 0)]
      ) {
        return false;
      }
    }
    if (raster.data[at * 4 + 3] !== 255) {
      return false;
    }
  }
  return true;
}

function pixel(raster: Raster | undefined, at: number): number[] {
  return Array.from(raster?.data.subarray(at * 4, at * 4 + 4) ?? []);
}

/** `pixels` as the rows of a PNG-predicted stream: every row starts with its filter byte, then the samples minus what the filter predicts. */
function pngRows(
  pixels: Uint8Array,
  width: number,
  height: number,
  components: number,
  kinds: readonly number[],
): Uint8Array {
  const row = width * components;
  const out = new Uint8Array(height * (row + 1));
  const sample = (x: number, y: number): number =>
    x < 0 || y < 0 ? 0 : (pixels[y * row + x] ?? 0);
  for (let y = 0; y < height; y += 1) {
    const kind = kinds[y % kinds.length] ?? 0;
    out[y * (row + 1)] = kind;
    for (let x = 0; x < row; x += 1) {
      const left = sample(x - components, y);
      const above = sample(x, y - 1);
      const upperLeft = sample(x - components, y - 1);
      const estimate = left + above - upperLeft;
      const toLeft = Math.abs(estimate - left);
      const toAbove = Math.abs(estimate - above);
      const toUpperLeft = Math.abs(estimate - upperLeft);
      const nearest =
        toLeft <= toAbove && toLeft <= toUpperLeft
          ? left
          : toAbove <= toUpperLeft
            ? above
            : upperLeft;
      const predicted = [0, left, above, (left + above) >> 1, nearest][kind] ?? 0;
      out[y * (row + 1) + 1 + x] = (sample(x, y) - predicted) & 255;
    }
  }
  return out;
}

describe('rawRaster', () => {
  it('reads red, green and blue samples into a picture with full opacity', async () => {
    const samples = noise(100 * 100 * 3);
    const raster = await read(100, 100, 3, samples);
    expect([raster?.width, raster?.height, raster?.data.length]).toEqual([100, 100, 100 * 100 * 4]);
    for (const at of [0, 1, 77, 100 * 100 - 1]) {
      expect(pixel(raster, at)).toEqual([
        samples[at * 3],
        samples[at * 3 + 1],
        samples[at * 3 + 2],
        255,
      ]);
    }
  });

  it('reads grey samples into equal red, green and blue', async () => {
    const samples = noise(200 * 200);
    const raster = await read(200, 200, 1, samples);
    for (const at of [0, 1, 500, 200 * 200 - 1]) {
      const value = samples[at];
      expect(pixel(raster, at)).toEqual([value, value, value, 255]);
    }
  });

  it('undoes each PNG filter of a stream with a predictor, in colour and in grey, rows of different filters mixed', async () => {
    for (const components of [3, 1] as const) {
      const width = components === 3 ? 100 : 200;
      const height = components === 3 ? 100 : 200;
      const pixels = noise(width * height * components, 2);
      for (const kinds of [[0], [1], [2], [3], [4], [0, 1, 2, 3, 4]]) {
        for (const predictor of [10, 15]) {
          const raster = await read(
            width,
            height,
            components,
            pngRows(pixels, width, height, components, kinds),
            {
              DecodeParms: {
                Predictor: predictor,
                Columns: width,
                Colors: components,
                BitsPerComponent: 8,
              },
            },
          );
          expect(shows(raster, pixels, components), `${String(kinds)} ${String(predictor)}`).toBe(
            true,
          );
        }
      }
    }
  });

  it('undoes the TIFF predictor, per component, from the second pixel of every row', async () => {
    const width = 100;
    const height = 100;
    const pixels = noise(width * height * 3, 3);
    const row = width * 3;
    const differences = Uint8Array.from(pixels, (value, at) =>
      at % row < 3 ? value : (value - (pixels[at - 3] ?? 0)) & 255,
    );
    const raster = await read(width, height, 3, differences, {
      DecodeParms: { Predictor: 2, Columns: width, Colors: 3, BitsPerComponent: 8 },
    });
    for (let at = 0; at < width * height; at += 1) {
      expect(pixel(raster, at).slice(0, 3)).toEqual(
        Array.from(pixels.subarray(at * 3, at * 3 + 3)),
      );
    }
  });

  it('reads the parameters from an array of one dictionary, and takes Predictor 1 for none', async () => {
    const width = 100;
    const pixels = noise(width * width * 3, 4);
    const { context } = await new Pictures().document;
    const inArray = await read(width, width, 3, pngRows(pixels, width, width, 3, [2]), {
      DecodeParms: context.obj([{ Predictor: 12, Columns: width, Colors: 3 }]),
    });
    expect(pixel(inArray, 5000).slice(0, 3)).toEqual(Array.from(pixels.subarray(15_000, 15_003)));
    const none = await read(width, width, 3, pixels, {
      DecodeParms: { Predictor: 1, Columns: 7, Colors: 9, BitsPerComponent: 4 },
    });
    expect(pixel(none, 5000).slice(0, 3)).toEqual(Array.from(pixels.subarray(15_000, 15_003)));
    const withoutKeys = await read(width, width, 3, pixels, { DecodeParms: {} });
    expect(withoutKeys).toBeDefined();
  });

  it('gives nothing for parameters that do not describe the picture, or a filter byte that is none of the five', async () => {
    const width = 100;
    const pixels = noise(width * width * 3, 5);
    const rows = pngRows(pixels, width, width, 3, [1]);
    const parameters = { Predictor: 15, Columns: width, Colors: 3, BitsPerComponent: 8 };
    expect(await read(width, width, 3, rows, { DecodeParms: parameters })).toBeDefined();
    for (const wrong of [
      { Columns: width - 1 },
      { Columns: undefined },
      { Colors: 1 },
      { Colors: undefined },
      { BitsPerComponent: 16 },
      { Predictor: 3 },
      { Predictor: 9 },
      { Predictor: 16 },
    ]) {
      const raster = await read(width, width, 3, rows, {
        DecodeParms: { ...parameters, ...wrong },
      });
      expect(raster, JSON.stringify(wrong)).toBeUndefined();
    }
    const broken = rows.slice();
    broken[0] = 5;
    expect(await read(width, width, 3, broken, { DecodeParms: parameters })).toBeUndefined();
    // Rows that are missing, and (for the TIFF predictor) a stream of the wrong length.
    expect(
      await read(width, width, 3, rows.subarray(0, rows.length - 1), { DecodeParms: parameters }),
    ).toBeUndefined();
    expect(
      await read(width, width, 3, pixels.subarray(1), {
        DecodeParms: { ...parameters, Predictor: 2 },
      }),
    ).toBeUndefined();
  });

  it('gives nothing for a stream that is one byte short or one byte long, and throws for one that does not inflate', async () => {
    const samples = noise(100 * 101 * 3);
    expect(await read(100, 100, 3, samples.subarray(0, 100 * 100 * 3 - 1))).toBeUndefined();
    expect(await read(100, 100, 3, samples.subarray(0, 100 * 100 * 3 + 1))).toBeUndefined();
    expect(await read(100, 100, 3, samples.subarray(0, 100 * 100 * 3))).toBeDefined();
    const pictures = new Pictures();
    const { context, ref, object } = await pictures.make(
      { Filter: 'FlateDecode' },
      { body: new Uint8Array(MIN_STREAM_BYTES).fill(7) },
    );
    const broken = candidateOf(context, ref, object);
    if (broken === undefined) {
      throw new Error('the test picture is not a candidate');
    }
    expect(() => rawRaster(broken, context)).toThrow();
  });
});
