import { deflateSync } from 'node:zlib';
import { crc32 } from '../src/pdf/crc32.ts';
import { bytes, segment, u16, u32 } from './image-fixtures.ts';

/**
 * Pictures with everything a camera or a phone writes into them, for the tests of the converter
 * (issue #20, ADR 0021): EXIF with a GPS position, a camera make and an orientation, XMP, a colour
 * profile, comments and text, a time stamp. The functions take the bytes of a real picture (made by
 * a browser) and put the metadata in, so the pixels stay decodable. Written for the tests, never
 * shipped; `metadata-reader.ts` is the independent reader that finds it again.
 */

export interface Wanted {
  /** The EXIF orientation tag to write (1 to 8). */
  readonly orientation?: number;
  /** A GPS position (latitude and longitude as two directory entries) in the EXIF block. */
  readonly gps?: boolean;
  /** A second EXIF directory with a thumbnail. */
  readonly thumbnail?: boolean;
  readonly xmp?: boolean;
  readonly icc?: boolean;
  /** Text: a JPEG comment, PNG text chunks (and a time stamp). */
  readonly text?: boolean;
}

function ascii(data: Uint8Array, from: number, length: number): string {
  return String.fromCharCode(...data.subarray(from, from + length));
}

function text(value: string): number[] {
  return Array.from(value, (char) => char.charCodeAt(0));
}

/**
 * An EXIF TIFF block (little endian): the camera make, the orientation, a pointer to a GPS
 * directory with a latitude and a longitude, and a second directory when `thumbnail` is set.
 */
export function tiffBlock(wanted: Wanted): Uint8Array<ArrayBuffer> {
  const entries: { tag: number; type: number; count: number; value: number[] }[] = [
    { tag: 0x010f, type: 2, count: 8, value: [] }, // Make: "TestCam\0", stored after the directories
    { tag: 0x0112, type: 3, count: 1, value: [...u16(wanted.orientation ?? 1, true), 0, 0] },
  ];
  if (wanted.gps === true) {
    entries.push({ tag: 0x8825, type: 4, count: 1, value: [] }); // pointer, set below
  }
  // Layout: header (8), IFD0 (2 + 12 n + 4), GPS IFD (2 + 12 * 4 + 4), IFD1 (2 + 4 + 4), data.
  const ifd0 = 8;
  const ifd0Size = 2 + 12 * entries.length + 4;
  const gpsAt = ifd0 + ifd0Size;
  const gpsSize = wanted.gps === true ? 2 + 12 * 4 + 4 : 0;
  const ifd1At = gpsAt + gpsSize;
  const ifd1Size = wanted.thumbnail === true ? 2 + 12 + 4 : 0;
  const dataAt = ifd1At + ifd1Size;
  const make = text('TestCam\0');
  const latitude = [
    ...u32(52, true),
    ...u32(1, true),
    ...u32(31, true),
    ...u32(1, true),
    ...u32(12, true),
    ...u32(1, true),
  ];
  const longitude = [
    ...u32(13, true),
    ...u32(1, true),
    ...u32(24, true),
    ...u32(1, true),
    ...u32(36, true),
    ...u32(1, true),
  ];
  const out: number[] = [
    ...text('II'),
    ...u16(42, true),
    ...u32(ifd0, true),
    ...u16(entries.length, true),
  ];
  for (const entry of entries) {
    const value =
      entry.tag === 0x010f
        ? u32(dataAt, true)
        : entry.tag === 0x8825
          ? u32(gpsAt, true)
          : entry.value;
    out.push(
      ...u16(entry.tag, true),
      ...u16(entry.type, true),
      ...u32(entry.count, true),
      ...value,
    );
  }
  out.push(...u32(wanted.thumbnail === true ? ifd1At : 0, true));
  if (wanted.gps === true) {
    const gps = [
      [0x0001, 2, 2, [...text('N\0'), 0, 0]],
      [0x0002, 5, 3, u32(dataAt + make.length, true)],
      [0x0003, 2, 2, [...text('E\0'), 0, 0]],
      [0x0004, 5, 3, u32(dataAt + make.length + 24, true)],
    ] as const;
    out.push(...u16(gps.length, true));
    for (const [tag, type, count, value] of gps) {
      out.push(...u16(tag, true), ...u16(type, true), ...u32(count, true), ...value);
    }
    out.push(...u32(0, true));
  }
  if (wanted.thumbnail === true) {
    // IFD1: the JPEG interchange format tag (0x0201) pointing at nothing useful, and the end.
    out.push(
      ...u16(1, true),
      ...u16(0x0201, true),
      ...u16(4, true),
      ...u32(1, true),
      ...u32(dataAt, true),
      ...u32(0, true),
    );
  }
  out.push(...make);
  if (wanted.gps === true) {
    out.push(...latitude, ...longitude);
  }
  return new Uint8Array(out);
}

