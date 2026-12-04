import { describe, expect, it } from 'vitest';
import { attempt, ShortRead, sniffImage } from '../../src/tools/images-to-pdf/sniff.ts';
import {
  bmp,
  bytes,
  exif,
  gif,
  jpeg,
  jpegTurned,
  orientationExif,
  png,
  segment,
  u16,
  webp,
} from '../image-fixtures.ts';

/** Every prefix shorter than `needed` bytes is a file that ends too early: none is an image. */
function prefixesAreRefused(file: Uint8Array, needed: number): void {
  for (let length = 0; length < needed; length += 1) {
    expect(sniffImage(file.subarray(0, length)), `a ${String(length)}-byte prefix`).toBeUndefined();
  }
  expect(sniffImage(file.subarray(0, needed))).toBeDefined();
}

describe('sniffImage: formats and sizes', () => {
  it('reads a PNG from its IHDR chunk', () => {
    expect(sniffImage(png(640, 480))).toEqual({
      format: 'png',
      width: 640,
      height: 480,
      orientation: 1,
      channels: 0,
    });
    expect(sniffImage(png(70000, 3))).toMatchObject({ width: 70000, height: 3 });
  });

  it('reads a GIF of either version, with little-endian sizes', () => {
    expect(sniffImage(gif(300, 200, '89a'))).toMatchObject({
      format: 'gif',
      width: 300,
      height: 200,
    });
    expect(sniffImage(gif(65535, 1, '87a'))).toMatchObject({
      format: 'gif',
      width: 65535,
      height: 1,
    });
  });

  it('reads the three kinds of BMP header', () => {
    expect(sniffImage(bmp(100, 50))).toMatchObject({ format: 'bmp', width: 100, height: 50 });
    // A negative height means the rows are stored top-down.
    expect(sniffImage(bmp(100, -50))).toMatchObject({ format: 'bmp', width: 100, height: 50 });
    expect(sniffImage(bmp(120, 60, 'os2'))).toMatchObject({
      format: 'bmp',
      width: 120,
      height: 60,
    });
  });

  it('refuses a BMP header of a size no version has, or with a width of zero or less', () => {
    const odd = bmp(100, 50);
    new DataView(odd.buffer).setUint32(14, 39, true);
    expect(sniffImage(odd)).toBeUndefined();
    new DataView(odd.buffer).setUint32(14, 40, true);
    expect(sniffImage(odd)).toBeDefined();
    const negative = bmp(100, 50);
    new DataView(negative.buffer).setInt32(18, -100, true);
    expect(sniffImage(negative)).toBeUndefined();
  });

  it('reads the three kinds of WebP', () => {
    expect(sniffImage(webp('lossy', 321, 123))).toMatchObject({
      format: 'webp',
      width: 321,
      height: 123,
    });
    expect(sniffImage(webp('lossless', 321, 123))).toMatchObject({
      format: 'webp',
      width: 321,
      height: 123,
    });
    expect(sniffImage(webp('extended', 321, 123))).toMatchObject({
      format: 'webp',
      width: 321,
      height: 123,
    });
    // The widest sizes each kind can hold.
    expect(sniffImage(webp('lossless', 16384, 16384))).toMatchObject({
      width: 16384,
      height: 16384,
    });
    expect(sniffImage(webp('extended', 2 ** 24, 2 ** 24))).toMatchObject({
      width: 2 ** 24,
      height: 2 ** 24,
    });
    expect(sniffImage(webp('lossy', 16383, 16383))).toMatchObject({ width: 16383, height: 16383 });
  });

  it('keeps the 14 bits of a lossy WebP size and ignores the scale bits above them', () => {
    const scaled = webp('lossy', 100, 50);
    new DataView(scaled.buffer).setUint16(26, 100 | 0xc000, true);
    new DataView(scaled.buffer).setUint16(28, 50 | 0x4000, true);
    expect(sniffImage(scaled)).toMatchObject({ width: 100, height: 50 });
  });

  it('refuses a WebP that is none of the three kinds, or lacks its marks', () => {
    const lossless = webp('lossless', 10, 10);
    lossless[20] = 0x2e;
    expect(sniffImage(lossless)).toBeUndefined();
    const lossy = webp('lossy', 10, 10);
    lossy[25] = 0x2b;
    expect(sniffImage(lossy)).toBeUndefined();
    const unknown = webp('lossy', 10, 10);
    unknown.set(bytes('VP8Z'), 12);
    expect(sniffImage(unknown)).toBeUndefined();
    const notWebp = webp('lossy', 10, 10);
    notWebp.set(bytes('WEBX'), 8);
    expect(sniffImage(notWebp)).toBeUndefined();
    expect(sniffImage(bytes('RIFF', new Uint8Array(40)))).toBeUndefined();
  });

  it('refuses a size of zero, in every format', () => {
    expect(sniffImage(png(0, 5))).toBeUndefined();
    expect(sniffImage(png(5, 0))).toBeUndefined();
    expect(sniffImage(gif(0, 5))).toBeUndefined();
    expect(sniffImage(gif(5, 0))).toBeUndefined();
    expect(sniffImage(bmp(0, 5))).toBeUndefined();
    expect(sniffImage(bmp(5, 0))).toBeUndefined();
    expect(sniffImage(jpeg({ width: 0, height: 5 }))).toBeUndefined();
    expect(sniffImage(jpeg({ width: 5, height: 0 }))).toBeUndefined();
  });

  it('does not mistake a lossy WebP whose frame tag looks like the lossless mark', () => {
    const lossy = webp('lossy', 321, 123);
    lossy[20] = 0x2f;
    expect(sniffImage(lossy)).toMatchObject({ format: 'webp', width: 321, height: 123 });
    // And a lossless one that has no mark is not read.
    const lossless = webp('lossless', 10, 10);
    lossless[20] = 0x2e;
    expect(sniffImage(lossless)).toBeUndefined();
  });

  it('refuses what it cannot tell from its first bytes', () => {
    expect(sniffImage(bytes())).toBeUndefined();
    expect(sniffImage(bytes('hello world, this is text'))).toBeUndefined();
    expect(sniffImage(bytes('%PDF-1.7 and more bytes to be long enough'))).toBeUndefined();
    expect(sniffImage(bytes('<svg xmlns="http://www.w3.org/2000/svg"/>'))).toBeUndefined();
    expect(sniffImage(bytes('GIF90a', new Uint8Array(10)))).toBeUndefined();
    expect(sniffImage(bytes([0xff], new Uint8Array(40)))).toBeUndefined();
  });

  it('needs the whole signature of a PNG and the IHDR chunk of length 13', () => {
    const wrongName = png(5, 5);
    wrongName.set(bytes('IHDX'), 12);
    expect(sniffImage(wrongName)).toBeUndefined();
    const wrongLength = png(5, 5);
    wrongLength[11] = 12;
    expect(sniffImage(wrongLength)).toBeUndefined();
    const wrongSignature = png(5, 5);
    wrongSignature[7] = 0x0b;
    expect(sniffImage(wrongSignature)).toBeUndefined();
  });

  it('never accepts a header that ends before its size', () => {
    prefixesAreRefused(png(10, 20), 24);
    prefixesAreRefused(gif(10, 20), 10);
    prefixesAreRefused(bmp(10, 20), 26);
    prefixesAreRefused(bmp(10, 20, 'os2'), 22);
    prefixesAreRefused(webp('lossy', 10, 20), 30);
    prefixesAreRefused(webp('lossless', 10, 20), 25);
    prefixesAreRefused(webp('extended', 10, 20), 30);
    // SOI, then the frame segment: marker, length, 6 bytes and 3 components of 3 bytes.
    prefixesAreRefused(jpeg({ width: 10, height: 20 }), 21);
  });

  it('reads a view into a larger buffer, not the buffer', () => {
    const inner = png(33, 44);
    const outer = new Uint8Array(100);
    outer.set(inner, 40);
    expect(sniffImage(outer.subarray(40))).toMatchObject({ format: 'png', width: 33, height: 44 });
    const photo = jpegTurned(30, 20, 6);
    const padded = new Uint8Array(photo.length + 9);
    padded.set(photo, 9);
    expect(sniffImage(padded.subarray(9))).toMatchObject({ width: 30, height: 20, orientation: 6 });
  });
});

