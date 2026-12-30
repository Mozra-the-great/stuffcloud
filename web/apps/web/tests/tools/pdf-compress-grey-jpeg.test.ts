import { decode, encode } from 'jpeg-js';
import { describe, expect, it } from 'vitest';
import type { Raster } from '../../src/images/raster.ts';
import { sniffImage } from '../../src/images/sniff.ts';
import { encodeGreyJpeg } from '../../src/tools/pdf-compress/grey-jpeg.ts';
import { psnr } from '../../src/tools/pdf-compress/quality.ts';
import { decodeJpeg } from '../pdfjs-decoders.ts';
import { random, rasterOf, whole } from '../raster-helpers.ts';

// The encoder is checked by two readers that share no code with it: jpeg-js and pdf.js. Its tables are
// compared with those jpeg-js writes, whose encoder is an implementation of its own.

function grey(width: number, height: number, level: (x: number, y: number) => number): Raster {
  return rasterOf(width, height, (x, y) => {
    const value = level(x, y);
    return [value, value, value, 255];
  });
}

/** What jpeg-js makes of the picture: three components, the same tables for the first. */
function reference(raster: Raster, quality: number): Uint8Array<ArrayBuffer> {
  return new Uint8Array(encode(raster, quality).data);
}

function read(bytes: Uint8Array): Raster {
  const { width, height, data } = decode(bytes, { useTArray: true, formatAsRGBA: true });
  return { width, height, data: new Uint8ClampedArray(data) };
}

/** The segments of a JPEG up to its picture data: marker and content. */
function segmentsOf(bytes: Uint8Array): { readonly marker: number; readonly content: number[] }[] {
  const found = [];
  let at = 2;
  for (;;) {
    const marker = bytes[at + 1] ?? 0;
    const length = ((bytes[at + 2] ?? 0) << 8) | (bytes[at + 3] ?? 0);
    expect(bytes[at]).toBe(0xff);
    found.push({ marker, content: Array.from(bytes.subarray(at + 4, at + 2 + length)) });
    at += 2 + length;
    if (marker === 0xda) {
      found.push({ marker: 0, content: Array.from(bytes.subarray(at)) });
      return found;
    }
  }
}

/** 150 pictures of every size, quality and kind of content; the kind is the number of the picture modulo 5. */
function pictures(): {
  readonly name: string;
  readonly picture: Raster;
  readonly quality: number;
}[] {
  const next = random(353);
  return Array.from({ length: 150 }, (_, run) => {
    const [width, height] = [whole(next, 1, 40), whole(next, 1, 40)];
    const quality = whole(next, 1, 100);
    const [a, b, c] = [whole(next, 1, 9), whole(next, 0, 255), whole(next, 0, 255)];
    const level = [
      () => whole(next, 0, 255),
      () => b,
      (x: number, y: number) => (((x >> (a & 3)) + (y >> (a & 3))) % 2 === 0 ? 0 : 255),
      (x: number, y: number) => (b * (width - x) + c * x) / width + (y % a),
      () => (next() < 0.03 ? 0 : 255),
    ][run % 5] as (x: number, y: number) => number;
    const name = `run ${String(run)}: ${String(width)} x ${String(height)}, quality ${String(quality)}`;
    return { name, picture: grey(width, height, level), quality };
  });
}

