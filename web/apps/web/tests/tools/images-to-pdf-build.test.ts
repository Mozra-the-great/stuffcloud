import {
  decodePDFRawStream,
  PDFArray,
  PDFDict,
  PDFDocument,
  PDFName,
  PDFRawStream,
  PDFRef,
  type PDFContext,
} from 'pdf-lib';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type * as LimitsModule from '../../src/tools/images-to-pdf/limits.ts';
import {
  buildPdf,
  checkImage,
  inspectImage,
  type BuildDeps,
} from '../../src/tools/images-to-pdf/build.ts';
import {
  imageMatrix,
  layoutImage,
  type LayoutOptions,
} from '../../src/tools/images-to-pdf/layout.ts';
import {
  fitsImageBytes,
  ImageTooLargeError,
  MAX_DECODED_PIXELS,
  MAX_DECODED_SIDE,
  MAX_TOTAL_DECODED_PIXELS,
  MAX_IMAGE_BYTES,
  MAX_IMAGES,
  MAX_JPEG_PIXELS,
} from '../../src/tools/images-to-pdf/limits.ts';
import type { DecodedImage } from '../../src/tools/images-to-pdf/types.ts';
import { bytes, gif, jpeg, jpegTurned, png, segment } from '../image-fixtures.ts';

/** The limits the tests may lower: a limit that is `undefined` keeps its real value. */
const limits = vi.hoisted((): { embedded?: number; pixels?: number; side?: number } => ({}));

vi.mock('../../src/tools/images-to-pdf/limits.ts', async (original) => {
  const real = await original<typeof LimitsModule>();
  const mocked = { ...real };
  for (const [name, key] of [
    ['MAX_EMBEDDED_BYTES', 'embedded'],
    ['MAX_DECODED_PIXELS', 'pixels'],
    ['MAX_DECODED_SIDE', 'side'],
  ] as const) {
    Object.defineProperty(mocked, name, {
      enumerable: true,
      get: (): number => limits[key] ?? real[name],
    });
  }
  return mocked;
});

afterEach(() => {
  delete limits.embedded;
  delete limits.pixels;
  delete limits.side;
});

const OPTIONS: LayoutOptions = { size: 'fit', orientation: 'auto', marginMm: 0, fitDpi: 72 };

function blob(file: Uint8Array<ArrayBuffer>): Blob {
  return new Blob([file]);
}

/** A file that claims `size` bytes and reads as `content`: the size checks need no real 256 MiB. */
function claimed(size: number, content: Uint8Array): Blob {
  return { size, arrayBuffer: () => Promise.resolve(content.slice().buffer) } as unknown as Blob;
}

function decoded(width: number, height: number, alpha = false): DecodedImage {
  const rgb = Uint8Array.from({ length: width * height * 3 }, (_, n) => n % 251);
  return {
    width,
    height,
    rgb,
    alpha: alpha ? Uint8Array.from({ length: width * height }, (_, n) => (n * 7) % 256) : undefined,
  };
}

function deps(
  image: DecodedImage = decoded(2, 2),
): BuildDeps & { decode: ReturnType<typeof vi.fn> } {
  return { decode: vi.fn<BuildDeps['decode']>().mockResolvedValue(image) };
}

const progress = (): void => undefined;

async function built(
  files: readonly Blob[],
  options: LayoutOptions = OPTIONS,
  using: BuildDeps = deps(),
): Promise<Uint8Array<ArrayBuffer>> {
  const output = await buildPdf({ kind: 'build', files, options }, using, progress);
  if (!output.ok) {
    throw new Error(`the build failed: ${output.issue}`);
  }
  return output.bytes;
}

function dictOf(context: PDFContext, value: unknown): PDFDict {
  const resolved = context.lookup(value as PDFRef);
  if (resolved instanceof PDFDict) {
    return resolved;
  }
  if (resolved instanceof PDFRawStream) {
    return resolved.dict;
  }
  throw new Error('not a dictionary');
}