/** A GIF with a global colour table of 4 colours, an extension and then a frame at `left`, `top`. */
function gifWithFrame(
  screen: [number, number],
  frame: { left: number; top: number; width: number; height: number },
  options: { table?: boolean; blocks?: Uint8Array } = {},
): Uint8Array<ArrayBuffer> {
  const table = options.table ?? true;
  return bytes(
    'GIF89a',
    u16(screen[0], true),
    u16(screen[1], true),
    [table ? 0x81 : 0x00, 0, 0],
    table ? new Uint8Array(12) : [],
    // A graphic control extension: label, one sub-block of 4 bytes, the end.
    options.blocks ?? bytes(0x21, 0xf9, 4, 0, 0, 0, 0, 0),
    [0x2c],
    u16(frame.left, true),
    u16(frame.top, true),
    u16(frame.width, true),
    u16(frame.height, true),
    [0],
  );
}

describe('sniffImage: the first frame of a GIF', () => {
  it('takes the frame when it reaches beyond the logical screen, on either side', () => {
    const wide = gifWithFrame([10, 10], { left: 0, top: 0, width: 60000, height: 5 });
    expect(sniffImage(wide)).toMatchObject({ format: 'gif', width: 60000, height: 10 });
    const tall = gifWithFrame([10, 10], { left: 0, top: 0, width: 5, height: 60000 });
    expect(sniffImage(tall)).toMatchObject({ width: 10, height: 60000 });
    const moved = gifWithFrame([10, 10], { left: 100, top: 200, width: 5, height: 5 });
    expect(sniffImage(moved)).toMatchObject({ width: 105, height: 205 });
  });

  it('keeps the screen when the frame is inside it, or equal to it', () => {
    expect(
      sniffImage(gifWithFrame([50, 40], { left: 5, top: 5, width: 10, height: 10 })),
    ).toMatchObject({
      width: 50,
      height: 40,
    });
    expect(
      sniffImage(gifWithFrame([50, 40], { left: 0, top: 0, width: 50, height: 40 })),
    ).toMatchObject({
      width: 50,
      height: 40,
    });
  });

  it('works without a colour table and with extensions made of several sub-blocks', () => {
    const plain = gifWithFrame(
      [1, 1],
      { left: 0, top: 0, width: 300, height: 200 },
      { table: false },
    );
    expect(sniffImage(plain)).toMatchObject({ width: 300, height: 200 });
    const blocks = bytes(0x21, 0xfe, 3, 'abc', 2, 'de', 0, 0x21, 0xf9, 4, 0, 0, 0, 0, 0);
    const commented = gifWithFrame(
      [1, 1],
      { left: 0, top: 0, width: 300, height: 200 },
      { blocks },
    );
    expect(sniffImage(commented)).toMatchObject({ width: 300, height: 200 });
    const none = gifWithFrame(
      [1, 1],
      { left: 0, top: 0, width: 300, height: 200 },
      { blocks: bytes() },
    );
    expect(sniffImage(none)).toMatchObject({ width: 300, height: 200 });
  });

  it('knows a colour table of two colours (the smallest) and the end of the sub-blocks', () => {
    const small = gifWithFrame([1, 1], { left: 0, top: 0, width: 77, height: 66 });
    // Packed byte 0x80: a table of 2 colours, 6 bytes instead of 12.
    const two = bytes(
      small.subarray(0, 10),
      0x80,
      small.subarray(11, 13),
      new Uint8Array(6),
      small.subarray(25),
    );
    expect(sniffImage(two)).toMatchObject({ width: 77, height: 66 });
    // Without the table flag the same bytes are read as blocks right after the header.
    const none = bytes(small.subarray(0, 10), 0x00, small.subarray(11, 13), small.subarray(25));
    expect(sniffImage(none)).toMatchObject({ width: 77, height: 66 });
  });

  it('takes a frame on a screen of size zero (the frame is the picture)', () => {
    expect(
      sniffImage(gifWithFrame([0, 0], { left: 0, top: 0, width: 20, height: 10 })),
    ).toMatchObject({
      width: 20,
      height: 10,
    });
  });

  it('falls back to the screen where the data ends or is not a frame', () => {
    const full = gifWithFrame([10, 10], { left: 0, top: 0, width: 500, height: 500 });
    // Cut anywhere before the frame header is complete: the screen it is.
    const frameStart = full.length - 10;
    // (The frame is known from its marker and 8 bytes: left, top, width and height.)
    for (let length = 10; length < frameStart + 9; length += 1) {
      expect(sniffImage(full.subarray(0, length)), `${String(length)} bytes`).toMatchObject({
        width: 10,
        height: 10,
      });
    }
    expect(sniffImage(full.subarray(0, frameStart + 9))).toMatchObject({
      width: 500,
      height: 500,
    });
    expect(sniffImage(full.subarray(0, frameStart + 8))).toMatchObject({ width: 10, height: 10 });
    // The trailer, or a byte that is no block at all, before any frame.
    const trailer = gifWithFrame(
      [10, 10],
      { left: 0, top: 0, width: 500, height: 500 },
      { blocks: bytes(0x3b, 0x00, 0x00) },
    );
    expect(sniffImage(trailer)).toMatchObject({ width: 10, height: 10 });
    const odd = gifWithFrame(
      [10, 10],
      { left: 0, top: 0, width: 500, height: 500 },
      { blocks: bytes(0x99, 0x00, 0x00) },
    );
    expect(sniffImage(odd)).toMatchObject({ width: 10, height: 10 });
  });
});

