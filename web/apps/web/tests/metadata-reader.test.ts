import { describe, expect, it } from 'vitest';
import { jpeg, png, webp } from './image-fixtures.ts';
import {
  avifFile,
  iccProfile,
  jpegWith,
  pngPicture,
  pngWith,
  tiffBlock,
  webpWith,
  type Wanted,
} from './metadata-builders.ts';
import { isClean, readMetadata } from './metadata-reader.ts';

/**
 * The reader that the tests of the converter use to prove "no metadata" is itself tested here, on
 * both sides: it finds every kind of metadata the builders put into a file, and it finds nothing in
 * a file that has none. A reader that never finds anything would make every other test pass.
 */

const EVERYTHING: Wanted = {
  orientation: 6,
  gps: true,
  thumbnail: true,
  xmp: true,
  icc: true,
  text: true,
};

const base = jpeg({ width: 8, height: 4 });

describe('the EXIF block of the builders', () => {
  it('is a TIFF header with directories at the offsets it says', () => {
    const tiff = tiffBlock({ orientation: 3, gps: true });
    expect(String.fromCharCode(tiff[0] ?? 0, tiff[1] ?? 0)).toBe('II');
    expect(new DataView(tiff.buffer).getUint16(2, true)).toBe(42);
    expect(new DataView(tiff.buffer).getUint32(4, true)).toBe(8);
  });

  it('has a colour profile with the header size and the signature of a profile', () => {
    const icc = iccProfile();
    const view = new DataView(icc.buffer);
    expect(view.getUint32(0)).toBe(icc.length);
    expect(String.fromCharCode(...icc.subarray(36, 40))).toBe('acsp');
    expect(String.fromCharCode(...icc.subarray(16, 24))).toBe('RGB XYZ ');
  });
});

describe('the reader, JPEG', () => {
  it('finds nothing in a file that has only the picture', () => {
    const report = readMetadata(base);
    expect(report.kind).toBe('jpeg');
    expect(report.found).toEqual([]);
    expect(isClean(report)).toBe(true);
    expect(report.orientation).toBeUndefined();
  });

  it('finds every kind of metadata a camera writes, and the orientation', () => {
    const report = readMetadata(jpegWith(base, EVERYTHING));
    expect(report.found).toEqual(
      expect.arrayContaining(['exif', 'gps', 'thumbnail', 'xmp', 'icc', 'comment', 'iptc']),
    );
    expect(report.orientation).toBe(6);
    expect(isClean(report)).toBe(false);
  });

  it.each([
    ['exif', {}, ['exif']],
    ['gps', { gps: true }, ['exif', 'gps']],
    ['thumbnail', { thumbnail: true }, ['exif', 'thumbnail']],
    ['xmp', { xmp: true }, ['exif', 'xmp']],
    ['icc', { icc: true }, ['exif', 'icc']],
    ['text', { text: true }, ['exif', 'comment', 'iptc']],
  ] as const)('reports %s on its own', (_name, wanted, expected) => {
    expect(readMetadata(jpegWith(base, wanted)).found).toEqual(expected);
  });

  it('reads the orientation of a big-endian block too, and none when the tag is absent', () => {
    expect(readMetadata(jpegWith(base, { orientation: 8 })).orientation).toBe(8);
    expect(readMetadata(jpegWith(base, {})).orientation).toBe(1);
  });

  it('reports data after the end marker and an unknown application segment', () => {
    const trailing = new Uint8Array([...base, 1, 2, 3]);
    expect(readMetadata(trailing).found).toEqual(['trailing']);
    const other = new Uint8Array([0xff, 0xd8, 0xff, 0xe5, 0, 4, 0, 0, ...base.subarray(2)]);
    expect(readMetadata(other).found).toEqual(['segment:0xe5']);
    const garbage = new Uint8Array([0xff, 0xd8, 0x12, 0x34, 0x56, 0x78]);
    expect(readMetadata(garbage).found).toEqual(['segment:garbage']);
  });

  it('does not take the colour transform segment of Adobe or a JFIF header for metadata', () => {
    const word = (text: string): number[] => Array.from(text, (char) => char.charCodeAt(0));
    const adobe = new Uint8Array([
      0xff,
      0xd8,
      0xff,
      0xee,
      0,
      7,
      ...word('Adobe'),
      ...base.subarray(2),
    ]);
    expect(readMetadata(adobe).found).toEqual([]);
    const jfif = new Uint8Array([
      0xff,
      0xd8,
      0xff,
      0xe0,
      0,
      7,
      ...word('JFIF\0'),
      ...base.subarray(2),
    ]);
    expect(readMetadata(jfif).found).toEqual([]);
    const thumbnail = new Uint8Array([
      0xff,
      0xd8,
      0xff,
      0xe0,
      0,
      7,
      ...word('JFXX\0'),
      ...base.subarray(2),
    ]);
    expect(readMetadata(thumbnail).found).toEqual(['thumbnail']);
  });
});