interface PageFacts {
  readonly width: number;
  readonly height: number;
  /** The operators of the page, one string. */
  readonly ops: string;
  readonly image: PDFRawStream;
  readonly imageDict: PDFDict;
  readonly context: PDFContext;
}

async function pagesOf(bytes: Uint8Array): Promise<PageFacts[]> {
  const document = await PDFDocument.load(bytes);
  return document.getPages().map((page) => {
    const context = document.context;
    const found = context.lookup(page.node.Contents());
    const streams = (
      found instanceof PDFArray ? found.asArray().map((ref) => context.lookup(ref)) : [found]
    ) as PDFRawStream[];
    const ops = streams
      .map((stream) => new TextDecoder().decode(decodePDFRawStream(stream).decode()))
      .join('');
    const resources = dictOf(context, page.node.Resources());
    const xobjects = dictOf(context, resources.get(PDFName.of('XObject')));
    const [name] = /\/\S+(?= Do)/.exec(ops) ?? [];
    const image = context.lookup(xobjects.get(PDFName.of((name ?? '').slice(1)))) as PDFRawStream;
    return {
      width: page.getWidth(),
      height: page.getHeight(),
      ops,
      image,
      imageDict: image.dict,
      context,
    };
  });
}

async function firstPage(bytes: Uint8Array): Promise<PageFacts> {
  const [page] = await pagesOf(bytes);
  if (page === undefined) {
    throw new Error('the PDF has no page');
  }
  return page;
}

function numbers(ops: string): number[] {
  const [, line] = /([-\d. e]+) cm/.exec(ops) ?? [];
  return (line ?? '').trim().split(/\s+/).map(Number);
}

function entry(dict: PDFDict, key: string): string {
  return dict.get(PDFName.of(key))?.toString() ?? '(missing)';
}

describe('checkImage', () => {
  it('passes what the header says is usable', () => {
    expect(checkImage(png(10, 20))).toMatchObject({
      ok: true,
      info: { format: 'png', width: 10, height: 20 },
    });
  });

  it('refuses what is no image, with the issue `unsupported`', () => {
    expect(checkImage(new TextEncoder().encode('plain text, not a picture'))).toEqual({
      ok: false,
      issue: 'unsupported',
    });
  });

  it('allows a decoded image up to the pixel limit and refuses one more row', () => {
    expect(MAX_DECODED_PIXELS).toBe(36_000_000);
    expect(checkImage(png(6000, 6000)).ok).toBe(true);
    expect(checkImage(png(6000, 6001))).toEqual({ ok: false, issue: 'too-many-pixels' });
    expect(checkImage(png(6001, 6000))).toEqual({ ok: false, issue: 'too-many-pixels' });
  });

  it('allows a decoded image up to the side limit and refuses a longer side', () => {
    expect(MAX_DECODED_SIDE).toBe(16_384);
    expect(checkImage(png(16_384, 1)).ok).toBe(true);
    expect(checkImage(png(1, 16_384)).ok).toBe(true);
    expect(checkImage(png(16_385, 1))).toEqual({ ok: false, issue: 'too-many-pixels' });
    expect(checkImage(png(1, 16_385))).toEqual({ ok: false, issue: 'too-many-pixels' });
  });

  it('lets a JPEG have more pixels and a longer side: it is never decoded', () => {
    expect(MAX_JPEG_PIXELS).toBe(100_000_000);
    expect(checkImage(jpeg({ width: 10_000, height: 10_000 })).ok).toBe(true);
    expect(checkImage(jpeg({ width: 10_001, height: 10_000 }))).toEqual({
      ok: false,
      issue: 'too-many-pixels',
    });
    expect(checkImage(jpeg({ width: 20_000, height: 100 })).ok).toBe(true);
  });

  it('holds a CMYK JPEG to the limits of a decoded image, because the browser decodes it', () => {
    expect(checkImage(jpeg({ width: 6000, height: 6000, channels: 4 })).ok).toBe(true);
    expect(checkImage(jpeg({ width: 7000, height: 7000, channels: 4 }))).toEqual({
      ok: false,
      issue: 'too-many-pixels',
    });
    expect(checkImage(jpeg({ width: 7000, height: 7000, channels: 1 })).ok).toBe(true);
  });
});

