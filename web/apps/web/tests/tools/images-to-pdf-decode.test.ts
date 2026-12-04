import { afterEach, describe, expect, it, vi } from 'vitest';
import { decodeInBrowser, STRIP_PIXELS } from '../../src/tools/images-to-pdf/decode.ts';
import {
  ImageTooLargeError,
  MAX_DECODED_PIXELS,
  MAX_DECODED_SIDE,
} from '../../src/tools/images-to-pdf/limits.ts';

/** A picture of `width` x `height`: the pixel at (x, y) has the RGBA value `pixel(x, y)`. */
function fakeBitmap(
  width: number,
  height: number,
  pixel: (x: number, y: number) => readonly [number, number, number, number],
): { width: number; height: number; close: ReturnType<typeof vi.fn>; pixel: typeof pixel } {
  return { width, height, close: vi.fn(), pixel };
}

interface Draw {
  readonly args: readonly number[];
}

/** An `OffscreenCanvas` that copies strips of a fake bitmap, the way a real one does. */
function stubBrowser(
  bitmap: ReturnType<typeof fakeBitmap>,
  options: { context?: boolean } = {},
): {
  readonly draws: Draw[];
  readonly clears: number[][];
  readonly canvases: [number, number][];
  readonly reads: number[][];
  readonly create: ReturnType<typeof vi.fn>;
} {
  const draws: Draw[] = [];
  const clears: number[][] = [];
  const canvases: [number, number][] = [];
  const reads: number[][] = [];
  const create = vi.fn(() => Promise.resolve(bitmap));
  vi.stubGlobal('createImageBitmap', create);
  vi.stubGlobal(
    'OffscreenCanvas',
    class {
      constructor(
        readonly width: number,
        readonly height: number,
      ) {
        canvases.push([width, height]);
      }
      getContext(kind: string, settings: unknown): unknown {
        expect(kind).toBe('2d');
        expect(settings).toEqual({ willReadFrequently: true });
        if (options.context === false) {
          return null;
        }
        let top = 0;
        const data = new Uint8ClampedArray(this.width * this.height * 4);
        return {
          clearRect: (...args: number[]): void => {
            clears.push(args);
            data.fill(0);
          },
          drawImage: (source: unknown, ...args: number[]): void => {
            expect(source).toBe(bitmap);
            draws.push({ args });
            const [sx, sy, sw, sh, dx, dy, dw, dh] = args as [
              number,
              number,
              number,
              number,
              number,
              number,
              number,
              number,
            ];
            expect([dx, dy, dw, dh]).toEqual([0, 0, sw, sh]);
            expect(sx).toBe(0);
            expect(sw).toBe(bitmap.width);
            top = sy;
            for (let y = 0; y < sh; y += 1) {
              for (let x = 0; x < sw; x += 1) {
                data.set(bitmap.pixel(x, sy + y), (y * this.width + x) * 4);
              }
            }
          },
          getImageData: (
            x: number,
            y: number,
            w: number,
            h: number,
          ): { data: Uint8ClampedArray } => {
            reads.push([x, y, w, h]);
            expect(top).toBeGreaterThanOrEqual(0);
            return { data: data.slice(0, w * h * 4) };
          },
        };
      }
    },
  );
  return { draws, clears, canvases, reads, create };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('decodeInBrowser', () => {
  it('turns the picture into RGB bytes, row by row, and drops the opacity when all is opaque', async () => {
    const bitmap = fakeBitmap(3, 2, (x, y) => [x * 10, y * 100, 7, 255]);
    const browser = stubBrowser(bitmap);
    const file = new Blob(['x']);
    const image = await decodeInBrowser(file);
    expect(browser.create).toHaveBeenCalledWith(file, { imageOrientation: 'from-image' });
    expect(image.width).toBe(3);
    expect(image.height).toBe(2);
    expect([...image.rgb]).toEqual([
      0, 0, 7, 10, 0, 7, 20, 0, 7, 0, 100, 7, 10, 100, 7, 20, 100, 7,
    ]);
    expect(image.alpha).toBeUndefined();
    expect(bitmap.close).toHaveBeenCalledTimes(1);
  });

  it('keeps the opacity when one pixel is not opaque', async () => {
    const bitmap = fakeBitmap(2, 2, (x, y) => [1, 2, 3, x === 1 && y === 1 ? 254 : 255]);
    stubBrowser(bitmap);
    const image = await decodeInBrowser(new Blob(['x']));
    expect([...(image.alpha ?? [])]).toEqual([255, 255, 255, 254]);
    const transparent = fakeBitmap(2, 1, () => [9, 9, 9, 0]);
    stubBrowser(transparent);
    expect([...((await decodeInBrowser(new Blob(['x']))).alpha ?? [])]).toEqual([0, 0]);
  });

  it('fills the opacity of the strips before the first transparent pixel with opaque', async () => {
    const width = 1024;
    const height = 2049;
    const bitmap = fakeBitmap(width, height, (x, y) => [1, 2, 3, x === 5 && y === 2048 ? 7 : 255]);
    stubBrowser(bitmap);
    const image = await decodeInBrowser(new Blob(['x']));
    const alpha = image.alpha ?? new Uint8Array(0);
    expect(alpha.length).toBe(width * height);
    expect(alpha[0]).toBe(255);
    expect(alpha[1024 * 1024]).toBe(255);
    expect(alpha[2048 * width + 4]).toBe(255);
    expect(alpha[2048 * width + 5]).toBe(7);
    expect(alpha[2048 * width + 6]).toBe(255);
    expect(alpha[width * height - 1]).toBe(255);
    expect(alpha.filter((value) => value !== 255)).toHaveLength(1);
  });

  it('reads the picture in strips of about a million pixels, each cleared and drawn at its own place', async () => {
    expect(STRIP_PIXELS).toBe(1 << 20);
    const width = 1024;
    const height = 2049;
    const bitmap = fakeBitmap(width, height, (x, y) => [x % 256, y % 256, (x + y) % 256, 255]);
    const browser = stubBrowser(bitmap);
    const image = await decodeInBrowser(new Blob(['x']));
    // 1024 rows of 1024 pixels make a strip: 2049 rows are three strips, the last with one row.
    expect(browser.canvases).toEqual([[width, 1024]]);
    expect(browser.draws.map((draw) => draw.args)).toEqual([
      [0, 0, width, 1024, 0, 0, width, 1024],
      [0, 1024, width, 1024, 0, 0, width, 1024],
      [0, 2048, width, 1, 0, 0, width, 1],
    ]);
    expect(browser.clears).toEqual([
      [0, 0, width, 1024],
      [0, 0, width, 1024],
      [0, 0, width, 1024],
    ]);
    expect(browser.reads).toEqual([
      [0, 0, width, 1024],
      [0, 0, width, 1024],
      [0, 0, width, 1],
    ]);
    const at = (x: number, y: number): number[] => [
      ...image.rgb.subarray((y * width + x) * 3, (y * width + x) * 3 + 3),
    ];
    expect(at(5, 0)).toEqual([5, 0, 5]);
    expect(at(700, 1500)).toEqual([700 % 256, 1500 % 256, 2200 % 256]);
    expect(at(1023, 2048)).toEqual([255, 2048 % 256, (1023 + 2048) % 256]);
    expect(image.rgb.length).toBe(width * height * 3);
  });

  it('refuses a picture beyond the pixel limit or the side limit, before it allocates anything', async () => {
    for (const [width, height] of [
      [6001, 6000],
      [6000, 6001],
      [MAX_DECODED_SIDE + 1, 1],
      [1, MAX_DECODED_SIDE + 1],
    ] as const) {
      const bitmap = fakeBitmap(width, height, () => [0, 0, 0, 255]);
      const browser = stubBrowser(bitmap);
      await expect(decodeInBrowser(new Blob(['x']))).rejects.toBeInstanceOf(ImageTooLargeError);
      expect(browser.canvases).toEqual([]);
      expect(bitmap.close).toHaveBeenCalledTimes(1);
    }
    expect(MAX_DECODED_PIXELS).toBe(36_000_000);
  });

  it('lets a picture exactly at the limits through to the allocation', async () => {
    const wide = fakeBitmap(MAX_DECODED_SIDE, 1, () => [0, 0, 0, 255]);
    const browser = stubBrowser(wide);
    const image = await decodeInBrowser(new Blob(['x']));
    expect(image.width).toBe(MAX_DECODED_SIDE);
    expect(browser.canvases).toEqual([[MAX_DECODED_SIDE, 1]]);
  });

  it('closes the bitmap when there is no 2D context, and says so', async () => {
    const bitmap = fakeBitmap(2, 2, () => [0, 0, 0, 255]);
    stubBrowser(bitmap, { context: false });
    await expect(decodeInBrowser(new Blob(['x']))).rejects.toThrow('no 2D drawing context');
    expect(bitmap.close).toHaveBeenCalledTimes(1);
  });

  it('passes on the error of a browser that cannot read the file', async () => {
    vi.stubGlobal('createImageBitmap', () =>
      Promise.reject(new DOMException('bad', 'InvalidStateError')),
    );
    await expect(decodeInBrowser(new Blob(['x']))).rejects.toThrow('bad');
  });
});
