import { crc32 } from 'node:zlib';
import { beforeAll, describe, expect, it } from 'vitest';
import { attachExif } from '../src/images/attach-exif.ts';
import { AvifStructureError, insertAvifExif } from '../src/images/avif-exif.ts';
import { sniffAvif } from '../src/images/avif.ts';
import { createAvifEncoder } from '../src/images/avif-encoder.ts';
import { writeExifCredits } from '../src/images/exif-credits.ts';
import { stripMetadata } from '../src/images/strip.ts';
import { exifWith, PRIVATE, riffChunk } from './credit-builders.ts';
import { bytes, jpeg, segment, u16, u32 } from './image-fixtures.ts';
import { box, fullBox, plainWebp, pngOf } from './metadata-builders.ts';
import { readMetadata } from './metadata-reader.ts';
import { decodePng } from './png-decode.ts';
import { flat, numbered } from './raster-helpers.ts';
import { AVIF_WASM_PATH, avifGlue, compileFile } from './wasm-helpers.ts';

/**
 * The new EXIF block in a finished file (issue #285, ADR 0029). What stands in the file afterwards is
 * read by `metadata-reader.ts`, which shares no code with the writer.
 */

const NAMES = { author: 'Jane Example', copyright: '© 2026 Jane Example' } as const;
const EXIF = writeExifCredits(NAMES) ?? new Uint8Array(0);
const SIZE = { width: 300, height: 2 } as const;

/** The file holds the two names and nothing else besides the picture. */
function expectOnlyNames(file: Uint8Array): void {
  const report = readMetadata(file);
  expect(report.found).toEqual(['exif']);
  expect(report.exif).toEqual([
    {
      entries: [
        { tag: 0x013b, text: `${NAMES.author}\0` },
        { tag: 0x8298, text: `${NAMES.copyright}\0` },
      ],
      stray: 0,
    },
  ]);
}

/** Where `part` starts in `whole`. */
function indexOf(whole: Uint8Array, part: Uint8Array): number {
  return Buffer.from(whole).indexOf(Buffer.from(part));
}

describe('the independent reader', () => {
  it('lists every entry of an EXIF block and counts the bytes that belong to none', () => {
    const file = attachExif(pngOf(flat(2, 2, [1, 2, 3, 255])), 'png', exifWith(NAMES), SIZE);
    const [content] = readMetadata(file).exif;
    expect(content?.entries.map(({ tag }) => tag)).toEqual([
      0x010f, 0x0132, 0x013b, 0x8298, 0xc62f,
    ]);
    expect(content?.stray).toBe(PRIVATE.thumbnail.length);
  });
});

