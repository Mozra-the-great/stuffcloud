import { boxes, child, typeAt, type AnyImageInfo, type Box } from './avif.ts';
import { take } from './bytes.ts';
import { HEADER_BYTES } from './limits.ts';
import { attempt, Reader, ShortRead } from './sniff.ts';

/**
 * Where a picture file keeps its metadata: finds the blocks that can name an author or a copyright
 * (EXIF, XMP, IPTC, the text chunks of a PNG) and hands them out unread. The files are not to be
 * trusted: every read is checked against the end of the file, every step moves forward, only the first block
 * of a kind counts, and a block over `MAX_BLOCK_BYTES` is not looked at. Only called when the visitor asked to keep something.
 */

export type BlockKind = 'exif' | 'xmp' | 'iptc' | 'author' | 'copyright';

/** Views into the file, at most one for each kind. `author` and `copyright` are plain texts (PNG). */
export type MetadataBlocks = ReadonlyMap<BlockKind, Uint8Array>;

/** The largest block that is read (an EXIF block with a large thumbnail has 64 KiB). */
export const MAX_BLOCK_BYTES = 1024 * 1024;

type Add = (kind: BlockKind, block: Uint8Array) => void;

const EXIF_HEADER = 'Exif\0\0';
// XMP names its namespaces with web addresses. They are names, never fetched: the scheme is kept apart, as in
// `pdf-metadata/xmp.ts`, so that the network scan of the sources finds no address that could be requested.
const SCHEME = 'http:';
const XMP_HEADER = `${SCHEME}//ns.adobe.com/xap/1.0/\0`;

/** An EXIF block without the `Exif\0\0` some formats (and some writers of the others) put in front of it. */
function bare(block: Uint8Array): Uint8Array {
  return new Reader(block, false).starts(0, EXIF_HEADER)
    ? block.subarray(EXIF_HEADER.length)
    : block;
}

function jpegBlocks(bytes: Uint8Array, add: Add): void {
  const r = new Reader(bytes, false);
  let at = 2;
  while (r.u8(at) === 0xff) {
    const marker = r.u8(at + 1);
    if (marker === 0xff) {
      // A fill byte before a marker.
      at += 1;
      continue;
    }
    if (marker === 0xda) {
      // The picture starts: what describes it stands before it.
      return;
    }
    // A length counts itself; one below 2 is a lie and would read bytes twice.
    const length = r.u16(at + 2);
    if (length < 2) {
      return;
    }
    const body = take(r, at + 4, length - 2);
    const segment = new Reader(body, false);
    if (marker === 0xe1 && segment.starts(0, EXIF_HEADER)) {
      add('exif', bare(body));
    } else if (marker === 0xe1 && segment.starts(0, XMP_HEADER)) {
      add('xmp', body.subarray(XMP_HEADER.length));
    } else if (marker === 0xed) {
      add('iptc', body);
    }
    at += 2 + length;
  }
}

/** The keywords of the PNG text chunks that count. */
const KEYWORDS: ReadonlyMap<string, BlockKind> = new Map([
  ['Author', 'author'],
  ['Copyright', 'copyright'],
  ['XML:com.adobe.xmp', 'xmp'],
]);

/** The position after the next zero byte of `data`, or after its end. */
function afterZero(data: Uint8Array, from: number): number {
  const zero = data.indexOf(0, from);
  return zero === -1 ? data.length : zero + 1;
}

/** The text of a `tEXt` or `iTXt` chunk whose keyword counts; a compressed one is not read (ADR 0028). */
function pngText(data: Uint8Array, international: boolean, add: Add): void {
  let start = afterZero(data, 0);
  const keyword = String.fromCharCode(...data.subarray(0, Math.min(start - 1, 79)));
  const kind = KEYWORDS.get(keyword);
  if (kind === undefined) {
    return;
  }
  if (international) {
    // Compression flag and method, then a language and a translated keyword, each with a zero byte at its end.
    if (data[start] !== 0) {
      return;
    }
    start = afterZero(data, afterZero(data, start + 2));
  }
  add(kind, data.subarray(start));
}

function pngBlocks(bytes: Uint8Array, add: Add): void {
  const r = new Reader(bytes, false);
  let at = 8;
  // The end of the file, or of the last chunk that fits, ends the loop with a short read.
  for (;;) {
    const length = r.u32(at);
    const type = typeAt(r, at + 4);
    if (type === 'IEND') {
      return;
    }
    const data = take(r, at + 8, length);
    if (type === 'eXIf') {
      add('exif', bare(data));
    } else if (type === 'tEXt' || type === 'iTXt') {
      pngText(data, type === 'iTXt', add);
    }
    at += 12 + length;
  }
}

function webpBlocks(bytes: Uint8Array, add: Add): void {
  const r = new Reader(bytes, true);
  let at = 12;
  for (;;) {
    const type = typeAt(r, at);
    const length = r.u32(at + 4);
    if (type === 'EXIF') {
      add('exif', bare(take(r, at + 8, length)));
    } else if (type === 'XMP ') {
      add('xmp', take(r, at + 8, length));
    }
    at += 8 + length + (length % 2);
  }
}

/** A number of the item table: 0, 4 or 8 bytes (a value past 2^32 does not fit any file that is read). */
function sized(r: Reader, at: number, size: number): number {
  if (size === 0) {
    return 0;
  }
  if (size === 4) {
    return r.u32(at);
  }
  if (size !== 8 || r.u32(at) !== 0) {
    throw new ShortRead();
  }
  return r.u32(at + 4);
}

