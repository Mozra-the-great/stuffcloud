import { describe, expect, it } from 'vitest';
import { JpegStructureError, stripJpegSegments } from '../src/images/jpeg-segments.ts';
import { stripMetadata } from '../src/images/strip.ts';
import { stripWebpChunks, WebpStructureError } from '../src/images/webp-chunks.ts';
import { bytes, jpeg, segment, u32 } from './image-fixtures.ts';
import { jpegWith, pngOf, pngWith, tiffBlock, webpWith, type Wanted } from './metadata-builders.ts';
import { isClean, readMetadata } from './metadata-reader.ts';
import { flat, random, whole } from './raster-helpers.ts';

const EVERYTHING: Wanted = {
  orientation: 6,
  gps: true,
  thumbnail: true,
  xmp: true,
  icc: true,
  text: true,
};

/** A RIFF chunk of a WebP file: name, size (little endian), data and the padding byte of an odd size. */
function chunk(name: string, data: number[] | Uint8Array): Uint8Array<ArrayBuffer> {
  return bytes(name, u32(data.length, true), data, data.length % 2 === 1 ? [0] : []);
}

function riff(...chunks: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const body = bytes('WEBP', ...chunks);
  return bytes('RIFF', u32(body.length, true), body);
}

/** `VP8X` data: flags, then width and height minus one as 24 bits each. */
function vp8x(flags: number, width: number, height: number): Uint8Array<ArrayBuffer> {
  const w = width - 1;
  const h = height - 1;
  return chunk('VP8X', [
    flags,
    0,
    0,
    0,
    w & 255,
    (w >> 8) & 255,
    (w >> 16) & 255,
    h & 255,
    (h >> 8) & 255,
    (h >> 16) & 255,
  ]);
}

const PICTURE = [1, 2, 3, 4, 5, 6];
const LOSSY = chunk('VP8 ', PICTURE);
const LOSSLESS = chunk('VP8L', [0x2f, 7, 0, 0, 0, 1]);

