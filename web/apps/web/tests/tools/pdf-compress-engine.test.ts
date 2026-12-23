import {
  decodePDFRawStream,
  PDFDocument,
  PDFName,
  PDFNumber,
  PDFRawStream,
  PDFStream,
  type PDFRef,
} from 'pdf-lib';
import { describe, expect, it, vi } from 'vitest';
import { resizeRaster } from '../../src/images/resample.ts';
import type { Raster } from '../../src/images/raster.ts';
import { MAX_TOTAL_INPUT_BYTES, MAX_TOTAL_PAGES } from '../../src/pdf/limits.ts';
import type { PictureCodec } from '../../src/tools/pdf-compress/codec.ts';
import {
  compressPdf,
  MIN_SHRUNK_SIDE,
  pageIssue,
  surveyPdf,
  targetSize,
} from '../../src/tools/pdf-compress/compress.ts';
import { PRESETS, type Preset } from '../../src/tools/pdf-compress/presets.ts';
import { psnr } from '../../src/tools/pdf-compress/quality.ts';
import { makeEncryptedPdf } from '../pdf-fixtures.ts';
import { iccProfile } from '../metadata-builders.ts';
import { item, random } from '../raster-helpers.ts';
import { nodeCodec } from '../pdf-compress-codec.ts';
import {
  flateImage,
  imagesOf,
  jpegOf,
  makeTextPdf,
  placeImage,
  scanPicture,
  type Pixels,
} from '../pdf-compress-fixtures.ts';

/** A preset that takes everything a picture can give: for tests of the mechanics, not of the numbers. */
const EAGER: Preset = { dpi: 100, quality: 60, minPsnr: 0, maxShare: 1 };

function photograph(side: number, seed: number): Pixels {
  return scanPicture({ width: side, height: side, seed, scale: 1, photograph: true });
}

interface Placed {
  /** The picture as a JPEG (default) or as Flate-coded samples. */
  readonly flate?: boolean;
  readonly side?: number;
  /** Width on the page, in points (and the height, unless `tall` is given). */
  readonly points?: number;
  readonly tall?: number;
  readonly seed?: number;
}

/** A one-page PDF with the pictures given, each on its own band of the page. */
async function pdfWith(
  pictures: readonly Placed[],
  prepare?: (document: PDFDocument, refs: PDFRef[]) => void,
): Promise<Uint8Array<ArrayBuffer>> {
  const document = await PDFDocument.create();
  document.addPage([600, 800]);
  const refs: PDFRef[] = [];
  for (const [index, picture] of pictures.entries()) {
    const pixels = photograph(picture.side ?? 300, picture.seed ?? index + 1);
    const ref =
      picture.flate === true
        ? flateImage(document, pixels)
        : (await document.embedJpg(jpegOf(pixels, 92))).ref;
    refs.push(ref);
    const points = picture.points ?? 108;
    placeImage(document, 0, `Im${String(index)}`, ref, {
      x: 10,
      y: 10 + index * 120,
      width: points,
      height: picture.tall ?? points,
    });
  }
  prepare?.(document, refs);
  return new Uint8Array(await document.save({ useObjectStreams: false }));
}

/** A codec whose saved picture has exactly `length` bytes, and whose decoder answers that picture with the pixels it was made of (so its PSNR is infinite). */
function sizedCodec(length: number): PictureCodec {
  let made: { bytes: Uint8Array<ArrayBuffer>; raster: Raster } | undefined;
  return {
    ...nodeCodec,
    decodeJpeg: (bytes) =>
      bytes === made?.bytes ? Promise.resolve(made.raster) : nodeCodec.decodeJpeg(bytes),
    encodeJpeg: (raster) => {
      made = { bytes: new Uint8Array(length), raster };
      return Promise.resolve(made.bytes);
    },
  };
}