describe('inspectImage', () => {
  it('reports the format and the size as the picture is shown', async () => {
    expect(await inspectImage(blob(png(30, 20)))).toEqual({
      kind: 'inspect',
      ok: true,
      format: 'png',
      width: 30,
      height: 20,
    });
    expect(await inspectImage(blob(jpegTurned(30, 20, 1)))).toMatchObject({
      width: 30,
      height: 20,
    });
    expect(await inspectImage(blob(jpegTurned(30, 20, 4)))).toMatchObject({
      width: 30,
      height: 20,
    });
    expect(await inspectImage(blob(jpegTurned(30, 20, 5)))).toMatchObject({
      width: 20,
      height: 30,
    });
    expect(await inspectImage(blob(jpegTurned(30, 20, 8)))).toMatchObject({
      width: 20,
      height: 30,
    });
  });

  it('says why a file cannot be used', async () => {
    expect(await inspectImage(blob(new TextEncoder().encode('not an image at all')))).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'unsupported',
    });
    expect(await inspectImage(blob(gif(7000, 7000)))).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'too-many-pixels',
    });
  });

  it('refuses a file over the byte limit before it reads it, and takes one exactly at the limit', async () => {
    const read = vi.fn(() => Promise.resolve(png(2, 2).buffer));
    const huge = { size: MAX_IMAGE_BYTES + 1, arrayBuffer: read } as unknown as Blob;
    expect(await inspectImage(huge)).toEqual({ kind: 'inspect', ok: false, issue: 'too-large' });
    expect(read).not.toHaveBeenCalled();
    expect(await inspectImage(claimed(MAX_IMAGE_BYTES, png(2, 2)))).toMatchObject({ ok: true });
  });

  it('reports a file that cannot be read, and a memory error', async () => {
    const unreadable = {
      size: 10,
      arrayBuffer: () => Promise.reject(new Error('gone')),
    } as unknown as Blob;
    expect(await inspectImage(unreadable)).toEqual({ kind: 'inspect', ok: false, issue: 'failed' });
    const memory = {
      size: 10,
      arrayBuffer: () => Promise.reject(new RangeError('Array buffer allocation failed')),
    } as unknown as Blob;
    expect(await inspectImage(memory)).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'out-of-memory',
    });
    const other = {
      size: 10,
      arrayBuffer: () => Promise.reject(new RangeError('out of range index')),
    } as unknown as Blob;
    expect(await inspectImage(other)).toEqual({ kind: 'inspect', ok: false, issue: 'failed' });
  });
});

describe('limits', () => {
  it('has the sizes the messages and the tests rely on', () => {
    expect(MAX_IMAGES).toBe(500);
    expect(MAX_IMAGE_BYTES).toBe(256 * 1024 * 1024);
    expect(fitsImageBytes(MAX_IMAGE_BYTES)).toBe(true);
    expect(fitsImageBytes(MAX_IMAGE_BYTES + 1)).toBe(false);
    expect(new ImageTooLargeError().name).toBe('ImageTooLargeError');
    expect(new ImageTooLargeError().message).toBe('the image has too many pixels to decode');
    expect(new ImageTooLargeError()).toBeInstanceOf(Error);
  });
});