describe('sniffImage: JPEG', () => {
  it('reads the size and the channels of baseline, extended and progressive frames', () => {
    for (const frame of [0xc0, 0xc1, 0xc2]) {
      expect(sniffImage(jpeg({ width: 4000, height: 3000, frame }))).toEqual({
        format: 'jpeg',
        width: 4000,
        height: 3000,
        orientation: 1,
        channels: 3,
      });
    }
    expect(sniffImage(jpeg({ width: 5, height: 6, channels: 1 }))).toMatchObject({ channels: 1 });
    expect(sniffImage(jpeg({ width: 5, height: 6, channels: 4 }))).toMatchObject({ channels: 4 });
    expect(sniffImage(jpeg({ width: 65535, height: 65535 }))).toMatchObject({
      width: 65535,
      height: 65535,
    });
  });

  it('refuses the kinds of JPEG no viewer or browser reads', () => {
    for (const frame of [0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf]) {
      expect(
        sniffImage(jpeg({ width: 5, height: 5, frame })),
        `frame ${frame.toString(16)}`,
      ).toBeUndefined();
    }
  });

  it('skips the segments that are not frames, also those whose marker is near a frame marker', () => {
    for (const marker of [0xc4, 0xc8, 0xcc, 0xdb, 0xe0, 0xfe]) {
      const file = jpeg({ width: 7, height: 8, before: [segment(marker, bytes(1, 2, 3))] });
      expect(sniffImage(file), `marker ${marker.toString(16)}`).toMatchObject({
        width: 7,
        height: 8,
      });
    }
  });

  it('skips fill bytes and markers without a length', () => {
    const base = jpeg({ width: 7, height: 8 });
    for (const lone of [[0x01], [0xd0], [0xd7], [0xd8], [0xff]]) {
      const file = bytes(
        [0xff, 0xd8],
        [0xff, ...lone.slice(0, 1)].slice(lone[0] === 0xff ? 1 : 0),
        base.subarray(2),
      );
      expect(sniffImage(file), `lone ${lone[0]?.toString(16)}`).toMatchObject({
        width: 7,
        height: 8,
      });
    }
    const filled = bytes(0xff, 0xd8, 0xff, 0xff, 0xff, 0xff, 0xe0, u16(4), 1, 2, base.subarray(2));
    expect(sniffImage(filled)).toMatchObject({ width: 7, height: 8 });
  });

  it('refuses a file that ends or starts its scan before any frame', () => {
    expect(sniffImage(bytes(0xff, 0xd8, 0xff, 0xd9, new Uint8Array(10)))).toBeUndefined();
    expect(
      sniffImage(bytes(0xff, 0xd8, segment(0xda, bytes(1, 2, 3)), new Uint8Array(10))),
    ).toBeUndefined();
    expect(sniffImage(bytes(0xff, 0xd8))).toBeUndefined();
  });

  it('stops at the end or the scan before a frame, even when a frame follows', () => {
    const frame = jpeg({ width: 7, height: 8 }).subarray(2);
    for (const marker of [0xd9, 0xda]) {
      expect(sniffImage(bytes(0xff, 0xd8, 0xff, marker, u16(2), frame))).toBeUndefined();
    }
    // The same bytes with a marker that is none of those are skipped.
    expect(sniffImage(bytes(0xff, 0xd8, 0xff, 0xdb, u16(2), frame))).toMatchObject({
      width: 7,
      height: 8,
    });
  });

  it('refuses a segment that says it is shorter than its own length field', () => {
    const frame = jpeg({ width: 7, height: 8 }).subarray(2);
    for (const length of [0, 1]) {
      expect(sniffImage(bytes(0xff, 0xd8, 0xff, 0xe0, u16(length), frame))).toBeUndefined();
    }
    expect(sniffImage(bytes(0xff, 0xd8, 0xff, 0xe0, u16(2), frame))).toMatchObject({
      width: 7,
      height: 8,
    });
  });

  it('refuses a damaged marker structure', () => {
    // Not a marker where one must be.
    expect(sniffImage(bytes(0xff, 0xd8, 0x00, 0x01, new Uint8Array(20)))).toBeUndefined();
    // A segment shorter than its own length field, and one that runs past the end.
    expect(sniffImage(bytes(0xff, 0xd8, 0xff, 0xe0, u16(1), new Uint8Array(20)))).toBeUndefined();
    expect(sniffImage(bytes(0xff, 0xd8, 0xff, 0xe0, u16(0), new Uint8Array(20)))).toBeUndefined();
    expect(sniffImage(bytes(0xff, 0xd8, 0xff, 0xe0, u16(40), new Uint8Array(10)))).toBeUndefined();
    // A segment of the smallest legal length is skipped.
    const small = jpeg({ width: 5, height: 5, before: [bytes(0xff, 0xe0, u16(2))] });
    expect(sniffImage(small)).toMatchObject({ width: 5, height: 5 });
  });

  it('accepts only 8 bits per sample and a complete frame header', () => {
    expect(sniffImage(jpeg({ width: 5, height: 5, precision: 12 }))).toBeUndefined();
    expect(sniffImage(jpeg({ width: 5, height: 5, precision: 8 }))).toBeDefined();
    // A frame header that is too short to hold height, width and channels.
    const short = bytes(0xff, 0xd8, 0xff, 0xc0, u16(7), 8, u16(5), u16(5), 3, new Uint8Array(4));
    expect(sniffImage(short)).toBeUndefined();
    const exact = bytes(0xff, 0xd8, 0xff, 0xc0, u16(8), 8, u16(5), u16(6), 3, new Uint8Array(4));
    expect(sniffImage(exact)).toMatchObject({ width: 6, height: 5 });
  });
});

