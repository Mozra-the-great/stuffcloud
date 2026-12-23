import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import { FormatUnsupportedError } from '../../src/images/codec.ts';
import { FORMAT_INFO } from '../../src/images/formats.ts';
import {
  HEADER_BYTES,
  ImageTooLargeError,
  MAX_FILE_BYTES,
  MAX_OUTPUT_BYTES,
  MAX_PIXELS,
  MAX_SIDE,
} from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import { crc32 } from '../../src/pdf/crc32.ts';
import { psnrOf, compareRasters } from '../../src/tools/image-convert/compare.ts';
import { describeChange } from '../../src/tools/image-convert/change.ts';
import {
  convertFile,
  inspectFile,
  targetFormat,
  type ConvertDeps,
} from '../../src/tools/image-convert/convert.ts';
import {
  CONVERT_FORMAT_INFO,
  CONVERT_FORMATS,
  DEFAULT_AVIF_QUALITY,
  DEFAULT_QUALITY,
  defaultQualityFor,
  sameConvertFormat,
} from '../../src/tools/image-convert/formats.ts';
import { convertIssueText, type FileIssue } from '../../src/tools/image-convert/issues.ts';
import {
  DIFFERENCE_GAIN,
  fitsAvif,
  fitsOptimiser,
  MAX_AVIF_PIXELS,
  MAX_OPTIMISE_PIXELS,
} from '../../src/tools/image-convert/limits.ts';
import { convertedName, ZIP_NAME } from '../../src/tools/image-convert/names.ts';
import type { ConvertOutput, ConvertSettings } from '../../src/tools/image-convert/types.ts';
import { bmp, gif, jpeg, jpegTurned, png, webp } from '../image-fixtures.ts';
import { avifFile, jpegWith, plainWebp, pngOf, pngWith, webpWith } from '../metadata-builders.ts';
import { isClean, readMetadata } from '../metadata-reader.ts';
import { decodePng } from '../png-decode.ts';
import { flat, numbered, pixelAt, rasterOf, rows } from '../raster-helpers.ts';

const DIRT = { orientation: 6, gps: true, xmp: true, icc: true, text: true } as const;

const NOTHING = { author: false, copyright: false } as const;
const SETTINGS: ConvertSettings = {
  format: 'same',
  quality: 80,
  optimisePng: false,
  keep: NOTHING,
};

function blobOf(bytes: Uint8Array<ArrayBuffer>): Blob {
  return new Blob([bytes]);
}

function sizedBlob(size: number): Blob {
  return Object.defineProperty<Blob>(new Blob([]), 'size', { value: size });
}

/** Every dependency a recorder: decoding gives `raster`; the browser's PNG encoder writes the metadata an encoder might. */
function fakeDeps(raster: Raster): {
  deps: ConvertDeps;
  decode: ReturnType<typeof vi.fn>;
  encode: ReturnType<typeof vi.fn>;
  encodeAvif: ReturnType<typeof vi.fn>;
  optimisePng: Mock<ConvertDeps['optimisePng']>;
} {
  const decode = vi.fn((): Promise<Raster> => Promise.resolve(raster));
  const encode = vi.fn((shaped: Raster, format: string): Promise<Blob> => {
    const plain = pngOf(shaped);
    // What an encoder of a browser might write besides the pixels: EXIF, a profile, text, a time.
    const bytes =
      format === 'png'
        ? pngWith(plain, DIRT)
        : format === 'jpeg'
          ? jpegWith(jpeg({ width: shaped.width, height: shaped.height }), DIRT)
          : webpWith(plainWebp(), shaped.width, shaped.height, DIRT);
    return Promise.resolve(new Blob([bytes], { type: FORMAT_INFO[format as 'png'].mime }));
  });
  const encodeAvif = vi.fn((): Promise<Uint8Array<ArrayBuffer>> =>
    Promise.resolve(new Uint8Array([9, 9, 9])),
  );
  const optimisePng = vi.fn((png: Uint8Array): Promise<Uint8Array<ArrayBuffer>> =>
    Promise.resolve(new Uint8Array(png)),
  );
  return {
    deps: { decode, encode, encodeAvif, optimisePng },
    decode,
    encode,
    encodeAvif,
    optimisePng,
  };
}

async function bytesOf(output: ConvertOutput): Promise<Uint8Array<ArrayBuffer>> {
  if (!output.ok) {
    throw new Error(`conversion failed: ${output.issue}`);
  }
  return new Uint8Array(await output.blob.arrayBuffer());
}

beforeEach(() => {
  i18n.setLocale('en');
});