describe('targetSize', () => {
  const preset: Preset = { dpi: 100, quality: 60, minPsnr: 0, maxShare: 1 };

  it('keeps the size of a picture whose placement is not known', () => {
    expect(targetSize(1000, 700, undefined, preset)).toEqual({ width: 1000, height: 700 });
  });

  it('shrinks to the resolution of the preset: inches times dpi, rounded', () => {
    // 360 x 180 points are 5 x 2.5 inches: 500 x 250 pixels at 100 dpi.
    expect(targetSize(1000, 500, { width: 360, height: 180 }, preset)).toEqual({
      width: 500,
      height: 250,
    });
    expect(targetSize(1000, 500, { width: 100, height: 100 }, preset)).toEqual({
      width: 139,
      height: 139,
    });
    expect(targetSize(1000, 500, { width: 101, height: 100 }, preset)).toEqual({
      width: 140,
      height: 139,
    });
  });

  it('leaves a picture alone that has up to 1.15 times the resolution, and shrinks it above', () => {
    // At 40 dpi the margin is 46 pixels over an inch (72 points): a product that is exact in floating point.
    const coarse: Preset = { ...preset, dpi: 40 };
    expect(targetSize(46, 46, { width: 72, height: 72 }, coarse)).toEqual({
      width: 46,
      height: 46,
    });
    expect(targetSize(47, 47, { width: 72, height: 72 }, coarse)).toEqual({
      width: 40,
      height: 40,
    });
    expect(targetSize(40, 40, { width: 72, height: 72 }, coarse)).toEqual({
      width: 40,
      height: 40,
    });
    expect(targetSize(116, 116, { width: 72, height: 72 }, preset)).toEqual({
      width: 100,
      height: 100,
    });
    expect(targetSize(114, 114, { width: 72, height: 72 }, preset)).toEqual({
      width: 114,
      height: 114,
    });
  });

  it('decides each side for itself', () => {
    expect(targetSize(1000, 100, { width: 72, height: 72 }, preset)).toEqual({
      width: 100,
      height: 100,
    });
    expect(targetSize(100, 1000, { width: 72, height: 72 }, preset)).toEqual({
      width: 100,
      height: 100,
    });
    expect(targetSize(1000, 90, { width: 72, height: 72 }, preset)).toEqual({
      width: 100,
      height: 90,
    });
  });

  it('never makes a side smaller than the minimum, nor larger than the picture, nor divides by zero', () => {
    expect(targetSize(5000, 5000, { width: 1, height: 1 }, preset)).toEqual({
      width: MIN_SHRUNK_SIDE,
      height: MIN_SHRUNK_SIDE,
    });
    expect(MIN_SHRUNK_SIDE).toBe(16);
    expect(targetSize(5000, 5000, { width: 0, height: 0 }, preset)).toEqual({
      width: 5000,
      height: 5000,
    });
    expect(targetSize(5000, 5000, { width: -5, height: 72 }, preset)).toEqual({
      width: 5000,
      height: 100,
    });
    expect(targetSize(20, 20, { width: 0.01, height: 0.01 }, preset)).toEqual({
      width: 16,
      height: 16,
    });
    expect(targetSize(10, 10, { width: 0.001, height: 0.001 }, preset)).toEqual({
      width: 10,
      height: 10,
    });
  });
});

describe('surveyPdf', () => {
  it('counts the pages and the pictures, and the ones it can read', async () => {
    const bytes = await pdfWith([{}, { flate: true }]);
    const output = await surveyPdf(new Blob([bytes]));
    expect(output).toMatchObject({ kind: 'inspect', ok: true });
    if (!output.ok) {
      return;
    }
    const sizes = await imagesOf(bytes);
    expect(output.survey).toEqual({
      pageCount: 1,
      pictures: 2,
      readable: 2,
      readableBytes: sizes.reduce((sum, image) => sum + image.bytes, 0),
      signed: false,
    });
  });

  it('does not count a picture it leaves alone as readable, and a file without pictures has none', async () => {
    const small = await pdfWith([{ side: 40, points: 40 }]);
    const output = await surveyPdf(new Blob([small]));
    expect(output).toMatchObject({
      ok: true,
      survey: { pictures: 1, readable: 0, readableBytes: 0 },
    });
    expect(await surveyPdf(new Blob([await makeTextPdf(1)]))).toMatchObject({
      ok: true,
      survey: { pictures: 0, readable: 0, readableBytes: 0 },
    });
  });

  it('says when the file is signed', async () => {
    const bytes = await pdfWith([{}], (document) => {
      document.catalog.set(
        PDFName.of('SigDict'),
        document.context.register(document.context.obj({ ByteRange: [0, 1, 2, 3] })),
      );
    });
    expect(await surveyPdf(new Blob([bytes]))).toMatchObject({
      ok: true,
      survey: { signed: true },
    });
  });

  it('reports why a file cannot be used: too large, empty, encrypted, broken', async () => {
    const huge = { size: MAX_TOTAL_INPUT_BYTES + 1 } as unknown as Blob;
    expect(await surveyPdf(huge)).toEqual({ kind: 'inspect', ok: false, issue: 'too-large' });
    const empty = await PDFDocument.create();
    expect(
      await surveyPdf(new Blob([new Uint8Array(await empty.save({ addDefaultPage: false }))])),
    ).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'empty',
    });
    expect(await surveyPdf(new Blob([await makeEncryptedPdf()]))).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'encrypted',
    });
    expect(await surveyPdf(new Blob(['not a pdf']))).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'broken',
    });
  });

  it('takes a file of exactly the largest size and refuses one byte more', async () => {
    const atLimit = {
      size: MAX_TOTAL_INPUT_BYTES,
      arrayBuffer: () => Promise.resolve(new ArrayBuffer(0)),
    } as unknown as Blob;
    expect(await surveyPdf(atLimit)).toMatchObject({ ok: false, issue: 'broken' });
  });
});

