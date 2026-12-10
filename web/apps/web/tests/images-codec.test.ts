import { afterEach, describe, expect, it, vi } from 'vitest';
import { decodeRaster, encodeRaster, FormatUnsupportedError } from '../src/images/codec.ts';
import { DEFAULT_QUALITY, FORMAT_INFO, OUTPUT_FORMATS, sameFormat } from '../src/images/formats.ts';
import { fitsPixels, ImageTooLargeError, MAX_PIXELS, MAX_SIDE } from '../src/images/limits.ts';
import {
  createRaster,
  flattenOntoWhite,
  hasTransparency,
  valueAt,
  type Raster,
} from '../src/images/raster.ts';
import { flat, item, pixelAt, rasterOf } from './raster-helpers.ts';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('formats', () => {
  it('knows the three formats, their types and extensions, which have a quality and which transparency', () => {
    expect(OUTPUT_FORMATS).toEqual(['png', 'jpeg', 'webp']);
    expect(FORMAT_INFO).toEqual({
      png: { mime: 'image/png', extension: 'png', lossy: false, alpha: true },
      jpeg: { mime: 'image/jpeg', extension: 'jpg', lossy: true, alpha: false },
      webp: { mime: 'image/webp', extension: 'webp', lossy: true, alpha: true },
    });
    expect(DEFAULT_QUALITY).toBe(90);
  });

  it('keeps a JPEG and a WebP and makes PNG of PNG, GIF and BMP', () => {
    expect(sameFormat('jpeg')).toBe('jpeg');
    expect(sameFormat('webp')).toBe('webp');
    expect(sameFormat('png')).toBe('png');
    expect(sameFormat('gif')).toBe('png');
    expect(sameFormat('bmp')).toBe('png');
  });
});

describe('limits', () => {
  it('accepts a picture up to both limits and refuses one beyond either', () => {
    expect(fitsPixels(MAX_SIDE, MAX_PIXELS / MAX_SIDE - 1)).toBe(true);
    expect(fitsPixels(10_000, 5000)).toBe(true);
    expect(fitsPixels(10_000, 5001)).toBe(false);
    expect(fitsPixels(MAX_SIDE, 1)).toBe(true);
    expect(fitsPixels(MAX_SIDE + 1, 1)).toBe(false);
    expect(fitsPixels(1, MAX_SIDE + 1)).toBe(false);
    expect(fitsPixels(1, 1)).toBe(true);
  });

  it('has an error with a name and a message', () => {
    const error = new ImageTooLargeError();
    expect(error.name).toBe('ImageTooLargeError');
    expect(error.message).toMatch(/too many pixels/);
  });
});

describe('raster', () => {
  it('makes a transparent black picture', () => {
    const raster = createRaster(3, 2);
    expect([raster.width, raster.height, raster.data.length]).toEqual([3, 2, 24]);
    expect(Array.from(raster.data).every((value) => value === 0)).toBe(true);
  });

  it('finds transparency in any pixel, and none in an opaque picture', () => {
    expect(hasTransparency(flat(3, 3, [1, 2, 3, 255]))).toBe(false);
    expect(hasTransparency(flat(3, 3, [1, 2, 3, 254]))).toBe(true);
    expect(hasTransparency(rasterOf(2, 2, (x, y) => [0, 0, 0, x === 1 && y === 1 ? 0 : 255]))).toBe(
      true,
    );
    expect(hasTransparency(rasterOf(2, 2, (x, y) => [0, 0, 0, x === 0 && y === 0 ? 7 : 255]))).toBe(
      true,
    );
    expect(hasTransparency(createRaster(0, 0))).toBe(false);
  });

  it('lays a picture on white: opaque stays, clear becomes white, half is halfway', () => {
    const raster = rasterOf(
      3,
      1,
      (x) =>
        [
          [10, 20, 30, 255],
          [0, 0, 0, 0],
          [0, 100, 200, 128],
        ][x] as [number, number, number, number],
    );
    expect(flattenOntoWhite(raster)).toBe(raster);
    expect(pixelAt(raster, 0, 0)).toEqual([10, 20, 30, 255]);
    expect(pixelAt(raster, 1, 0)).toEqual([255, 255, 255, 255]);
    // alpha 128: colour * 128/255 + 255 * 127/255, rounded by the clamped array.
    expect(pixelAt(raster, 2, 0)).toEqual([127, 177, 227, 255]);
  });

  it('reads a value of a list, and zero past its end', () => {
    expect(valueAt([4, 5, 6], 1)).toBe(5);
    expect(valueAt([4, 5, 6], 3)).toBe(0);
    expect(valueAt(new Uint8Array([9]), 0)).toBe(9);
  });
});