describe('formats', () => {
  it('lists what the tool saves, with the types and extensions of each', () => {
    expect(CONVERT_FORMATS).toEqual(['png', 'jpeg', 'webp', 'avif']);
    expect(CONVERT_FORMAT_INFO.png).toEqual(FORMAT_INFO.png);
    expect(CONVERT_FORMAT_INFO.jpeg).toEqual(FORMAT_INFO.jpeg);
    expect(CONVERT_FORMAT_INFO.webp).toEqual(FORMAT_INFO.webp);
    expect(CONVERT_FORMAT_INFO.avif).toEqual({
      mime: 'image/avif',
      extension: 'avif',
      lossy: true,
      alpha: true,
    });
  });

  it('keeps JPEG, WebP and AVIF as they are and gives PNG for the rest', () => {
    expect(sameConvertFormat('jpeg')).toBe('jpeg');
    expect(sameConvertFormat('webp')).toBe('webp');
    expect(sameConvertFormat('avif')).toBe('avif');
    expect(sameConvertFormat('png')).toBe('png');
    expect(sameConvertFormat('gif')).toBe('png');
    expect(sameConvertFormat('bmp')).toBe('png');
  });

  it('starts every lossy format at its own quality', () => {
    expect(DEFAULT_AVIF_QUALITY).toBe(60);
    expect(DEFAULT_QUALITY).toBe(80);
    expect(defaultQualityFor('avif')).toBe(60);
    expect(defaultQualityFor('jpeg')).toBe(80);
    expect(defaultQualityFor('webp')).toBe(80);
    expect(defaultQualityFor('png')).toBe(80);
    expect(defaultQualityFor('same')).toBe(80);
  });

  it('names the target of "same" by the picture, and any other choice as chosen', () => {
    expect(targetFormat(SETTINGS, 'gif')).toBe('png');
    expect(targetFormat(SETTINGS, 'avif')).toBe('avif');
    expect(targetFormat({ ...SETTINGS, format: 'webp' }, 'jpeg')).toBe('webp');
    expect(targetFormat({ ...SETTINGS, format: 'avif' }, 'png')).toBe('avif');
  });
});

describe('names', () => {
  it('says "compressed" when the format stays and "converted" when it changes', () => {
    expect(convertedName('photo.png', 'png', 'png')).toBe('photo_compressed.png');
    expect(convertedName('photo.jpg', 'jpeg', 'jpeg')).toBe('photo_compressed.jpg');
    expect(convertedName('photo.jpeg', 'jpeg', 'webp')).toBe('photo_converted.webp');
    expect(convertedName('photo.png', 'png', 'avif')).toBe('photo_converted.avif');
    expect(convertedName('photo.avif', 'avif', 'avif')).toBe('photo_compressed.avif');
    // A GIF or BMP saved as PNG is a conversion, never "compressed".
    expect(convertedName('anim.gif', 'gif', 'png')).toBe('anim_converted.png');
    expect(convertedName('scan.bmp', 'bmp', 'jpeg')).toBe('scan_converted.jpg');
    expect(convertedName('holiday.2024.webp', 'webp', 'webp')).toBe('holiday.2024_compressed.webp');
    expect(convertedName('no-extension', 'png', 'jpeg')).toBe('no-extension_converted.jpg');
    expect(convertedName('...', 'png', 'png')).toBe('document_compressed.png');
    expect(ZIP_NAME).toBe('images_converted.zip');
  });

  it('never gives a result the name of its original', () => {
    for (const from of ['png', 'jpeg', 'webp', 'avif', 'gif', 'bmp'] as const) {
      for (const to of CONVERT_FORMATS) {
        expect(convertedName(`x.${from}`, from, to)).not.toBe(`x.${from}`);
      }
    }
  });
});

describe('limits of the codecs', () => {
  it('let a picture reach the pixel limit and not pass it', () => {
    expect(fitsAvif(5000, 5000)).toBe(true);
    expect(fitsAvif(5000, 5001)).toBe(false);
    expect(fitsAvif(1, 1)).toBe(true);
    expect(fitsOptimiser(5000, 5000)).toBe(true);
    expect(fitsOptimiser(5000, 5001)).toBe(false);
    expect(MAX_AVIF_PIXELS).toBe(25_000_000);
    expect(MAX_OPTIMISE_PIXELS).toBe(25_000_000);
    expect(MAX_AVIF_PIXELS).toBeLessThan(MAX_PIXELS);
    expect(DIFFERENCE_GAIN).toBe(8);
  });
});

describe('describeChange', () => {
  it('says by how many whole percent a file got smaller or larger', () => {
    expect(describeChange(1000, 400)).toEqual({ kind: 'smaller', percent: 60 });
    expect(describeChange(1000, 1500)).toEqual({ kind: 'larger', percent: 50 });
    expect(describeChange(1000, 0)).toEqual({ kind: 'smaller', percent: 100 });
  });

  it('calls less than half a percent "the same", at the boundary on both sides', () => {
    expect(describeChange(1000, 1000)).toEqual({ kind: 'same' });
    expect(describeChange(1000, 1004)).toEqual({ kind: 'same' });
    expect(describeChange(1000, 996)).toEqual({ kind: 'same' });
    expect(describeChange(1000, 1005)).toEqual({ kind: 'larger', percent: 1 });
    expect(describeChange(1000, 995)).toEqual({ kind: 'smaller', percent: 1 });
  });

  it('has nothing to compare with when the original is empty', () => {
    expect(describeChange(0, 5)).toEqual({ kind: 'same' });
    expect(describeChange(-1, 5)).toEqual({ kind: 'same' });
  });
});