describe('compressPdf: refusals', () => {
  const codec = nodeCodec;

  it('refuses the files surveyPdf refuses, with the same reasons', async () => {
    const progress = vi.fn();
    const huge = { size: MAX_TOTAL_INPUT_BYTES + 1 } as unknown as Blob;
    expect(await compressPdf(huge, 'low', { codec }, progress)).toEqual({
      kind: 'compress',
      ok: false,
      issue: 'too-large',
    });
    const empty = new Blob([
      new Uint8Array(await (await PDFDocument.create()).save({ addDefaultPage: false })),
    ]);
    expect(await compressPdf(empty, 'low', { codec }, progress)).toEqual({
      kind: 'compress',
      ok: false,
      issue: 'empty',
    });
    const encrypted = new Blob([await makeEncryptedPdf()]);
    expect(await compressPdf(encrypted, 'low', { codec }, progress)).toEqual({
      kind: 'compress',
      ok: false,
      issue: 'encrypted',
    });
    expect(await compressPdf(new Blob(['no']), 'low', { codec }, progress)).toEqual({
      kind: 'compress',
      ok: false,
      issue: 'broken',
    });
    expect(progress).not.toHaveBeenCalled();
  });

  it('refuses a document of no page and one of more pages than the limit, and takes the numbers between', () => {
    expect(pageIssue(0)).toBe('empty');
    expect(pageIssue(1)).toBeUndefined();
    expect(pageIssue(MAX_TOTAL_PAGES)).toBeUndefined();
    expect(pageIssue(MAX_TOTAL_PAGES + 1)).toBe('too-large');
  });

  it('reports a memory failure of the browser as out of memory, not as a damaged file', async () => {
    const bytes = await pdfWith([{}]);
    const failing: PictureCodec = {
      ...nodeCodec,
      encodeJpeg: () => Promise.reject(new RangeError('Array buffer allocation failed')),
    };
    const output = await compressPdf(new Blob([bytes]), 'high', { codec: failing }, vi.fn());
    expect(output).toEqual({ kind: 'compress', ok: false, issue: 'out-of-memory' });
    const decoding: PictureCodec = {
      ...nodeCodec,
      decodeJpeg: () => Promise.reject(new RangeError('Invalid array length')),
    };
    expect(await compressPdf(new Blob([bytes]), 'high', { codec: decoding }, vi.fn())).toEqual({
      kind: 'compress',
      ok: false,
      issue: 'out-of-memory',
    });
  });

  it('leaves a picture the browser cannot decode as it is, and goes on with the next', async () => {
    const bytes = await pdfWith([{ seed: 1 }, { seed: 2 }]);
    let calls = 0;
    const flaky: PictureCodec = {
      ...nodeCodec,
      decodeJpeg: (picture) => {
        calls += 1;
        return calls === 1
          ? Promise.reject(new Error('cannot decode'))
          : nodeCodec.decodeJpeg(picture);
      },
    };
    const output = await compressPdf(new Blob([bytes]), EAGER, { codec: flaky }, vi.fn());
    expect(output).toMatchObject({
      ok: true,
      report: { pictures: 2, recompressed: 1, untouched: 1 },
    });
  });
});

