/**
 * An independent reader of the metadata in picture files, for the tests of the converter (issue
 * #20, ADR 0021): "the metadata is gone" is only worth something when the one who checks it does
 * not share code with the one who removes it. Nothing here imports from `src/`; it reads the bytes
 * of JPEG, PNG, WebP and AVIF files with its own `DataView` code and reports everything that is
 * about the picture and not the picture: EXIF (and the GPS block and the thumbnail inside it),
 * XMP, ICC colour profiles, IPTC, text and comments, a time stamp, and anything after the end of
 * the file. It is a test tool: lenient where a reader of real files must be, strict where a
 * hiding place could be (unknown segments are reported, not skipped).
 */

export type PictureKind = 'jpeg' | 'png' | 'webp' | 'avif' | 'unknown';

export interface MetadataReport {
  readonly kind: PictureKind;
  /** Everything that is metadata, by name: `exif`, `gps`, `thumbnail`, `xmp`, `icc`, `iptc`, `comment`, `text:<keyword>`, `time`, `trailing`, `segment:<name>`, `chunk:<name>`, `box:<name>`. Empty for a clean file. */
  readonly found: readonly string[];
  /** The EXIF orientation tag, when there is one. */
  readonly orientation: number | undefined;
  /** The names of all segments, chunks or boxes of the file, in order (what the structure is). */
  readonly structure: readonly string[];
}

const ascii = (bytes: Uint8Array, from: number, length: number): string =>
  String.fromCharCode(...bytes.subarray(from, from + length));

function starts(bytes: Uint8Array, at: number, text: string): boolean {
  return ascii(bytes, at, text.length) === text;
}

interface Tiff {
  readonly exifFound: string[];
  readonly orientation: number | undefined;
}

/** Reads a TIFF block (EXIF): the first directory's tags 0x0112 (orientation) and 0x8825 (GPS), and whether a second directory (the thumbnail) follows. */
function readTiff(tiff: Uint8Array): Tiff {
  const found: string[] = ['exif'];
  if (tiff.length < 8) {
    return { exifFound: found, orientation: undefined };
  }
  const little = ascii(tiff, 0, 2) === 'II';
  const view = new DataView(tiff.buffer, tiff.byteOffset, tiff.byteLength);
  const u16 = (at: number): number => (at + 2 <= tiff.length ? view.getUint16(at, little) : 0);
  const u32 = (at: number): number => (at + 4 <= tiff.length ? view.getUint32(at, little) : 0);
  const first = u32(4);
  const count = u16(first);
  let orientation: number | undefined;
  for (let n = 0; n < count; n += 1) {
    const entry = first + 2 + n * 12;
    if (u16(entry) === 0x0112) {
      orientation = u16(entry + 8);
    }
    if (u16(entry) === 0x8825) {
      found.push('gps');
    }
  }
  if (u32(first + 2 + count * 12) !== 0) {
    found.push('thumbnail');
  }
  return { exifFound: found, orientation };
}

function readJpeg(bytes: Uint8Array): MetadataReport {
  const found: string[] = [];
  const structure: string[] = [];
  let orientation: number | undefined;
  let at = 2;
  while (at + 4 <= bytes.length) {
    if (bytes[at] !== 0xff) {
      found.push('segment:garbage');
      break;
    }
    const marker = bytes[at + 1] ?? 0;
    if (marker === 0xff) {
      at += 1;
      continue;
    }
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const length = view.getUint16(at + 2);
    const body = bytes.subarray(at + 4, at + 2 + length);
    structure.push(`0x${marker.toString(16)}`);
    if (marker === 0xe1 && starts(body, 0, 'Exif\0\0')) {
      const tiff = readTiff(body.subarray(6));
      found.push(...tiff.exifFound);
      orientation ??= tiff.orientation;
    } else if (marker === 0xe1 && starts(body, 0, 'http://ns.adobe.com/xap/1.0/\0')) {
      found.push('xmp');
    } else if (marker === 0xe1 && starts(body, 0, 'http://ns.adobe.com/xmp/extension/\0')) {
      found.push('xmp');
    } else if (marker === 0xe2 && starts(body, 0, 'ICC_PROFILE\0')) {
      found.push('icc');
    } else if (marker === 0xed) {
      found.push('iptc');
    } else if (marker === 0xfe) {
      found.push('comment');
    } else if (marker === 0xe0 && starts(body, 0, 'JFXX\0')) {
      found.push('thumbnail');
    } else if (marker >= 0xe1 && marker <= 0xef && !(marker === 0xee && starts(body, 0, 'Adobe'))) {
      // Any other application segment: not the picture.
      found.push(`segment:0x${marker.toString(16)}`);
    }
    if (marker === 0xda) {
      // The scan: its data runs to the first end marker (inside the data an 0xFF is always followed by 0x00 or a restart marker), and nothing follows it in a clean file.
      let end = at + 2 + length;
      while (end + 1 < bytes.length && !(bytes[end] === 0xff && bytes[end + 1] === 0xd9)) {
        end += 1;
      }
      if (end + 2 !== bytes.length) {
        found.push('trailing');
      }
      break;
    }
    at += 2 + length;
  }
  return { kind: 'jpeg', found, orientation, structure };
}