describe('issue texts', () => {
  const ALL: FileIssue[] = [
    'unsupported',
    'too-large',
    'too-many-pixels',
    'avif-too-large',
    'optimise-too-large',
    'out-of-memory',
    'format-unsupported',
    'failed',
    'results-too-large',
  ];

  it.each(['en', 'de'] as const)(
    'has a sentence with the file name for every issue (%s)',
    (locale) => {
      i18n.setLocale(locale);
      const seen = new Set<string>();
      for (const issue of ALL) {
        const text = convertIssueText(issue, 'cat.png');
        expect(text, issue).not.toMatch(/\{|\}|imgconv\./);
        seen.add(text);
      }
      // No two issues share a sentence.
      expect(seen.size).toBe(ALL.length);
    },
  );

  it('says what to do about a memory error and about a format the browser cannot save (English)', () => {
    i18n.setLocale('en');
    expect(convertIssueText('out-of-memory', 'a.png')).toBe(
      'The browser ran out of memory while working on a.png. Close other tabs, use smaller pictures or choose a lighter format.',
    );
    expect(convertIssueText('format-unsupported', 'a.png')).toBe(
      'This browser cannot save a.png in the chosen format. Choose another format.',
    );
  });

  it('names the file and the limit each issue is about (English)', () => {
    expect(convertIssueText('too-many-pixels', 'a.png')).toBe(
      'a.png has too many pixels: at most 50 megapixels and 16,384 pixels on a side.',
    );
    expect(convertIssueText('avif-too-large', 'a.png')).toContain(
      'a.png has more than 25 megapixels',
    );
    expect(convertIssueText('optimise-too-large', 'a.png')).toContain(
      'a.png has more than 25 megapixels',
    );
    expect(convertIssueText('too-large', 'a.png')).toBe('a.png is larger than 128MB.');
    expect(convertIssueText('results-too-large', 'a.png')).toContain(
      `the limit is ${String(MAX_OUTPUT_BYTES / 1024 / 1024 / 1024)}GB`,
    );
  });
});

describe('psnrOf', () => {
  it('is nothing for no error and 10 log10 (255^2 / error) otherwise', () => {
    expect(psnrOf(0)).toBeNull();
    expect(psnrOf(1)).toBeCloseTo(48.1308, 3);
    expect(psnrOf(255 * 255)).toBeCloseTo(0, 10);
    expect(psnrOf(100)).toBeCloseTo(28.1308, 3);
    expect(psnrOf(0.0001)).toBeGreaterThan(psnrOf(0.001) ?? 0);
  });
});

describe('compareRasters, the number', () => {
  it('counts the three colour channels as they show, and the opacity only through them', () => {
    const a = rasterOf(1, 1, () => [100, 50, 0, 255]);
    const b = rasterOf(1, 1, () => [80, 50, 10, 128]);
    const shown = (value: number, alpha: number): number => (value * alpha) / 255;
    const squares =
      (shown(100, 255) - shown(80, 128)) ** 2 +
      (shown(50, 255) - shown(50, 128)) ** 2 +
      (shown(0, 255) - shown(10, 128)) ** 2;
    expect(compareRasters(a, b, 1).psnr).toBeCloseTo(psnrOf(squares / 3) ?? NaN, 10);
  });
});