describe('attachExif', () => {
  const cut = (file: Uint8Array, at: number, length: number): number[] => [
    ...file.subarray(0, at),
    ...file.subarray(at + length),
  ];

  it('puts the segment of a JPEG behind the start marker, or behind the JFIF header', () => {
    const added = 4 + 6 + EXIF.length;
    const plain = stripMetadata(jpeg({ width: 300, height: 2 }), 'jpeg');
    const jfif = bytes(
      plain.subarray(0, 2),
      segment(0xe0, bytes('JFIF\0', [1, 1, 0, 0, 1, 0, 1, 0, 0])),
      plain.subarray(2),
    );
    for (const [file, at] of [
      [plain, 2],
      [jfif, 20],
    ] as const) {
      const made = attachExif(file, 'jpeg', EXIF, SIZE);
      expectOnlyNames(made);
      expect(Array.from(made.subarray(at, at + 2))).toEqual([0xff, 0xe1]);
      // Without the segment it is the file it was.
      expect(cut(made, at, added)).toEqual(Array.from(file));
    }
  });

  it('puts the chunk of a PNG behind its header chunk, with its checksum', () => {
    const picture = numbered(5, 4);
    const file = pngOf(picture);
    const made = attachExif(file, 'png', EXIF, SIZE);
    expectOnlyNames(made);
    expect(readMetadata(made).structure).toEqual(['IHDR', 'eXIf', 'IDAT', 'IEND']);
    expect(cut(made, 33, 12 + EXIF.length)).toEqual(Array.from(file));
    const checksum = new DataView(made.buffer).getUint32(33 + 8 + EXIF.length);
    expect(checksum).toBe(crc32(made.subarray(37, 41 + EXIF.length)));
    expect(Array.from(decodePng(made).data)).toEqual(Array.from(picture.data));
  });

  describe('WebP', () => {
    const header = (flags: number): Uint8Array =>
      riffChunk('VP8X', bytes([flags, 0, 0, 0], [0x2b, 1, 0], [1, 0, 0]));
    const riff = (...chunks: Uint8Array[]): Uint8Array<ArrayBuffer> => {
      const body = bytes('WEBP', ...chunks);
      return bytes('RIFF', u32(body.length, true), body);
    };

    it('gives a plain file the extended header with the size and the EXIF flag', () => {
      const file = plainWebp([1, 2, 3]);
      const made = attachExif(file, 'webp', EXIF, SIZE);
      expectOnlyNames(made);
      expect(made).toEqual(riff(header(0x08), file.subarray(12), riffChunk('EXIF', EXIF)));
    });

    it('looks for that bit in a lossless picture only', () => {
      const picture = riffChunk('VP8 ', bytes([1, 2, 3, 4, 0x10, 6]));
      const made = attachExif(riff(picture), 'webp', EXIF, SIZE);
      expect(made).toEqual(riff(header(0x08), picture, riffChunk('EXIF', EXIF)));
    });

    it('says that a lossless picture is transparent when its own header does', () => {
      for (const [bit, flags] of [
        [0x10, 0x18],
        [0xef, 0x08],
      ] as const) {
        const picture = riffChunk('VP8L', bytes([0x2f, 0xff, 0xff, 0xff, bit, 0, 1, 2]));
        const made = attachExif(riff(picture), 'webp', EXIF, SIZE);
        expect(made).toEqual(riff(header(flags), picture, riffChunk('EXIF', EXIF)));
      }
    });

    it('keeps the transparency of a file with an extended header', () => {
      const alpha = riffChunk('ALPH', bytes([1, 2]));
      const picture = riffChunk('VP8 ', bytes([1, 2, 3, 4]));
      const made = attachExif(riff(header(0x10), alpha, picture), 'webp', EXIF, SIZE);
      expectOnlyNames(made);
      expect(made).toEqual(riff(header(0x18), alpha, picture, riffChunk('EXIF', EXIF)));
    });
  });
});