describe('the reader, PNG', () => {
  const picture = pngPicture(4, 3, [10, 20, 30, 255]);

  it('finds nothing in a file that has only the picture', () => {
    const report = readMetadata(picture);
    expect(report.kind).toBe('png');
    expect(report.found).toEqual([]);
    expect(report.structure).toEqual(['IHDR', 'IDAT', 'IEND']);
  });

  it('finds EXIF with a GPS position, XMP, a profile, text and a time', () => {
    const report = readMetadata(pngWith(picture, EVERYTHING));
    expect(report.found).toEqual(
      expect.arrayContaining(['exif', 'gps', 'thumbnail', 'xmp', 'icc', 'text:Author', 'time']),
    );
    expect(report.orientation).toBe(6);
  });

  it('notes the chunks that only describe how to show the pixels, and flags unknown ones', () => {
    const view = new DataView(new ArrayBuffer(4));
    expect(view.byteLength).toBe(4);
    const withGamma = new Uint8Array([
      ...picture.subarray(0, 33),
      0,
      0,
      0,
      4,
      0x67,
      0x41,
      0x4d,
      0x41,
      0,
      0,
      0xb1,
      0x8f,
      0x0b,
      0xfc,
      0x61,
      0x05,
      ...picture.subarray(33),
    ]);
    expect(readMetadata(withGamma).found).toEqual([]);
    expect(readMetadata(withGamma).structure).toContain('gAMA');
    const unknown = new Uint8Array([
      ...picture.subarray(0, 33),
      0,
      0,
      0,
      0,
      0x7a,
      0x7a,
      0x7a,
      0x7a,
      0,
      0,
      0,
      0,
      ...picture.subarray(33),
    ]);
    expect(readMetadata(unknown).found).toEqual(['chunk:zzzz']);
  });

  it('reports what follows the end chunk', () => {
    expect(
      readMetadata(new Uint8Array([...picture, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])).found,
    ).toEqual(['trailing']);
  });
});

describe('the reader, WebP', () => {
  const plain = new Uint8Array([
    ...[0x52, 0x49, 0x46, 0x46, 18, 0, 0, 0, 0x57, 0x45, 0x42, 0x50],
    ...[0x56, 0x50, 0x38, 0x20, 6, 0, 0, 0, 1, 2, 3, 4, 5, 6],
  ]);

  it('finds nothing in a plain file', () => {
    const report = readMetadata(plain);
    expect(report.kind).toBe('webp');
    expect(report.found).toEqual([]);
  });

  it('finds EXIF, XMP and a profile in an extended file', () => {
    const report = readMetadata(webpWith(plain, 8, 4, EVERYTHING));
    expect(report.found).toEqual(expect.arrayContaining(['exif', 'gps', 'xmp', 'icc']));
    expect(report.structure).toEqual(['VP8X', 'ICCP', 'VP8 ', 'EXIF', 'XMP ']);
    expect(report.orientation).toBe(6);
  });

  it('refuses to build on a file with no picture chunk, takes the picture of an extended file, and flags bytes past the declared size', () => {
    expect(() => webpWith(webp('extended', 8, 4), 8, 4, {})).toThrow('picture chunk');
    const again = webpWith(webpWith(plain, 8, 4, EVERYTHING), 8, 4, {});
    expect(readMetadata(again).structure).toEqual(['VP8X', 'VP8 ', 'EXIF']);
    expect(readMetadata(new Uint8Array([...plain, 0, 0])).found).toEqual(['trailing']);
  });
});

describe('the reader, AVIF', () => {
  it('finds nothing in a file with the picture and its size', () => {
    const report = readMetadata(avifFile({ width: 8, height: 4, colour: 'nclx' }));
    expect(report.kind).toBe('avif');
    expect(report.found).toEqual([]);
    expect(report.structure).toContain('meta/iinf');
  });

  it('finds EXIF and XMP items and a profile', () => {
    const report = readMetadata(
      avifFile({ width: 8, height: 4, items: ['Exif', 'mime'], colour: 'prof' }),
    );
    expect(report.found).toEqual(['exif', 'xmp', 'icc']);
    expect(readMetadata(avifFile({ width: 1, height: 1, colour: 'rICC' })).found).toEqual(['icc']);
  });

  it('reports an item and a box it does not know', () => {
    expect(readMetadata(avifFile({ width: 1, height: 1, items: ['tmap'] })).found).toEqual([
      'item:tmap',
    ]);
    const extra = new Uint8Array([
      ...avifFile({ width: 1, height: 1 }),
      0,
      0,
      0,
      8,
      0x66,
      0x72,
      0x65,
      0x65,
    ]);
    expect(readMetadata(extra).found).toEqual(['box:free']);
  });
});

describe('the reader, anything else', () => {
  it('does not know a file that is no picture of these kinds', () => {
    expect(readMetadata(new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])).found).toEqual([
      'unknown-format',
    ]);
    expect(png(1, 1).length).toBeGreaterThan(0);
  });
});