describe('stripJpegSegments', () => {
  const base = jpeg({ width: 40, height: 30 });

  it('leaves a file that has only the picture byte for byte as it is', () => {
    expect(stripJpegSegments(base)).toEqual(base);
    expect(stripJpegSegments(base)).not.toBe(base);
  });

  it('takes every kind of metadata off and leaves exactly the picture', () => {
    const dirty = jpegWith(base, EVERYTHING);
    expect(isClean(readMetadata(dirty))).toBe(false);
    const clean = stripJpegSegments(dirty);
    expect(clean).toEqual(base);
    expect(readMetadata(clean).found).toEqual([]);
  });

  it.each([
    ['EXIF', { orientation: 3 }],
    ['XMP', { xmp: true }],
    ['an ICC profile', { icc: true }],
    ['a comment and IPTC', { text: true }],
  ] as const)('takes %s off', (_name, wanted) => {
    expect(stripJpegSegments(jpegWith(base, wanted))).toEqual(base);
  });

  it('takes every application segment but APP0 and APP14, and comments, off', () => {
    for (let marker = 0xe1; marker <= 0xef; marker += 1) {
      const dirty = bytes(
        base.subarray(0, 2),
        segment(marker, bytes('Adobe-ish payload')),
        base.subarray(2),
      );
      const expected = marker === 0xee ? bytes(base.subarray(0, 2), base.subarray(2)) : base;
      expect(stripJpegSegments(dirty), marker.toString(16)).toEqual(expected);
    }
    expect(
      stripJpegSegments(bytes(base.subarray(0, 2), segment(0xfe, bytes('note')), base.subarray(2))),
    ).toEqual(base);
  });

  it('keeps a plain JFIF header and Adobe’s colour transform flag, and drops a JFIF header with a thumbnail, JFXX and a foreign APP0', () => {
    const jfif = segment(0xe0, bytes('JFIF\0', [1, 1, 0, 0, 1, 0, 1, 0, 0]));
    const adobe = segment(0xee, bytes('Adobe', [0, 100, 0, 0, 0, 0, 1]));
    const plain = bytes(base.subarray(0, 2), jfif, adobe, base.subarray(2));
    expect(stripJpegSegments(plain)).toEqual(plain);
    const thumb = segment(0xe0, bytes('JFIF\0', [1, 1, 0, 0, 1, 0, 1, 1, 1, 255, 0, 0]));
    expect(stripJpegSegments(bytes(base.subarray(0, 2), thumb, base.subarray(2)))).toEqual(base);
    const jfxx = segment(0xe0, bytes('JFXX\0', [0x10, 1, 2, 3, 4, 5, 6, 7, 8, 9]));
    expect(stripJpegSegments(bytes(base.subarray(0, 2), jfxx, base.subarray(2)))).toEqual(base);
    // The length of a JFIF header is exactly 16: one byte more or less goes.
    const longer = segment(0xe0, bytes('JFIF\0', [1, 1, 0, 0, 1, 0, 1, 0, 0, 9]));
    const shorter = segment(0xe0, bytes('JFIF\0', [1, 1, 0, 0, 1, 0, 1, 0]));
    expect(stripJpegSegments(bytes(base.subarray(0, 2), longer, base.subarray(2)))).toEqual(base);
    expect(stripJpegSegments(bytes(base.subarray(0, 2), shorter, base.subarray(2)))).toEqual(base);
    // Another name with the same length is no JFIF header, and no Adobe header either.
    const other = segment(0xe0, bytes('JFAF\0', [1, 1, 0, 0, 1, 0, 1, 0, 0]));
    expect(stripJpegSegments(bytes(base.subarray(0, 2), other, base.subarray(2)))).toEqual(base);
    const foreign = segment(0xee, bytes('Adobf', [0, 100, 0, 0, 0, 0, 1]));
    expect(stripJpegSegments(bytes(base.subarray(0, 2), foreign, base.subarray(2)))).toEqual(base);
    const longAdobe = segment(0xee, bytes('Adobe', [0, 100, 0, 0, 0, 0, 1, 9]));
    expect(stripJpegSegments(bytes(base.subarray(0, 2), longAdobe, base.subarray(2)))).toEqual(
      base,
    );
  });

  it('keeps the tables, the frame and every scan with its entropy-coded data, restart markers and stuffed bytes included', () => {
    const dqt = segment(0xdb, bytes(0, new Uint8Array(64).fill(3)));
    const dht = segment(0xc4, bytes(0, new Uint8Array(16), [0]));
    const frame = segment(0xc2, bytes(8, [0, 30, 0, 40], 1, [1, 0x11, 0]));
    const header = segment(0xda, bytes(1, 1, 0, 0, 63, 0));
    const scan = bytes([0x12, 0xff, 0x00, 0x34, 0xff, 0xd0, 0x56, 0xff, 0x00, 0xff, 0xd7, 0x78]);
    const second = segment(0xda, bytes(1, 1, 0x10, 1, 5, 0x10));
    const file = bytes(
      [0xff, 0xd8],
      segment(0xe1, tiffBlock({ gps: true })),
      dqt,
      frame,
      dht,
      header,
      scan,
      segment(0xfe, bytes('between scans')),
      second,
      scan,
      [0xff, 0xd9],
    );
    expect(stripJpegSegments(file)).toEqual(
      bytes([0xff, 0xd8], dqt, frame, dht, header, scan, second, scan, [0xff, 0xd9]),
    );
  });

  it('accepts fill bytes before a marker, and a restart marker or TEM between segments', () => {
    const filled = bytes(
      base.subarray(0, 2),
      [0xff, 0xff, 0xff],
      segment(0xe1, bytes('x')).subarray(0),
      base.subarray(2),
    );
    expect(stripJpegSegments(filled)).toEqual(base);
    const lone = bytes(base.subarray(0, 2), [0xff, 0x01, 0xff, 0xd3], base.subarray(2));
    expect(stripJpegSegments(lone)).toEqual(lone);
  });

  it('keeps a segment whose length is exactly the two bytes of the length, and every marker without a length', () => {
    expect(
      stripJpegSegments(bytes(base.subarray(0, 2), [0xff, 0xdb, 0, 2], base.subarray(2))),
    ).toEqual(bytes(base.subarray(0, 2), [0xff, 0xdb, 0, 2], base.subarray(2)));
    // A comment of length 2 has no text and goes.
    expect(
      stripJpegSegments(bytes(base.subarray(0, 2), [0xff, 0xfe, 0, 2], base.subarray(2))),
    ).toEqual(base);
    for (const marker of [0x01, 0xd0, 0xd1, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7]) {
      // What follows is no length: read as one it would reach past the end of the file.
      const lone = bytes(base.subarray(0, 2), [0xff, marker], base.subarray(2));
      expect(stripJpegSegments(lone), marker.toString(16)).toEqual(lone);
    }
  });

  it('ends a scan at any marker that is not a restart marker, the tables between scans included', () => {
    const scan = bytes([0x12, 0xff, 0x00, 0x34, 0xff, 0xd0, 0x56, 0xff, 0xd7, 0x78]);
    const header = segment(0xda, bytes(1, 1, 0, 0, 63, 0));
    const frame = segment(0xc2, bytes(8, [0, 30, 0, 40], 1, [1, 0x11, 0]));
    for (const marker of [0xc4, 0xcf, 0xdb, 0xdd, 0xe1, 0xfe]) {
      const next = segment(marker, bytes('table'));
      const file = bytes([0xff, 0xd8], frame, header, scan, next, header, scan, [0xff, 0xd9]);
      const expected =
        (marker >= 0xe1 && marker <= 0xef) || marker === 0xfe
          ? bytes([0xff, 0xd8], frame, header, scan, header, scan, [0xff, 0xd9])
          : file;
      expect(stripJpegSegments(file), marker.toString(16)).toEqual(expected);
    }
  });

  it('keeps the entropy-coded data of a scan as it is: stuffed bytes, restart markers and fill bytes before a marker', () => {
    const header = segment(0xda, bytes(1, 1, 0, 0, 63, 0));
    const frame = segment(0xc2, bytes(8, [0, 30, 0, 40], 1, [1, 0x11, 0]));
    const scans = [
      [0x12, 0x34, 0x56],
      [0x12, 0xff, 0x00, 0x34],
      [0x12, 0xff, 0xff, 0xd0, 0x56],
      [0x12, 0xff, 0xff, 0xff, 0xd7, 0x56],
      [0x12, 0x34, 0xff],
      [0x12, 0x34, 0xff, 0xff],
    ];
    for (const data of scans) {
      const file = bytes([0xff, 0xd8], frame, header, data, [0xff, 0xd9]);
      // A trailing `FF` of the data is a fill byte of the end marker: it stays with the scan.
      expect(stripJpegSegments(file), JSON.stringify(data)).toEqual(file);
    }
  });

  it('refuses what hides after a segment or a scan: bytes that are no marker, a table with a length that lies', () => {
    const header = segment(0xda, bytes(1, 1, 0, 0, 63, 0));
    const frame = segment(0xc2, bytes(8, [0, 30, 0, 40], 1, [1, 0x11, 0]));
    const scan = [0x12, 0xff, 0x00, 0x34];
    expect(() =>
      stripJpegSegments(bytes([0xff, 0xd8], [0xff, 0xdb, 0, 2, 1, 2, 3], [0xff, 0xd9])),
    ).toThrow(JpegStructureError);
    expect(() =>
      stripJpegSegments(
        bytes([0xff, 0xd8], frame, header, scan, [0xff, 0xc4, 0xff, 0xff, 0], [0xff, 0xd9]),
      ),
    ).toThrow(JpegStructureError);
    expect(() => stripJpegSegments(bytes([0xff, 0xd8], frame, header, scan))).toThrow(
      JpegStructureError,
    );
  });

  it('keeps the segments that are the picture and drops every other marker, reserved ones included', () => {
    const structure = new Set([
      0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcc, 0xcd, 0xce, 0xcf,
      0xdb, 0xdc, 0xdd,
    ]);
    const lone = new Set([
      0x00,
      0x01,
      0xd8,
      0xd9,
      0xda,
      0xff,
      0xe0,
      0xee,
      ...Array.from({ length: 8 }, (_, n) => 0xd0 + n),
    ]);
    for (let marker = 0x02; marker <= 0xfe; marker += 1) {
      if (lone.has(marker)) {
        continue;
      }
      const file = bytes(base.subarray(0, 2), segment(marker, bytes('data')), base.subarray(2));
      expect(stripJpegSegments(file), marker.toString(16)).toEqual(
        structure.has(marker) ? file : base,
      );
    }
  });

  it('leaves random entropy-coded data untouched whatever metadata surrounds it (property)', () => {
    const next = random(20_261_213);
    const header = segment(0xda, bytes(1, 1, 0, 0, 63, 0));
    const frame = segment(0xc2, bytes(8, [0, 30, 0, 40], 1, [1, 0x11, 0]));
    for (let n = 0; n < 100; n += 1) {
      const data: number[] = [];
      for (let k = whole(next, 1, 60); k > 0; k -= 1) {
        const value = whole(next, 0, 255);
        data.push(value);
        if (value === 0xff) {
          data.push(0);
        } else if (next() < 0.15) {
          data.push(
            ...Array.from({ length: whole(next, 0, 2) }, () => 0xff),
            0xff,
            0xd0 + whole(next, 0, 7),
          );
        }
      }
      const plain = bytes([0xff, 0xd8], frame, header, data, [0xff, 0xd9]);
      const dirty = jpegWith(plain, EVERYTHING);
      expect(stripJpegSegments(dirty), JSON.stringify(data)).toEqual(plain);
    }
  });

  it('drops whatever follows the end marker, even another JPEG with all its metadata', () => {
    expect(stripJpegSegments(bytes(base, [1, 2, 3]))).toEqual(base);
    expect(stripJpegSegments(bytes(base, jpegWith(base, EVERYTHING)))).toEqual(base);
  });

  it('refuses what is no JPEG, what is cut off and what lies about its lengths', () => {
    const refused: [string, Uint8Array][] = [
      ['empty', new Uint8Array(0)],
      ['three bytes', new Uint8Array([0xff, 0xd8, 0xff])],
      ['png', pngOf(flat(2, 2, [0, 0, 0, 255]))],
      ['no start marker', bytes([0xff, 0xd9], base.subarray(2))],
      ['no end marker', base.subarray(0, base.length - 2)],
      ['only the start', bytes([0xff, 0xd8, 0xff, 0xd9, 0, 0]).subarray(0, 3)],
      [
        'garbage where a marker belongs',
        bytes(base.subarray(0, 2), [1, 2, 3, 4, 5, 6], base.subarray(2)),
      ],
      ['length below 2', bytes(base.subarray(0, 2), [0xff, 0xdb, 0, 1], base.subarray(2))],
      ['length zero', bytes(base.subarray(0, 2), [0xff, 0xdb, 0, 0], base.subarray(2))],
      ['segment past the end', bytes(base.subarray(0, 2), [0xff, 0xdb, 0xff, 0xff, 1, 2])],
      ['segment one byte past the end', bytes(base.subarray(0, 2), [0xff, 0xe1, 0, 6, 1, 2, 3])],
      ['marker without a length at the end', bytes(base.subarray(0, 2), [0xff, 0xdb])],
      [
        'a first byte that is no marker, with a plausible length after it',
        bytes(base.subarray(0, 2), [0x01, 0xdb, 0, 2], base.subarray(2)),
      ],
      [
        'a stuffed zero with a plausible length after it',
        bytes(base.subarray(0, 2), [0xff, 0x00, 0, 2], base.subarray(2)),
      ],
      [
        'a second start marker with a plausible length after it',
        bytes(base.subarray(0, 2), [0xff, 0xd8, 0, 2], base.subarray(2)),
      ],
      ['only the start marker', new Uint8Array([0xff, 0xd8])],
      ['a marker byte without its marker', new Uint8Array([0xff, 0xd8, 0xff])],
      ['first byte wrong', bytes([0x00, 0xd8], base.subarray(2))],
      ['a segment cut inside its length', bytes(base.subarray(0, 2), [0xff, 0xdb, 0])],
      [
        'a segment that ends exactly at the end of the file',
        bytes(base.subarray(0, 2), [0xff, 0xdb, 0, 2]),
      ],
      ['stuffed zero outside a scan', bytes(base.subarray(0, 2), [0xff, 0x00, 0xff, 0xd9])],
      ['a second start marker', bytes(base.subarray(0, 2), [0xff, 0xd8], base.subarray(2))],
      [
        'scan that never ends',
        bytes([0xff, 0xd8], segment(0xda, bytes(1, 1, 0, 0, 63, 0)), [1, 2, 3, 0xff, 0x00]),
      ],
    ];
    for (const [name, file] of refused) {
      expect(() => stripJpegSegments(file), name).toThrow(JpegStructureError);
    }
    expect(() => stripJpegSegments(new Uint8Array(0))).toThrow(
      'the file is not a well-formed JPEG',
    );
    expect(new JpegStructureError().name).toBe('JpegStructureError');
  });

  it('either strips or refuses every prefix of a file with metadata, and never fails any other way (property)', () => {
    const whole_ = jpegWith(base, EVERYTHING);
    for (let length = 0; length < whole_.length; length += 1) {
      let outcome: 'ok' | 'refused' = 'ok';
      try {
        const clean = stripJpegSegments(whole_.subarray(0, length));
        expect(isClean(readMetadata(clean))).toBe(true);
      } catch (error) {
        expect(error).toBeInstanceOf(JpegStructureError);
        outcome = 'refused';
      }
      // A file that is cut before its end marker is never passed on.
      if (length < whole_.length) {
        expect(outcome).toBe('refused');
      }
    }
  });

  it('gives the picture back for a hundred seeded files with a seeded set of metadata (property)', () => {
    const next = random(20_261_211);
    for (let n = 0; n < 100; n += 1) {
      const picture = jpeg({ width: whole(next, 1, 500), height: whole(next, 1, 500) });
      const wanted: Wanted = {
        orientation: whole(next, 1, 8),
        gps: next() < 0.5,
        thumbnail: next() < 0.5,
        xmp: next() < 0.5,
        icc: next() < 0.5,
        text: next() < 0.5,
      };
      const clean = stripJpegSegments(jpegWith(picture, wanted));
      expect(clean).toEqual(picture);
      expect(stripJpegSegments(clean)).toEqual(clean);
    }
  });
});