describe('compareRasters', () => {
  it('finds no difference in two equal pictures: a black difference and no PSNR', () => {
    const picture = numbered(8, 6);
    const comparison = compareRasters(picture, picture, 8);
    expect(comparison.psnr).toBeNull();
    expect(Array.from(comparison.difference.data)).toEqual(
      Array.from(flat(8, 6, [0, 0, 0, 255]).data),
    );
    expect(rows(comparison.original)).toEqual(rows(picture));
    expect(rows(comparison.result)).toEqual(rows(picture));
  });

  it('measures a difference of one level in every channel: the error, the PSNR and a grey that is DIFFERENCE_GAIN times it', () => {
    const a = flat(4, 4, [100, 100, 100, 255]);
    const b = flat(4, 4, [101, 101, 101, 255]);
    const comparison = compareRasters(a, b, 4);
    expect(comparison.psnr).toBeCloseTo(psnrOf(1) ?? 0, 6);
    expect(pixelAt(comparison.difference, 0, 0)).toEqual([8, 8, 8, 255]);
    expect(pixelAt(comparison.difference, 3, 3)).toEqual([8, 8, 8, 255]);
  });

  it('draws the largest difference of any channel, saturating at 255', () => {
    const a = flat(2, 2, [0, 0, 0, 255]);
    const b = flat(2, 2, [0, 40, 0, 255]);
    expect(pixelAt(compareRasters(a, b, 2).difference, 0, 0)).toEqual([255, 255, 255, 255]);
    const c = flat(2, 2, [0, 10, 0, 255]);
    expect(pixelAt(compareRasters(a, c, 2).difference, 0, 0)).toEqual([80, 80, 80, 255]);
    const d = flat(2, 2, [0, 31, 0, 255]);
    expect(pixelAt(compareRasters(a, d, 2).difference, 0, 0)).toEqual([248, 248, 248, 255]);
    const e = flat(2, 2, [0, 32, 0, 255]);
    expect(pixelAt(compareRasters(a, e, 2).difference, 0, 0)).toEqual([255, 255, 255, 255]);
  });

  it('shows where the pictures differ, and only there', () => {
    const a = flat(4, 4, [50, 50, 50, 255]);
    const b = rasterOf(4, 4, (x, y) =>
      x === 3 && y === 0 ? [90, 50, 50, 255] : [50, 50, 50, 255],
    );
    const { difference } = compareRasters(a, b, 4);
    expect(pixelAt(difference, 3, 0)).toEqual([255, 255, 255, 255]);
    expect(pixelAt(difference, 0, 0)).toEqual([0, 0, 0, 255]);
    expect(pixelAt(difference, 3, 3)).toEqual([0, 0, 0, 255]);
  });

  it('counts colour by its opacity: what lies under a transparent pixel is no difference, a change of opacity is', () => {
    const a = flat(2, 2, [200, 10, 10, 0]);
    const b = flat(2, 2, [0, 255, 0, 0]);
    expect(compareRasters(a, b, 2).psnr).toBeNull();
    expect(pixelAt(compareRasters(a, b, 2).difference, 0, 0)).toEqual([0, 0, 0, 255]);
    const c = flat(2, 2, [200, 10, 10, 255]);
    const comparison = compareRasters(a, c, 2);
    expect(comparison.psnr).not.toBeNull();
    expect(pixelAt(comparison.difference, 0, 0)).toEqual([255, 255, 255, 255]);
    // Opacity alone, with the same colour: the opacity difference is drawn.
    const black = flat(2, 2, [0, 0, 0, 255]);
    const clear = flat(2, 2, [0, 0, 0, 0]);
    expect(pixelAt(compareRasters(black, clear, 2).difference, 0, 0)).toEqual([255, 255, 255, 255]);
    // Half opacity: the shown colour is halved.
    const half = flat(2, 2, [200, 200, 200, 128]);
    const full = flat(2, 2, [200, 200, 200, 255]);
    expect(pixelAt(compareRasters(half, full, 2).difference, 0, 0)).toEqual([255, 255, 255, 255]);
  });

  it('makes the pictures as large as the page needs, never larger than they are, and cells of the mean', () => {
    const a = flat(8, 4, [0, 0, 0, 255]);
    const b = rasterOf(8, 4, (x) => (x < 4 ? [0, 0, 0, 255] : [16, 0, 0, 255]));
    const small = compareRasters(a, b, 4);
    expect([small.original.width, small.original.height]).toEqual([4, 2]);
    expect([small.result.width, small.result.height]).toEqual([4, 2]);
    expect([small.difference.width, small.difference.height]).toEqual([4, 2]);
    expect(pixelAt(small.difference, 1, 0)).toEqual([0, 0, 0, 255]);
    expect(pixelAt(small.difference, 2, 0)).toEqual([128, 128, 128, 255]);
    const large = compareRasters(a, b, 1000);
    expect([large.original.width, large.original.height]).toEqual([8, 4]);
  });

  it('averages the differences of the pixels a cell covers', () => {
    const a = flat(2, 1, [0, 0, 0, 255]);
    const b = rasterOf(2, 1, (x) => (x === 0 ? [0, 0, 0, 255] : [8, 0, 0, 255]));
    expect(pixelAt(compareRasters(a, b, 1).difference, 0, 0)).toEqual([32, 32, 32, 255]);
  });

  it('refuses two pictures of different sizes, in either direction', () => {
    expect(() => compareRasters(flat(2, 2, [0, 0, 0, 255]), flat(3, 2, [0, 0, 0, 255]), 2)).toThrow(
      RangeError,
    );
    expect(() => compareRasters(flat(2, 2, [0, 0, 0, 255]), flat(2, 3, [0, 0, 0, 255]), 2)).toThrow(
      'the two pictures differ in size',
    );
  });

  it('computes the PSNR over all three channels and all pixels', () => {
    // One pixel of four, one channel of three, off by 12: mean squared error 144 / 12 = 12.
    const a = flat(2, 2, [0, 0, 0, 255]);
    const b = rasterOf(2, 2, (x, y) => (x === 0 && y === 0 ? [12, 0, 0, 255] : [0, 0, 0, 255]));
    expect(compareRasters(a, b, 2).psnr).toBeCloseTo(psnrOf(12) ?? 0, 9);
  });
});

