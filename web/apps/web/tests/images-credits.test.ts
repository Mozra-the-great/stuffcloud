import { describe, expect, it } from 'vitest';
import {
  cleanCredit,
  creditsOf,
  decodeText,
  MAX_CREDIT_CHARS,
  pickCredits,
} from '../src/images/credits.ts';
import { ascii, big, join, small, take } from '../src/images/bytes.ts';
import { readExifCredits, writeExifCredits } from '../src/images/exif-credits.ts';
import { readIptcCredits } from '../src/images/iptc-credits.ts';
import { Reader, ShortRead } from '../src/images/sniff.ts';
import { readXmpCredits } from '../src/images/xmp-credits.ts';
import {
  dataSet,
  exifBlock,
  exifWith,
  iptcWith,
  resource,
  textEntry,
  xmpWith,
} from './credit-builders.ts';
import { bytes, u16, u32 } from './image-fixtures.ts';

/** The texts a visitor can keep when a picture is converted (issue #285, ADR 0029): reading them from the three kinds of blocks, and the new EXIF block. */

const NAMES = { author: 'Jane Example', copyright: '© 2026 Jane Example' } as const;
const utf8 = (text: string): Uint8Array => new TextEncoder().encode(text);
const char = (code: number): string => String.fromCodePoint(code);

describe('the byte helpers', () => {
  it('write numbers in both orders', () => {
    expect(big(0x01020304, 4)).toEqual([1, 2, 3, 4]);
    expect(big(0xfffe, 2)).toEqual([0xff, 0xfe]);
    expect(small(0x01020304, 4)).toEqual([4, 3, 2, 1]);
    expect(small(0x01020304, 3)).toEqual([4, 3, 2]);
    expect(small(0xfffe, 2)).toEqual([0xfe, 0xff]);
  });

  it('join parts and take a view that lies inside the bytes', () => {
    const joined = join(ascii('ab'), new Uint8Array([1]), []);
    expect(Array.from(joined)).toEqual([97, 98, 1]);
    const r = new Reader(joined, false);
    expect(Array.from(take(r.bytes, 1, 2))).toEqual([98, 1]);
    expect(take(r.bytes, 3, 0)).toHaveLength(0);
    expect(() => take(r.bytes, 1, 3)).toThrow(ShortRead);
  });
});

describe('cleanCredit', () => {
  it('makes one line: gaps and control characters become one space, the ends are trimmed', () => {
    expect(cleanCredit([' \tJane\r\n\u0000 \u0085Example\u0007 '])).toBe('Jane Example');
  });

  it('joins several texts and leaves empty ones out', () => {
    expect(cleanCredit(['Jane Example', ' ', 'Alex Example'])).toBe('Jane Example; Alex Example');
    expect(cleanCredit([])).toBeUndefined();
    expect(cleanCredit(['', ' \n '])).toBeUndefined();
  });

  it('drops what nobody can see, but not the joiners some scripts need', () => {
    for (const code of [0x202e, 0x2066, 0x200b, 0xfeff, 0xe0041, 0xe000, 0xd800, 0xad]) {
      expect(cleanCredit([`a${char(code)}b`]), code.toString(16)).toBe('ab');
    }
    for (const code of [0x200c, 0x200d]) {
      expect(cleanCredit([`a${char(code)}b`])).toBe(`a${char(code)}b`);
    }
    expect(cleanCredit(['名前 Пример é 😀'])).toBe('名前 Пример é 😀');
  });

  it('keeps a text of the longest length and cuts one that is a character longer', () => {
    const longest = '😀'.repeat(MAX_CREDIT_CHARS);
    expect(cleanCredit([longest])).toBe(longest);
    const cut = cleanCredit([`${longest}a`]);
    expect(cut).toBe(`${'😀'.repeat(MAX_CREDIT_CHARS - 1)}…`);
  });
});

describe('decodeText', () => {
  it('reads UTF-8, and Windows-1252 when it is not UTF-8', () => {
    expect(decodeText(utf8('© Zoë'))).toBe('© Zoë');
    expect(decodeText(new Uint8Array([0xa9, 0x20, 0x5a, 0x6f, 0xeb, 0x80]))).toBe('© Zoë€');
  });
});

