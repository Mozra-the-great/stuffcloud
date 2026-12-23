import { describe, expect, it } from 'vitest';
import { findBlocks, MAX_BLOCK_BYTES } from '../src/images/metadata-blocks.ts';
import { readCredits } from '../src/images/read-credits.ts';
import type { InputFormat } from '../src/tools/image-convert/formats.ts';
import {
  avifItems,
  exifWith,
  iptcWith,
  jpegBlocks,
  pngBlocks,
  pngChunk,
  riffChunk,
  webpBlocks,
  xmpWith,
  type Blocks,
  type ItemTable,
} from './credit-builders.ts';
import { bmp, bytes, gif, jpeg, png, segment, u32 } from './image-fixtures.ts';
import { box, fullBox } from './metadata-builders.ts';
import { noise, random, whole } from './raster-helpers.ts';

/** Finding the metadata blocks of a file nobody can trust (issue #285, ADR 0029). */

const BOTH = { author: true, copyright: true } as const;
const EXIF = exifWith({ author: 'From Exif' });
const XMP = xmpWith({ author: 'From Xmp', copyright: 'Xmp rights' });
const IPTC = iptcWith({ author: 'From Iptc', copyright: 'Iptc rights' });
const PICTURE = riffChunk('VP8 ', bytes([1, 2, 3]));
const utf8 = (text: string): Uint8Array => new TextEncoder().encode(text);

const FILES: Readonly<Record<'jpeg' | 'png' | 'webp' | 'avif', (blocks: Blocks) => Uint8Array>> = {
  jpeg: (blocks) => jpegBlocks(jpeg({ width: 8, height: 4 }), blocks),
  png: (blocks) => pngBlocks(png(8, 4), blocks),
  webp: (blocks) => webpBlocks(PICTURE, blocks),
  avif: (blocks) => avifItems({ blocks }),
};
const FORMATS = ['jpeg', 'png', 'webp', 'avif'] as const;

const kinds = (file: Uint8Array, format: InputFormat): string[] => [
  ...findBlocks(file, format).keys(),
];
const textOf = (file: Uint8Array, format: InputFormat, kind: 'exif' | 'xmp' | 'author'): string =>
  new TextDecoder().decode(findBlocks(file, format).get(kind));

describe('findBlocks', () => {
  it.each(FORMATS)('hands out the very bytes of the EXIF and XMP blocks of a %s', (format) => {
    const blocks = findBlocks(FILES[format]({ exif: EXIF, xmp: XMP }), format);
    expect([...blocks.keys()]).toEqual(['exif', 'xmp']);
    expect(Array.from(blocks.get('exif') ?? [])).toEqual(Array.from(EXIF));
    expect(new TextDecoder().decode(blocks.get('xmp'))).toBe(XMP);
  });

  it.each(FORMATS)('finds nothing in a %s that has nothing', (format) => {
    expect(kinds(FILES[format]({}), format)).toEqual([]);
    expect(kinds(new Uint8Array(0), format)).toEqual([]);
  });

  it('looks for nothing in a GIF and a BMP', () => {
    expect(kinds(gif(8, 4), 'gif')).toEqual([]);
    expect(kinds(bmp(8, 4), 'bmp')).toEqual([]);
  });

  it.each(['png', 'webp', 'avif'] as const)(
    'takes the EXIF header some writers put in front off again (%s)',
    (format) => {
      const file = FILES[format]({ exif: bytes('Exif\0\0', EXIF) });
      expect(Array.from(findBlocks(file, format).get('exif') ?? [])).toEqual(Array.from(EXIF));
    },
  );

  it.each(FORMATS)('survives every cut of a %s, and never makes up a block', (format) => {
    const file = FILES[format]({ exif: EXIF, xmp: XMP });
    for (let end = 0; end < file.length; end += 1) {
      for (const [kind, block] of findBlocks(file.subarray(0, end), format)) {
        const expected = kind === 'exif' ? EXIF : utf8(XMP);
        expect(block.length).toBeLessThanOrEqual(expected.length);
      }
    }
  });
});