describe('buildPdf: a JPEG goes into the file as it is', () => {
  it('writes the bytes untouched as a DCT stream with the size from the header', async () => {
    const file = jpeg({ width: 40, height: 30 });
    const using = deps();
    const page = await firstPage(await built([blob(file)], OPTIONS, using));
    expect(using.decode).not.toHaveBeenCalled();
    expect(page.image.contents).toEqual(file);
    expect(entry(page.imageDict, 'Filter')).toBe('/DCTDecode');
    expect(entry(page.imageDict, 'Subtype')).toBe('/Image');
    expect(entry(page.imageDict, 'ColorSpace')).toBe('/DeviceRGB');
    expect(entry(page.imageDict, 'Width')).toBe('40');
    expect(entry(page.imageDict, 'Height')).toBe('30');
    expect(entry(page.imageDict, 'BitsPerComponent')).toBe('8');
    expect([page.width, page.height]).toEqual([40, 30]);
  });

  it('knows a grey JPEG', async () => {
    const page = await firstPage(await built([blob(jpeg({ width: 8, height: 8, channels: 1 }))]));
    expect(entry(page.imageDict, 'ColorSpace')).toBe('/DeviceGray');
  });

  it('copes with a JPEG that is a view into a larger buffer', async () => {
    const file = jpeg({ width: 12, height: 9 });
    const padded = new Uint8Array(file.length + 5);
    padded.set(file, 5);
    const page = await firstPage(await built([new Blob([padded.subarray(5)])]));
    expect(page.image.contents).toEqual(file);
  });

  it('draws it in the placement, with the matrix of its EXIF turn', async () => {
    for (const value of [1, 2, 3, 4, 5, 6, 7, 8] as const) {
      const bytes = await built([blob(jpegTurned(30, 20, value))], { ...OPTIONS, size: 'a4' });
      const page = await firstPage(bytes);
      const sideways = value >= 5;
      const placement = layoutImage(sideways ? 20 : 30, sideways ? 30 : 20, {
        ...OPTIONS,
        size: 'a4',
      });
      const expected = imageMatrix(placement, value);
      const got = numbers(page.ops);
      expect(got).toHaveLength(6);
      got.forEach((n, at) => {
        expect(n, `orientation ${String(value)} entry ${String(at)}`).toBeCloseTo(
          expected[at] ?? Number.NaN,
          3,
        );
      });
      expect(page.ops).toMatch(/^q\n.* cm\n\/\S+ Do\nQ\n?$/);
      expect(page.width).toBeCloseTo(placement.pageWidth, 3);
    }
  });

  it('makes a page of the shown size for a turned photo on a fitted page', async () => {
    const page = await firstPage(await built([blob(jpegTurned(30, 20, 6))]));
    expect([page.width, page.height]).toEqual([20, 30]);
  });
});

describe('buildPdf: what a JPEG brings along stays out of the file', () => {
  it('leaves the location, the camera and the thumbnail of a photo out, and still turns it upright', async () => {
    const exif = segment(0xe1, bytes('Exif', 0, 0, 'GPSLatitude=52.5N Camera=XY-1'));
    const photo = jpegTurned(30, 20, 6);
    const withGps = bytes(photo.subarray(0, 2), exif, photo.subarray(2), 'trailing GPSLatitude');
    const pdf = await built([blob(withGps)]);
    expect(Buffer.from(pdf).toString('latin1')).not.toContain('GPSLatitude');
    expect(Buffer.from(pdf).toString('latin1')).not.toContain('Camera=XY-1');
    const page = await firstPage(pdf);
    expect(page.image.contents.length).toBeLessThan(withGps.length);
    expect(page.image.contents.subarray(0, 2)).toEqual(new Uint8Array([0xff, 0xd8]));
    expect([page.width, page.height]).toEqual([20, 30]);
    expect(entry(page.imageDict, 'Width')).toBe('30');
    expect(entry(page.imageDict, 'Height')).toBe('20');
  });

  it('refuses a JPEG with no picture data, naming it', async () => {
    const empty = bytes(
      0xff,
      0xd8,
      segment(0xc0, bytes(8, [0, 5], [0, 5], 1, [1, 0x11, 0])),
      0xff,
      0xd9,
    );
    expect(
      await buildPdf({ kind: 'build', files: [blob(empty)], options: OPTIONS }, deps(), progress),
    ).toEqual({
      kind: 'build',
      ok: false,
      issue: 'failed',
      index: 0,
    });
  });
});