describe('creditsOf and pickCredits', () => {
  it('leave out what has no text', () => {
    expect(creditsOf({ author: [' '], copyright: ['x'] })).toStrictEqual({ copyright: 'x' });
    expect(creditsOf({ author: ['a'], copyright: [] })).toStrictEqual({ author: 'a' });
  });

  it('take each wanted field from the first source that has it, and no other field', () => {
    const sources = [{ copyright: 'c1' }, { author: 'a2', copyright: 'c2' }, { author: 'a3' }];
    expect(pickCredits(sources, { author: true, copyright: true })).toEqual({
      author: 'a2',
      copyright: 'c1',
    });
    expect(pickCredits(sources, { author: true, copyright: false })).toEqual({ author: 'a2' });
    expect(pickCredits(sources, { author: false, copyright: true })).toEqual({ copyright: 'c1' });
    expect(pickCredits(sources, { author: false, copyright: false })).toEqual({});
    expect(pickCredits([{}], { author: true, copyright: true })).toEqual({});
  });
});

describe('readExifCredits', () => {
  it('finds both fields in either byte order, and only them', () => {
    expect(readExifCredits(exifWith(NAMES))).toEqual(NAMES);
    expect(readExifCredits(exifWith(NAMES, false))).toEqual(NAMES);
    expect(readExifCredits(exifWith({ author: 'Jane Example' }))).toEqual({
      author: 'Jane Example',
    });
    expect(readExifCredits(exifWith({}))).toEqual({});
  });

  it('refuses a block that does not start as a TIFF block', () => {
    const block = exifWith(NAMES);
    for (const at of [0, 1, 2, 3]) {
      const broken = new Uint8Array(block);
      broken[at] = 0x7a;
      expect(readExifCredits(broken), String(at)).toEqual({});
    }
    const wrongOrder = new Uint8Array(exifWith(NAMES, false));
    wrongOrder.set([0x2a, 0], 2);
    expect(readExifCredits(wrongOrder)).toEqual({});
    expect(readExifCredits(new Uint8Array(0))).toEqual({});
  });

  it('reads a value of up to four bytes in the entry and a longer one where the entry points', () => {
    expect(readExifCredits(exifBlock([textEntry(0x013b, 'Jan')]))).toEqual({ author: 'Jan' });
    expect(readExifCredits(exifBlock([textEntry(0x013b, 'Jane')]))).toEqual({ author: 'Jane' });
  });

  it('ends the author at the first zero byte and takes two parts of a copyright, not three', () => {
    const value = utf8('one\0two\0three\0');
    const block = exifBlock([
      { tag: 0x013b, type: 2, value },
      { tag: 0x8298, type: 2, value },
    ]);
    expect(readExifCredits(block)).toEqual({ author: 'one', copyright: 'one; two' });
    // The editor alone: the photographer's part is a space, as the standard says.
    const editor = exifBlock([{ tag: 0x8298, type: 2, value: utf8(' \0Example Press\0') }]);
    expect(readExifCredits(editor)).toEqual({ copyright: 'Example Press' });
  });

  it('takes the text types only, and the first entry of a tag', () => {
    const of = (type: number): unknown =>
      readExifCredits(exifBlock([{ tag: 0x013b, type, value: utf8('Jane Example\0') }]));
    expect(of(2)).toEqual({ author: 'Jane Example' });
    expect(of(129)).toEqual({ author: 'Jane Example' });
    for (const type of [0, 1, 3, 7]) {
      expect(of(type), String(type)).toEqual({});
    }
    const twice = exifBlock([textEntry(0x013b, 'first one'), textEntry(0x013b, 'second one')]);
    expect(readExifCredits(twice)).toEqual({ author: 'first one' });
  });

  it('leaves out a value that reaches past the block by one byte, and keeps the other field', () => {
    const value = utf8('Jane Example\0');
    const at = (offset: number, count: number): unknown =>
      readExifCredits(
        exifBlock([textEntry(0x8298, 'mine'), { tag: 0x013b, type: 2, value, count, offset }]),
      );
    // Header 10, two entries 24, end 4, then "mine\0" at 38 and the value at 43: the block has 56 bytes.
    expect(at(43, 13)).toEqual({ author: 'Jane Example', copyright: 'mine' });
    expect(at(43, 14)).toEqual({ copyright: 'mine' });
    expect(at(0xffffffff, 0xffffffff)).toEqual({ copyright: 'mine' });
  });

  it('gives what stands before the cut when a directory claims more entries than it has', () => {
    const block = exifWith(NAMES).slice(0, 10 + 5 * 12 + 4 + 200);
    const more = new Uint8Array(block);
    more.set([0xff, 0xff], 8);
    expect(readExifCredits(more)).toEqual(NAMES);
    // One that claims none has none, whatever stands behind the count.
    const none = exifBlock([textEntry(0x013b, 'Jane Example')]);
    none.set([0, 0], 8);
    expect(readExifCredits(none)).toEqual({});
    expect(readExifCredits(block.subarray(0, 10 + 2 * 12))).toEqual({});
    // A directory outside the block, and one that starts at the header itself: no loop, no text.
    for (const start of [0xffffffff, 0]) {
      const lost = new Uint8Array(block);
      lost.set(u32(start, true), 4);
      expect(readExifCredits(lost)).toEqual({});
    }
  });
});