describe('JPEG', () => {
  const start = [0xff, 0xd8];
  const exif = segment(0xe1, bytes('Exif\0\0', EXIF));

  it('finds the IPTC segment, and only the first block of a kind', () => {
    const file = FILES.jpeg({ exif: EXIF, xmp: XMP, iptc: IPTC });
    expect(kinds(file, 'jpeg')).toEqual(['exif', 'xmp', 'iptc']);
    expect(Array.from(findBlocks(file, 'jpeg').get('iptc') ?? [])).toEqual(Array.from(IPTC));
    const twice = bytes(start, exif, segment(0xe1, bytes('Exif\0\0', 'other')));
    expect(Array.from(findBlocks(twice, 'jpeg').get('exif') ?? [])).toEqual(Array.from(EXIF));
  });

  it('knows a block by its marker and its name', () => {
    const file = bytes(
      start,
      segment(0xe2, bytes('Exif\0\0', EXIF)),
      segment(0xe2, bytes('http://ns.adobe.com/xap/1.0/\0', XMP)),
      segment(0xe1, bytes('http://ns.adobe.com/xmp/extension/\0', XMP)),
      segment(0xfe, IPTC),
    );
    expect(kinds(file, 'jpeg')).toEqual([]);
  });

  it('skips fill bytes, and stops at the picture, at a lie about a length and at what is no marker', () => {
    expect(kinds(bytes(start, [0xff, 0xff], exif), 'jpeg')).toEqual(['exif']);
    expect(kinds(bytes(start, segment(0xda, bytes([1])), exif), 'jpeg')).toEqual([]);
    expect(kinds(bytes(start, [0xff, 0xe5, 0, 2], exif), 'jpeg')).toEqual(['exif']);
    // A length of 1 would put the next marker on the length itself.
    expect(kinds(bytes(start, [0xff, 0xe5, 0, 1], exif), 'jpeg')).toEqual([]);
    expect(kinds(bytes(start, [0xff, 0xe5, 0, 0], exif), 'jpeg')).toEqual([]);
    // Not even an empty IPTC block.
    expect(kinds(bytes(start, [0xff, 0xed, 0, 1]), 'jpeg')).toEqual([]);
    expect(kinds(bytes(start, [0xff, 0xed, 0, 2]), 'jpeg')).toEqual(['iptc']);
    expect(kinds(bytes(start, [0], exif), 'jpeg')).toEqual([]);
    const lie = bytes(start, segment(0xe5, bytes([0])), [0], exif);
    expect(kinds(lie, 'jpeg')).toEqual([]);
  });
});

describe('PNG', () => {
  const HEAD = png(8, 4).subarray(0, 33);
  const text = (type: string, ...content: (string | number[])[]): Uint8Array =>
    bytes(HEAD, pngChunk(type, bytes(...content)));

  it('finds the text chunks for author and copyright, and no other text', () => {
    const file = FILES.png({
      text: [
        ['Title', 'x'],
        ['Author', 'Jane Example'],
        ['Copyright', 'Mine'],
        ['author', 'y'],
      ],
    });
    expect(kinds(file, 'png')).toEqual(['author', 'copyright']);
    expect(textOf(file, 'png', 'author')).toBe('Jane Example');
  });

  it('reads an international text behind its language and translated keyword, never a compressed one', () => {
    const plain = text('iTXt', 'Author\0', [0, 0], 'en\0', 'Author\0', 'Jane Example');
    expect(textOf(plain, 'png', 'author')).toBe('Jane Example');
    expect(kinds(text('iTXt', 'Author\0', [1, 0], '\0\0', 'Jane'), 'png')).toEqual([]);
    expect(kinds(text('iTXt', 'Author\0'), 'png')).toEqual([]);
    expect(kinds(text('zTXt', 'Author\0', [0], 'Jane'), 'png')).toEqual([]);
    // A chunk that stops inside its header has an empty text, not a piece of the header.
    expect(textOf(text('iTXt', 'Author\0', [0, 0], 'en'), 'png', 'author')).toBe('');
  });

  it('needs the zero byte after a keyword', () => {
    expect(kinds(text('tEXt', 'Author'), 'png')).toEqual([]);
    expect(kinds(text('tEXt', 'x'.repeat(50_000), [0], 'x'), 'png')).toEqual([]);
  });

  it('reads a block behind the picture, but nothing behind the end', () => {
    const file = png(8, 4);
    const late = bytes(HEAD, pngChunk('IDAT', bytes([1])), pngChunk('eXIf', EXIF));
    expect(kinds(late, 'png')).toEqual(['exif']);
    const end = pngChunk('IEND', new Uint8Array(0));
    expect(kinds(bytes(file.subarray(0, 33), end, pngChunk('eXIf', EXIF)), 'png')).toEqual([]);
  });

  it('stops at a chunk that is longer than the file', () => {
    const huge = bytes(HEAD, u32(0xffffffff), 'eXIf', EXIF);
    expect(kinds(huge, 'png')).toEqual([]);
  });

  it('takes a block of the largest size and leaves one that is a byte larger', () => {
    const block = (size: number): Uint8Array =>
      new Uint8Array([
        ...HEAD,
        ...u32(size),
        ...[0x65, 0x58, 0x49, 0x66],
        ...new Uint8Array(size + 4),
      ]);
    expect(findBlocks(block(MAX_BLOCK_BYTES), 'png').get('exif')).toHaveLength(MAX_BLOCK_BYTES);
    expect(kinds(block(MAX_BLOCK_BYTES + 1), 'png')).toEqual([]);
  });
});