describe('AVIF from the real encoder', () => {
  let opaque = new Uint8Array(0);
  let transparent = new Uint8Array(0);

  beforeAll(async () => {
    const encode = createAvifEncoder({
      create: avifGlue,
      compile: () => compileFile(AVIF_WASM_PATH),
    });
    opaque = await encode(numbered(32, 24), 60);
    transparent = await encode(flat(32, 24, [200, 30, 40, 90]), 60);
  }, 60_000);

  it('gets one more item with the two names, and the picture data is where the table says', () => {
    for (const file of [opaque, transparent]) {
      expect(readMetadata(file).found).toEqual([]);
      const made = insertAvifExif(file, EXIF);
      expect(attachExif(file, 'avif', EXIF, SIZE)).toEqual(made);
      expectOnlyNames(made);
      expect(sniffAvif(made)).toEqual(sniffAvif(file));

      const before = tables(file);
      const after = tables(made);
      expect(after.items).toHaveLength(before.items.length + 1);
      expect(before.count).toBe(before.items.length);
      expect(after.count).toBe(after.items.length);
      before.items.forEach((item, at) => {
        expect(after.items[at]?.id).toBe(item.id);
        expect(Array.from(after.items[at]?.data ?? [])).toEqual(Array.from(item.data));
        expect(item.data.length).toBeGreaterThan(0);
      });
      const added = after.items.at(-1);
      expect(added?.id).toBe(before.items.length + 1);
      expect(Array.from(added?.data ?? [])).toEqual([0, 0, 0, 0, ...EXIF]);
      // The new item describes the picture (item 1); links that were there stay.
      const cdsc = bytes(u32(14), 'cdsc', u16(before.items.length + 1), u16(1), u16(1));
      expect(indexOf(made, bytes(before.links, cdsc))).toBeGreaterThan(0);
      expect(readMetadata(made).structure.find((name) => name.startsWith('meta/'))).toBe(
        'meta/hdlr',
      );
      // Every other list of the file is there, byte for byte.
      for (const type of ['hdlr', 'pitm', 'iprp']) {
        expect(indexOf(made, before.box(type)), type).toBeGreaterThan(0);
      }
      expect(made.length - file.length).toBe(
        12 + EXIF.length + 21 + 14 + 14 + (before.links.length === 0 ? 12 : 0),
      );
    }
    expect(tables(opaque).links).toHaveLength(0);
    expect(tables(transparent).links.length).toBeGreaterThan(0);
  });

  it('refuses a file that is laid out in another way', () => {
    const patched = (type: string, at: number, value: number[]): Uint8Array => {
      const file = new Uint8Array(transparent);
      file.set(value, indexOf(file, bytes(type)) + 4 + at);
      return file;
    };
    // The untouched file is fine; each of these changes one thing.
    expect(() => insertAvifExif(patched('pitm', 0, [0]), EXIF)).not.toThrow();
    for (const [name, file] of [
      ['version of pitm', patched('pitm', 0, [1])],
      ['version of iinf', patched('iinf', 0, [1])],
      ['version of iloc', patched('iloc', 0, [1])],
      ['version of iref', patched('iref', 0, [1])],
      ['sizes', patched('iloc', 4, [0x44, 0x40])],
      ['too few items', patched('iloc', 6, [0, 1])],
      ['too many items', patched('iloc', 6, [0, 3])],
      ['no iloc', bytes(patched('iloc', -4, [0x66]))],
      ['no meta', patched('meta', -4, [0x66])],
      ['cut off', transparent.subarray(0, 60)],
      ['empty', new Uint8Array(0)],
    ] as const) {
      expect(() => insertAvifExif(file, EXIF), name).toThrow(AvifStructureError);
    }
    const lists = box('ftyp', 'avif', u32(0));
    const short = fullBox('iloc', 0, [0x44]);
    const file = bytes(
      lists,
      fullBox('meta', 0, fullBox('pitm', 0, u16(1)), fullBox('iinf', 0, u16(0)), short),
    );
    expect(() => insertAvifExif(file, EXIF)).toThrow('the AVIF file is not laid out as expected');
    expect(new AvifStructureError().name).toBe('AvifStructureError');
  });
});

/** The items of an AVIF file of libavif, read here with plain offsets (iloc version 0, one piece each). */
function tables(file: Uint8Array): {
  items: { id: number; data: Uint8Array }[];
  /** The number of items the other list (`iinf`) claims. */
  count: number;
  links: Uint8Array;
  box: (type: string) => Uint8Array;
} {
  const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
  const find = (type: string): Uint8Array => {
    const at = indexOf(file, bytes(type)) - 4;
    return at < 0 ? new Uint8Array(0) : file.subarray(at, at + view.getUint32(at));
  };
  const iloc = find('iloc').subarray(12);
  const list = new DataView(iloc.buffer, iloc.byteOffset, iloc.byteLength);
  const items = Array.from({ length: list.getUint16(2) }, (_, n) => {
    const from = list.getUint32(4 + n * 14 + 6);
    return {
      id: list.getUint16(4 + n * 14),
      data: file.subarray(from, from + list.getUint32(4 + n * 14 + 10)),
    };
  });
  const claimed = find('iinf').subarray(12, 14);
  const count = (claimed[0] ?? 0) * 256 + (claimed[1] ?? 0);
  return { items, count, links: find('iref').subarray(12), box: find };
}