describe('writeExifCredits', () => {
  it('writes nothing for nothing', () => {
    expect(writeExifCredits({})).toBeUndefined();
  });

  it('writes a block with exactly the bytes the format asks for', () => {
    expect(Array.from(writeExifCredits({ author: 'Jane', copyright: 'abc' }) ?? [])).toEqual(
      Array.from(
        bytes(
          'II*\0',
          u32(8, true),
          u16(2, true),
          // Author: 5 characters with the zero byte, so it stands behind the directory (at 38).
          [...u16(0x013b, true), ...u16(2, true), ...u32(5, true), ...u32(38, true)],
          // Copyright: 4 characters with the zero byte fit in the entry.
          [...u16(0x8298, true), ...u16(2, true), ...u32(4, true)],
          'abc\0',
          u32(0, true),
          'Jane\0',
          // Values are padded to an even length.
          [0],
        ),
      ),
    );
    // A short value fills its place in the entry, and the end of the directory follows.
    expect(Array.from((writeExifCredits({ author: 'a' }) ?? []).slice(18))).toEqual([
      97, 0, 0, 0, 0, 0, 0, 0,
    ]);
  });

  it('puts the second value where the first one ends, for even and odd lengths', () => {
    for (const author of ['Jane Example', 'Jane Examples']) {
      const written = writeExifCredits({ author, copyright: NAMES.copyright });
      expect(written?.length).toBe(38 + 14 + 22);
      expect(readExifCredits(written ?? new Uint8Array(0))).toEqual({
        author,
        copyright: NAMES.copyright,
      });
    }
  });
});

describe('readXmpCredits', () => {
  const rdf = (content: string, attributes = ''): Uint8Array =>
    utf8(
      `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF><rdf:Description ${attributes}>${content}</rdf:Description></rdf:RDF></x:xmpmeta>`,
    );

  it('finds both fields and nothing else', () => {
    expect(readXmpCredits(utf8(xmpWith(NAMES)))).toEqual(NAMES);
    expect(readXmpCredits(utf8(xmpWith({})))).toEqual({});
  });

  it('reads every author of a list, and the first language of the copyright', () => {
    const packet = rdf(
      '<dc:creator><rdf:Bag><rdf:li>One</rdf:li><rdf:li>Two</rdf:li></rdf:Bag></dc:creator>' +
        '<dc:rights><rdf:Alt><rdf:li xml:lang="x-default">Mine</rdf:li><rdf:li xml:lang="de">Meins</rdf:li></rdf:Alt></dc:rights>',
    );
    expect(readXmpCredits(packet)).toEqual({ author: 'One; Two', copyright: 'Mine' });
  });

  it('reads the texts written as attributes or as plain elements, and the element first', () => {
    expect(readXmpCredits(rdf('', 'dc:creator="One" dc:rights="Mine"'))).toEqual({
      author: 'One',
      copyright: 'Mine',
    });
    expect(
      readXmpCredits(
        rdf(
          '<dc:creator>Two</dc:creator><dc:rights>Yours</dc:rights>',
          'dc:creator="One" dc:rights="Mine"',
        ),
      ),
    ).toEqual({ author: 'Two', copyright: 'Yours' });
  });

  it('takes no text from a structure it does not know', () => {
    expect(readXmpCredits(rdf('<dc:creator><ex:a>x</ex:a></dc:creator>'))).toEqual({});
    expect(
      readXmpCredits(
        rdf('<dc:creator><rdf:Seq><rdf:li><ex:a>x</ex:a></rdf:li></rdf:Seq></dc:creator>'),
      ),
    ).toEqual({});
    expect(readXmpCredits(rdf('<dc:rights><rdf:Alt>text</rdf:Alt></dc:rights>'))).toEqual({});
    expect(readXmpCredits(utf8('<x:xmpmeta>text</x:xmpmeta>'))).toEqual({});
    expect(readXmpCredits(utf8('<a><rdf:RDF>text</rdf:RDF></a>'))).toEqual({});
    expect(
      readXmpCredits(utf8('<a><rdf:RDF><rdf:Description>text</rdf:Description></rdf:RDF></a>')),
    ).toEqual({});
  });

  it('reads several descriptions, a packet without the outer element and one that ends with zero bytes', () => {
    const one = '<rdf:Description><dc:creator>One</dc:creator></rdf:Description>';
    const two = '<rdf:Description><dc:rights>Mine</dc:rights></rdf:Description>';
    expect(readXmpCredits(utf8(`<rdf:RDF>${one}${two}</rdf:RDF>\0\0`))).toEqual({
      author: 'One',
      copyright: 'Mine',
    });
  });

  it('gives nothing for what is not XML and for a document with entities of its own', () => {
    expect(readXmpCredits(new Uint8Array(0))).toEqual({});
    expect(readXmpCredits(utf8(xmpWith(NAMES)).subarray(0, 300))).toEqual({});
    const bomb = `<!DOCTYPE a [<!ENTITY b "x">]>${xmpWith({ author: '&b;' }).replace(/^<\?.*?\?>/, '')}`;
    expect(readXmpCredits(utf8(bomb))).toEqual({});
  });

  it('takes a list of more authors than a call can have arguments', () => {
    const packet = rdf(
      `<dc:creator><rdf:Seq>${'<rdf:li/>'.repeat(200_000)}</rdf:Seq></dc:creator>`,
    );
    expect(readXmpCredits(packet)).toEqual({});
  });
});