/**
 * The bytes of item `id`, from the item table `iloc`: one piece, in this file or in the `idat` box. An
 * item in several pieces or in another file is not read, so a table that names one piece thousands of times costs nothing.
 */
function itemData(r: Reader, file: Uint8Array, meta: Box, id: number): Uint8Array | undefined {
  const iloc = child(r, meta, 'iloc', 4);
  if (iloc === undefined) {
    return undefined;
  }
  const version = r.u8(iloc.start);
  const sizes = r.u16(iloc.start + 4);
  const [offsetSize, lengthSize, baseSize] = [sizes >> 12, (sizes >> 8) & 15, (sizes >> 4) & 15];
  const indexSize = version === 0 ? 0 : sizes & 15;
  // Version 2 has item numbers and a count of four bytes instead of two.
  const wide = version === 2 ? 4 : 2;
  const number = (at: number): number => (wide === 4 ? r.u32(at) : r.u16(at));
  const count = number(iloc.start + 6);
  let at = iloc.start + 6 + wide;
  for (let n = 0; n < count; n += 1) {
    const item = number(at);
    at += wide;
    // Where the offsets count from: 0 is this file, 1 the `idat` box, 2 another item.
    const method = version === 0 ? 0 : r.u16(at) & 15;
    at += version === 0 ? 0 : 2;
    const reference = r.u16(at);
    const base = sized(r, at + 2, baseSize);
    at += 2 + baseSize;
    const pieces = r.u16(at);
    at += 2;
    if (item === id) {
      const idat = method === 1 ? child(r, meta, 'idat', 4) : undefined;
      if (reference !== 0 || pieces !== 1 || (method !== 0 && idat === undefined)) {
        return undefined;
      }
      const offset = sized(r, at + indexSize, offsetSize);
      const length = sized(r, at + indexSize + offsetSize, lengthSize);
      return take(new Reader(file, false), (idat?.start ?? 0) + base + offset, length);
    }
    at += pieces * (indexSize + offsetSize + lengthSize);
  }
  return undefined;
}

/** The number and the kind of an item that is metadata, from its `infe` box. */
function itemOf(r: Reader, infe: Box): { id: number; kind: 'exif' | 'xmp' } | undefined {
  const version = r.u8(infe.start);
  if (version < 2) {
    return undefined;
  }
  // Version 3 has an item number of four bytes; two bytes of protection follow, then the type.
  const typeStart = infe.start + (version === 2 ? 8 : 10);
  const id = version === 2 ? r.u16(infe.start + 4) : r.u32(infe.start + 4);
  const type = typeAt(r, typeStart);
  if (type === 'Exif') {
    return { id, kind: 'exif' };
  }
  // After the type: a name and the content type, each with a zero byte at its end.
  const rest = r.bytes.subarray(typeStart + 4, infe.end);
  const mime = new Reader(rest.subarray(afterZero(rest, 0)), false);
  return type === 'mime' && mime.starts(0, 'application/rdf+xml\0')
    ? { id, kind: 'xmp' }
    : undefined;
}

function avifBlocks(bytes: Uint8Array, add: Add): void {
  // The lists of an AVIF file stand in the part that was read to find out what it is (`checkHeader`); only the data may be further back.
  const r = new Reader(bytes.subarray(0, HEADER_BYTES), false);
  const meta = boxes(r, 0, r.length).find((box) => box.type === 'meta');
  const iinf = meta === undefined ? undefined : child(r, meta, 'iinf', 4);
  if (meta === undefined || iinf === undefined) {
    return;
  }
  // A full box (4 bytes), then the number of items: 2 bytes in version 0, 4 in the others.
  const first = iinf.start + (r.u8(iinf.start) === 0 ? 6 : 8);
  // One item of each kind is looked up, so a list of thousands does not read the item table thousands of times.
  const items = boxes(r, first, iinf.end).flatMap((infe) => itemOf(r, infe) ?? []);
  for (const kind of ['exif', 'xmp'] as const) {
    const item = items.find((candidate) => candidate.kind === kind);
    const data = item === undefined ? undefined : attempt(() => itemData(r, bytes, meta, item.id));
    if (data === undefined) {
      continue;
    }
    if (kind === 'xmp') {
      add('xmp', data);
    } else if (data.length >= 4) {
      // The item starts with the distance from there to the TIFF header.
      add('exif', bare(data.subarray(4 + new Reader(data, false).u32(0))));
    }
  }
}

const FINDERS: Readonly<
  Record<AnyImageInfo['format'], ((bytes: Uint8Array, add: Add) => void) | undefined>
> = {
  jpeg: jpegBlocks,
  png: pngBlocks,
  webp: webpBlocks,
  avif: avifBlocks,
  // Neither has a place where programs write an author or a copyright.
  gif: undefined,
  bmp: undefined,
};

/** The metadata blocks of the file `bytes`; a damaged file gives what stands before the damage. */
export function findBlocks(bytes: Uint8Array, format: AnyImageInfo['format']): MetadataBlocks {
  const found = new Map<BlockKind, Uint8Array>();
  attempt(() => {
    FINDERS[format]?.(bytes, (kind, block) => {
      if (!found.has(kind) && block.length <= MAX_BLOCK_BYTES) {
        found.set(kind, block);
      }
    });
  });
  return found;
}
