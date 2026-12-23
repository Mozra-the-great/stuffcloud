import { crc32 } from '../src/pdf/crc32.ts';
import { bytes, segment, u16, u32 } from './image-fixtures.ts';
import { box, fullBox } from './metadata-builders.ts';

/**
 * Pictures that name an author and a copyright right next to things nobody asked to keep (a place, a
 * device, a serial number, a time, a thumbnail), for the tests of the choice "keep from the original"
 * (issue #285, ADR 0029). Written for the tests; what is kept is read back by `metadata-reader.ts`.
 */

export interface Names {
  readonly author?: string;
  readonly copyright?: string;
}

/** Texts that must never reach a result; every one stands in the same block as an author or a copyright. */
export const PRIVATE = {
  device: 'ExampleCam 9000',
  serial: 'SN-0042-EXAMPLE',
  time: '2024:05:03 14:22:10',
  place: 'Example Harbour',
  note: 'a private note',
  thumbnail: 'THUMBNAIL-PIXELS',
} as const;

const utf8 = (text: string): Uint8Array => new TextEncoder().encode(text);

export interface ExifEntry {
  readonly tag: number;
  readonly type: number;
  readonly value: Uint8Array;
  /** Instead of the number of values and the place that belong to `value`: what a hostile file claims. */
  readonly count?: number;
  readonly offset?: number;
}

export const textEntry = (tag: number, text: string): ExifEntry => ({
  tag,
  type: 2,
  value: utf8(`${text}\0`),
});

/** A TIFF block with one directory of `entries` (in the order given) and, behind it, `rest`. */
export function exifBlock(
  entries: readonly ExifEntry[],
  { little = true, rest = '' }: { readonly little?: boolean; readonly rest?: string } = {},
): Uint8Array<ArrayBuffer> {
  const table: (number[] | Uint8Array)[] = [];
  const values: Uint8Array[] = [];
  let at = 8 + 2 + entries.length * 12 + 4;
  for (const { tag, type, value, count, offset } of entries) {
    const inline = value.length <= 4 && offset === undefined;
    table.push(u16(tag, little), u16(type, little), u32(count ?? value.length, little));
    table.push(inline ? bytes(value, new Uint8Array(4 - value.length)) : u32(offset ?? at, little));
    if (!inline) {
      values.push(value);
      at += value.length;
    }
  }
  return bytes(
    little ? 'II' : 'MM',
    u16(42, little),
    u32(8, little),
    u16(entries.length, little),
    ...table,
    u32(0, little),
    ...values,
    rest,
  );
}

/** The EXIF block of a camera: the names among its make, serial number, time and a thumbnail. */
export function exifWith(names: Names, little = true): Uint8Array<ArrayBuffer> {
  return exifBlock(
    [
      textEntry(0x010f, PRIVATE.device),
      textEntry(0x0132, PRIVATE.time),
      ...(names.author === undefined ? [] : [textEntry(0x013b, names.author)]),
      ...(names.copyright === undefined ? [] : [textEntry(0x8298, names.copyright)]),
      textEntry(0xc62f, PRIVATE.serial),
    ],
    { little, rest: PRIVATE.thumbnail },
  );
}

const NS = 'xmlns:rdf="urn:example:rdf" xmlns:dc="urn:example:dc" xmlns:ex="urn:example:ex"';

/** An XMP packet with the names among a place, a serial number and a time. */
export function xmpWith(names: Names): string {
  return [
    '<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/">',
    `<rdf:RDF ${NS}><rdf:Description rdf:about="" ex:SerialNumber="${PRIVATE.serial}">`,
    `<ex:City>${PRIVATE.place}</ex:City><ex:CreateDate>${PRIVATE.time}</ex:CreateDate>`,
    names.author === undefined
      ? ''
      : `<dc:creator><rdf:Seq><rdf:li>${names.author}</rdf:li></rdf:Seq></dc:creator>`,
    names.copyright === undefined
      ? ''
      : `<dc:rights><rdf:Alt><rdf:li xml:lang="x-default">${names.copyright}</rdf:li></rdf:Alt></dc:rights>`,
    `<dc:description>${PRIVATE.note}</dc:description>`,
    '</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>',
  ].join('');
}