describe('readIptcCredits', () => {
  const segmentOf = (...sets: Uint8Array[]): Uint8Array =>
    bytes('Photoshop 3.0\0', resource(0x0404, bytes(...sets)));

  it('finds both fields behind other resources and other data sets', () => {
    expect(readIptcCredits(iptcWith(NAMES))).toEqual(NAMES);
    expect(readIptcCredits(iptcWith({}))).toEqual({});
  });

  it('joins several by-lines', () => {
    expect(readIptcCredits(segmentOf(dataSet(80, 'One'), dataSet(80, 'Two')))).toEqual({
      author: 'One; Two',
    });
  });

  it('refuses another header, and gives nothing without an IPTC resource', () => {
    const other = new Uint8Array(iptcWith(NAMES));
    other[0] = 0x70;
    expect(readIptcCredits(other)).toEqual({});
    expect(readIptcCredits(bytes('Photoshop 3.0\0', resource(1, dataSet(80, 'One'))))).toEqual({});
    expect(readIptcCredits(new Uint8Array(0))).toEqual({});
  });

  it('skips a resource by its padded name and size', () => {
    for (const name of ['', 'a', 'ab']) {
      for (const data of [bytes([]), bytes([1]), bytes([1, 2])]) {
        const body = bytes(
          'Photoshop 3.0\0',
          resource(1, data, name),
          resource(0x0404, dataSet(80, 'One'), name),
        );
        expect(readIptcCredits(body), `${name} ${String(data.length)}`).toEqual({ author: 'One' });
      }
    }
  });

  it('looks at record 2 only', () => {
    const other = new Uint8Array(dataSet(80, 'One'));
    other[1] = 3;
    expect(readIptcCredits(segmentOf(other))).toEqual({});
  });

  it('stops at a byte that starts no data set and at a length of a length, and keeps what came before', () => {
    const one = dataSet(80, 'One');
    expect(readIptcCredits(segmentOf(one, bytes([0]), dataSet(116, 'Mine')))).toEqual({
      author: 'One',
    });
    // 0x8000 and above says that a longer length follows; 0x7fff is the longest plain one.
    const plain = dataSet(80, 'a'.repeat(0x7fff));
    expect(readIptcCredits(segmentOf(plain)).author).toHaveLength(300);
    const extended = bytes([0x1c, 2, 80, 0x80, 0], new Uint8Array(0x8000).fill(0x61));
    expect(readIptcCredits(segmentOf(one, extended))).toEqual({ author: 'One' });
  });

  it('leaves out a data set and a resource that reach past the end by one byte', () => {
    const short = bytes([0x1c, 2, 116, 0, 5], 'Mine');
    expect(readIptcCredits(segmentOf(dataSet(80, 'One'), short))).toEqual({ author: 'One' });
    const whole = segmentOf(dataSet(80, 'Ones'), dataSet(116, 'Mine'));
    expect(readIptcCredits(whole)).toEqual({ author: 'Ones', copyright: 'Mine' });
    expect(readIptcCredits(whole.subarray(0, whole.length - 1))).toEqual({});
  });
});