describe('compressPdf: what becomes of a picture', () => {
  const codec = nodeCodec;

  it('replaces a JPEG that is drawn larger than the preset needs by a smaller one at the target size', async () => {
    const original = await pdfWith([{ side: 300, points: 108 }]);
    const output = await compressPdf(new Blob([original]), 'medium', { codec }, vi.fn());
    expect(output.ok).toBe(true);
    if (!output.ok) {
      return;
    }
    const [before] = await imagesOf(original);
    const [after] = await imagesOf(output.bytes);
    expect(before).toMatchObject({ filter: '/DCTDecode', width: 300, height: 300 });
    // 108 points are 1.5 inches: 225 pixels at 150 dpi.
    expect(after).toMatchObject({ filter: '/DCTDecode', width: 225, height: 225 });
    expect(after?.bytes).toBeLessThan((before?.bytes ?? 0) * 0.9);
    expect(output.report).toMatchObject({
      pageCount: 1,
      pictures: 1,
      recompressed: 1,
      kept: 0,
      untouched: 0,
      picturesBefore: before?.bytes,
      picturesAfter: after?.bytes,
      signed: false,
    });
    expect(output.report.worstPsnr).toBeGreaterThanOrEqual(PRESETS.medium.minPsnr);
    expect(output.bytes.length).toBeLessThan(original.length);
  });

  it('turns a Flate-coded picture into a JPEG, with the colour space and depth of the new stream', async () => {
    const original = await pdfWith([{ flate: true, side: 300, points: 108 }]);
    const output = await compressPdf(new Blob([original]), 'high', { codec }, vi.fn());
    expect(output.ok).toBe(true);
    if (!output.ok) {
      return;
    }
    const document = await PDFDocument.load(output.bytes);
    const found = document.context
      .enumerateIndirectObjects()
      .map(([, object]) => object)
      .filter(
        (object): object is PDFRawStream =>
          object instanceof PDFRawStream &&
          object.dict.get(PDFName.of('Subtype')) === PDFName.of('Image'),
      );
    expect(found).toHaveLength(1);
    const { dict } = item(found, 0);
    expect(dict.get(PDFName.of('Filter'))).toBe(PDFName.of('DCTDecode'));
    expect(dict.get(PDFName.of('ColorSpace'))).toBe(PDFName.of('DeviceRGB'));
    expect(dict.get(PDFName.of('BitsPerComponent'))).toEqual(PDFNumber.of(8));
    expect(dict.get(PDFName.of('Width'))).toEqual(PDFNumber.of(150));
    expect(dict.get(PDFName.of('Height'))).toEqual(PDFNumber.of(150));
    expect(dict.has(PDFName.of('DecodeParms'))).toBe(false);
    // The bytes are a JPEG of that size.
    const decoded = await nodeCodec.decodeJpeg(Uint8Array.from(found[0]?.getContents() ?? []));
    expect([decoded.width, decoded.height]).toEqual([150, 150]);
  });

  it('keeps every other entry of the picture dictionary and drops those that described the old coding', async () => {
    const original = await pdfWith([{ flate: true }], (document, [ref]) => {
      const { context } = document;
      const stream = context.lookup(ref, PDFStream);
      const mask = context.register(
        context.stream(new Uint8Array(4), {
          Type: 'XObject',
          Subtype: 'Image',
          Width: 1,
          Height: 1,
          ColorSpace: 'DeviceGray',
          BitsPerComponent: 8,
        }),
      );
      stream.dict.set(PDFName.of('SMask'), mask);
      stream.dict.set(PDFName.of('Interpolate'), context.obj(true));
      stream.dict.set(PDFName.of('Name'), PDFName.of('Im0'));
      stream.dict.set(PDFName.of('Decode'), context.obj([0, 1, 0, 1, 0, 1]));
    });
    const output = await compressPdf(new Blob([original]), 'high', { codec }, vi.fn());
    expect(output.ok).toBe(true);
    if (!output.ok) {
      return;
    }
    const document = await PDFDocument.load(output.bytes);
    const picture = document.context
      .enumerateIndirectObjects()
      .map(([, object]) => object)
      .find(
        (object): object is PDFRawStream =>
          object instanceof PDFRawStream &&
          object.dict.get(PDFName.of('Filter')) === PDFName.of('DCTDecode'),
      );
    const keys = (picture?.dict.keys() ?? []).map((key) => key.decodeText()).sort();
    expect(keys).toEqual(
      [
        'BitsPerComponent',
        'ColorSpace',
        'Filter',
        'Height',
        'Interpolate',
        'Length',
        'Name',
        'SMask',
        'Subtype',
        'Type',
        'Width',
      ].sort(),
    );
  });

  it('keeps a picture when the saved one would not be at most 90 percent of it', async () => {
    const original = await pdfWith([{}]);
    const [before] = await imagesOf(original);
    // A JPEG as large as the old one.
    const output = await compressPdf(
      new Blob([original]),
      { ...EAGER, maxShare: 0.9 },
      { codec: sizedCodec(before?.bytes ?? 0) },
      vi.fn(),
    );
    expect(output).toMatchObject({ ok: true, report: { recompressed: 0, kept: 1, untouched: 0 } });
    expect((await imagesOf(output.ok ? output.bytes : new Uint8Array()))[0]?.bytes).toBe(
      before?.bytes,
    );
  });

  it('takes a picture of exactly the share the preset allows and refuses one byte more', async () => {
    const original = await pdfWith([{}]);
    const [before] = await imagesOf(original);
    const size = before?.bytes ?? 0;
    const outcome = async (length: number, maxShare: number): Promise<string> => {
      const preset: Preset = { dpi: 100, quality: 60, minPsnr: 0, maxShare };
      const output = await compressPdf(
        new Blob([original]),
        preset,
        { codec: sizedCodec(length) },
        vi.fn(),
      );
      return output.ok
        ? `${String(output.report.recompressed)}/${String(output.report.kept)}`
        : 'failed';
    };
    expect(await outcome(size, 1)).toBe('1/0');
    expect(await outcome(size + 1, 1)).toBe('0/1');
    const half = Math.floor(size / 2);
    expect(await outcome(half, 0.5)).toBe('1/0');
    expect(await outcome(half + 1, 0.5)).toBe('0/1');
  });

  it('keeps a picture whose saved version is below the PSNR floor of the preset, and takes it at the floor', async () => {
    const original = await pdfWith([{ points: 216, side: 300 }]);
    const probe = await compressPdf(new Blob([original]), EAGER, { codec: nodeCodec }, vi.fn());
    const worst = probe.ok ? probe.report.worstPsnr : Number.NaN;
    expect(Number.isFinite(worst)).toBe(true);
    const at = await compressPdf(
      new Blob([original]),
      { ...EAGER, minPsnr: worst },
      { codec: nodeCodec },
      vi.fn(),
    );
    expect(at).toMatchObject({ ok: true, report: { recompressed: 1, kept: 0 } });
    const above = await compressPdf(
      new Blob([original]),
      { ...EAGER, minPsnr: worst + 0.001 },
      { codec: nodeCodec },
      vi.fn(),
    );
    expect(above).toMatchObject({ ok: true, report: { recompressed: 0, kept: 1 } });
  });

  it('keeps a picture whose saved version cannot be compared (a decoder that answers another size)', async () => {
    const original = await pdfWith([{}]);
    let decodes = 0;
    const odd: PictureCodec = {
      ...nodeCodec,
      decodeJpeg: async (bytes) => {
        decodes += 1;
        const raster = await nodeCodec.decodeJpeg(bytes);
        return decodes === 1 ? raster : { ...raster, width: raster.width - 1 };
      },
    };
    const output = await compressPdf(new Blob([original]), EAGER, { codec: odd }, vi.fn());
    expect(output).toMatchObject({ ok: true, report: { recompressed: 0, kept: 1 } });
  });

  it('leaves a picture alone whose pixels are not the size its dictionary states', async () => {
    const original = await pdfWith([{ side: 300 }]);
    const wrong: PictureCodec = {
      ...nodeCodec,
      decodeJpeg: async (bytes) => {
        const raster = await nodeCodec.decodeJpeg(bytes);
        return { ...raster, height: raster.height - 1 };
      },
    };
    const output = await compressPdf(new Blob([original]), EAGER, { codec: wrong }, vi.fn());
    expect(output).toMatchObject({ ok: true, report: { recompressed: 0, kept: 0, untouched: 1 } });
    const narrow: PictureCodec = {
      ...nodeCodec,
      decodeJpeg: async (bytes) => {
        const raster = await nodeCodec.decodeJpeg(bytes);
        return { ...raster, width: raster.width - 1 };
      },
    };
    expect(
      await compressPdf(new Blob([original]), EAGER, { codec: narrow }, vi.fn()),
    ).toMatchObject({ report: { untouched: 1 } });
  });

  it('leaves the pictures it does not read byte for byte as they were', async () => {
    const original = await pdfWith([{ side: 40, points: 40 }, {}]);
    const before = await imagesOf(original);
    const output = await compressPdf(new Blob([original]), 'high', { codec }, vi.fn());
    expect(output).toMatchObject({
      ok: true,
      report: { pictures: 2, recompressed: 1, untouched: 1 },
    });
    const after = await imagesOf(output.ok ? output.bytes : new Uint8Array());
    const small = (list: readonly { width: number }[]): number | undefined =>
      list.find((image) => image.width === 40)?.width;
    expect(small(after)).toBe(small(before));
    expect(after.find((image) => image.width === 40)?.bytes).toBe(
      before.find((image) => image.width === 40)?.bytes,
    );
  });
});