describe('sniffImage: EXIF orientation of a JPEG', () => {
  it('reads every orientation, in both byte orders', () => {
    for (let value = 1; value <= 8; value += 1) {
      for (const little of [true, false]) {
        const file = jpeg({
          width: 30,
          height: 20,
          before: [segment(0xe1, orientationExif(value, little))],
        });
        expect(sniffImage(file)?.orientation, `value ${String(value)}`).toBe(value);
      }
    }
  });

  it("keeps the stored size: the turn is the caller's to apply", () => {
    expect(sniffImage(jpegTurned(30, 20, 6))).toMatchObject({
      width: 30,
      height: 20,
      orientation: 6,
    });
  });

  it('treats a value outside 1 to 8 as no turn', () => {
    for (const value of [0, 9, 255, 65535]) {
      expect(sniffImage(jpegTurned(30, 20, value))?.orientation, `value ${String(value)}`).toBe(1);
    }
  });

  it('wants a single 16-bit integer', () => {
    const wrongType = exif([{ tag: 0x0112, type: 4, count: 1, value: 6 }]);
    const wrongCount = exif([{ tag: 0x0112, type: 3, count: 2, value: 6 }]);
    for (const payload of [wrongType, wrongCount]) {
      const file = jpeg({ width: 30, height: 20, before: [segment(0xe1, payload)] });
      expect(sniffImage(file)?.orientation).toBe(1);
    }
  });

  it('finds the tag among other tags', () => {
    const payload = exif([
      { tag: 0x010f, type: 2, count: 4, value: 0 },
      { tag: 0x0110, type: 2, count: 4, value: 0 },
      { tag: 0x0112, type: 3, count: 1, value: 8 },
    ]);
    const file = jpeg({ width: 30, height: 20, before: [segment(0xe1, payload)] });
    expect(sniffImage(file)?.orientation).toBe(8);
    const without = exif([{ tag: 0x010f, type: 2, count: 4, value: 0 }]);
    expect(
      sniffImage(jpeg({ width: 3, height: 2, before: [segment(0xe1, without)] }))?.orientation,
    ).toBe(1);
    expect(
      sniffImage(jpeg({ width: 3, height: 2, before: [segment(0xe1, exif([]))] }))?.orientation,
    ).toBe(1);
  });

  it('refuses an EXIF block that is not one', () => {
    const cases = [
      exif([{ tag: 0x0112, type: 3, count: 1, value: 6 }], { signature: 'Exig\0\0' }),
      exif([{ tag: 0x0112, type: 3, count: 1, value: 6 }], { signature: 'Exif\0\u0001' }),
      exif([{ tag: 0x0112, type: 3, count: 1, value: 6 }], { order: 'IM' }),
      exif([{ tag: 0x0112, type: 3, count: 1, value: 6 }], { magic: 43 }),
      exif([{ tag: 0x0112, type: 3, count: 1, value: 6 }], { directory: 1000 }),
      exif([{ tag: 0x010f, type: 3, count: 1, value: 6 }], { claimed: 50 }),
      bytes('Exif\0\0II'),
      bytes('Exif'),
    ];
    for (const [at, payload] of cases.entries()) {
      const file = jpeg({ width: 30, height: 20, before: [segment(0xe1, payload)] });
      expect(sniffImage(file), `case ${String(at)}`).toMatchObject({
        width: 30,
        height: 20,
        orientation: 1,
      });
    }
  });

  it('keeps the first orientation that says something and ignores later EXIF blocks', () => {
    const file = jpeg({
      width: 30,
      height: 20,
      before: [segment(0xe1, orientationExif(6)), segment(0xe1, orientationExif(3))],
    });
    expect(sniffImage(file)?.orientation).toBe(6);
    const later = jpeg({
      width: 30,
      height: 20,
      before: [segment(0xe1, orientationExif(1)), segment(0xe1, orientationExif(3))],
    });
    expect(sniffImage(later)?.orientation).toBe(3);
  });

  it('reads an EXIF block that ends exactly at its last entry, and not one that is cut', () => {
    const entry = [{ tag: 0x0112, type: 3, count: 1, value: 6 }];
    const full = exif(entry);
    // The block without the 4-byte "next directory" field and the 2 padding bytes after the value
    // still holds the entry completely.
    const trimmed = full.subarray(0, full.length - 6);
    expect(
      sniffImage(jpeg({ width: 3, height: 2, before: [segment(0xe1, trimmed)] }))?.orientation,
    ).toBe(6);
    const cut = full.subarray(0, full.length - 7);
    expect(
      sniffImage(jpeg({ width: 3, height: 2, before: [segment(0xe1, cut)] }))?.orientation,
    ).toBe(1);
  });

  it('reads an EXIF block whose directory is the last thing it holds', () => {
    // 6 (signature) + 8 (TIFF header) = 14 bytes, then the count: a directory that claims one entry but has none.
    const header = exif([], { claimed: 1 }).subarray(0, 14 + 2);
    const file = jpeg({ width: 3, height: 2, before: [segment(0xe1, header)] });
    expect(sniffImage(file)?.orientation).toBe(1);
    // A directory that starts right at the end.
    const atEnd = exif([], { directory: 8 }).subarray(0, 14);
    expect(
      sniffImage(jpeg({ width: 3, height: 2, before: [segment(0xe1, atEnd)] }))?.orientation,
    ).toBe(1);
  });
});

