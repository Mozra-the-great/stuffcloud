import { describe, expect, it } from 'vitest';
import { imageIssueOf } from '../src/images/issues.ts';
import { FormatUnsupportedError } from '../src/images/codec.ts';
import { ImageTooLargeError } from '../src/images/limits.ts';
import { PngStructureError, stripPngChunks } from '../src/images/png-chunks.ts';
import { crc32 } from '../src/pdf/crc32.ts';
import { bytes, u32 } from './image-fixtures.ts';
import { pngOf, pngPicture, pngWith } from './metadata-builders.ts';
import { isClean, readMetadata } from './metadata-reader.ts';
import { decodePng } from './png-decode.ts';
import { numbered, random, rows, whole } from './raster-helpers.ts';

const EVERYTHING = { orientation: 6, gps: true, thumbnail: true, xmp: true, icc: true, text: true };

function chunk(type: string, data: number[] = []): Uint8Array<ArrayBuffer> {
  const body = bytes(type, data);
  return bytes(u32(data.length), body, u32(crc32(body)));
}

const SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

describe('stripPngChunks', () => {
  it('leaves a file that has only the picture byte for byte as it is', () => {
    const plain = pngOf(numbered(5, 3));
    expect(stripPngChunks(plain)).toEqual(plain);
    expect(stripPngChunks(plain)).not.toBe(plain);
  });

  it('takes every kind of metadata off and leaves the same pixels', () => {
    const picture = numbered(7, 5);
    const dirty = pngWith(pngOf(picture), EVERYTHING);
    expect(isClean(readMetadata(dirty))).toBe(false);
    const clean = stripPngChunks(dirty);
    expect(readMetadata(clean).found).toEqual([]);
    expect(readMetadata(clean).structure).toEqual(['IHDR', 'IDAT', 'IEND']);
    expect(rows(decodePng(clean))).toEqual(rows(picture));
    expect(clean.length).toBeLessThan(dirty.length);
  });

  it.each([
    ['eXIf', { orientation: 3 }],
    ['iTXt', { xmp: true }],
    ['iCCP', { icc: true }],
    ['tEXt and tIME', { text: true }],
  ] as const)('takes %s off', (_name, wanted) => {
    const dirty = pngWith(pngOf(numbered(3, 3)), wanted);
    expect(readMetadata(dirty).structure.length).toBeGreaterThan(3);
    expect(readMetadata(stripPngChunks(dirty)).structure).toEqual(['IHDR', 'IDAT', 'IEND']);
  });

  it('keeps the chunks that are the picture: the header, the palette, the transparency of a palette, the data (in order) and the end', () => {
    const file = bytes(
      SIGNATURE,
      chunk('IHDR', [0, 0, 0, 1, 0, 0, 0, 1, 8, 3, 0, 0, 0]),
      chunk('tEXt', [65, 0, 66]),
      chunk('PLTE', [1, 2, 3]),
      chunk('tRNS', [128]),
      chunk('gAMA', [0, 0, 0, 1]),
      chunk('IDAT', [1, 2]),
      chunk('zTXt', [1]),
      chunk('IDAT', [3, 4]),
      chunk('IEND'),
    );
    expect(readMetadata(stripPngChunks(file)).structure).toEqual([
      'IHDR',
      'PLTE',
      'tRNS',
      'IDAT',
      'IDAT',
      'IEND',
    ]);
  });

  it('copies the kept chunks as they are, checksums included', () => {
    const header = chunk('IHDR', [0, 0, 0, 2, 0, 0, 0, 2, 8, 6, 0, 0, 0]);
    const data = chunk('IDAT', [9, 8, 7]);
    const end = chunk('IEND');
    const out = stripPngChunks(bytes(SIGNATURE, header, chunk('eXIf', [1]), data, end));
    expect(out).toEqual(bytes(SIGNATURE, header, data, end));
  });

  it('writes the end chunk the way every PNG has it, whatever data the file put into it', () => {
    const plain = pngOf(numbered(3, 3));
    const iend = chunk('IEND');
    expect(plain.subarray(plain.length - 12)).toEqual(iend);
    const stuffed = bytes(plain.subarray(0, plain.length - 12), chunk('IEND', [1, 2, 3, 4, 5]));
    expect(stripPngChunks(stuffed)).toEqual(plain);
    expect(readMetadata(stripPngChunks(stuffed)).found).toEqual([]);
  });

  it('drops what follows the end chunk', () => {
    const plain = pngOf(numbered(2, 2));
    const out = stripPngChunks(bytes(plain, [1, 2, 3, 4, 5]));
    expect(out).toEqual(plain);
    expect(isClean(readMetadata(out))).toBe(true);
    // Even a whole further chunk after IEND is not part of the picture.
    expect(stripPngChunks(bytes(plain, chunk('tEXt', [65, 0, 66])))).toEqual(plain);
  });

  it('refuses what is not a PNG, one that is cut off, a chunk that runs past the end, and one with no end', () => {
    const plain = pngOf(numbered(2, 2));
    const refused: [string, Uint8Array][] = [
      ['empty', new Uint8Array(0)],
      ['signature only cut', new Uint8Array(SIGNATURE.slice(0, 7))],
      [
        'wrong signature',
        bytes([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0b], plain.subarray(8)),
      ],
      ['jpeg', new Uint8Array([0xff, 0xd8, 0xff, 0xd9, 0, 0, 0, 0, 0, 0, 0, 0])],
      ['no chunks', new Uint8Array(SIGNATURE)],
      ['header cut short', plain.subarray(0, 8 + 11)],
      ['last chunk cut', plain.subarray(0, plain.length - 1)],
      ['no end chunk', plain.subarray(0, plain.length - 12)],
      ['huge length', bytes(SIGNATURE, u32(0xffffffff), 'IHDR', new Uint8Array(20))],
      ['length one too long', bytes(SIGNATURE, u32(2), 'IEND', new Uint8Array(5))],
    ];
    for (const [name, file] of refused) {
      expect(() => stripPngChunks(file), name).toThrow(PngStructureError);
    }
    expect(() => stripPngChunks(new Uint8Array(0))).toThrow('the file is not a well-formed PNG');
    expect(new PngStructureError().name).toBe('PngStructureError');
  });

  it('takes a chunk that ends exactly at the end of the file, and a header-less minimal file', () => {
    expect(stripPngChunks(bytes(SIGNATURE, chunk('IEND')))).toEqual(
      bytes(SIGNATURE, chunk('IEND')),
    );
    // Twelve bytes are the smallest chunk: one byte fewer is cut.
    expect(() => stripPngChunks(bytes(SIGNATURE, chunk('IEND').subarray(0, 11)))).toThrow(
      PngStructureError,
    );
  });

  it('refuses a file cut inside a chunk header, at every length, with the refusal of this module and not a range error', () => {
    const iend = chunk('IEND');
    for (let cut = 0; cut < 12; cut += 1) {
      const file = bytes(SIGNATURE, iend.subarray(0, cut));
      if (cut === 0) {
        expect(() => stripPngChunks(file), 'no chunk').toThrow(PngStructureError);
      } else {
        expect(() => stripPngChunks(file), String(cut)).toThrow(PngStructureError);
      }
    }
    expect(() => stripPngChunks(new Uint8Array(SIGNATURE.slice(0, 7)))).toThrow(PngStructureError);
    expect(() => stripPngChunks(new Uint8Array(0))).toThrow('the file is not a well-formed PNG');
  });

  it('works on a view into a larger buffer', () => {
    const plain = pngOf(numbered(3, 2));
    const padded = bytes([7, 7, 7], plain, [8, 8]);
    expect(stripPngChunks(padded.subarray(3, 3 + plain.length))).toEqual(plain);
  });

  it('holds for a hundred seeded pictures with a seeded set of metadata (property)', () => {
    const next = random(20_261_210);
    for (let n = 0; n < 100; n += 1) {
      const width = whole(next, 1, 12);
      const height = whole(next, 1, 12);
      const picture = numbered(width, height);
      const wanted = {
        orientation: whole(next, 1, 8),
        gps: next() < 0.5,
        thumbnail: next() < 0.5,
        xmp: next() < 0.5,
        icc: next() < 0.5,
        text: next() < 0.5,
      };
      const dirty = pngWith(pngOf(picture), wanted);
      const clean = stripPngChunks(dirty);
      expect(readMetadata(clean).found).toEqual([]);
      expect(rows(decodePng(clean))).toEqual(rows(picture));
      // Stripping twice changes nothing.
      expect(stripPngChunks(clean)).toEqual(clean);
    }
  });

  it('keeps a picture of one flat colour as it is (the builder the specs use)', () => {
    const file = pngPicture(3, 2, [1, 2, 3, 4]);
    expect(stripPngChunks(file)).toEqual(file);
  });
});