describe('compressPdf: sizes on the page', () => {
  it('re-encodes a picture at its own size when it is drawn where the reader does not follow', async () => {
    const original = await pdfWith([{ side: 300, points: 108 }], (document, [ref]) => {
      const { context } = document;
      const annot = context.register(
        context.obj({
          Type: 'Annot',
          Subtype: 'Stamp',
          Rect: [0, 0, 10, 10],
          AP: { N: ref },
        }),
      );
      document.getPage(0).node.set(PDFName.of('Annots'), context.obj([annot]));
    });
    const output = await compressPdf(new Blob([original]), 'high', { codec: nodeCodec }, vi.fn());
    expect(output.ok).toBe(true);
    const [after] = await imagesOf(output.ok ? output.bytes : new Uint8Array());
    expect([after?.width, after?.height]).toEqual([300, 300]);
  });

  it('shrinks a picture to the largest size it is drawn at on any page', async () => {
    const original = await pdfWith([{ side: 300, points: 54 }], (document, refs) => {
      document.addPage([600, 800]);
      placeImage(document, 1, 'Again', item(refs, 0), { x: 0, y: 0, width: 108, height: 108 });
    });
    const output = await compressPdf(new Blob([original]), 'high', { codec: nodeCodec }, vi.fn());
    const [after] = await imagesOf(output.ok ? output.bytes : new Uint8Array());
    // The larger drawing (108 points, 1.5 inches) needs 150 pixels at 100 dpi.
    expect([after?.width, after?.height]).toEqual([150, 150]);
  });

  it('does not enlarge: a picture with fewer pixels than the preset has dpi is only saved again', async () => {
    // 300 pixels over 2 inches are 150 dpi; the preset asks for 200.
    const original = await pdfWith([{ side: 300, points: 144 }]);
    const output = await compressPdf(
      new Blob([original]),
      { ...EAGER, dpi: 200 },
      { codec: nodeCodec },
      vi.fn(),
    );
    expect(output).toMatchObject({ ok: true, report: { recompressed: 1 } });
    const [after] = await imagesOf(output.ok ? output.bytes : new Uint8Array());
    expect([after?.width, after?.height]).toEqual([300, 300]);
  });
});

