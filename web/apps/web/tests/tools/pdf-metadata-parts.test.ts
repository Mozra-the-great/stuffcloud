import { describe, expect, it } from 'vitest';
import { formatPdfDate, parsePdfDate, xmpDate } from '../../src/tools/pdf-metadata/date.ts';
import { cleanName, editedName } from '../../src/tools/pdf-metadata/names.ts';
import {
  buildXmp,
  MAX_XMP_BYTES,
  MAX_XMP_PROPERTIES,
  MAX_XMP_VALUE_CHARS,
  readXmp,
} from '../../src/tools/pdf-metadata/xmp.ts';
import type { Fields } from '../../src/tools/pdf-metadata/types.ts';
import { sampleXmp } from '../metadata-fixtures.ts';

const bytes = (text: string): Uint8Array => new TextEncoder().encode(text);

describe('parsePdfDate', () => {
  it('reads every part of a full date with an offset', () => {
    expect(parsePdfDate("D:20240503142210+02'00'")).toEqual({
      year: 2024,
      month: 5,
      day: 3,
      hour: 14,
      minute: 22,
      second: 10,
      offsetMinutes: 120,
    });
    expect(parsePdfDate("D:20240503142210-05'30'")?.offsetMinutes).toBe(-330);
    expect(parsePdfDate('D:20240503142210Z')?.offsetMinutes).toBe(0);
  });

  it('fills what the file leaves out: month and day with 1, the time with 0, and no offset', () => {
    expect(parsePdfDate('D:2024')).toEqual({
      year: 2024,
      month: 1,
      day: 1,
      hour: 0,
      minute: 0,
      second: 0,
      offsetMinutes: undefined,
    });
    expect(parsePdfDate('D:202405')?.month).toBe(5);
    expect(parsePdfDate('D:20240503')?.day).toBe(3);
    expect(parsePdfDate('D:2024050314')?.hour).toBe(14);
    expect(parsePdfDate('D:202405031422')?.minute).toBe(22);
  });

  it('takes the forms files in the wild have: no D:, no apostrophes, an offset without minutes, trailing apostrophe', () => {
    expect(parsePdfDate('20240503142210')?.second).toBe(10);
    expect(parsePdfDate('D:20240503142210+0200')?.offsetMinutes).toBe(120);
    expect(parsePdfDate('D:20240503142210+02')?.offsetMinutes).toBe(120);
    expect(parsePdfDate("D:20240503142210+02'")?.offsetMinutes).toBe(120);
    expect(parsePdfDate("  D:20240503142210+02'00'  ")?.offsetMinutes).toBe(120);
  });

  it('takes only a whole date: nothing in front of it, nothing behind it', () => {
    expect(parsePdfDate('x2024')).toBeUndefined();
    expect(parsePdfDate('D:2024x')).toBeUndefined();
    expect(parsePdfDate('1D:2024')).toBeUndefined();
  });

  it('takes the UTC form some producers write, a Z followed by a zero offset', () => {
    expect(parsePdfDate("D:20240503142210Z00'00'")?.offsetMinutes).toBe(0);
    expect(parsePdfDate('D:20240503142210Z0000')?.offsetMinutes).toBe(0);
    expect(parsePdfDate("D:20240503142210Z00'00")?.offsetMinutes).toBe(0);
    expect(parsePdfDate('D:20240503142210Z00')).toBeUndefined();
    expect(formatPdfDate("D:20240503142210Z00'00'")).toBe('2024-05-03 14:22:10 +00:00');
    expect(xmpDate("D:20240503142210Z00'00'")).toBe('2024-05-03T14:22:10Z');
  });

  it('knows the days of each month, leap years included', () => {
    expect(parsePdfDate('D:20240229')).toBeDefined();
    expect(parsePdfDate('D:20230229')).toBeUndefined();
    expect(parsePdfDate('D:20240431')).toBeUndefined();
    expect(parsePdfDate('D:20240430')).toBeDefined();
    expect(parsePdfDate('D:20241231')).toBeDefined();
    expect(parsePdfDate('D:20240100')).toBeUndefined();
    expect(parsePdfDate('D:20240132')).toBeUndefined();
  });

  it('refuses a month, hour, minute, second or offset that does not exist, and text that is no date', () => {
    for (const raw of [
      'D:20240001',
      'D:20241301',
      'D:2024050324',
      'D:202405031460',
      'D:20240503146060',
      'D:20240503142260',
      "D:20240503142210+24'00'",
      "D:20240503142210+02'60'" + 'x',
      'D:2024050314221',
      'D:20x4',
      '',
      'yesterday',
      'D:',
      'D:202',
    ]) {
      expect(parsePdfDate(raw), raw).toBeUndefined();
    }
    expect(parsePdfDate('D:20240503235959')).toBeDefined();
    expect(parsePdfDate("D:20240503142210+23'59'")?.offsetMinutes).toBe(23 * 60 + 59);
    expect(parsePdfDate('D:20240503000000')).toBeDefined();
  });
});