describe('buildPdf: what all the images take together', () => {
  /** A PNG header of 6000 x 5000 pixels: 30 megapixels. */
  const big = (): Blob => blob(png(6000, 5000));

  it('takes decoded pictures up to the total pixel limit and refuses the one that goes over it', async () => {
    expect(MAX_TOTAL_DECODED_PIXELS).toBe(300_000_000);
    const using = deps(decoded(2, 2));
    const ten = Array.from({ length: 10 }, big);
    expect(
      await buildPdf({ kind: 'build', files: ten, options: OPTIONS }, using, progress),
    ).toMatchObject({
      ok: true,
      pageCount: 10,
    });
    const eleven = Array.from({ length: 11 }, big);
    const using2 = deps(decoded(2, 2));
    expect(
      await buildPdf({ kind: 'build', files: eleven, options: OPTIONS }, using2, progress),
    ).toEqual({
      kind: 'build',
      ok: false,
      issue: 'too-many-pixels',
      index: 10,
    });
    // The picture that does not fit is refused before the browser decodes it.
    expect(using2.decode).toHaveBeenCalledTimes(10);
  }, 30_000);

  it('does not count a JPEG, which is never decoded', async () => {
    const jpegs = Array.from({ length: 12 }, () => blob(jpeg({ width: 8000, height: 5000 })));
    const using = deps();
    expect(
      await buildPdf({ kind: 'build', files: jpegs, options: OPTIONS }, using, progress),
    ).toMatchObject({
      ok: true,
      pageCount: 12,
    });
    expect(using.decode).not.toHaveBeenCalled();
  });
});

describe('buildPdf: everything else is decoded by the browser', () => {
  it('stores 8-bit RGB, deflated, and no mask when every pixel is opaque', async () => {
    const image = decoded(6, 4);
    const using = deps(image);
    const file = blob(png(6, 4));
    const page = await firstPage(await built([file], OPTIONS, using));
    expect(using.decode).toHaveBeenCalledWith(file);
    expect(entry(page.imageDict, 'Filter')).toBe('/FlateDecode');
    expect(entry(page.imageDict, 'ColorSpace')).toBe('/DeviceRGB');
    expect(entry(page.imageDict, 'BitsPerComponent')).toBe('8');
    expect(entry(page.imageDict, 'Width')).toBe('6');
    expect(entry(page.imageDict, 'Height')).toBe('4');
    expect(entry(page.imageDict, 'SMask')).toBe('(missing)');
    expect(decodePDFRawStream(page.image).decode()).toEqual(image.rgb);
    expect([page.width, page.height]).toEqual([6, 4]);
    expect(numbers(page.ops)).toEqual([6, 0, 0, 4, 0, 0]);
  });

  it('adds the opacity as a grey soft mask of its own', async () => {
    const image = decoded(6, 4, true);
    const page = await firstPage(await built([blob(png(6, 4))], OPTIONS, deps(image)));
    const maskRef = page.imageDict.get(PDFName.of('SMask'));
    expect(maskRef).toBeInstanceOf(PDFRef);
    const mask = page.context.lookup(maskRef) as PDFRawStream;
    expect(entry(mask.dict, 'ColorSpace')).toBe('/DeviceGray');
    expect(entry(mask.dict, 'Filter')).toBe('/FlateDecode');
    expect(entry(mask.dict, 'BitsPerComponent')).toBe('8');
    expect(entry(mask.dict, 'Width')).toBe('6');
    expect(entry(mask.dict, 'Height')).toBe('4');
    expect(entry(mask.dict, 'Subtype')).toBe('/Image');
    expect(decodePDFRawStream(mask).decode()).toEqual(image.alpha);
  });

  it('sends a CMYK JPEG through the decoder as well, and draws it upright', async () => {
    const using = deps(decoded(5, 4));
    const page = await firstPage(
      await built([blob(jpeg({ width: 5, height: 4, channels: 4 }))], OPTIONS, using),
    );
    expect(using.decode).toHaveBeenCalledTimes(1);
    expect(entry(page.imageDict, 'Filter')).toBe('/FlateDecode');
    expect(numbers(page.ops)).toEqual([5, 0, 0, 4, 0, 0]);
  });

  it('takes the size of the page from the decoded picture, not the header', async () => {
    const page = await firstPage(await built([blob(png(10, 10))], OPTIONS, deps(decoded(4, 6))));
    expect([page.width, page.height]).toEqual([4, 6]);
  });
});