class FakeContext {
  readonly drawImage = vi.fn();
  readonly putImageData = vi.fn();
  constructor(private readonly pixels: Uint8ClampedArray<ArrayBuffer>) {}
  getImageData = vi.fn(() => ({ data: this.pixels }));
}

interface Canvases {
  readonly made: FakeCanvas[];
}

class FakeCanvas {
  static readonly instances: FakeCanvas[] = [];
  static context: FakeContext | null = null;
  static answer: Blob = new Blob(['x'], { type: 'image/png' });
  static contextCalls: unknown[][] = [];
  readonly convertToBlob = vi.fn(() => Promise.resolve(FakeCanvas.answer));
  constructor(
    public width: number,
    public height: number,
  ) {
    FakeCanvas.instances.push(this);
  }
  getContext(...args: unknown[]): FakeContext | null {
    FakeCanvas.contextCalls.push(args);
    // Only a 2D context exists: a canvas asked for another kind has none.
    return args[0] === '2d' ? FakeCanvas.context : null;
  }
}

class FakeImageData {
  constructor(
    readonly data: Uint8ClampedArray,
    readonly width: number,
    readonly height: number,
  ) {}
}

function resetCanvas(): Canvases {
  FakeCanvas.instances.length = 0;
  FakeCanvas.contextCalls = [];
  FakeCanvas.context = null;
  FakeCanvas.answer = new Blob(['x'], { type: 'image/png' });
  vi.stubGlobal('OffscreenCanvas', FakeCanvas);
  vi.stubGlobal('ImageData', FakeImageData);
  return { made: FakeCanvas.instances };
}

describe('decodeRaster', () => {
  function bitmap(
    width: number,
    height: number,
  ): { width: number; height: number; close: () => void } {
    return { width, height, close: vi.fn() };
  }

  it('asks the browser for the picture as it is shown, draws it and reads the pixels back', async () => {
    const { made } = resetCanvas();
    const pixels = new Uint8ClampedArray([1, 2, 3, 255, 4, 5, 6, 255]);
    FakeCanvas.context = new FakeContext(pixels);
    const decoded = bitmap(2, 1);
    const create = vi.fn(() => Promise.resolve(decoded));
    vi.stubGlobal('createImageBitmap', create);
    const file = new Blob(['f']);
    const raster = await decodeRaster(file);
    expect(create).toHaveBeenCalledWith(file, { imageOrientation: 'from-image' });
    expect(raster).toEqual({ width: 2, height: 1, data: pixels });
    expect(FakeCanvas.contextCalls).toEqual([['2d', { willReadFrequently: true }]]);
    expect(FakeCanvas.context.drawImage).toHaveBeenCalledWith(decoded, 0, 0);
    expect(FakeCanvas.context.getImageData).toHaveBeenCalledWith(0, 0, 2, 1);
    expect(decoded.close).toHaveBeenCalledTimes(1);
    // The canvas gives its memory back.
    expect([made[0]?.width, made[0]?.height]).toEqual([0, 0]);
  });

  it('can be told to leave the turn of the picture alone, as a PDF stores it', async () => {
    resetCanvas();
    FakeCanvas.context = new FakeContext(new Uint8ClampedArray([1, 2, 3, 255]));
    const create = vi.fn(() => Promise.resolve(bitmap(1, 1)));
    vi.stubGlobal('createImageBitmap', create);
    const file = new Blob(['f']);
    await decodeRaster(file, 'none');
    expect(create).toHaveBeenCalledWith(file, { imageOrientation: 'none' });
  });

  it('refuses a picture beyond the limits and still closes the bitmap', async () => {
    resetCanvas();
    for (const [width, height] of [
      [MAX_SIDE + 1, 1],
      [10_000, 5001],
    ] as const) {
      const decoded = bitmap(width, height);
      vi.stubGlobal('createImageBitmap', () => Promise.resolve(decoded));
      await expect(decodeRaster(new Blob(['f']))).rejects.toBeInstanceOf(ImageTooLargeError);
      expect(decoded.close).toHaveBeenCalledTimes(1);
    }
  });

  it('fails when there is no drawing context, and closes the bitmap', async () => {
    resetCanvas();
    const decoded = bitmap(2, 2);
    vi.stubGlobal('createImageBitmap', () => Promise.resolve(decoded));
    await expect(decodeRaster(new Blob(['f']))).rejects.toThrow('no 2D drawing context');
    expect(decoded.close).toHaveBeenCalledTimes(1);
  });

  it('lets the failure of the browser through', async () => {
    resetCanvas();
    vi.stubGlobal('createImageBitmap', () => Promise.reject(new Error('cannot decode')));
    await expect(decodeRaster(new Blob(['f']))).rejects.toThrow('cannot decode');
  });
});