/** One IPTC data set of record 2. */
export function dataSet(number: number, value: string | Uint8Array): Uint8Array<ArrayBuffer> {
  const data = typeof value === 'string' ? utf8(value) : value;
  return bytes(0x1c, 2, number, u16(data.length), data);
}

/** One Photoshop resource block: type, a name, data; name and data padded to an even length. */
export function resource(type: number, data: Uint8Array, name = ''): Uint8Array<ArrayBuffer> {
  return bytes(
    '8BIM',
    u16(type),
    name.length,
    name,
    name.length % 2 === 0 ? [0] : [],
    u32(data.length),
    data,
    data.length % 2 === 1 ? [0] : [],
  );
}

/** The body of an `APP13` segment with the names among a city and a date. */
export function iptcWith(names: Names): Uint8Array<ArrayBuffer> {
  return bytes(
    'Photoshop 3.0\0',
    resource(0x03ed, bytes([1, 2, 3])),
    resource(
      0x0404,
      bytes(
        dataSet(55, '20240503'),
        names.author === undefined ? [] : dataSet(80, names.author),
        dataSet(90, PRIVATE.place),
        names.copyright === undefined ? [] : dataSet(116, names.copyright),
        dataSet(120, PRIVATE.note),
      ),
      'odd',
    ),
  );
}

export interface Blocks {
  readonly exif?: Uint8Array;
  readonly xmp?: string;
  readonly iptc?: Uint8Array;
  /** Text chunks of a PNG: keyword and text. */
  readonly text?: readonly (readonly [keyword: string, text: string])[];
}

const XMP_NAME = 'http://ns.adobe.com/xap/1.0/\0';

/** `jpeg` with the blocks as segments after its start marker. */
export function jpegBlocks(jpeg: Uint8Array, blocks: Blocks): Uint8Array<ArrayBuffer> {
  return bytes(
    jpeg.subarray(0, 2),
    blocks.exif === undefined ? [] : segment(0xe1, bytes('Exif\0\0', blocks.exif)),
    blocks.xmp === undefined ? [] : segment(0xe1, bytes(XMP_NAME, utf8(blocks.xmp))),
    blocks.iptc === undefined ? [] : segment(0xed, blocks.iptc),
    jpeg.subarray(2),
  );
}

export function pngChunk(type: string, data: Uint8Array): Uint8Array<ArrayBuffer> {
  const body = bytes(type, data);
  return bytes(u32(data.length), body, u32(crc32(body)));
}

/** `png` with the blocks as chunks behind its header chunk. */
export function pngBlocks(png: Uint8Array, blocks: Blocks): Uint8Array<ArrayBuffer> {
  return bytes(
    png.subarray(0, 33),
    blocks.exif === undefined ? [] : pngChunk('eXIf', blocks.exif),
    blocks.xmp === undefined
      ? []
      : pngChunk('iTXt', bytes('XML:com.adobe.xmp\0', [0, 0, 0, 0], utf8(blocks.xmp))),
    ...(blocks.text ?? []).map(([keyword, text]) =>
      pngChunk('tEXt', bytes(keyword, [0], utf8(text))),
    ),
    png.subarray(33),
  );
}

export function riffChunk(type: string, data: Uint8Array): Uint8Array<ArrayBuffer> {
  return bytes(type, u32(data.length, true), data, data.length % 2 === 1 ? [0] : []);
}

/** The blocks as chunks of a WebP file behind the `picture` chunk. */
export function webpBlocks(picture: Uint8Array, blocks: Blocks): Uint8Array<ArrayBuffer> {
  const body = bytes(
    'WEBP',
    riffChunk('VP8X', bytes([0x0c, 0, 0, 0, 7, 0, 0, 7, 0, 0])),
    picture,
    blocks.exif === undefined ? [] : riffChunk('EXIF', blocks.exif),
    blocks.xmp === undefined ? [] : riffChunk('XMP ', utf8(blocks.xmp)),
  );
  return bytes('RIFF', u32(body.length, true), body);
}