describe('compressPdf: what the file holds besides the pictures', () => {
  const codec = nodeCodec;

  it('does not count a picture that nothing reaches, and leaves it out of the copy', async () => {
    const original = await pdfWith([{}], (document) => {
      const { context } = document;
      context.register(
        context.stream(jpegOf(photograph(300, 99), 92), {
          Type: 'XObject',
          Subtype: 'Image',
          Width: 300,
          Height: 300,
          ColorSpace: 'DeviceRGB',
          BitsPerComponent: 8,
          Filter: 'DCTDecode',
        }),
      );
    });
    expect(await imagesOf(original)).toHaveLength(2);
    const output = await compressPdf(new Blob([original]), 'medium', { codec }, vi.fn());
    expect(output).toMatchObject({ ok: true, report: { pictures: 1, recompressed: 1 } });
    expect(await imagesOf(output.ok ? output.bytes : new Uint8Array())).toHaveLength(1);
  });

  it('gives up shrinking, not saving again, when the page descriptions cannot be read', async () => {
    const original = await pdfWith([{ side: 300, points: 108 }], (document) => {
      const { context } = document;
      document
        .getPage(0)
        .node.set(
          PDFName.of('Contents'),
          context.register(context.stream('q Q', { Filter: 'NoSuchDecode' })),
        );
    });
    const output = await compressPdf(new Blob([original]), 'high', { codec }, vi.fn());
    expect(output).toMatchObject({ ok: true, report: { recompressed: 1 } });
    const [after] = await imagesOf(output.ok ? output.bytes : new Uint8Array());
    expect([after?.width, after?.height]).toEqual([300, 300]);
  });

  it('decides the two sides of a picture apart: only the height is shrunk when only it is too fine', async () => {
    // 300 pixels over 300 points are 72 dpi across, and over 100 points 216 dpi down.
    const original = await pdfWith([{ side: 300, points: 300, tall: 100 }]);
    const output = await compressPdf(new Blob([original]), 'high', { codec }, vi.fn());
    const [after] = await imagesOf(output.ok ? output.bytes : new Uint8Array());
    expect([after?.width, after?.height]).toEqual([300, 139]);
    const other = await pdfWith([{ side: 300, points: 100, tall: 300 }]);
    const flipped = await compressPdf(new Blob([other]), 'high', { codec }, vi.fn());
    const [turned] = await imagesOf(flipped.ok ? flipped.bytes : new Uint8Array());
    expect([turned?.width, turned?.height]).toEqual([139, 300]);
  });

  it('leaves a picture alone whose samples are not as many as its size says', async () => {
    const original = await pdfWith([], (document) => {
      const { context } = document;
      const next = random(5);
      const samples = Uint8Array.from({ length: 100 * 100 * 3 }, () => Math.floor(next() * 256));
      const ref = context.register(
        context.flateStream(samples, {
          Type: 'XObject',
          Subtype: 'Image',
          Width: 100,
          Height: 101,
          ColorSpace: 'DeviceRGB',
          BitsPerComponent: 8,
        }),
      );
      placeImage(document, 0, 'Odd', ref, { x: 0, y: 0, width: 50, height: 50 });
    });
    const output = await compressPdf(new Blob([original]), EAGER, { codec }, vi.fn());
    expect(output).toMatchObject({
      ok: true,
      report: { pictures: 1, recompressed: 0, kept: 0, untouched: 1 },
    });
  });

  it('leaves a picture alone whose stream does not inflate', async () => {
    const original = await pdfWith([], (document) => {
      const { context } = document;
      const ref = context.register(
        PDFRawStream.of(
          context.obj({
            Type: 'XObject',
            Subtype: 'Image',
            Width: 100,
            Height: 100,
            ColorSpace: 'DeviceRGB',
            BitsPerComponent: 8,
            Filter: 'FlateDecode',
          }),
          new Uint8Array(20_000).fill(7),
        ),
      );
      placeImage(document, 0, 'Bad', ref, { x: 0, y: 0, width: 50, height: 50 });
    });
    const output = await compressPdf(new Blob([original]), EAGER, { codec }, vi.fn());
    expect(output).toMatchObject({ ok: true, report: { pictures: 1, untouched: 1 } });
  });

  it('keeps the one colour profile two replaced pictures share, once', async () => {
    const profileBytes = iccProfile();
    const profileSize = profileBytes.length;
    const original = await pdfWith(
      [{ flate: true }, { flate: true, seed: 8 }],
      (document, refs) => {
        const { context } = document;
        const profile = context.register(
          context.stream(profileBytes, { N: 3, Alternate: 'DeviceRGB' }),
        );
        for (const ref of refs) {
          context
            .lookup(ref, PDFStream)
            .dict.set(PDFName.of('ColorSpace'), context.obj([PDFName.of('ICCBased'), profile]));
        }
      },
    );
    const profiles = (bytes: Uint8Array): Promise<number> =>
      PDFDocument.load(bytes).then(
        (document) =>
          document.context
            .enumerateIndirectObjects()
            .filter(
              ([, object]) =>
                object instanceof PDFRawStream && object.getContentsSize() === profileSize,
            ).length,
      );
    expect(await profiles(original)).toBe(1);
    const output = await compressPdf(new Blob([original]), 'medium', { codec }, vi.fn());
    expect(output).toMatchObject({ ok: true, report: { recompressed: 2 } });
    expect(await profiles(output.ok ? output.bytes : new Uint8Array())).toBe(1);
  });

  it('packs the objects into object streams', async () => {
    const output = await compressPdf(new Blob([await makeTextPdf(2)]), 'low', { codec }, vi.fn());
    expect(output.ok).toBe(true);
    expect(Buffer.from(output.ok ? output.bytes : new Uint8Array()).toString('latin1')).toContain(
      '/ObjStm',
    );
  });
});