describe('inspectFile', () => {
  it('reports the format and the shown size of each kind of picture, AVIF included', async () => {
    const cases = [
      { file: png(40, 30), format: 'png', width: 40, height: 30 },
      { file: jpeg({ width: 64, height: 48 }), format: 'jpeg', width: 64, height: 48 },
      { file: gif(5, 6), format: 'gif', width: 5, height: 6 },
      { file: bmp(7, 8), format: 'bmp', width: 7, height: 8 },
      { file: webp('lossy', 9, 10), format: 'webp', width: 9, height: 10 },
      { file: avifFile({ width: 11, height: 12 }), format: 'avif', width: 11, height: 12 },
      {
        file: avifFile({ width: 11, height: 12, rotation: 1 }),
        format: 'avif',
        width: 12,
        height: 11,
      },
      { file: jpegTurned(64, 48, 6), format: 'jpeg', width: 48, height: 64 },
    ] as const;
    for (const { file, ...expected } of cases) {
      expect(await inspectFile({ kind: 'inspect', file: blobOf(file) })).toEqual({
        kind: 'inspect',
        ok: true,
        ...expected,
      });
    }
  });

  it('refuses what is not a picture, a file over the size limit, and a picture over the pixel limits', async () => {
    const fail = (issue: string): unknown => ({ kind: 'inspect', ok: false, issue });
    expect(await inspectFile({ kind: 'inspect', file: new Blob(['plain text']) })).toEqual(
      fail('unsupported'),
    );
    expect(await inspectFile({ kind: 'inspect', file: sizedBlob(MAX_FILE_BYTES + 1) })).toEqual(
      fail('too-large'),
    );
    expect(await inspectFile({ kind: 'inspect', file: sizedBlob(MAX_FILE_BYTES) })).toEqual(
      fail('unsupported'),
    );
    expect(await inspectFile({ kind: 'inspect', file: blobOf(png(MAX_SIDE + 1, 1)) })).toEqual(
      fail('too-many-pixels'),
    );
    expect(
      await inspectFile({
        kind: 'inspect',
        file: blobOf(avifFile({ width: MAX_SIDE + 1, height: 1 })),
      }),
    ).toEqual(fail('too-many-pixels'));
    expect(
      await inspectFile({ kind: 'inspect', file: blobOf(png(10_000, MAX_PIXELS / 10_000 + 1)) }),
    ).toEqual(fail('too-many-pixels'));
  });

  it('reads only the start of a file, and turns a failing read into an issue', async () => {
    const slice = vi.fn((_start: number, end: number) => new Blob([png(2, 2)]).slice(0, end));
    await inspectFile({ kind: 'inspect', file: Object.assign(new Blob([png(2, 2)]), { slice }) });
    expect(slice).toHaveBeenCalledWith(0, HEADER_BYTES);
    const file = Object.assign(new Blob(['x']), {
      slice: (): never => {
        throw new RangeError('Array buffer allocation failed');
      },
    });
    expect(await inspectFile({ kind: 'inspect', file })).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'out-of-memory',
    });
  });
});