describe('WebP', () => {
  it('steps over the padding of a chunk with an odd length, and over none of an even one', () => {
    for (const length of [3, 4]) {
      const file = webpBlocks(riffChunk('VP8 ', new Uint8Array(length)), { exif: EXIF });
      expect(kinds(file, 'webp'), String(length)).toEqual(['exif']);
    }
  });

  it('stops at a chunk that is longer than the file', () => {
    const file = bytes('RIFF', u32(0), 'WEBP', 'EXIF', u32(0xffffffff, true), EXIF);
    expect(kinds(file, 'webp')).toEqual([]);
  });
});

describe('AVIF', () => {
  const blocks = { exif: EXIF, xmp: XMP } as const;
  const both = (options: Omit<ItemTable, 'blocks'>): string[] => {
    const file = avifItems({ blocks, ...options });
    const found = findBlocks(file, 'avif');
    for (const [kind, block] of found) {
      expect(Array.from(block)).toEqual(Array.from(kind === 'exif' ? EXIF : utf8(XMP)));
    }
    return [...found.keys()];
  };

  it('reads every way the tables can be written', () => {
    for (const version of [0, 1, 2] as const) {
      for (const infe of [2, 3] as const) {
        for (const iinf of [0, 1] as const) {
          for (const sizes of [
            [4, 4, 0, 0],
            [8, 4, 4, 4],
            [4, 8, 8, 8],
            [4, 4, 4, 0],
          ] as const) {
            const base = sizes[2] === 0 ? 0 : 5;
            const name = [version, infe, iinf, ...sizes].join(' ');
            expect(both({ version, infe, iinf, sizes, base }), name).toEqual(['exif', 'xmp']);
          }
        }
      }
    }
    expect(both({ version: 1, method: 1 })).toEqual(['exif', 'xmp']);
  });

  it('reads no item in several pieces, in another file, in an unknown place or of a strange size', () => {
    expect(both({ pieces: 2 })).toEqual([]);
    expect(both({ pieces: 0 })).toEqual([]);
    expect(both({ reference: 1 })).toEqual([]);
    expect(both({ version: 1, method: 2 })).toEqual([]);
    expect(both({ sizes: [2, 4, 0, 0] })).toEqual([]);
    // A position past 4 GiB.
    expect(both({ sizes: [8, 4, 0, 0], high: 1 })).toEqual([]);
  });

  it('knows an item by its type, and XMP by its content type', () => {
    expect(both({ mime: 'text/plain' })).toEqual(['exif']);
    // The entries of version 0 and 1 have another layout and name no type.
    expect(both({ infe: 1 })).toEqual([]);
  });

  it('starts the EXIF block where the item says, and takes none from an item without that number', () => {
    const shifted = avifItems({ blocks: { exif: EXIF } });
    // The item data starts behind the one byte of the picture; its first four bytes are the distance.
    const at = shifted.length - EXIF.length - 4;
    shifted.set([0, 0, 0, 4], at);
    expect(Array.from(findBlocks(shifted, 'avif').get('exif') ?? [])).toEqual(
      Array.from(EXIF.subarray(4)),
    );
    const meta = (length: number): Uint8Array =>
      bytes(
        box('ftyp', 'avif', u32(0)),
        fullBox(
          'meta',
          0,
          fullBox('iinf', 0, [0, 1], fullBox('infe', 2, [0, 1, 0, 0], 'Exif', [0])),
          fullBox('iloc', 0, [0x44, 0, 0, 1, 0, 1, 0, 0, 0, 1], u32(0), u32(length)),
        ),
      );
    expect(kinds(meta(3), 'avif')).toEqual([]);
    expect(kinds(meta(4), 'avif')).toEqual(['exif']);
  });

  it('gives nothing when a list is missing', () => {
    const ftyp = box('ftyp', 'avif', u32(0));
    const iinf = fullBox('iinf', 0, [0, 1], fullBox('infe', 2, [0, 1, 0, 0], 'Exif', [0]));
    const iloc = fullBox('iloc', 0, [0x44, 0, 0, 0]);
    expect(kinds(ftyp, 'avif')).toEqual([]);
    expect(kinds(bytes(ftyp, fullBox('meta', 0, iloc)), 'avif')).toEqual([]);
    expect(kinds(bytes(ftyp, fullBox('meta', 0, iinf)), 'avif')).toEqual([]);
    expect(kinds(bytes(ftyp, fullBox('meta', 0, iinf, iloc)), 'avif')).toEqual([]);
  });

  /** A file with the given lists and an item table with entries of 14 bytes: number, this file, one piece, position, length. */
  const listed = (infes: Uint8Array[], iloc: Uint8Array, ...more: Uint8Array[]): Uint8Array =>
    bytes(
      box('ftyp', 'avif', u32(0)),
      fullBox('meta', 0, fullBox('iinf', 0, [0, infes.length], ...infes), iloc, ...more),
    );
  const place = (id: number, at: number, length: number): Uint8Array =>
    bytes([0, id, 0, 0, 0, 1], u32(at), u32(length));
  const exifItem = fullBox('infe', 2, [0, 1, 0, 0], 'Exif', [0]);
  const xmpItem = fullBox('infe', 2, [0, 2, 0, 0], 'mime', [0], 'application/rdf+xml', [0]);

  it('reads as many entries of the item table as it says, and no more', () => {
    const table = (count: number): Uint8Array =>
      fullBox('iloc', 0, [0x44, 0, 0, count], place(7, 0, 4), place(1, 0, 4));
    expect(kinds(listed([exifItem], table(2)), 'avif')).toEqual(['exif']);
    expect(kinds(listed([exifItem], table(1)), 'avif')).toEqual([]);
    expect(kinds(listed([exifItem], table(0)), 'avif')).toEqual([]);
  });

  it('keeps the XMP item when the EXIF item is too short to have a start', () => {
    const table = fullBox('iloc', 0, [0x44, 0, 0, 2], place(1, 0, 3), place(2, 0, 3));
    expect(kinds(listed([exifItem, xmpItem], table), 'avif')).toEqual(['xmp']);
  });

  it('knows no item by a type or a content type that stands in another place', () => {
    const table = fullBox('iloc', 0, [0x44, 0, 0, 1], place(1, 0, 4));
    // Version 1 has a name here, not a type.
    const named = fullBox('infe', 1, u32(1), [0, 0], 'Exif', [0]);
    expect(kinds(listed([named], table), 'avif')).toEqual([]);
    const other = fullBox('infe', 2, [0, 1, 0, 0], 'abcd', [0], 'application/rdf+xml', [0]);
    expect(kinds(listed([other], table), 'avif')).toEqual([]);
  });

  it('counts from the start of the file when the item says so, also next to an "idat" box', () => {
    const table = fullBox('iloc', 0, [0x44, 0, 0, 1], place(2, 4, 4));
    const file = listed([xmpItem], table, box('idat', 'other data'));
    expect(textOf(file, 'avif', 'xmp')).toBe('ftyp');
  });

  it('takes no number of two bytes for one of eight', () => {
    // Read as eight bytes, the position would be zero and the size of the next box.
    const table = fullBox('iloc', 0, [0x24, 0, 0, 1, 0, 2, 0, 0, 0, 1], [0, 0], u32(0));
    expect(kinds(listed([xmpItem], table, box('free')), 'avif')).toEqual([]);
  });

  it('gives up quickly on an item table that claims more entries than it has', () => {
    const iinf = fullBox('iinf', 0, [0, 1], fullBox('infe', 3, u32(9), [0, 0], 'Exif', [0]));
    const iloc = fullBox('iloc', 2, [0x44, 0], u32(0xffffffff), new Uint8Array(100));
    const file = bytes(box('ftyp', 'avif', u32(0)), fullBox('meta', 0, iinf, iloc));
    expect(kinds(file, 'avif')).toEqual([]);
  });

  it('looks for the lists only in the part of the file that says what it is', () => {
    const file = avifItems({ blocks });
    const ftyp = file.subarray(0, 20);
    const far = new Uint8Array(4 * 1024 * 1024);
    far.set(ftyp);
    far.set(box('free').subarray(0, 8), 20);
    new DataView(far.buffer).setUint32(20, far.length - 20);
    const late = new Uint8Array(far.length + file.length);
    late.set(far);
    late.set(file.subarray(20), far.length);
    expect(kinds(late, 'avif')).toEqual([]);
  });
});