export interface ItemTable {
  readonly blocks: Blocks;
  /** Version of `iloc` (0, 1 or 2) and of `infe` (2 or 3). */
  readonly version?: 0 | 1 | 2;
  readonly infe?: 1 | 2 | 3;
  /** Version of `iinf`. */
  readonly iinf?: 0 | 1;
  /** Bytes of an offset, a length, a base offset and an index in `iloc`. */
  readonly sizes?: readonly [number, number, number, number];
  /** 0: the data is in the file, 1: in the `idat` box; anything else is written as it is. */
  readonly method?: number;
  readonly reference?: number;
  readonly pieces?: number;
  readonly mime?: string;
  /** Added to every offset, and taken off again by the base offset when there is one. */
  readonly base?: number;
  readonly high?: number;
}

/** An AVIF file (structure only) whose metadata items hold `blocks`, with the item tables written every way the format allows. */
export function avifItems(options: ItemTable): Uint8Array<ArrayBuffer> {
  const {
    blocks,
    version = 0,
    infe = 2,
    iinf = 0,
    sizes = [4, 4, 0, 0],
    method = 0,
    reference = 0,
    pieces = 1,
    mime = 'application/rdf+xml',
    base = 0,
    high = 0,
  } = options;
  const items: { type: string; extra: Uint8Array | number[]; data: Uint8Array }[] = [
    { type: 'av01', extra: [], data: bytes([0]) },
  ];
  if (blocks.exif !== undefined) {
    items.push({ type: 'Exif', extra: [], data: bytes([0, 0, 0, 0], blocks.exif) });
  }
  if (blocks.xmp !== undefined) {
    items.push({ type: 'mime', extra: bytes(mime, [0]), data: utf8(blocks.xmp) });
  }
  const number = (value: number, wide: boolean): number[] => (wide ? u32(value) : u16(value));
  const sized = (value: number, size: number): number[] =>
    size === 0
      ? []
      : size === 8
        ? [...u32(high), ...u32(value)]
        : size === 4
          ? u32(value)
          : u16(value);
  const [offsetSize, lengthSize, baseSize, indexSize] = sizes;
  const infes = items.map(({ type, extra }, at) =>
    fullBox('infe', infe, number(at + 1, infe === 3), u16(0), type, [0], extra),
  );
  const data = bytes(...items.map((item) => item.data));
  const build = (dataAt: number): Uint8Array<ArrayBuffer> => {
    let at = dataAt;
    const rows = items.map((item, n) => {
      const row = bytes(
        number(n + 1, version === 2),
        version === 0 ? [] : u16(method),
        u16(reference),
        sized(base, baseSize),
        u16(pieces),
        ...Array.from({ length: pieces }, () =>
          bytes(
            version === 0 ? [] : sized(1, indexSize),
            sized(at - base, offsetSize),
            sized(item.data.length, lengthSize),
          ),
        ),
      );
      at += item.data.length;
      return row;
    });
    return fullBox(
      'meta',
      0,
      fullBox('iinf', iinf, number(items.length, iinf === 1), ...infes),
      fullBox(
        'iloc',
        version,
        [(offsetSize << 4) | lengthSize, (baseSize << 4) | indexSize],
        number(items.length, version === 2),
        ...rows,
      ),
      box('iprp', box('ipco', fullBox('ispe', 0, u32(8), u32(8)))),
      method === 1 ? box('idat', data) : [],
    );
  };
  const ftyp = box('ftyp', 'avif', u32(0), 'avif');
  const dataAt = ftyp.length + build(0).length + 8;
  return bytes(ftyp, build(method === 1 ? 0 : dataAt), box('mdat', data));
}