describe('buildPdf: the document', () => {
  it('makes one page per image, in order, and reports them', async () => {
    const files = [
      blob(jpeg({ width: 10, height: 10 })),
      blob(png(20, 20)),
      blob(jpeg({ width: 30, height: 30 })),
    ];
    const steps: [number, number][] = [];
    const output = await buildPdf(
      { kind: 'build', files, options: OPTIONS },
      deps(decoded(20, 20)),
      (done, total) => steps.push([done, total]),
    );
    expect(output).toMatchObject({ kind: 'build', ok: true, pageCount: 3 });
    const pages = await pagesOf((output as { bytes: Uint8Array }).bytes);
    expect(pages.map((page) => page.width)).toEqual([10, 20, 30]);
    expect(steps).toEqual([
      [1, 4],
      [2, 4],
      [3, 4],
      [4, 4],
    ]);
  });

  it('starts with a PDF header and leaves no producer, creator or date in it', async () => {
    const bytes = await built([blob(jpeg({ width: 10, height: 10 }))]);
    expect(new TextDecoder().decode(bytes.subarray(0, 8))).toMatch(/^%PDF-1\.\d/);
    const document = await PDFDocument.load(bytes, { updateMetadata: false });
    expect(document.getProducer()).toBeUndefined();
    expect(document.getCreator()).toBeUndefined();
    expect(document.getCreationDate()).toBeUndefined();
    expect(document.getModificationDate()).toBeUndefined();
    expect(document.getTitle()).toBeUndefined();
  });

  it('gives every page its own copy of an image drawn twice', async () => {
    const file = jpeg({ width: 10, height: 10 });
    const pages = await pagesOf(await built([blob(file), blob(file)]));
    expect(pages).toHaveLength(2);
    expect(pages[1]?.image.contents).toEqual(file);
  });

  it('uses the layout options', async () => {
    const page = await firstPage(
      await built([blob(jpeg({ width: 100, height: 200 }))], {
        size: 'letter',
        orientation: 'landscape',
        marginMm: 10,
        fitDpi: 72,
      }),
    );
    expect([page.width, page.height]).toEqual([792, 612]);
  });
});