describe('stripWebpChunks', () => {
  it('leaves a plain file byte for byte as it is, lossy and lossless', () => {
    for (const picture of [LOSSY, LOSSLESS]) {
      const file = riff(picture);
      expect(stripWebpChunks(file)).toEqual(file);
      expect(stripWebpChunks(file)).not.toBe(file);
    }
  });

  it('turns the file of Chromium (extended header, profile, picture) into a plain one', () => {
    const chromium = riff(vp8x(0x20, 120, 80), chunk('ICCP', [1, 2, 3, 4]), LOSSY);
    expect(readMetadata(chromium).found).toEqual(['icc']);
    const clean = stripWebpChunks(chromium);
    expect(clean).toEqual(riff(LOSSY));
    expect(readMetadata(clean).found).toEqual([]);
  });

  it('takes every kind of metadata off', () => {
    const plain = riff(LOSSY);
    const dirty = webpWith(plain, 120, 80, EVERYTHING);
    expect(readMetadata(dirty).found).toEqual(
      expect.arrayContaining(['exif', 'gps', 'xmp', 'icc']),
    );
    const clean = stripWebpChunks(dirty);
    expect(clean).toEqual(plain);
    expect(readMetadata(clean).found).toEqual([]);
    const lossless = riff(LOSSLESS);
    expect(stripWebpChunks(webpWith(lossless, 120, 80, EVERYTHING))).toEqual(lossless);
  });

  it('keeps transparency next to a lossy picture: an extended header with the canvas size and that flag alone', () => {
    const alpha = chunk('ALPH', [0, 9, 9, 9, 9]);
    const dirty = riff(
      vp8x(0x20 | 0x10 | 0x08 | 0x04, 300, 200),
      chunk('ICCP', [1, 2, 3, 4]),
      alpha,
      LOSSY,
      chunk('EXIF', [1, 2, 3]),
      chunk('XMP ', [4, 5, 6, 7]),
    );
    const clean = stripWebpChunks(dirty);
    expect(clean).toEqual(riff(vp8x(0x10, 300, 200), alpha, LOSSY));
    expect(readMetadata(clean).found).toEqual([]);
    expect(readMetadata(clean).structure).toEqual(['VP8X', 'ALPH', 'VP8 ']);
  });

  it('clears the reserved bytes of the extended header too', () => {
    const header = vp8x(0x10, 300, 200);
    const noisy = new Uint8Array(header);
    noisy[9] = 7;
    noisy[10] = 8;
    noisy[11] = 9;
    const alpha = chunk('ALPH', [0, 1, 2, 3]);
    expect(stripWebpChunks(riff(noisy, alpha, LOSSY))).toEqual(riff(header, alpha, LOSSY));
  });

  it('drops the extended header of a lossless picture: transparency is in its bitstream', () => {
    expect(stripWebpChunks(riff(vp8x(0x10, 7, 1), LOSSLESS))).toEqual(riff(LOSSLESS));
  });

  it('drops chunks it does not know and keeps the padding of an odd picture chunk', () => {
    const odd = chunk('VP8 ', [1, 2, 3]);
    expect(odd.length).toBe(12);
    expect(stripWebpChunks(riff(chunk('abcd', [1, 2, 3, 4]), odd, chunk('zzzz', [9])))).toEqual(
      riff(odd),
    );
  });

  it('accepts a chunk without data at the very end and refuses one whose header or data the declared size cuts', () => {
    expect(stripWebpChunks(riff(LOSSY, chunk('abcd', [])))).toEqual(riff(LOSSY));
    const file = riff(LOSSY, chunk('abcd', [1, 2, 3, 4]));
    // The bytes are all there, the RIFF size declares less: a chunk header cut after 4 bytes, and a chunk whose data is cut.
    for (const [cut, name] of [
      [4, 'header cut'],
      [2, 'data cut'],
    ] as const) {
      const copy = new Uint8Array(file);
      const declared =
        new DataView(copy.buffer).getUint32(4, true) - (name === 'header cut' ? 8 : cut);
      new DataView(copy.buffer).setUint32(4, declared, true);
      expect(() => stripWebpChunks(copy), name).toThrow(WebpStructureError);
    }
    // A header that the size cuts exactly: `RIFF` size 8 `WEBP` `VP8 ` and nothing more.
    expect(() => stripWebpChunks(bytes('RIFF', u32(8, true), 'WEBP', 'VP8 '))).toThrow(
      WebpStructureError,
    );
  });

  it('writes an extended header of exactly ten bytes of data, and refuses any other length', () => {
    const alpha = chunk('ALPH', [0, 1, 2, 3]);
    const flags = [0x10, 0, 0, 0, 1, 0, 0, 1, 0, 0];
    for (const data of [flags.slice(0, 9), [...flags, 7, 7], [...flags, 7]]) {
      expect(() => stripWebpChunks(riff(chunk('VP8X', data), alpha, LOSSY))).toThrow(
        WebpStructureError,
      );
    }
    expect(stripWebpChunks(riff(chunk('VP8X', flags), alpha, LOSSY))).toEqual(
      riff(chunk('VP8X', flags), alpha, LOSSY),
    );
  });

  it('drops bytes after the size the file declares', () => {
    const file = riff(LOSSY);
    expect(stripWebpChunks(bytes(file, [1, 2, 3, 4]))).toEqual(file);
  });

  it('refuses what is no WebP, what is cut off and what lies about its sizes', () => {
    const file = riff(LOSSY);
    const withSize = (size: number): Uint8Array => {
      const copy = new Uint8Array(file);
      new DataView(copy.buffer).setUint32(4, size, true);
      return copy;
    };
    const refused: [string, Uint8Array][] = [
      ['empty', new Uint8Array(0)],
      ['eleven bytes', file.subarray(0, 11)],
      ['not RIFF', bytes('RIFX', file.subarray(4))],
      ['not WEBP', bytes(file.subarray(0, 8), 'WEBQ', file.subarray(12))],
      ['size past the file', withSize(file.length - 8 + 1)],
      ['size below the header', withSize(3)],
      ['chunk header cut', file.subarray(0, 12 + 7)],
      ['chunk data cut', file.subarray(0, file.length - 1)],
      ['chunk size past the end', bytes('RIFF', u32(16, true), 'WEBP', 'VP8 ', u32(100, true))],
      ['no picture', riff(chunk('EXIF', [1, 2]))],
      ['two pictures', riff(LOSSY, LOSSLESS)],
      ['an animation', riff(vp8x(0x02, 1, 1), chunk('ANIM', [0, 0, 0, 0, 0, 0]), LOSSY)],
      ['alpha next to a lossless picture', riff(vp8x(0x10, 1, 1), chunk('ALPH', [1]), LOSSLESS)],
      ['alpha without the extended header', riff(chunk('ALPH', [1]), LOSSY)],
      ['two alpha chunks', riff(vp8x(0x10, 1, 1), chunk('ALPH', [1]), chunk('ALPH', [2]), LOSSY)],
      [
        'alpha with a short extended header',
        riff(chunk('VP8X', [0x10, 0, 0, 0]), chunk('ALPH', [1]), LOSSY),
      ],
    ];
    for (const [name, input] of refused) {
      expect(() => stripWebpChunks(input), name).toThrow(WebpStructureError);
    }
    expect(() => stripWebpChunks(new Uint8Array(0))).toThrow('the file is not a well-formed WebP');
    expect(new WebpStructureError().name).toBe('WebpStructureError');
  });

  it('either strips or refuses every prefix of a file with metadata, and never fails any other way (property)', () => {
    const full = webpWith(riff(LOSSY), 120, 80, EVERYTHING);
    for (let length = 0; length < full.length; length += 1) {
      expect(() => stripWebpChunks(full.subarray(0, length)), String(length)).toThrow(
        WebpStructureError,
      );
    }
  });

  it('gives the picture back for a hundred seeded files with a seeded set of metadata (property)', () => {
    const next = random(20_261_212);
    for (let n = 0; n < 100; n += 1) {
      const data = Array.from({ length: whole(next, 1, 40) }, () => whole(next, 0, 255));
      const plain = riff(chunk(next() < 0.5 ? 'VP8 ' : 'VP8L', data));
      const wanted: Wanted = {
        orientation: whole(next, 1, 8),
        gps: next() < 0.5,
        thumbnail: next() < 0.5,
        xmp: next() < 0.5,
        icc: next() < 0.5,
        text: next() < 0.5,
      };
      expect(
        stripWebpChunks(webpWith(plain, whole(next, 1, 500), whole(next, 1, 500), wanted)),
      ).toEqual(plain);
    }
  });
});

describe('stripMetadata', () => {
  it('hands each format to its own filter', () => {
    const jpegFile = jpeg({ width: 8, height: 8 });
    expect(stripMetadata(jpegWith(jpegFile, EVERYTHING), 'jpeg')).toEqual(jpegFile);
    const pngFile = pngOf(flat(3, 2, [1, 2, 3, 255]));
    expect(stripMetadata(pngWith(pngFile, EVERYTHING), 'png')).toEqual(pngFile);
    expect(stripMetadata(webpWith(riff(LOSSY), 8, 8, EVERYTHING), 'webp')).toEqual(riff(LOSSY));
  });

  it('does not take a file for another format than it is told', () => {
    const jpegFile = jpeg({ width: 8, height: 8 });
    expect(() => stripMetadata(jpegFile, 'png')).toThrow();
    expect(() => stripMetadata(jpegFile, 'webp')).toThrow();
    expect(() => stripMetadata(pngOf(flat(1, 1, [0, 0, 0, 255])), 'jpeg')).toThrow();
  });
});