describe('formatPdfDate', () => {
  it('writes the date for people, with the offset when the file has one', () => {
    expect(formatPdfDate("D:20240503142210+02'00'")).toBe('2024-05-03 14:22:10 +02:00');
    expect(formatPdfDate("D:20240503142210-05'30'")).toBe('2024-05-03 14:22:10 -05:30');
    expect(formatPdfDate('D:20240503142210Z')).toBe('2024-05-03 14:22:10 +00:00');
    expect(formatPdfDate('D:20240503142210')).toBe('2024-05-03 14:22:10');
    expect(formatPdfDate('D:2024')).toBe('2024-01-01 00:00:00');
    expect(formatPdfDate('D:00420102')).toBe('0042-01-02 00:00:00');
  });

  it('leaves what is not a date as the file wrote it', () => {
    expect(formatPdfDate('last Tuesday')).toBe('last Tuesday');
    expect(formatPdfDate('D:20241301')).toBe('D:20241301');
  });
});

describe('xmpDate', () => {
  it('writes ISO 8601: Z for UTC, the offset otherwise, none when there is none', () => {
    expect(xmpDate("D:20240503142210+02'00'")).toBe('2024-05-03T14:22:10+02:00');
    expect(xmpDate('D:20240503142210Z')).toBe('2024-05-03T14:22:10Z');
    expect(xmpDate("D:20240503142210+00'00'")).toBe('2024-05-03T14:22:10Z');
    expect(xmpDate('D:20240503142210')).toBe('2024-05-03T14:22:10');
    expect(xmpDate('D:2024')).toBe('2024-01-01T00:00:00');
    expect(xmpDate('D:00420102')).toBe('0042-01-02T00:00:00');
  });

  it('says nothing for what is not a date', () => {
    expect(xmpDate('soon')).toBeUndefined();
  });
});