describe('buildPdf: refusals', () => {
  it('names the image that is not an image', async () => {
    const files = [
      blob(jpeg({ width: 4, height: 4 })),
      blob(new TextEncoder().encode('just words')),
    ];
    const steps = vi.fn();
    expect(await buildPdf({ kind: 'build', files, options: OPTIONS }, deps(), steps)).toEqual({
      kind: 'build',
      ok: false,
      issue: 'unsupported',
      index: 1,
    });
    expect(steps).toHaveBeenCalledTimes(1);
  });

  it('names an image that has too many pixels, whatever its position', async () => {
    const files = [blob(gif(7000, 7000)), blob(jpeg({ width: 4, height: 4 }))];
    expect(await buildPdf({ kind: 'build', files, options: OPTIONS }, deps(), progress)).toEqual({
      kind: 'build',
      ok: false,
      issue: 'too-many-pixels',
      index: 0,
    });
  });

  it('refuses a picture the browser decoded larger than its header said', async () => {
    const using: BuildDeps = { decode: () => Promise.reject(new ImageTooLargeError()) };
    expect(
      await buildPdf(
        { kind: 'build', files: [blob(png(5, 5))], options: OPTIONS },
        using,
        progress,
      ),
    ).toEqual({
      kind: 'build',
      ok: false,
      issue: 'too-many-pixels',
      index: 0,
    });
  });

  it('reports a browser that cannot decode, and memory that runs out', async () => {
    const failing: BuildDeps = { decode: () => Promise.reject(new Error('EncodingError')) };
    const files = [blob(jpeg({ width: 4, height: 4 })), blob(png(5, 5))];
    expect(await buildPdf({ kind: 'build', files, options: OPTIONS }, failing, progress)).toEqual({
      kind: 'build',
      ok: false,
      issue: 'failed',
      index: 1,
    });
    const memory: BuildDeps = {
      decode: () => Promise.reject(new RangeError('Array buffer allocation failed')),
    };
    expect(
      await buildPdf(
        { kind: 'build', files: [blob(png(5, 5))], options: OPTIONS },
        memory,
        progress,
      ),
    ).toEqual({
      kind: 'build',
      ok: false,
      issue: 'out-of-memory',
      index: 0,
    });
    const range: BuildDeps = { decode: () => Promise.reject(new RangeError('bad index')) };
    expect(
      await buildPdf(
        { kind: 'build', files: [blob(png(5, 5))], options: OPTIONS },
        range,
        progress,
      ),
    ).toMatchObject({
      issue: 'failed',
    });
  });

  it('takes a number of images from 1 to the limit', async () => {
    const empty = await buildPdf({ kind: 'build', files: [], options: OPTIONS }, deps(), progress);
    expect(empty).toEqual({ kind: 'build', ok: false, issue: 'too-large' });
    const tiny = blob(jpeg({ width: 1, height: 1 }));
    const most = await buildPdf(
      { kind: 'build', files: Array.from({ length: MAX_IMAGES }, () => tiny), options: OPTIONS },
      deps(),
      progress,
    );
    expect(most).toMatchObject({ ok: true, pageCount: MAX_IMAGES });
    const over = await buildPdf(
      {
        kind: 'build',
        files: Array.from({ length: MAX_IMAGES + 1 }, () => tiny),
        options: OPTIONS,
      },
      deps(),
      progress,
    );
    expect(over).toEqual({ kind: 'build', ok: false, issue: 'too-large' });
  });

  it('takes files up to the byte limit together and refuses more, before it reads any', async () => {
    const content = jpeg({ width: 2, height: 2 });
    const half = MAX_IMAGE_BYTES / 2;
    const ok = await buildPdf(
      { kind: 'build', files: [claimed(half, content), claimed(half, content)], options: OPTIONS },
      deps(),
      progress,
    );
    expect(ok).toMatchObject({ ok: true });
    const read = vi.fn(() => Promise.resolve(content.buffer));
    const over = await buildPdf(
      {
        kind: 'build',
        files: [
          { size: half, arrayBuffer: read } as unknown as Blob,
          { size: half + 1, arrayBuffer: read } as unknown as Blob,
        ],
        options: OPTIONS,
      },
      deps(),
      progress,
    );
    expect(over).toEqual({ kind: 'build', ok: false, issue: 'too-large' });
    expect(read).not.toHaveBeenCalled();
  });

  it('keeps a failure that is not an image error to a plain `failed` without an index', async () => {
    const files = [blob(jpeg({ width: 4, height: 4 }))];
    const broken = (): void => {
      throw new Error('the page is gone');
    };
    // The progress callback of the last step throws after the last image: the file write is where it fails.
    const output = await buildPdf(
      { kind: 'build', files, options: OPTIONS },
      deps(),
      (done, total) => {
        if (done === total) {
          broken();
        }
      },
    );
    expect(output).toEqual({ kind: 'build', ok: false, issue: 'failed' });
  });
});