describe('encodeRaster', () => {
  function prepared(mime: string): FakeContext {
    resetCanvas();
    FakeCanvas.answer = new Blob(['saved'], { type: mime });
    const context = new FakeContext(new Uint8ClampedArray());
    FakeCanvas.context = context;
    return context;
  }

  it('puts the pixels on a canvas of the picture size and saves them in the format asked for', async () => {
    const context = prepared('image/png');
    const raster = flat(2, 3, [1, 2, 3, 255]);
    const blob = await encodeRaster(raster, 'png', 55);
    expect(blob).toBe(FakeCanvas.answer);
    const canvas = item(FakeCanvas.instances, 0);
    expect(canvas.convertToBlob).toHaveBeenCalledWith({ type: 'image/png' });
    const [image, x, y] = context.putImageData.mock.calls[0] as [FakeImageData, number, number];
    expect([image.data, image.width, image.height, x, y]).toEqual([raster.data, 2, 3, 0, 0]);
    expect([canvas.width, canvas.height]).toEqual([0, 0]);
  });

  it('hands a quality between 0 and 1 to the formats that have one', async () => {
    for (const [format, mime] of [
      ['jpeg', 'image/jpeg'],
      ['webp', 'image/webp'],
    ] as const) {
      prepared(mime);
      await encodeRaster(flat(1, 1, [0, 0, 0, 255]), format, 75);
      expect(item(FakeCanvas.instances, 0).convertToBlob).toHaveBeenCalledWith({
        type: mime,
        quality: 0.75,
      });
    }
  });

  it('lays a transparent picture on white for a JPEG only', async () => {
    const transparent = (): Raster => flat(1, 1, [0, 0, 0, 0]);
    prepared('image/jpeg');
    const forJpeg = transparent();
    await encodeRaster(forJpeg, 'jpeg', 90);
    expect(pixelAt(forJpeg, 0, 0)).toEqual([255, 255, 255, 255]);
    for (const [format, mime] of [
      ['png', 'image/png'],
      ['webp', 'image/webp'],
    ] as const) {
      prepared(mime);
      const kept = transparent();
      await encodeRaster(kept, format, 90);
      expect(pixelAt(kept, 0, 0)).toEqual([0, 0, 0, 0]);
    }
    // An opaque picture is not touched.
    prepared('image/jpeg');
    const opaque = flat(1, 1, [9, 8, 7, 255]);
    await encodeRaster(opaque, 'jpeg', 90);
    expect(pixelAt(opaque, 0, 0)).toEqual([9, 8, 7, 255]);
  });

  it('says so when the browser answers with another format', async () => {
    prepared('image/png');
    const failure = await encodeRaster(flat(1, 1, [0, 0, 0, 255]), 'webp', 90).catch(
      (error: unknown) => error,
    );
    expect(failure).toBeInstanceOf(FormatUnsupportedError);
    expect((failure as FormatUnsupportedError).format).toBe('webp');
    expect((failure as FormatUnsupportedError).name).toBe('FormatUnsupportedError');
    expect((failure as FormatUnsupportedError).message).toBe(
      'this browser cannot save webp images',
    );
  });

  it('fails when there is no drawing context', async () => {
    resetCanvas();
    await expect(encodeRaster(flat(1, 1, [0, 0, 0, 255]), 'png', 90)).rejects.toThrow(
      'no 2D drawing context',
    );
  });
});