describe('encodeGreyJpeg', () => {
  it('writes the segments of a baseline JPEG with one component', () => {
    const bytes = encodeGreyJpeg(
      grey(300, 258, () => 200),
      75,
    );
    expect(Array.from(bytes.subarray(0, 2))).toEqual([0xff, 0xd8]);
    const segments = segmentsOf(bytes);
    expect(segments.map(({ marker }) => marker)).toEqual([0xe0, 0xdb, 0xc0, 0xc4, 0xc4, 0xda, 0]);
    const [header, , frame] = segments;
    expect(header?.content).toEqual([0x4a, 0x46, 0x49, 0x46, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0]);
    expect(frame?.content).toEqual([8, 1, 2, 1, 44, 1, 1, 0x11, 0]);
    expect(segments[5]?.content).toEqual([1, 1, 0, 0, 63, 0]);
    expect(segments[6]?.content.slice(-2)).toEqual([0xff, 0xd9]);
    expect(sniffImage(bytes)).toMatchObject({ width: 300, height: 258, channels: 1 });
  });

  it('writes each block once, and nothing for what lies past the picture', () => {
    // A block of middle grey is "no difference" (00) and "the rest is zero" (1010); ones fill the last byte.
    const data = (width: number, height: number): number[] | undefined =>
      segmentsOf(
        encodeGreyJpeg(
          grey(width, height, () => 128),
          50,
        ),
      ).at(-1)?.content;
    expect(data(8, 8)).toEqual([0b00101011, 0xff, 0xd9]);
    expect(data(1, 1)).toEqual([0b00101011, 0xff, 0xd9]);
    for (const [width, height] of [
      [16, 8],
      [8, 16],
      [9, 8],
      [8, 9],
    ] as const) {
      expect(data(width, height)).toEqual([0b00101000, 0b10101111, 0xff, 0xd9]);
    }
  });

  it('has the tables of the standard for luminance at every quality', () => {
    const picture = grey(8, 8, () => 90);
    for (const quality of [1, 2, 10, 25, 49, 50, 51, 60, 75, 85, 99, 100]) {
      const own = segmentsOf(encodeGreyJpeg(picture, quality));
      const other = segmentsOf(reference(picture, quality));
      const tables = (list: typeof own, marker: number): number[] =>
        list.filter((one) => one.marker === marker).flatMap(({ content }) => content);
      // Both start with table 0, the one for luminance.
      expect(tables(own, 0xdb), String(quality)).toEqual(tables(other, 0xdb).slice(0, 65));
      expect(tables(own, 0xc4)).toEqual(tables(other, 0xc4).slice(0, 29 + 179));
    }
  });

  // One test for each kind of content: all of them in one took more than half of the time limit in CI (#381).
  it.each([
    ['noise', 0],
    ['one level', 1],
    ['a chessboard', 2],
    ['a slope with a pattern', 3],
    ['white with a few black dots', 4],
  ])('is read by both readers with the picture it was made of: %s', (_content, kind) => {
    for (const { name, picture, quality } of pictures().filter((_, run) => run % 5 === kind)) {
      const { width, height } = picture;
      const bytes = encodeGreyJpeg(picture, quality);
      const one = read(bytes);
      const two = decodeJpeg(bytes);
      expect([two.width, two.height, two.components], name).toEqual([width, height, 1]);
      const own = psnr(picture, one);
      // The same loss as an encoder with the same tables (above 45 dB a single level decides).
      const other = psnr(picture, read(reference(picture, quality)));
      expect(own, name).toBeGreaterThan(Math.min(other, 45) - 0.5);
      // The readers round in ways of their own.
      const far = two.samples.reduce(
        (most, value, at) => Math.max(most, Math.abs(value - (one.data[at * 4] ?? 0))),
        0,
      );
      expect(far, name).toBeLessThanOrEqual(2);
      // In the picture data an FF is followed by a 0, so no reader sees a marker in it.
      const data = segmentsOf(bytes).at(-1)?.content.slice(0, -2) ?? [];
      expect(
        data.every((value, at) => value !== 255 || data[at + 1] === 0),
        name,
      ).toBe(true);
    }
  });

  it('keeps the largest steps from one block to the next, and long runs of zeros', () => {
    const blocks = grey(64, 16, (x, y) => (((x >> 3) + (y >> 3)) % 2 === 0 ? 0 : 255));
    expect(psnr(blocks, read(encodeGreyJpeg(blocks, 100)))).toBeGreaterThan(50);
    // One detail only, the finest: 62 zeros stand before it.
    const wave = (n: number): number => Math.cos(((2 * n + 1) * 7 * Math.PI) / 16);
    for (const size of [110, -110]) {
      const finest = grey(8, 8, (x, y) => 128 + size * wave(x) * wave(y));
      const bytes = encodeGreyJpeg(finest, 90);
      expect(psnr(finest, read(bytes))).toBeGreaterThan(40);
    }
  });

  it('grows with a picture that needs more room than it starts with', () => {
    const next = random(3);
    const noise = grey(400, 400, () => whole(next, 0, 255));
    const bytes = encodeGreyJpeg(noise, 100);
    expect(bytes.length).toBeGreaterThan(2 * 65_536);
    expect(psnr(noise, read(bytes))).toBeGreaterThan(50);
  });

  it('is smaller than the same picture with three components', () => {
    const next = random(5);
    const picture = grey(200, 200, (x) => x + whole(next, 0, 20));
    for (const quality of [60, 75, 85]) {
      expect(encodeGreyJpeg(picture, quality).length).toBeLessThan(
        reference(picture, quality).length,
      );
    }
  });
});