describe('readXmp', () => {
  it('lists the properties of a packet: attributes and elements, lists and language alternatives', () => {
    const packet = sampleXmp();
    const found = readXmp(bytes(packet));
    expect(found).toMatchObject({
      bytes: bytes(packet).length,
      unreadable: false,
      truncated: false,
    });
    expect(found.properties).toEqual([
      { name: 'xmp:CreatorTool', value: 'Creator-App-Name' },
      { name: 'pdf:Producer', value: 'Producer-Engine-Name' },
      { name: 'dc:format', value: 'application/pdf' },
      { name: 'dc:title', value: 'Board-Minutes-Title' },
      { name: 'dc:creator', value: 'Alice-Author-Name, Bob' },
      { name: 'ex:Secret', value: 'XmpOnly-Secret-Value' },
    ]);
  });

  it('reads several descriptions, a bag, a structure and a repeated element', () => {
    const packet = [
      '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r">',
      '<rdf:Description rdf:about="a" xmlns:p="urn:p"><p:Bag><rdf:Bag><rdf:li>one</rdf:li><rdf:li>two</rdf:li></rdf:Bag></p:Bag>',
      '<p:Struct><p:A>x</p:A><p:B>y</p:B></p:Struct><p:Rep>1</p:Rep><p:Rep>2</p:Rep><p:Empty/></rdf:Description>',
      '<rdf:Description rdf:about="b" xmlns:q="urn:q" q:Z="last"/>',
      '</rdf:RDF></x:xmpmeta>',
    ].join('');
    expect(readXmp(bytes(packet)).properties).toEqual([
      { name: 'p:Bag', value: 'one, two' },
      { name: 'p:Struct', value: 'x, y' },
      { name: 'p:Rep', value: '1, 2' },
      { name: 'q:Z', value: 'last' },
    ]);
  });

  it('skips the namespace declarations, rdf:about and xml: attributes, and reads UTF-16 packets', () => {
    const packet =
      '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xml:lang="en" xmlns:p="urn:p" p:A="ü"/></rdf:RDF></x:xmpmeta>';
    expect(readXmp(bytes(packet)).properties).toEqual([{ name: 'p:A', value: 'ü' }]);
    const big = Uint8Array.from([
      0xfe,
      0xff,
      ...Array.from(packet).flatMap((c) => [0, c.charCodeAt(0)]),
    ]);
    expect(readXmp(big).properties).toEqual([{ name: 'p:A', value: 'ü' }]);
    const little = Uint8Array.from([
      0xff,
      0xfe,
      ...Array.from(packet).flatMap((c) => [c.charCodeAt(0), 0]),
    ]);
    expect(readXmp(little).properties).toHaveLength(1);
  });

  it('does not list empty properties', () => {
    const packet =
      '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p" p:A="" p:B="  "><p:C></p:C></rdf:Description></rdf:RDF></x:xmpmeta>';
    expect(readXmp(bytes(packet)).properties).toEqual([]);
  });

  it('cuts the list at 200 properties and a value at 500 characters', () => {
    const many = Array.from(
      { length: MAX_XMP_PROPERTIES + 3 },
      (_, n) => `<p:K${String(n)}>v</p:K${String(n)}>`,
    ).join('');
    const packet = `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p">${many}</rdf:Description></rdf:RDF></x:xmpmeta>`;
    const found = readXmp(bytes(packet));
    expect(found.properties).toHaveLength(MAX_XMP_PROPERTIES);
    expect(found.truncated).toBe(true);
    const exact = readXmp(bytes(packet.replace(/<p:K(?:200|201|202)>v<\/p:K\d+>/g, '')));
    expect(exact.properties).toHaveLength(MAX_XMP_PROPERTIES);
    expect(exact.truncated).toBe(false);
    const long = `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p"><p:L>${'a'.repeat(MAX_XMP_VALUE_CHARS + 1)}</p:L><p:M>${'b'.repeat(MAX_XMP_VALUE_CHARS)}</p:M></rdf:Description></rdf:RDF></x:xmpmeta>`;
    const [cut, whole] = readXmp(bytes(long)).properties;
    expect(cut?.value).toBe(`${'a'.repeat(MAX_XMP_VALUE_CHARS)}…`);
    expect(whole?.value).toBe('b'.repeat(MAX_XMP_VALUE_CHARS));
  });

  it('does not follow a structure deeper than it reads', () => {
    let nested = 'deep';
    for (let level = 0; level < 12; level += 1) {
      nested = `<p:N${String(level)}>${nested}</p:N${String(level)}>`;
    }
    const packet = `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p"><p:Top>${nested}</p:Top><p:Shallow><p:A><p:B>ok</p:B></p:A></p:Shallow></rdf:Description></rdf:RDF></x:xmpmeta>`;
    expect(readXmp(bytes(packet)).properties).toEqual([{ name: 'p:Shallow', value: 'ok' }]);
  });

  it('reads only the items of an Alt, a Seq and a Bag, and nothing of what else the container holds', () => {
    const wrap = (inner: string): string =>
      `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p">${inner}</rdf:Description></rdf:RDF></x:xmpmeta>`;
    for (const kind of ['rdf:Alt', 'rdf:Seq', 'rdf:Bag']) {
      const packet = wrap(
        `<p:L><${kind}><rdf:li>one</rdf:li><p:other>stray</p:other><rdf:li>two</rdf:li></${kind}></p:L>`,
      );
      expect(readXmp(bytes(packet)).properties, kind).toEqual([{ name: 'p:L', value: 'one, two' }]);
    }
  });

  it('lists nothing for a container without items or with text instead of them', () => {
    const wrap = (inner: string): string =>
      `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p">${inner}</rdf:Description></rdf:RDF></x:xmpmeta>`;
    for (const kind of ['rdf:Alt', 'rdf:Seq', 'rdf:Bag']) {
      expect(readXmp(bytes(wrap(`<p:L><${kind}>text</${kind}></p:L>`))).properties, kind).toEqual(
        [],
      );
      expect(
        readXmp(bytes(wrap(`<p:L><${kind}><p:other>stray</p:other></${kind}></p:L>`))).properties,
        kind,
      ).toEqual([]);
      expect(readXmp(bytes(wrap(`<p:L><${kind}/></p:L>`))).properties, kind).toEqual([]);
    }
  });

  it('leaves out the parts of a list or a structure that are empty, and does not count the text of a description', () => {
    const wrap = (inner: string, attributes = ''): string =>
      `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p"${attributes}>${inner}</rdf:Description></rdf:RDF></x:xmpmeta>`;
    expect(readXmp(bytes(wrap('<p:Rep>1</p:Rep><p:Rep/><p:Rep>2</p:Rep>'))).properties).toEqual([
      { name: 'p:Rep', value: '1, 2' },
    ]);
    expect(readXmp(bytes(wrap('<p:S><p:A>x</p:A><p:B/><p:C>y</p:C></p:S>'))).properties).toEqual([
      { name: 'p:S', value: 'x, y' },
    ]);
    expect(readXmp(bytes(wrap('words between', ' p:A="kept"'))).properties).toEqual([
      { name: 'p:A', value: 'kept' },
    ]);
  });

  it('reads a text with attributes next to it as the text', () => {
    const packet =
      '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p"><p:T xml:lang="de">  Hallo  </p:T></rdf:Description></rdf:RDF></x:xmpmeta>';
    expect(readXmp(bytes(packet)).properties).toEqual([{ name: 'p:T', value: 'Hallo' }]);
  });

  it('follows a structure down to the sixth level and no further, also inside a repeated element', () => {
    const wrap = (inner: string): string =>
      `<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p">${inner}</rdf:Description></rdf:RDF></x:xmpmeta>`;
    const chain = (levels: number, leaf: string): string => {
      let nested = leaf;
      for (let level = levels - 1; level >= 0; level -= 1) {
        nested = `<p:N${String(level)}>${nested}</p:N${String(level)}>`;
      }
      return nested;
    };
    const leaf = '<p:Leaf>deep</p:Leaf>';
    // N0 .. N5 are six levels: the structure of the last one is read, the one of a seventh level is not.
    expect(readXmp(bytes(wrap(chain(6, leaf)))).properties).toEqual([
      { name: 'p:N0', value: 'deep' },
    ]);
    expect(readXmp(bytes(wrap(chain(7, leaf)))).properties).toEqual([]);
    // A repeated element counts as one level: its items are one level deeper than the list.

    const items = '<p:X><p:Leaf>a</p:Leaf></p:X><p:X><p:Leaf>b</p:Leaf></p:X>';

    expect(readXmp(bytes(wrap(chain(4, items)))).properties).toEqual([
      { name: 'p:N0', value: 'a, b' },
    ]);
    expect(readXmp(bytes(wrap(chain(5, items)))).properties).toEqual([]);
    // The items of an Alt, a Seq or a Bag are one level deeper than the container.
    const structured = '<rdf:Bag><rdf:li><p:A>x</p:A></rdf:li></rdf:Bag>';
    expect(readXmp(bytes(wrap(chain(5, structured)))).properties).toEqual([
      { name: 'p:N0', value: 'x' },
    ]);
    expect(readXmp(bytes(wrap(chain(6, structured)))).properties).toEqual([]);
    // Text items of a list at the deepest level are still read.
    expect(readXmp(bytes(wrap(chain(6, '<p:T>a</p:T><p:T>b</p:T>')))).properties).toEqual([
      { name: 'p:N0', value: 'a, b' },
    ]);
  });

  it('knows a UTF-16 packet by both bytes of its mark and by nothing else', () => {
    const packet =
      '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p" p:A="ü"/></rdf:RDF></x:xmpmeta>';
    const big = Array.from(packet).flatMap((c) => [0, c.charCodeAt(0)]);
    const little = Array.from(packet).flatMap((c) => [c.charCodeAt(0), 0]);
    const withMark = (mark: number[], body: number[]): Uint8Array =>
      Uint8Array.from([...mark, ...body]);
    expect(readXmp(withMark([0xfe, 0xff], big)).unreadable).toBe(false);
    expect(readXmp(withMark([0xff, 0xfe], little)).unreadable).toBe(false);
    for (const mark of [
      [0xfe, 0x00],
      [0x00, 0xff],
      [0xfe, 0xfe],
      [0xff, 0xff],
    ]) {
      expect(readXmp(withMark(mark, big)).unreadable, mark.join()).toBe(true);
    }
    for (const mark of [
      [0xff, 0x00],
      [0x00, 0xfe],
      [0xfe, 0xfe],
      [0xff, 0xff],
    ]) {
      expect(readXmp(withMark(mark, little)).unreadable, mark.join()).toBe(true);
    }
  });

  it('reads a packet of exactly 1 MiB', () => {
    const head = '<x:xmpmeta xmlns:x="adobe:ns:meta/"/>';
    const packet = `${head}${' '.repeat(MAX_XMP_BYTES - head.length)}`;
    expect(bytes(packet).length).toBe(MAX_XMP_BYTES);
    expect(readXmp(bytes(packet)).unreadable).toBe(false);
    expect(readXmp(bytes(`${packet} `)).unreadable).toBe(true);
  });

  it('says it cannot read a packet that is no XML, is empty, or is over 1 MiB, and gives only its size', () => {
    for (const text of ['<unclosed>', '', 'plain text', '<!DOCTYPE x [<!ENTITY a "b">]><x/>']) {
      expect(readXmp(bytes(text)), text).toEqual({
        bytes: bytes(text).length,
        properties: [],
        unreadable: true,
        truncated: false,
      });
    }
    expect(readXmp(new Uint8Array(MAX_XMP_BYTES + 1))).toMatchObject({
      unreadable: true,
      bytes: MAX_XMP_BYTES + 1,
    });
    const padded = `<x:xmpmeta xmlns:x="adobe:ns:meta/"/>${' '.repeat(MAX_XMP_BYTES - 40)}`;
    expect(bytes(padded).length).toBeLessThanOrEqual(MAX_XMP_BYTES);
    expect(readXmp(bytes(padded)).unreadable).toBe(false);
  });

  it('finds nothing in an XML document that is not XMP', () => {
    expect(readXmp(bytes('<html><body>x</body></html>'))).toMatchObject({
      properties: [],
      unreadable: false,
    });
    expect(
      readXmp(bytes('<x:xmpmeta xmlns:x="adobe:ns:meta/">text</x:xmpmeta>')).properties,
    ).toEqual([]);
    expect(
      readXmp(
        bytes(
          '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r">text</rdf:RDF></x:xmpmeta>',
        ),
      ).properties,
    ).toEqual([]);
    expect(
      readXmp(
        bytes(
          '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description>text</rdf:Description></rdf:RDF></x:xmpmeta>',
        ),
      ).properties,
    ).toEqual([]);
  });
});