describe('compressPdf: masks', () => {
  const codec = nodeCodec;

  /** A picture with a soft mask big enough to be taken on by itself: 8-bit grey samples in a Flate stream. */
  async function withSoftMask(): Promise<{ bytes: Uint8Array<ArrayBuffer>; mask: Uint8Array }> {
    const next = random(9);
    const mask = Uint8Array.from({ length: 200 * 200 }, () => Math.floor(next() * 256));
    const bytes = await pdfWith([{ flate: true }], (document, refs) => {
      const { context } = document;
      const target = context.register(
        context.flateStream(mask, {
          Type: 'XObject',
          Subtype: 'Image',
          Width: 200,
          Height: 200,
          ColorSpace: 'DeviceGray',
          BitsPerComponent: 8,
        }),
      );
      context.lookup(item(refs, 0), PDFStream).dict.set(PDFName.of('SMask'), target);
    });
    return { bytes, mask };
  }

  it('leaves the soft mask of a picture as it is: 8-bit grey, the same samples, and counts it as untouched', async () => {
    const { bytes, mask } = await withSoftMask();
    const survey = await surveyPdf(new Blob([bytes]));
    expect(survey).toMatchObject({ ok: true, survey: { pictures: 2, readable: 1 } });
    const output = await compressPdf(new Blob([bytes]), 'medium', { codec }, vi.fn());
    expect(output).toMatchObject({
      ok: true,
      report: { pictures: 2, recompressed: 1, kept: 0, untouched: 1 },
    });
    if (!output.ok) {
      return;
    }
    const document = await PDFDocument.load(output.bytes);
    const masks = document.context
      .enumerateIndirectObjects()
      .flatMap(([, object]) =>
        object instanceof PDFRawStream &&
        object.dict.get(PDFName.of('ColorSpace')) === PDFName.of('DeviceGray')
          ? [object]
          : [],
      );
    expect(masks).toHaveLength(1);
    expect(masks[0]?.dict.get(PDFName.of('Filter'))).toBe(PDFName.of('FlateDecode'));
    expect(Uint8Array.from(decodePDFRawStream(item(masks, 0)).decode())).toEqual(mask);
  });
});