describe('readCredits', () => {
  it('takes each field from the first place that names it: EXIF, XMP, IPTC, then PNG text', () => {
    expect(readCredits(FILES.jpeg({ exif: EXIF, xmp: XMP, iptc: IPTC }), 'jpeg', BOTH)).toEqual({
      author: 'From Exif',
      copyright: 'Xmp rights',
    });
    expect(readCredits(FILES.jpeg({ xmp: XMP, iptc: IPTC }), 'jpeg', BOTH)).toEqual({
      author: 'From Xmp',
      copyright: 'Xmp rights',
    });
    expect(readCredits(FILES.jpeg({ iptc: IPTC }), 'jpeg', BOTH)).toEqual({
      author: 'From Iptc',
      copyright: 'Iptc rights',
    });
    const text = [
      ['Author', 'From Text'],
      ['Copyright', 'Text rights'],
    ] as const;
    expect(readCredits(FILES.png({ exif: EXIF, text }), 'png', BOTH)).toEqual({
      author: 'From Exif',
      copyright: 'Text rights',
    });
  });

  it('gives only what is wanted, and nothing for a file without any', () => {
    const file = FILES.png({ xmp: XMP });
    expect(readCredits(file, 'png', { author: true, copyright: false })).toEqual({
      author: 'From Xmp',
    });
    expect(readCredits(file, 'png', { author: false, copyright: true })).toEqual({
      copyright: 'Xmp rights',
    });
    expect(readCredits(FILES.png({}), 'png', BOTH)).toEqual({});
    expect(readCredits(gif(8, 4), 'gif', BOTH)).toEqual({});
  });
});