const XMP_PACKET =
  '<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:creator><rdf:Seq><rdf:li>Jane Example</rdf:li></rdf:Seq></dc:creator></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>';

function fixed(value: number): number[] {
  return u32(Math.round(value * 65536), false);
}

function xyz(x: number, y: number, z: number): number[] {
  return [...text('XYZ '), 0, 0, 0, 0, ...fixed(x), ...fixed(y), ...fixed(z)];
}

type Primaries = readonly (readonly [number, number, number])[];
export const SRGB: Primaries = [
  [0.4361, 0.2225, 0.0139],
  [0.3851, 0.7169, 0.0971],
  [0.1431, 0.0606, 0.7141],
];
/** The primaries of Display P3, the colour space of phone cameras. */
export const WIDE: Primaries = [
  [0.5151, 0.2412, 0],
  [0.292, 0.6922, 0.0419],
  [0.1571, 0.0666, 0.7841],
];

/** A small, valid colour profile for an RGB monitor (sRGB primaries unless others are given, gamma 2.2), the kind of thing a camera embeds. */
export function iccProfile(primaries: Primaries = SRGB): Uint8Array<ArrayBuffer> {
  const description = [
    ...text('desc'),
    0,
    0,
    0,
    0,
    ...u32(9, false),
    ...text('TestRGB\0\0'),
    ...new Array<number>(4 + 4 + 2 + 1 + 67).fill(0),
  ];
  const copyright = [...text('text'), 0, 0, 0, 0, ...text('Public\0')];
  const curve = [...text('curv'), 0, 0, 0, 0, ...u32(1, false), ...u16(0x0233, false), 0, 0];
  const tags: [string, number[]][] = [
    ['desc', description],
    ['cprt', copyright],
    ['wtpt', xyz(0.9642, 1, 0.8249)],
    ...primaries.map(([x, y, z], at): [string, number[]] => [
      ['rXYZ', 'gXYZ', 'bXYZ'][at] ?? '',
      xyz(x, y, z),
    ]),
    ['rTRC', curve],
    ['gTRC', curve],
    ['bTRC', curve],
  ];
  const pad = (data: number[]): number[] => [
    ...data,
    ...new Array<number>((4 - (data.length % 4)) % 4).fill(0),
  ];
  let offset = 128 + 4 + tags.length * 12;
  const table: number[] = [...u32(tags.length, false)];
  const data: number[] = [];
  for (const [name, content] of tags) {
    table.push(...text(name), ...u32(offset, false), ...u32(content.length, false));
    const padded = pad(content);
    data.push(...padded);
    offset += padded.length;
  }
  const header = [
    ...u32(offset, false),
    ...new Array<number>(4).fill(0),
    ...u32(0x02100000, false),
    ...text('mntrRGB XYZ '),
    ...new Array<number>(12).fill(0),
    ...text('acsp'),
    ...new Array<number>(28).fill(0),
    ...fixed(0.9642),
    ...fixed(1),
    ...fixed(0.8249),
    ...new Array<number>(48).fill(0),
  ];
  return new Uint8Array([...header.slice(0, 128), ...table, ...data]);
}

/** `jpeg` with the metadata `wanted` inserted right after the start marker, as a camera writes it. */
export function jpegWith(jpeg: Uint8Array, wanted: Wanted): Uint8Array<ArrayBuffer> {
  const parts: Uint8Array[] = [jpeg.subarray(0, 2)];
  parts.push(segment(0xe1, bytes('Exif\0\0', tiffBlock(wanted))));
  if (wanted.xmp === true) {
    parts.push(segment(0xe1, bytes('http://ns.adobe.com/xap/1.0/\0', XMP_PACKET)));
  }
  if (wanted.icc === true) {
    parts.push(segment(0xe2, bytes('ICC_PROFILE\0', 1, 1, iccProfile())));
  }
  if (wanted.text === true) {
    parts.push(segment(0xfe, bytes('Taken by Jane Example')));
    parts.push(segment(0xed, bytes('Photoshop 3.0\0', '8BIM')));
  }
  parts.push(jpeg.subarray(2));
  return bytes(...parts);
}