describe('convertFile', () => {
  const picture = numbered(6, 4);
  const file = (): Blob => blobOf(png(6, 4));

  it('decodes, saves with the chosen format and quality, and reports the size and the checksum of what it saved', async () => {
    const { deps, decode, encode } = fakeDeps(picture);
    const progress = vi.fn();
    const output = await convertFile(
      {
        kind: 'convert',
        file: file(),
        settings: { ...SETTINGS, format: 'jpeg', quality: 63 },
        compare: null,
      },
      deps,
      { progress },
    );
    expect(decode).toHaveBeenCalledTimes(1);
    expect(encode).toHaveBeenCalledWith(picture, 'jpeg', 63);
    expect(output).toMatchObject({
      kind: 'convert',
      ok: true,
      format: 'jpeg',
      width: 6,
      height: 4,
    });
    const bytes = await bytesOf(output);
    // The encoder wrote metadata; what is saved is the picture alone.
    expect(bytes).toEqual(jpeg({ width: 6, height: 4 }));
    expect(readMetadata(bytes).found).toEqual([]);
    expect(output.ok && output.crc32).toBe(crc32(bytes));
    expect(output.ok && output.blob.type).toBe('image/jpeg');
    expect(output.ok && output.comparison).toBeUndefined();
    expect(progress.mock.calls).toEqual([
      [1, 3],
      [2, 3],
      [3, 3],
    ]);
  });

  it('saves WebP through the browser encoder and AVIF through the AVIF encoder, each with its quality', async () => {
    const { deps, encode, encodeAvif } = fakeDeps(picture);
    const webpOut = await convertFile(
      {
        kind: 'convert',
        file: file(),
        settings: { ...SETTINGS, format: 'webp', quality: 41 },
        compare: null,
      },
      deps,
      { progress: vi.fn() },
    );
    expect(encode).toHaveBeenCalledWith(picture, 'webp', 41);
    expect(webpOut.ok && webpOut.blob.type).toBe('image/webp');
    const avifOut = await convertFile(
      {
        kind: 'convert',
        file: file(),
        settings: { ...SETTINGS, format: 'avif', quality: 55 },
        compare: null,
      },
      deps,
      { progress: vi.fn() },
    );
    expect(encodeAvif).toHaveBeenCalledWith(picture, 55);
    expect(encode).toHaveBeenCalledTimes(1);
    expect(avifOut).toMatchObject({ ok: true, format: 'avif' });
    expect(avifOut.ok && avifOut.blob.type).toBe('image/avif');
    expect(Array.from(await bytesOf(avifOut))).toEqual([9, 9, 9]);
  });

  it('keeps the format of the picture for "same", AVIF input included', async () => {
    const { deps } = fakeDeps(picture);
    const cases = [
      [jpeg({ width: 6, height: 4 }), 'jpeg'],
      [webp('lossy', 6, 4), 'webp'],
      [avifFile({ width: 6, height: 4 }), 'avif'],
      [gif(6, 4), 'png'],
      [bmp(6, 4), 'png'],
      [png(6, 4), 'png'],
    ] as const;
    for (const [bytes, format] of cases) {
      const output = await convertFile(
        { kind: 'convert', file: blobOf(bytes), settings: SETTINGS, compare: null },
        deps,
        { progress: vi.fn() },
      );
      expect(output, format).toMatchObject({ ok: true, format });
    }
  });

  it('takes metadata with it: whatever the browser wrote into a PNG is not in the result', async () => {
    const { deps } = fakeDeps(picture);
    const output = await convertFile(
      { kind: 'convert', file: file(), settings: { ...SETTINGS, format: 'png' }, compare: null },
      deps,
      { progress: vi.fn() },
    );
    const bytes = await bytesOf(output);
    const report = readMetadata(bytes);
    expect(report.kind).toBe('png');
    expect(report.found).toEqual([]);
    expect(report.structure).toEqual(['IHDR', 'IDAT', 'IEND']);
    expect(rows(decodePng(bytes))).toEqual(rows(picture));
    // The proof is not vacuous: the encoder did write metadata, and the reader finds it.
    const written = new Uint8Array(await (await deps.encode(picture, 'png', 80)).arrayBuffer());
    expect(readMetadata(written).found).toEqual(
      expect.arrayContaining(['exif', 'gps', 'xmp', 'icc', 'text:Author', 'time']),
    );
  });

  it('hands the PNG to the optimiser when asked, and keeps what is smaller, stripped of metadata', async () => {
    const { deps, optimisePng } = fakeDeps(picture);
    const small = pngOf(flat(1, 1, [1, 2, 3, 255]));
    optimisePng.mockImplementation(() =>
      Promise.resolve(pngWith(small, { gps: true, text: true })),
    );
    // The optimised file (with its metadata) is smaller than the browser's file with all of it.
    const output = await convertFile(
      {
        kind: 'convert',
        file: file(),
        settings: { ...SETTINGS, format: 'png', optimisePng: true },
        compare: null,
      },
      deps,
      { progress: vi.fn() },
    );
    expect(optimisePng).toHaveBeenCalledTimes(1);
    const bytes = await bytesOf(output);
    expect(isClean(readMetadata(bytes))).toBe(true);
    expect(bytes).toEqual(small);
  });

  it('keeps the browser file when the optimiser did not make it smaller (equal size included)', async () => {
    const { deps, optimisePng } = fakeDeps(picture);
    const written = new Uint8Array(await (await deps.encode(picture, 'png', 80)).arrayBuffer());
    // The same size with other picture data (a byte inside `IDAT` flipped), and a larger file of another picture.
    const sameSize = new Uint8Array(written);
    const idat = Array.from(written).findIndex(
      (_, at) => String.fromCharCode(...written.subarray(at, at + 4)) === 'IDAT',
    );
    sameSize[idat + 4] = (sameSize[idat + 4] ?? 0) ^ 0xff;
    const larger = pngWith(pngOf(numbered(12, 9)), DIRT);
    expect(larger.length).toBeGreaterThan(written.length);
    expect(sameSize).not.toEqual(written);
    expect(sameSize.length).toBe(written.length);
    for (const answer of [sameSize, larger]) {
      optimisePng.mockImplementationOnce(() => Promise.resolve(new Uint8Array(answer)));
      const output = await convertFile(
        {
          kind: 'convert',
          file: file(),
          settings: { ...SETTINGS, format: 'png', optimisePng: true },
          compare: null,
        },
        deps,
        { progress: vi.fn() },
      );
      const bytes = await bytesOf(output);
      expect(bytes).toEqual(pngOf(picture));
      expect(isClean(readMetadata(bytes))).toBe(true);
    }
  });

  it('counts the pixels again after decoding: a file that looks small but decodes large is refused for AVIF and for the optimiser, before anything is encoded', async () => {
    const big: Raster = { width: 6000, height: 4500, data: new Uint8ClampedArray(4) };
    for (const [settings, issue] of [
      [{ ...SETTINGS, format: 'avif' }, 'avif-too-large'],
      [{ ...SETTINGS, format: 'png', optimisePng: true }, 'optimise-too-large'],
    ] as const) {
      const { deps, encode, encodeAvif, optimisePng } = fakeDeps(big);
      const output = await convertFile(
        { kind: 'convert', file: file(), settings, compare: null },
        deps,
        { progress: vi.fn() },
      );
      expect(output).toEqual({ kind: 'convert', ok: false, issue });
      expect(encode).not.toHaveBeenCalled();
      expect(encodeAvif).not.toHaveBeenCalled();
      expect(optimisePng).not.toHaveBeenCalled();
    }
    // The same size is no problem for the formats that need no WebAssembly, or with the optimiser off.
    for (const settings of [
      { ...SETTINGS, format: 'jpeg' },
      { ...SETTINGS, format: 'png', optimisePng: false },
    ] as const) {
      const { deps } = fakeDeps({ width: 5000, height: 4000, data: new Uint8ClampedArray(4) });
      const output = await convertFile(
        { kind: 'convert', file: file(), settings, compare: null },
        deps,
        { progress: vi.fn() },
      );
      expect(!output.ok && output.issue).not.toBe('avif-too-large');
    }
  });

  it('does not call the optimiser unless asked, and not for other formats', async () => {
    const { deps, optimisePng } = fakeDeps(picture);
    await convertFile(
      {
        kind: 'convert',
        file: file(),
        settings: { ...SETTINGS, format: 'png', optimisePng: false },
        compare: null,
      },
      deps,
      { progress: vi.fn() },
    );
    await convertFile(
      {
        kind: 'convert',
        file: file(),
        settings: { ...SETTINGS, format: 'jpeg', optimisePng: true },
        compare: null,
      },
      deps,
      { progress: vi.fn() },
    );
    await convertFile(
      {
        kind: 'convert',
        file: file(),
        settings: { ...SETTINGS, format: 'avif', optimisePng: true },
        compare: null,
      },
      deps,
      { progress: vi.fn() },
    );
    expect(optimisePng).not.toHaveBeenCalled();
  });

  it('compares the result with the picture when asked: reads it back and makes the pictures', async () => {
    const { deps, decode } = fakeDeps(picture);
    decode.mockResolvedValueOnce(picture).mockResolvedValueOnce(flat(6, 4, [0, 0, 0, 255]));
    const output = await convertFile(
      { kind: 'convert', file: file(), settings: { ...SETTINGS, format: 'jpeg' }, compare: 3 },
      deps,
      { progress: vi.fn() },
    );
    expect(decode).toHaveBeenCalledTimes(2);
    expect(decode.mock.calls[1]?.[0]).toBeInstanceOf(Blob);
    expect(output.ok && output.comparison?.original.width).toBe(3);
    expect(output.ok && output.comparison?.psnr).not.toBeNull();
  });

  it('is done without a comparison when the result cannot be read back', async () => {
    const { deps, decode } = fakeDeps(picture);
    decode.mockResolvedValueOnce(picture).mockRejectedValueOnce(new Error('cannot decode'));
    const output = await convertFile(
      { kind: 'convert', file: file(), settings: { ...SETTINGS, format: 'avif' }, compare: 3 },
      deps,
      { progress: vi.fn() },
    );
    expect(output).toMatchObject({ ok: true });
    expect(output.ok && output.comparison).toBeUndefined();
    // A result of another size is no comparison either.
    decode.mockResolvedValueOnce(picture).mockResolvedValueOnce(flat(2, 2, [0, 0, 0, 255]));
    const other = await convertFile(
      { kind: 'convert', file: file(), settings: { ...SETTINGS, format: 'avif' }, compare: 3 },
      deps,
      { progress: vi.fn() },
    );
    expect(other.ok && other.comparison).toBeUndefined();
  });

  it('refuses before decoding what the header already rules out', async () => {
    const { deps, decode } = fakeDeps(picture);
    const run = async (
      bytes: Uint8Array<ArrayBuffer>,
      settings: ConvertSettings,
    ): Promise<ConvertOutput> =>
      convertFile({ kind: 'convert', file: blobOf(bytes), settings, compare: null }, deps, {
        progress: vi.fn(),
      });
    expect(await run(new Uint8Array([1, 2, 3]), SETTINGS)).toEqual({
      kind: 'convert',
      ok: false,
      issue: 'unsupported',
    });
    expect(await run(png(MAX_SIDE + 1, 1), SETTINGS)).toEqual({
      kind: 'convert',
      ok: false,
      issue: 'too-many-pixels',
    });
    // AVIF output: 5000 x 5000 is the last that fits, 5000 x 5001 the first that does not.
    const avif = { ...SETTINGS, format: 'avif' } as const;
    expect(await run(png(5000, 5001), avif)).toEqual({
      kind: 'convert',
      ok: false,
      issue: 'avif-too-large',
    });
    expect(await run(png(5001, 5000), avif)).toEqual({
      kind: 'convert',
      ok: false,
      issue: 'avif-too-large',
    });
    // The optimiser: only for PNG output with the option on.
    const optimise = { ...SETTINGS, format: 'png', optimisePng: true } as const;
    expect(await run(png(5000, 5001), optimise)).toEqual({
      kind: 'convert',
      ok: false,
      issue: 'optimise-too-large',
    });
    expect(
      await run(jpeg({ width: 5000, height: 5001 }), {
        ...SETTINGS,
        format: 'same',
        optimisePng: true,
      }),
    ).toMatchObject({ ok: true });
    expect(decode).toHaveBeenCalledTimes(1);
    // A picture stored sideways is measured as it is shown (a turned 5001 x 5000 is 5000 x 5001).
    expect(await run(jpegTurned(5001, 5000, 6), avif)).toEqual({
      kind: 'convert',
      ok: false,
      issue: 'avif-too-large',
    });
  });

  it('lets the pictures at the limits through to the encoders', async () => {
    const { deps, encodeAvif, optimisePng } = fakeDeps(picture);
    const avif = await convertFile(
      {
        kind: 'convert',
        file: blobOf(png(5000, 5000)),
        settings: { ...SETTINGS, format: 'avif' },
        compare: null,
      },
      deps,
      { progress: vi.fn() },
    );
    expect(avif.ok).toBe(true);
    expect(encodeAvif).toHaveBeenCalledTimes(1);
    const optimised = await convertFile(
      {
        kind: 'convert',
        file: blobOf(png(5000, 5000)),
        settings: { ...SETTINGS, format: 'png', optimisePng: true },
        compare: null,
      },
      deps,
      { progress: vi.fn() },
    );
    expect(optimised.ok).toBe(true);
    expect(optimisePng).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['too many pixels', new ImageTooLargeError(), 'too-many-pixels'],
    ['a format the browser cannot save', new FormatUnsupportedError('webp'), 'format-unsupported'],
    ['a memory error', new RangeError('Array buffer allocation failed'), 'out-of-memory'],
    ['a WebAssembly abort', new WebAssembly.RuntimeError('Aborted(OOM)'), 'out-of-memory'],
    ['anything else', new Error('boom'), 'failed'],
    ['a thrown string', 'invalid PNG', 'failed'],
  ] as const)('reports %s of the decoder as %s', async (_name, failure, issue) => {
    const { deps, decode } = fakeDeps(picture);
    decode.mockRejectedValue(failure);
    expect(
      await convertFile(
        { kind: 'convert', file: file(), settings: SETTINGS, compare: null },
        deps,
        {
          progress: vi.fn(),
        },
      ),
    ).toEqual({ kind: 'convert', ok: false, issue });
  });

  it('reports a failing encoder, optimiser or AVIF encoder, and not a partial result', async () => {
    for (const [format, which] of [
      ['png', 'encode'],
      ['avif', 'encodeAvif'],
    ] as const) {
      const { deps, encode, encodeAvif } = fakeDeps(picture);
      (which === 'encode' ? encode : encodeAvif).mockRejectedValue(new Error('boom'));
      expect(
        await convertFile(
          { kind: 'convert', file: file(), settings: { ...SETTINGS, format }, compare: null },
          deps,
          {
            progress: vi.fn(),
          },
        ),
      ).toEqual({ kind: 'convert', ok: false, issue: 'failed' });
    }
    const { deps, optimisePng } = fakeDeps(picture);
    optimisePng.mockRejectedValue(new RangeError('Array buffer allocation failed'));
    expect(
      await convertFile(
        {
          kind: 'convert',
          file: file(),
          settings: { ...SETTINGS, format: 'png', optimisePng: true },
          compare: null,
        },
        deps,
        { progress: vi.fn() },
      ),
    ).toEqual({ kind: 'convert', ok: false, issue: 'out-of-memory' });
  });

  it('takes metadata out of every format the browser saves: PNG, JPEG and WebP, whatever the encoder wrote', async () => {
    const { deps } = fakeDeps(picture);
    const kinds = { png: 'png', jpeg: 'jpeg', webp: 'webp' } as const;
    for (const format of ['png', 'jpeg', 'webp'] as const) {
      const output = await convertFile(
        { kind: 'convert', file: file(), settings: { ...SETTINGS, format }, compare: null },
        deps,
        { progress: vi.fn() },
      );
      const bytes = await bytesOf(output);
      const report = readMetadata(bytes);
      expect(report.kind).toBe(kinds[format]);
      expect(report.found, format).toEqual([]);
      expect(output.ok && output.crc32).toBe(crc32(bytes));
      // The proof is not vacuous: the encoder did write all of it, and the reader finds it.
      const written = new Uint8Array(await (await deps.encode(picture, format, 80)).arrayBuffer());
      expect(readMetadata(written).found).toEqual(
        expect.arrayContaining(['exif', 'gps', 'xmp', 'icc']),
      );
    }
  });

  it.each([
    ['png', new Uint8Array([1, 2, 3])],
    ['jpeg', new Uint8Array([1, 2, 3])],
    ['webp', new Uint8Array([1, 2, 3])],
    ['jpeg', pngOf(flat(2, 2, [0, 0, 0, 255]))],
  ] as const)(
    'refuses a %s from the encoder that is no such file, as a failure',
    async (format, bytes) => {
      const { deps, encode } = fakeDeps(picture);
      encode.mockResolvedValue(new Blob([bytes]));
      expect(
        await convertFile(
          { kind: 'convert', file: file(), settings: { ...SETTINGS, format }, compare: null },
          deps,
          { progress: vi.fn() },
        ),
      ).toEqual({ kind: 'convert', ok: false, issue: 'failed' });
    },
  );
});