describe('imageIssueOf', () => {
  it('names each failure the visitor can do something about', () => {
    expect(imageIssueOf(new ImageTooLargeError())).toBe('too-many-pixels');
    expect(imageIssueOf(new FormatUnsupportedError('webp'))).toBe('format-unsupported');
  });

  it('calls the memory errors of browsers and of WebAssembly by what they are', () => {
    for (const message of [
      'Array buffer allocation failed',
      'allocation size overflow',
      'Out of memory',
      'Invalid array length',
      'Invalid typed array length: buffer length',
      'WebAssembly.Memory(): could not allocate memory',
      'Aborted(OOM)',
      'Aborted(oom). Build with -sASSERTIONS',
      'Cannot enlarge memory arrays',
    ]) {
      expect(imageIssueOf(new RangeError(message)), message).toBe('out-of-memory');
      expect(imageIssueOf(new WebAssembly.RuntimeError(message)), message).toBe('out-of-memory');
    }
  });

  it('keeps every other failure "failed", and every other class of error with it', () => {
    expect(imageIssueOf(new RangeError('index out of bounds'))).toBe('failed');
    expect(imageIssueOf(new WebAssembly.RuntimeError('unreachable'))).toBe('failed');
    expect(imageIssueOf(new WebAssembly.RuntimeError('room for more'))).toBe('failed');
    expect(imageIssueOf(new Error('allocation failed'))).toBe('failed');
    expect(imageIssueOf(new TypeError('out of memory'))).toBe('failed');
    expect(imageIssueOf('Out of memory')).toBe('failed');
    expect(imageIssueOf(undefined)).toBe('failed');
    expect(imageIssueOf(null)).toBe('failed');
  });
});