describe('sniffImage: the last checks of each reader', () => {
  const frame = jpeg({ width: 7, height: 8 }).subarray(2);

  it('does not read a RIFF file that is no WebP, nor a WebP without the RIFF mark', () => {
    const notRiff = webp('lossy', 10, 10);
    notRiff.set(bytes('RIFX'), 0);
    expect(sniffImage(notRiff)).toBeUndefined();
    expect(sniffImage(webp('lossy', 10, 10))).toBeDefined();
  });

  it('reads a byte order mark that is neither II nor MM as no EXIF', () => {
    // The directory is written big-endian and valid; only the mark ("IM") is wrong.
    const entry = [{ tag: 0x0112, type: 3, count: 1, value: 6 }];
    const wrong = exif(entry, { little: false, order: 'IM' });
    const file = jpeg({ width: 30, height: 20, before: [segment(0xe1, wrong)] });
    expect(sniffImage(file)?.orientation).toBe(1);
    const right = exif(entry, { little: false });
    expect(
      sniffImage(jpeg({ width: 30, height: 20, before: [segment(0xe1, right)] }))?.orientation,
    ).toBe(6);
  });

  it('reads only as many directory entries as the directory says', () => {
    // What follows the last entry looks like an orientation entry; it is the next-directory field.
    const none = exif([{ tag: 0x0112, type: 3, count: 1, value: 6 }], { claimed: 0 });
    expect(
      sniffImage(jpeg({ width: 30, height: 20, before: [segment(0xe1, none)] }))?.orientation,
    ).toBe(1);
    const one = exif(
      [
        { tag: 0x010f, type: 2, count: 1, value: 0 },
        { tag: 0x0112, type: 3, count: 1, value: 6 },
      ],
      {
        claimed: 1,
      },
    );
    expect(
      sniffImage(jpeg({ width: 30, height: 20, before: [segment(0xe1, one)] }))?.orientation,
    ).toBe(1);
  });

  it('takes a byte that starts no marker for the end of the markers, even when a frame follows', () => {
    const file = bytes(0xff, 0xd8, [0x00, 0xe0, 0x00, 0x02], frame);
    expect(sniffImage(file)).toBeUndefined();
  });

  it('refuses every other kind of frame, even when a baseline frame follows it', () => {
    for (const marker of [0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf]) {
      const other = segment(marker, bytes(8, [0, 5], [0, 5], 1, [1, 0x11, 0]));
      expect(sniffImage(bytes(0xff, 0xd8, other, frame)), marker.toString(16)).toBeUndefined();
    }
  });

  it('takes a segment for a frame only by its marker, whatever its bytes look like', () => {
    // Decoys that look like a frame of 1 x 2 pixels, with markers on both sides of the frame markers.
    const look = bytes(8, [0, 2], [0, 1], 3, [1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
    for (const marker of [0xb0, 0xbf, 0xc4, 0xc8, 0xcc, 0xdb, 0xe0]) {
      const file = bytes(0xff, 0xd8, segment(marker, look), frame);
      expect(sniffImage(file), marker.toString(16)).toMatchObject({ width: 7, height: 8 });
    }
  });

  it('keeps the orientation that was read when other segments follow the EXIF one', () => {
    const file = jpeg({
      width: 30,
      height: 20,
      before: [
        segment(0xe1, orientationExif(6)),
        segment(0xfe, bytes('comment')),
        segment(0xe2, bytes('profile')),
      ],
    });
    expect(sniffImage(file)?.orientation).toBe(6);
  });

  it('knows the end of a GIF block list from a block it does not know, even with a frame after it', () => {
    // (the cases are in the GIF tests above; this one checks the trailer byte on its own)
    expect(sniffImage(bytes('GIF89a', u16(3, true), u16(4, true), [0, 0, 0], 0x3b))).toMatchObject({
      width: 3,
      height: 4,
    });
  });
});

describe('attempt', () => {
  const fail = (error: Error): number => {
    throw error;
  };

  it('turns a read past the end into undefined, and lets every other error through', () => {
    expect(attempt(() => 5)).toBe(5);
    expect(attempt(() => fail(new ShortRead()))).toBeUndefined();
    expect(() => attempt(() => fail(new Error('something else')))).toThrow('something else');
    expect(() => attempt(() => fail(new TypeError('not a short read')))).toThrow(TypeError);
  });
});

describe('sniffImage: only APP1 holds the EXIF block', () => {
  it('ignores an EXIF payload in any other segment', () => {
    for (const marker of [0xe0, 0xe2, 0xed, 0xfe, 0xdb]) {
      const file = jpeg({
        width: 30,
        height: 20,
        before: [segment(marker, orientationExif(6))],
      });
      expect(sniffImage(file)?.orientation, marker.toString(16)).toBe(1);
    }
  });
});