function readPng(bytes: Uint8Array): MetadataReport {
  const found: string[] = [];
  const structure: string[] = [];
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let orientation: number | undefined;
  let at = 8;
  let ended = false;
  while (at + 12 <= bytes.length && !ended) {
    const length = view.getUint32(at);
    const name = ascii(bytes, at + 4, 4);
    const data = bytes.subarray(at + 8, at + 8 + length);
    structure.push(name);
    if (name === 'eXIf') {
      const tiff = readTiff(data);
      found.push(...tiff.exifFound);
      orientation ??= tiff.orientation;
    } else if (name === 'iCCP') {
      found.push('icc');
    } else if (name === 'tIME') {
      found.push('time');
    } else if (name === 'tEXt' || name === 'zTXt' || name === 'iTXt') {
      const keyword = ascii(data, 0, Math.max(0, data.indexOf(0)));
      found.push(keyword === 'XML:com.adobe.xmp' ? 'xmp' : `text:${keyword}`);
    } else if (!['IHDR', 'PLTE', 'tRNS', 'IDAT', 'IEND'].includes(name)) {
      // Ancillary chunks that only describe how to show the pixels (gamma, white point, size in dots) are noted, not flagged.
      if (!['gAMA', 'cHRM', 'sRGB', 'pHYs', 'sBIT', 'bKGD', 'hIST'].includes(name)) {
        found.push(`chunk:${name}`);
      }
    }
    ended = name === 'IEND';
    at += 12 + length;
  }
  if (at < bytes.length) {
    found.push('trailing');
  }
  return { kind: 'png', found, orientation, structure };
}

function readWebp(bytes: Uint8Array): MetadataReport {
  const found: string[] = [];
  const structure: string[] = [];
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let orientation: number | undefined;
  let at = 12;
  while (at + 8 <= bytes.length) {
    const name = ascii(bytes, at, 4);
    const length = view.getUint32(at + 4, true);
    structure.push(name);
    if (name === 'EXIF') {
      // Some writers put the `Exif\0\0` header in front of the TIFF block, some do not.
      const data = bytes.subarray(at + 8, at + 8 + length);
      const tiff = readTiff(starts(data, 0, 'Exif\0\0') ? data.subarray(6) : data);
      found.push(...tiff.exifFound);
      orientation ??= tiff.orientation;
    } else if (name === 'XMP ') {
      found.push('xmp');
    } else if (name === 'ICCP') {
      found.push('icc');
    } else if (!['VP8 ', 'VP8L', 'VP8X', 'ALPH', 'ANIM', 'ANMF'].includes(name)) {
      found.push(`chunk:${name.trim()}`);
    }
    at += 8 + length + (length % 2);
  }
  if (view.getUint32(4, true) + 8 !== bytes.length) {
    found.push('trailing');
  }
  return { kind: 'webp', found, orientation, structure };
}

interface Box {
  readonly name: string;
  readonly start: number;
  readonly end: number;
}

function boxesOf(bytes: Uint8Array, from: number, to: number): Box[] {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const list: Box[] = [];
  let at = from;
  while (at + 8 <= to) {
    const size = view.getUint32(at) === 0 ? to - at : view.getUint32(at);
    if (size < 8 || at + size > to) {
      break;
    }
    list.push({ name: ascii(bytes, at + 4, 4), start: at + 8, end: at + size });
    at += size;
  }
  return list;
}

function readAvif(bytes: Uint8Array): MetadataReport {
  const found: string[] = [];
  const structure: string[] = [];
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  for (const top of boxesOf(bytes, 0, bytes.length)) {
    structure.push(top.name);
    if (top.name !== 'meta') {
      if (!['ftyp', 'mdat'].includes(top.name)) {
        found.push(`box:${top.name}`);
      }
      continue;
    }
    // `meta` is a full box: four bytes of version and flags first.
    for (const box of boxesOf(bytes, top.start + 4, top.end)) {
      structure.push(`meta/${box.name}`);
      if (box.name === 'iinf') {
        // Items: `infe` boxes after a count (2 bytes in version 0, 4 in the others).
        const wide = (bytes[box.start] ?? 0) !== 0;
        for (const item of boxesOf(bytes, box.start + 4 + (wide ? 4 : 2), box.end)) {
          const version = bytes[item.start] ?? 0;
          // Version 2: item id (2 bytes), protection (2), type (4). Version 3: item id is 4 bytes.
          const typeAt = item.start + 4 + (version >= 3 ? 4 : 2) + 2;
          const type = ascii(bytes, typeAt, 4);
          structure.push(`item:${type}`);
          if (type === 'Exif') {
            found.push('exif');
          } else if (type === 'mime') {
            found.push('xmp');
          } else if (!['av01', 'grid'].includes(type)) {
            found.push(`item:${type}`);
          }
        }
      } else if (box.name === 'iprp') {
        for (const property of boxesOf(bytes, box.start, box.end)) {
          if (property.name !== 'ipco') {
            continue;
          }
          for (const entry of boxesOf(bytes, property.start, property.end)) {
            structure.push(`prop:${entry.name}`);
            if (entry.name === 'colr') {
              const type = ascii(bytes, entry.start, 4);
              if (type === 'prof' || type === 'rICC') {
                found.push('icc');
              }
            }
          }
        }
      }
    }
  }
  if (view.byteLength < 12) {
    found.push('trailing');
  }
  return { kind: 'avif', found, orientation: undefined, structure };
}

/** Everything the file says besides its pixels. */
export function readMetadata(bytes: Uint8Array): MetadataReport {
  if (bytes[0] === 0xff && bytes[1] === 0xd8) {
    return readJpeg(bytes);
  }
  if (starts(bytes, 1, 'PNG')) {
    return readPng(bytes);
  }
  if (starts(bytes, 0, 'RIFF') && starts(bytes, 8, 'WEBP')) {
    return readWebp(bytes);
  }
  if (starts(bytes, 4, 'ftyp')) {
    return readAvif(bytes);
  }
  return { kind: 'unknown', found: ['unknown-format'], orientation: undefined, structure: [] };
}

/** Whether the report finds nothing but the picture. */
export function isClean(report: MetadataReport): boolean {
  return report.found.length === 0;
}
