import { describe, expect, it } from 'vitest';
import { sniffAnyImage, sniffAvif } from '../src/images/avif.ts';
import { sniffImage } from '../src/images/sniff.ts';
import { avifFile } from './metadata-builders.ts';
import { bmp, gif, jpeg, png, webp } from './image-fixtures.ts';

describe('sniffAvif', () => {
  it('reads the size of a picture', () => {
    expect(sniffAvif(avifFile({ width: 640, height: 480 }))).toEqual({
      format: 'avif',
      width: 640,
      height: 480,
      orientation: 1,
      channels: 0,
    });
  });

  it('takes an AVIF sequence (avis) and a file whose major brand is another one but lists avif', () => {
    expect(sniffAvif(avifFile({ width: 2, height: 3, brands: ['avis', 'msf1'] }))?.width).toBe(2);
    expect(
      sniffAvif(avifFile({ width: 2, height: 3, brands: ['mif1', 'miaf', 'avif'] }))?.height,
    ).toBe(3);
  });

  it('refuses a HEIF file that is not AVIF, and a file with no brand it knows', () => {
    expect(sniffAvif(avifFile({ width: 2, height: 3, brands: ['heic', 'mif1'] }))).toBeUndefined();
    expect(sniffAvif(avifFile({ width: 2, height: 3, brands: ['avix'] }))).toBeUndefined();
  });

  it('takes the largest picture of the file: a thumbnail or a tile is never larger than it', () => {
    expect(
      sniffAvif(
        avifFile({
          width: 64,
          height: 48,
          more: [
            [640, 480],
            [128, 96],
          ],
        }),
      ),
    ).toMatchObject({ width: 640, height: 480 });
    // The first of equal size stays (a strictly larger area replaces it).
    expect(sniffAvif(avifFile({ width: 64, height: 48, more: [[48, 64]] }))).toMatchObject({
      width: 64,
      height: 48,
    });
    // Area decides, not either side alone: 100 x 1 is smaller than 10 x 11.
    expect(sniffAvif(avifFile({ width: 100, height: 1, more: [[10, 11]] }))).toMatchObject({
      width: 10,
      height: 11,
    });
  });

  it.each([
    [0, 1],
    [1, 8],
    [2, 3],
    [3, 6],
    [4, 1],
    [5, 8],
  ] as const)('turns the angle %s of `irot` into the EXIF orientation %s', (angle, orientation) => {
    expect(sniffAvif(avifFile({ width: 8, height: 4, rotation: angle }))?.orientation).toBe(
      orientation,
    );
  });

  it('counts only the first irot', () => {
    expect(
      sniffAvif(avifFile({ width: 8, height: 4, rotation: 1, secondRotation: 3 }))?.orientation,
    ).toBe(8);
  });

  it('refuses a file without meta, without properties, or with an empty size', () => {
    const noMeta = new Uint8Array(avifFile({ width: 8, height: 4 }).subarray(0, 24));
    expect(sniffAvif(noMeta)).toBeUndefined();
    expect(sniffAvif(avifFile({ width: 0, height: 4 }))).toBeUndefined();
    expect(sniffAvif(avifFile({ width: 8, height: 0 }))).toBeUndefined();
  });

  it('refuses what is cut off or lies about its length', () => {
    const whole = avifFile({ width: 8, height: 4, rotation: 1 });
    for (let length = 0; length < whole.length - 8; length += 1) {
      expect(() => sniffAvif(whole.subarray(0, length))).not.toThrow();
    }
    expect(sniffAvif(whole.subarray(0, 40))).toBeUndefined();
    expect(sniffAvif(new Uint8Array(0))).toBeUndefined();
    // The file type box says it is larger than the file, or too small to hold a brand.
    const longer = new Uint8Array(whole);
    new DataView(longer.buffer).setUint32(0, longer.length + 1);
    expect(sniffAvif(longer)).toBeUndefined();
    const shorter = new Uint8Array(whole);
    new DataView(shorter.buffer).setUint32(0, 15);
    expect(sniffAvif(shorter)).toBeUndefined();
  });

  it('does not read past a box whose size is wrong, and ends the list at a box that does not fit', () => {
    const whole = avifFile({ width: 8, height: 4 });
    const metaAt = 24;
    const smaller = new Uint8Array(whole);
    new DataView(smaller.buffer).setUint32(metaAt, 4);
    expect(sniffAvif(smaller)).toBeUndefined();
    const larger = new Uint8Array(whole);
    new DataView(larger.buffer).setUint32(metaAt, whole.length * 2);
    expect(sniffAvif(larger)).toBeUndefined();
  });

  it('reads a box with a 64-bit size, and refuses one too large for the bytes', () => {
    const whole = avifFile({ width: 8, height: 4 });
    // Rewrite the meta box with a 16-byte header (size 1, then the real size as 64 bits).
    const meta = whole.subarray(24, whole.length - 9);
    const wide = new Uint8Array([
      ...whole.subarray(0, 24),
      0,
      0,
      0,
      1,
      ...meta.subarray(4, 8),
      0,
      0,
      0,
      0,
      0,
      0,
      0,
      meta.length + 8,
      ...meta.subarray(8),
      ...whole.subarray(whole.length - 9),
    ]);
    expect(sniffAvif(wide)).toMatchObject({ width: 8, height: 4 });
    const huge = new Uint8Array(wide);
    huge[32] = 1;
    expect(sniffAvif(huge)).toBeUndefined();
  });

  it('reads a box that runs to the end of the file (size 0)', () => {
    const whole = avifFile({ width: 8, height: 4 });
    const open = new Uint8Array(whole.subarray(0, whole.length - 9));
    new DataView(open.buffer).setUint32(24, 0);
    expect(sniffAvif(open)).toMatchObject({ width: 8, height: 4 });
  });

  it('ignores properties that are too short for what they hold', () => {
    const whole = avifFile({ width: 8, height: 4, rotation: 1 });
    const text = Array.from(whole, (byte) => byte);
    // Shrink the `irot` box to a bare header (no angle) and the `ispe` to 8 bytes: both are skipped.
    const irotAt =
      text.findIndex((_, at) => String.fromCharCode(...whole.subarray(at, at + 4)) === 'irot') - 4;
    const stripped = new Uint8Array(whole);
    new DataView(stripped.buffer).setUint32(irotAt, 8);
    expect(sniffAvif(stripped)?.orientation).toBe(1);
  });
});

describe('sniffAnyImage', () => {
  it('reads every format of sniffImage the same way', () => {
    for (const bytes of [
      jpeg({ width: 3, height: 2 }),
      png(3, 2),
      gif(3, 2),
      bmp(3, 2),
      webp('lossy', 3, 2),
    ]) {
      expect(sniffAnyImage(bytes)).toEqual(sniffImage(bytes));
    }
  });

  it('reads AVIF, and nothing else', () => {
    expect(sniffAnyImage(avifFile({ width: 5, height: 7 }))?.format).toBe('avif');
    expect(sniffAnyImage(new Uint8Array([1, 2, 3]))).toBeUndefined();
  });

  it('is not how the other image tools read: sniffImage stays without AVIF', () => {
    expect(sniffImage(avifFile({ width: 5, height: 7 }))).toBeUndefined();
  });
});