describe('buildPdf: the bytes the images add to the file', () => {
  it('counts a decoded picture with its mask, and all pictures together, against the limit', async () => {
    const image = decoded(6, 4, true);
    const probe = await firstPage(await built([blob(png(6, 4))], OPTIONS, deps(image)));
    const mask = probe.context.lookup(probe.imageDict.get(PDFName.of('SMask'))) as PDFRawStream;
    const one = probe.image.contents.length + mask.contents.length;
    expect(mask.contents.length).toBeGreaterThan(0);
    const run = (count: number): ReturnType<typeof buildPdf> =>
      buildPdf(
        {
          kind: 'build',
          files: Array.from({ length: count }, () => blob(png(6, 4))),
          options: OPTIONS,
        },
        deps(image),
        progress,
      );
    limits.embedded = one;
    expect(await run(1)).toMatchObject({ ok: true });
    limits.embedded = one - 1;
    expect(await run(1)).toStrictEqual({ kind: 'build', ok: false, issue: 'too-large', index: 0 });
    limits.embedded = 2 * one;
    expect(await run(2)).toMatchObject({ ok: true });
    limits.embedded = 2 * one - 1;
    expect(await run(2)).toStrictEqual({ kind: 'build', ok: false, issue: 'too-large', index: 1 });
  });

  it('counts a picture without a mask by its own stream only', async () => {
    const image = decoded(6, 4);
    const probe = await firstPage(await built([blob(png(6, 4))], OPTIONS, deps(image)));
    limits.embedded = probe.image.contents.length;
    const output = await buildPdf(
      { kind: 'build', files: [blob(png(6, 4))], options: OPTIONS },
      deps(image),
      progress,
    );
    expect(output).toMatchObject({ ok: true });
  });

  it('counts a JPEG by the bytes that are written, which are fewer than the file', async () => {
    const photo = jpegTurned(30, 20, 6);
    const probe = await firstPage(await built([blob(photo)]));
    const written = probe.image.contents.length;
    expect(written).toBeLessThan(photo.length);
    limits.embedded = written;
    expect(
      await buildPdf({ kind: 'build', files: [blob(photo)], options: OPTIONS }, deps(), progress),
    ).toMatchObject({ ok: true });
    limits.embedded = written - 1;
    expect(
      await buildPdf({ kind: 'build', files: [blob(photo)], options: OPTIONS }, deps(), progress),
    ).toStrictEqual({
      kind: 'build',
      ok: false,
      issue: 'too-large',
      index: 0,
    });
  });
});

describe('buildPdf: the objects it writes', () => {
  it('types every image object as an image XObject and names it on the page', async () => {
    const jpegPage = await firstPage(await built([blob(jpeg({ width: 8, height: 8 }))]));
    expect(entry(jpegPage.imageDict, 'Type')).toBe('/XObject');
    expect(jpegPage.ops).toMatch(/\/Image\S* Do/);
    const decodedPage = await firstPage(
      await built([blob(png(6, 4))], OPTIONS, deps(decoded(6, 4, true))),
    );
    expect(entry(decodedPage.imageDict, 'Type')).toBe('/XObject');
    expect(entry(decodedPage.imageDict, 'Subtype')).toBe('/Image');
    expect(decodedPage.ops).toMatch(/\/Image\S* Do/);
    const maskRef = decodedPage.imageDict.get(PDFName.of('SMask'));
    const mask = decodedPage.context.lookup(maskRef) as PDFRawStream;
    expect(entry(mask.dict, 'Type')).toBe('/XObject');
  });

  it('writes no soft mask entry for a picture without opacity', async () => {
    const page = await firstPage(await built([blob(png(6, 4))], OPTIONS, deps(decoded(6, 4))));
    expect(page.imageDict.has(PDFName.of('SMask'))).toBe(false);
  });

  it('says which image failed, and nothing else when the failure is in the file as a whole', async () => {
    const failing: BuildDeps = { decode: () => Promise.reject(new Error('EncodingError')) };
    const output = await buildPdf(
      { kind: 'build', files: [blob(png(5, 5))], options: OPTIONS },
      failing,
      progress,
    );
    expect(output).toStrictEqual({ kind: 'build', ok: false, issue: 'failed', index: 0 });
    const writing = await buildPdf(
      { kind: 'build', files: [blob(jpeg({ width: 4, height: 4 }))], options: OPTIONS },
      deps(),
      (done, total) => {
        if (done === total) {
          throw new Error('the file could not be written');
        }
      },
    );
    expect(writing).toStrictEqual({ kind: 'build', ok: false, issue: 'failed' });
    const count = await buildPdf({ kind: 'build', files: [], options: OPTIONS }, deps(), progress);
    expect(count).toStrictEqual({ kind: 'build', ok: false, issue: 'too-large' });
  });
});