function chunk(type: string, data: Uint8Array | number[]): Uint8Array<ArrayBuffer> {
  const body = bytes(type, data);
  return bytes(u32(data.length), body, u32(crc32(body)));
}

/** `png` with the metadata `wanted` as chunks after the header chunk. */
export function pngWith(png: Uint8Array, wanted: Wanted): Uint8Array<ArrayBuffer> {
  const extra: Uint8Array[] = [chunk('eXIf', tiffBlock(wanted))];
  if (wanted.xmp === true) {
    extra.push(chunk('iTXt', bytes('XML:com.adobe.xmp\0', 0, 0, '\0\0', XMP_PACKET)));
  }
  if (wanted.icc === true) {
    extra.push(chunk('iCCP', bytes('TestRGB\0', 0, deflateSync(iccProfile()))));
  }
  if (wanted.text === true) {
    extra.push(chunk('tEXt', bytes('Author\0Jane Example')));
    extra.push(chunk('tIME', [0x07, 0xe8, 12, 9, 10, 11, 12]));
  }
  // The signature (8 bytes) and the header chunk (25 bytes) stay in front.
  return bytes(png.subarray(0, 33), ...extra, png.subarray(33));
}

/** The chunk that holds the picture (`VP8 ` or `VP8L`) of a WebP file, plain or extended, with its padding. */
function pictureChunk(webp: Uint8Array): Uint8Array {
  const view = new DataView(webp.buffer, webp.byteOffset, webp.byteLength);
  let at = 12;
  while (at + 8 <= webp.length) {
    const name = ascii(webp, at, 4);
    const length = view.getUint32(at + 4, true);
    const end = at + 8 + length + (length % 2);
    if (name === 'VP8 ' || name === 'VP8L') {
      return webp.subarray(at, end);
    }
    at = end;
  }
  throw new Error('webpWith needs a WebP file with a picture chunk');
}

/**
 * `webp` (a lossy or lossless file, plain or extended: only its picture chunk is taken, as a browser writes it) as an extended file with the
 * metadata `wanted`: a `VP8X` header chunk with the canvas size and the flags, `ICCP` in front of
 * the picture, `EXIF` and `XMP ` behind it.
 */
export function webpWith(
  webp: Uint8Array,
  width: number,
  height: number,
  wanted: Wanted,
): Uint8Array<ArrayBuffer> {
  const picture = pictureChunk(webp);
  const profile = wanted.icc === true ? iccProfile() : undefined;
  const exifData = tiffBlock(wanted);
  const xmpData = wanted.xmp === true ? bytes(XMP_PACKET) : undefined;
  const flags = (profile === undefined ? 0 : 0x20) | 0x08 | (xmpData === undefined ? 0 : 0x04);
  const riff = (name: string, data: Uint8Array): Uint8Array<ArrayBuffer> =>
    bytes(name, u32(data.length, true), data, data.length % 2 === 1 ? [0] : []);
  const header = riff(
    'VP8X',
    bytes(
      flags,
      0,
      0,
      0,
      [(width - 1) & 0xff, ((width - 1) >> 8) & 0xff, ((width - 1) >> 16) & 0xff],
      [(height - 1) & 0xff, ((height - 1) >> 8) & 0xff, ((height - 1) >> 16) & 0xff],
    ),
  );
  const body = bytes(
    'WEBP',
    header,
    profile === undefined ? [] : riff('ICCP', profile),
    picture,
    riff('EXIF', exifData),
    xmpData === undefined ? [] : riff('XMP ', xmpData),
  );
  return bytes('RIFF', u32(body.length, true), body);
}

/** A PNG of `width` x `height` pixels with the same colour everywhere (`rgba`), as a decoder reads it: header, one data chunk, end. */
export function pngPicture(
  width: number,
  height: number,
  rgba: readonly [number, number, number, number],
): Uint8Array<ArrayBuffer> {
  const rows = Array.from({ length: height }, () => [
    0,
    ...Array.from({ length: width }, () => rgba).flat(),
  ]);
  return bytes(
    [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a],
    chunk('IHDR', bytes(u32(width), u32(height), [8, 6, 0, 0, 0])),
    chunk('IDAT', deflateSync(new Uint8Array(rows.flat()))),
    chunk('IEND', []),
  );
}

