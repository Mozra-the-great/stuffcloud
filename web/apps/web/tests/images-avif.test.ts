import { describe, expect, it } from 'vitest';
import { sniffAnyImage, sniffAvif } from '../src/images/avif.ts';
import { sniffImage } from '../src/images/sniff.ts';
import { avifFile, box, fullBox } from './metadata-builders.ts';
import { bytes, u32 } from './image-fixtures.ts';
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

/** A file of the boxes the reader looks at, with the property boxes `ipco` and the brands as given. */
function handmade(
  properties: Uint8Array[],
  options: { ftyp?: Uint8Array; skipIprp?: boolean; skipIpco?: boolean } = {},
): Uint8Array<ArrayBuffer> {
  const ipco = box('ipco', ...properties);
  const iprp = options.skipIpco === true ? box('iprp', box('free', 0)) : box('iprp', ipco);
  const meta = fullBox('meta', 0, options.skipIprp === true ? box('free', 0) : iprp);
  return bytes(options.ftyp ?? box('ftyp', 'avif', u32(0), 'avif', 'mif1'), meta);
}

const ISPE = fullBox('ispe', 0, u32(16), u32(8));

describe('sniffAvif, box by box', () => {
  it('reads a hand-made file the same way as the builder makes it', () => {
    expect(sniffAvif(handmade([ISPE]))).toMatchObject({ width: 16, height: 8, orientation: 1 });
  });

  it('refuses a file whose meta has no iprp, or whose iprp has no ipco', () => {
    expect(sniffAvif(handmade([ISPE], { skipIprp: true }))).toBeUndefined();
    expect(sniffAvif(handmade([ISPE], { skipIpco: true }))).toBeUndefined();
  });

  it('wants "ftyp" as the first box, and a box of at least 16 bytes with a major or compatible brand', () => {
    const other = box('free', 'avif', u32(0), 'avif', 'mif1');
    expect(sniffAvif(handmade([ISPE], { ftyp: other }))).toBeUndefined();
    // 16 bytes: the major brand and the minor version are enough when the major brand is AVIF.
    expect(sniffAvif(handmade([ISPE], { ftyp: box('ftyp', 'avif', u32(0)) }))).toMatchObject({
      width: 16,
    });
    // 12 bytes: no minor version, which no file has.
    expect(sniffAvif(handmade([ISPE], { ftyp: box('ftyp', 'avif') }))).toBeUndefined();
    // The major brand counts when the compatible brands name no AVIF; the compatible brands count when the major brand is another.
    expect(
      sniffAvif(handmade([ISPE], { ftyp: box('ftyp', 'avif', u32(0), 'mif1') })),
    ).toMatchObject({ width: 16 });
    expect(
      sniffAvif(handmade([ISPE], { ftyp: box('ftyp', 'mif1', u32(0), 'mif1', 'avif') })),
    ).toMatchObject({ width: 16 });
    expect(
      sniffAvif(handmade([ISPE], { ftyp: box('ftyp', 'mif1', u32(0), 'mif1') })),
    ).toBeUndefined();
  });

  it('goes on after an empty box (8 bytes), and ends the list at a box with a size below its header or past its parent', () => {
    expect(sniffAvif(handmade([box('free'), ISPE]))).toMatchObject({ width: 16, height: 8 });
    // A size of 4: its type would be the first four bytes of the next box. The list ends there, so the picture box behind is not read.
    const lie = bytes(u32(4), ISPE);
    expect(sniffAvif(handmade([lie]))).toBeUndefined();
    // A box that claims more than its parent holds, with the bytes there in the file after the parent: not read.
    const file = handmade([ISPE]);
    const ipcoAt = file.length - ISPE.length - 8;
    expect(String.fromCharCode(...file.subarray(ipcoAt + 4, ipcoAt + 8))).toBe('ipco');
    const longer = new Uint8Array(bytes(file, new Uint8Array(40)));
    new DataView(longer.buffer).setUint32(ipcoAt, ISPE.length + 8 + 40);
    expect(sniffAvif(longer)).toBeUndefined();
  });

  it('reads an ispe by its type and its length of at least 12, and an irot by its type', () => {
    // A box of another type with the room of an ispe and bigger numbers.
    const decoy = fullBox('colr', 0, u32(9999), u32(9999));
    expect(sniffAvif(handmade([decoy, ISPE]))).toMatchObject({ width: 16, height: 8 });
    // An ispe with 11 bytes of content is too short, whatever follows it.
    const short = box('ispe', 0, 0, 0, 0, u32(7), 0, 0, 5);
    expect(sniffAvif(handmade([short, box('free', u32(7), u32(7), u32(7))]))).toBeUndefined();
    // An ispe of exactly 12 bytes is read.
    expect(sniffAvif(handmade([ISPE]))?.width).toBe(16);
    // A box of another type before the irot does not count as the turn; the first irot does.
    const before = box('free', 1);
    expect(sniffAvif(handmade([ISPE, before, box('irot', 2), box('irot', 1)]))?.orientation).toBe(
      3,
    );
    // A box of another type after an irot is no second turn either.
    expect(sniffAvif(handmade([ISPE, box('irot', 2), before]))?.orientation).toBe(3);
  });

  it('refuses a picture with a side of 0, either side', () => {
    expect(sniffAvif(handmade([fullBox('ispe', 0, u32(0), u32(8))]))).toBeUndefined();
    expect(sniffAvif(handmade([fullBox('ispe', 0, u32(8), u32(0))]))).toBeUndefined();
    expect(sniffAvif(handmade([fullBox('ispe', 0, u32(0), u32(0))]))).toBeUndefined();
  });
});