const NONE: Fields = {
  title: '',
  author: '',
  subject: '',
  keywords: '',
  creator: '',
  producer: '',
};

describe('buildXmp', () => {
  it('writes a packet that its own reader reads back, property by property', () => {
    const fields: Fields = {
      title: 'T',
      author: 'A',
      subject: 'S',
      keywords: 'K',
      creator: 'C',
      producer: 'P',
    };
    const packet = buildXmp({
      fields,
      created: "D:20240503142210+02'00'",
      modified: 'D:20240504Z',
    });
    expect(readXmp(bytes(packet)).properties).toEqual([
      { name: 'dc:format', value: 'application/pdf' },
      { name: 'dc:title', value: 'T' },
      { name: 'dc:creator', value: 'A' },
      { name: 'dc:description', value: 'S' },
      { name: 'pdf:Keywords', value: 'K' },
      { name: 'pdf:Producer', value: 'P' },
      { name: 'xmp:CreatorTool', value: 'C' },
      { name: 'xmp:CreateDate', value: '2024-05-03T14:22:10+02:00' },
      { name: 'xmp:ModifyDate', value: '2024-05-04T00:00:00Z' },
    ]);
  });

  it('writes an element only for a field that has text, each under its own name', () => {
    const only = (name: keyof Fields): string =>
      buildXmp({ fields: { ...NONE, [name]: 'x' }, created: undefined, modified: undefined });
    const elements = {
      title: '<dc:title>',
      author: '<dc:creator>',
      subject: '<dc:description>',
      keywords: '<pdf:Keywords>',
      producer: '<pdf:Producer>',
      creator: '<xmp:CreatorTool>',
    } as const;
    const empty = buildXmp({ fields: NONE, created: undefined, modified: undefined });
    for (const [name, element] of Object.entries(elements) as [keyof Fields, string][]) {
      expect(empty, name).not.toContain(element);
      const packet = only(name);
      expect(packet, name).toContain(element);
      for (const other of Object.values(elements)) {
        if (other !== element) {
          expect(packet, `${name} not ${other}`).not.toContain(other);
        }
      }
    }
  });

  it('keeps line breaks and tabs in a text and drops what XML cannot hold', () => {
    const packet = buildXmp({
      fields: { ...NONE, title: 'a\nb\rc\td\u0000e\u0008f\ud7ffg\ue000h\ufffdi\ufffej😀k' },
      created: undefined,
      modified: undefined,
    });
    expect(packet).toContain('a\nb\rc\td' + 'ef\ud7ffg\ue000h\ufffdi' + 'j😀k');
    expect(packet).not.toContain('\u0000');
    expect(packet).not.toContain('\ufffe');
  });

  it('leaves out what is empty, and dates it cannot read', () => {
    const packet = buildXmp({ fields: NONE, created: 'soon', modified: undefined });
    expect(readXmp(bytes(packet)).properties).toEqual([
      { name: 'dc:format', value: 'application/pdf' },
    ]);
    expect(packet).not.toContain('CreateDate');
    expect(buildXmp({ fields: NONE, created: undefined, modified: 'later' })).not.toContain(
      'ModifyDate',
    );
  });

  it('is a packet with the usual wrapper: begin with a byte order mark, an end marker, the three namespaces', () => {
    const packet = buildXmp({ fields: NONE, created: undefined, modified: undefined });
    expect(
      packet.startsWith(
        `<?xpacket begin="${String.fromCharCode(0xfeff)}" id="W5M0MpCehiHzreSzNTczkc9d"?>`,
      ),
    ).toBe(true);
    expect(packet.endsWith('<?xpacket end="w"?>')).toBe(true);
    expect(packet).toContain('xmlns:x="adobe:ns:meta/"');
    expect(packet).toContain('rdf:about=""');
    for (const [prefix, address] of [
      ['rdf', 'www.w3.org/1999/02/22-rdf-syntax-ns#'],
      ['dc', 'purl.org/dc/elements/1.1/'],
      ['pdf', 'ns.adobe.com/pdf/1.3/'],
      ['xmp', 'ns.adobe.com/xap/1.0/'],
    ] as const) {
      expect(packet).toContain(`xmlns:${prefix}="http://${address}"`);
    }
  });

  it('escapes markup and quotes, and drops the characters XML cannot hold', () => {
    const odd = `<&>"'${String.fromCharCode(0)}${String.fromCharCode(8)}${String.fromCharCode(0xb)}${String.fromCharCode(0xc)}${String.fromCharCode(0xe)}${String.fromCharCode(0x1f)}\t\n\r${String.fromCharCode(0xd800)}${String.fromCharCode(0xfffe)}${String.fromCharCode(0xffff)}😀`;
    const packet = buildXmp({
      fields: { ...NONE, title: odd },
      created: undefined,
      modified: undefined,
    });
    expect(packet).toContain("&lt;&amp;&gt;&quot;'");
    const title = readXmp(bytes(packet)).properties.find(
      (property) => property.name === 'dc:title',
    );
    expect(title?.value.startsWith(`<&>"'`)).toBe(true);
    expect(title?.value.endsWith('😀')).toBe(true);
    // the reader trims the text; every forbidden character is gone and the allowed ones stayed
    expect(packet).not.toContain(String.fromCharCode(0));
    expect(packet).not.toContain(String.fromCharCode(0x1f));
    expect(packet).not.toContain(String.fromCharCode(0xfffe));
    expect(packet).toContain('😀');
    expect(packet).toContain('\t');
  });

  it('keeps the characters at the edges of the allowed ranges', () => {
    const edges = [0x20, 0xd7ff, 0xe000, 0xfffd, 0x10000, 0x10ffff].map((code) =>
      String.fromCodePoint(code),
    );
    const packet = buildXmp({
      fields: { ...NONE, keywords: edges.join('') },
      created: undefined,
      modified: undefined,
    });
    for (const edge of edges) {
      expect(packet).toContain(edge);
    }
  });
});

describe('names', () => {
  it('names the new files after the old ones', () => {
    expect(editedName('report.pdf')).toBe('report_edited.pdf');
    expect(cleanName('report.PDF')).toBe('report_clean.pdf');
    expect(editedName('a/b.pdf')).toBe('a_b_edited.pdf');
    expect(cleanName('.pdf')).toBe('document_clean.pdf');
  });
});