export interface AvifBoxes {
  readonly width: number;
  readonly height: number;
  /** Further `ispe` sizes (a thumbnail, a tile), after the first. */
  readonly more?: readonly (readonly [number, number])[];
  /** The `irot` angle (0 to 3), or none. */
  readonly rotation?: number;
  /** A second `irot` (the first one counts). */
  readonly secondRotation?: number;
  /** Items besides the picture: `Exif` and `mime` (XMP). */
  readonly items?: readonly string[];
  /** A `colr` box of this type (`prof`, `rICC` or `nclx`). */
  readonly colour?: string;
  readonly brands?: readonly string[];
}

export function box(
  type: string,
  ...content: (number | number[] | Uint8Array | string)[]
): Uint8Array<ArrayBuffer> {
  const body = bytes(...content);
  return bytes(u32(8 + body.length), type, body);
}

export function fullBox(
  type: string,
  version: number,
  ...content: (number | number[] | Uint8Array | string)[]
): Uint8Array<ArrayBuffer> {
  return box(type, version, 0, 0, 0, ...content);
}

/** The boxes of an AVIF file as far as the readers look at them: no picture data, only the structure. */
export function avifFile(options: AvifBoxes): Uint8Array<ArrayBuffer> {
  const brands = options.brands ?? ['avif', 'mif1'];
  const ftyp = box('ftyp', brands[0] ?? 'avif', u32(0), ...brands);
  const sizes: (readonly [number, number])[] = [
    [options.width, options.height],
    ...(options.more ?? []),
  ];
  const properties = [
    ...sizes.map(([w, h]) => fullBox('ispe', 0, u32(w), u32(h))),
    ...(options.rotation === undefined ? [] : [box('irot', options.rotation)]),
    ...(options.secondRotation === undefined ? [] : [box('irot', options.secondRotation)]),
    ...(options.colour === undefined
      ? []
      : [
          box(
            'colr',
            options.colour,
            options.colour === 'nclx' ? [0, 1, 0, 13, 0, 6, 0x80] : iccProfile(),
          ),
        ]),
  ];
  const items = ['av01', ...(options.items ?? [])];
  const infe = items.map((type, at) => fullBox('infe', 2, u16(at + 1), u16(0), type, 0));
  const meta = fullBox(
    'meta',
    0,
    fullBox('hdlr', 0, u32(0), 'pict', new Uint8Array(13)),
    fullBox('pitm', 0, u16(1)),
    fullBox('iinf', 0, u16(items.length), ...infe),
    box('iprp', box('ipco', ...properties), fullBox('ipma', 0, u32(0))),
  );
  return bytes(ftyp, meta, box('mdat', 0));
}

/** A PNG (8 bits, colour type 6) with the pixels of `raster`, written plainly, the way a fast encoder does. */
export function pngOf(raster: {
  readonly width: number;
  readonly height: number;
  readonly data: Uint8ClampedArray;
}): Uint8Array<ArrayBuffer> {
  const stride = raster.width * 4;
  const raw = new Uint8Array((stride + 1) * raster.height);
  for (let y = 0; y < raster.height; y += 1) {
    raw.set(raster.data.subarray(y * stride, (y + 1) * stride), y * (stride + 1) + 1);
  }
  return bytes(
    [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a],
    chunk('IHDR', bytes(u32(raster.width), u32(raster.height), [8, 6, 0, 0, 0])),
    chunk('IDAT', deflateSync(raw, { level: 1 })),
    chunk('IEND', []),
  );
}

/** A plain lossy WebP file (a `VP8 ` chunk with the bytes `payload`, which no decoder would take: the tests of the converter only read its structure). */
export function plainWebp(
  payload: readonly number[] = [1, 2, 3, 4, 5, 6],
): Uint8Array<ArrayBuffer> {
  const chunk = bytes(
    'VP8 ',
    u32(payload.length, true),
    payload,
    payload.length % 2 === 1 ? [0] : [],
  );
  const body = bytes('WEBP', chunk);
  return bytes('RIFF', u32(body.length, true), body);
}