describe('hostile files (properties)', () => {
  const next = random(285_001);

  it.each(FORMATS)('never throw, whatever bytes of a %s are changed', (format) => {
    const file = FILES[format]({ exif: EXIF, xmp: XMP, iptc: IPTC });
    for (let run = 0; run < 1500; run += 1) {
      const broken = new Uint8Array(file);
      for (let change = whole(next, 1, 6); change > 0; change -= 1) {
        // The bytes that make a reader go wrong: large counts and lengths, zero, one.
        broken[whole(next, 0, broken.length - 1)] =
          [0, 1, 0x7f, 0x80, 0xff][whole(next, 0, 4)] ?? 0;
      }
      const end = whole(next, 0, 3) === 0 ? whole(next, 0, broken.length) : broken.length;
      const credits = readCredits(broken.subarray(0, end), format, BOTH);
      for (const text of Object.values(credits)) {
        expect(Array.from(text).length).toBeLessThanOrEqual(300);
        expect(text).not.toMatch(/[\p{Cc}\p{Zl}\p{Zp}]/u);
      }
    }
  });

  it.each(FORMATS)('never throw on noise behind the start of a %s', (format) => {
    const head = FILES[format]({}).subarray(0, format === 'avif' ? 28 : 12);
    for (let run = 0; run < 500; run += 1) {
      const rest = noise(next, whole(next, 1, 12), 10, true).data;
      expect(() => readCredits(bytes(head, new Uint8Array(rest)), format, BOTH)).not.toThrow();
    }
  });
});