describe('compressPdf: progress and the rest of the file', () => {
  it('tells the progress before every picture and at the end, and the report counts them', async () => {
    const original = await pdfWith([{ seed: 1 }, { seed: 2 }, { seed: 3, side: 40, points: 40 }]);
    const progress = vi.fn();
    const output = await compressPdf(new Blob([original]), 'high', { codec: nodeCodec }, progress);
    expect(progress.mock.calls).toEqual([
      [0, 3],
      [1, 3],
      [3, 3],
    ]);
    expect(output).toMatchObject({ report: { pictures: 3, recompressed: 2, untouched: 1 } });
  });

  it('reports a file without pictures as done in one step, and still packs its objects', async () => {
    const original = await makeTextPdf(3);
    const progress = vi.fn();
    const output = await compressPdf(
      new Blob([original]),
      'medium',
      { codec: nodeCodec },
      progress,
    );
    expect(progress.mock.calls).toEqual([[1, 1]]);
    expect(output.ok).toBe(true);
    if (!output.ok) {
      return;
    }
    expect(output.report).toEqual({
      pageCount: 3,
      pictures: 0,
      recompressed: 0,
      kept: 0,
      untouched: 0,
      picturesBefore: 0,
      picturesAfter: 0,
      worstPsnr: Number.POSITIVE_INFINITY,
      signed: false,
    });
    expect(output.bytes.length).toBeLessThan(original.length);
    expect((await PDFDocument.load(output.bytes)).getPageCount()).toBe(3);
  });

  it('removes what nothing reaches, and says the file was signed', async () => {
    const original = await pdfWith([{}], (document) => {
      document.context.register(document.context.stream(new Uint8Array(20_000).fill(7)));
      document.catalog.set(
        PDFName.of('SigDict'),
        document.context.register(document.context.obj({ ByteRange: [0, 1, 2, 3] })),
      );
    });
    const output = await compressPdf(new Blob([original]), 'low', { codec: nodeCodec }, vi.fn());
    expect(output.ok).toBe(true);
    if (!output.ok) {
      return;
    }
    expect(output.report.signed).toBe(true);
    const after = await PDFDocument.load(output.bytes);
    const streams = after.context
      .enumerateIndirectObjects()
      .filter(
        ([, object]) => object instanceof PDFRawStream && object.getContentsSize() === 20_000,
      );
    expect(streams).toHaveLength(0);
  });

  it('keeps the pages, their sizes and the text as they were', async () => {
    const original = await makeTextPdf(2);
    const output = await compressPdf(new Blob([original]), 'high', { codec: nodeCodec }, vi.fn());
    expect(output.ok).toBe(true);
    if (!output.ok) {
      return;
    }
    const before = await PDFDocument.load(original);
    const after = await PDFDocument.load(output.bytes);
    expect(after.getPages().map((page) => page.getSize())).toEqual(
      before.getPages().map((page) => page.getSize()),
    );
    expect(after.getPage(0).node.Annots()?.size()).toBe(1);
  });

  it('takes a preset given as a value as well as by name', async () => {
    const original = await pdfWith([{ side: 300, points: 108 }]);
    const byName = await compressPdf(new Blob([original]), 'high', { codec: nodeCodec }, vi.fn());
    const byValue = await compressPdf(
      new Blob([original]),
      PRESETS.high,
      { codec: nodeCodec },
      vi.fn(),
    );
    expect(byName.ok && byValue.ok ? byValue.bytes : undefined).toEqual(
      byName.ok ? byName.bytes : null,
    );
  });
});

describe('compressPdf: quality of what it writes', () => {
  it('writes a picture that is the resized original within the PSNR floor of the preset, checked apart from the report', async () => {
    for (const id of ['low', 'medium', 'high'] as const) {
      const pixels = photograph(300, 4);
      const jpeg = jpegOf(pixels, 92);
      const document = await PDFDocument.create();
      document.addPage([600, 800]);
      const image = await document.embedJpg(jpeg);
      placeImage(document, 0, 'Im', image.ref, { x: 0, y: 0, width: 72, height: 72 });
      const original = new Uint8Array(await document.save({ useObjectStreams: false }));
      const output = await compressPdf(new Blob([original]), id, { codec: nodeCodec }, vi.fn());
      expect(output.ok).toBe(true);
      if (!output.ok) {
        return;
      }
      const reloaded = await PDFDocument.load(output.bytes);
      const stream = reloaded.context
        .enumerateIndirectObjects()
        .map(([, object]) => object)
        .find(
          (object): object is PDFRawStream =>
            object instanceof PDFRawStream &&
            object.dict.get(PDFName.of('Subtype')) === PDFName.of('Image'),
        );
      const written = await nodeCodec.decodeJpeg(Uint8Array.from(stream?.getContents() ?? []));
      const source = await nodeCodec.decodeJpeg(jpeg);
      const reference: Raster = resizeRaster(source, written.width, written.height);
      expect(psnr(reference, written), id).toBeGreaterThanOrEqual(PRESETS[id].minPsnr);
      expect(output.report.worstPsnr, id).toBeGreaterThanOrEqual(PRESETS[id].minPsnr);
    }
  });
});
