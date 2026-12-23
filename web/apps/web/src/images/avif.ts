import { attempt, Reader, sniffImage, type ExifOrientation, type ImageInfo } from './sniff.ts';

/**
 * AVIF headers. Only the converter reads AVIF (the browser decodes it, ADR 0021), so this reader is
 * kept apart from `sniffImage`: the other image tools keep the formats they list. An AVIF file is a
 * tree of boxes (ISO base media file format); the size of the picture is in an `ispe` property
 * inside `meta` > `iprp` > `ipco`, a turn in an `irot` property next to it.
 */

export interface AvifInfo {
  readonly format: 'avif';
  /** Pixels as stored in the file (the largest `ispe` of the file: a thumbnail or a tile is never larger than the picture). */
  readonly width: number;
  readonly height: number;
  /** 1, 3, 6 or 8 from the `irot` property (the browser turns the picture when it decodes); mirrors are not read. */
  readonly orientation: ExifOrientation;
  readonly channels: 0;
}

/** What a header reader of the converter answers. */
export type AnyImageInfo = ImageInfo | AvifInfo;

/** Brands that say "this is an AVIF picture" (`avif`) or "an AVIF sequence" (`avis`). */
const BRANDS = ['avif', 'avis'];

export interface Box {
  readonly type: string;
  /** Where the content starts (after the size and type, and the version and flags of a full box when `full`). */
  readonly start: number;
  readonly end: number;
}

export function typeAt(r: Reader, at: number): string {
  return String.fromCharCode(r.u8(at), r.u8(at + 1), r.u8(at + 2), r.u8(at + 3));
}

/** The boxes between `from` and `to`; a box that does not fit its parent ends the list. */
export function boxes(r: Reader, from: number, to: number): Box[] {
  // Stryker disable next-line ArrayDeclaration: a stray string in the list has no `type` and no `end`, so no `find` or loop below acts on it.
  const found: Box[] = [];
  let at = from;
  // Stryker disable next-line EqualityOperator: a box of exactly 8 bytes is empty, and no box that is read here holds anything in it.
  while (at + 8 <= to) {
    let size = r.u32(at);
    let header = 8;
    if (size === 1) {
      // A 64-bit size follows the type; a size past 2^32 does not fit the bytes that were read anyway.
      if (r.u32(at + 8) !== 0) {
        break;
      }
      size = r.u32(at + 12);
      header = 16;
    } else if (size === 0) {
      // The box runs to the end of the file.
      size = to - at;
    }
    if (size < header || at + size > to) {
      break;
    }
    found.push({ type: typeAt(r, at + 4), start: at + header, end: at + size });
    at += size;
  }
  return found;
}

export function child(r: Reader, parent: Box, type: string, skip = 0): Box | undefined {
  return boxes(r, parent.start + skip, parent.end).find((box) => box.type === type);
}

/** `irot` stores quarter turns anticlockwise; EXIF names the turn that brings the stored picture upright. */
const ROTATIONS: readonly ExifOrientation[] = [1, 8, 3, 6];

function properties(r: Reader): AvifInfo | undefined {
  const top = boxes(r, 0, r.length);
  const meta = top.find((box) => box.type === 'meta');
  if (meta === undefined) {
    return undefined;
  }
  // `meta` is a full box: four bytes of version and flags come first.
  const iprp = child(r, meta, 'iprp', 4);
  const ipco = iprp === undefined ? undefined : child(r, iprp, 'ipco');
  if (ipco === undefined) {
    return undefined;
  }
  let width = 0;
  let height = 0;
  let angle = 0;
  let turned = false;
  for (const box of boxes(r, ipco.start, ipco.end)) {
    const length = box.end - box.start;
    if (box.type === 'ispe' && length >= 12) {
      // A full box: version and flags (4 bytes), then the two sizes.
      const w = r.u32(box.start + 4);
      const h = r.u32(box.start + 8);
      if (w * h > width * height) {
        width = w;
        height = h;
      }
    } else if (box.type === 'irot' && length >= 1 && !turned) {
      angle = r.u8(box.start) & 3;
      turned = true;
    }
  }
  // A size is only taken when both sides are above 0 (`w * h > 0`), so one of them being 0 means all are.
  if (width === 0) {
    return undefined;
  }
  return { format: 'avif', width, height, orientation: ROTATIONS[angle] ?? 1, channels: 0 };
}

/** The format and size of an AVIF picture in `bytes` (at least its header), or `undefined`. */
export function sniffAvif(bytes: Uint8Array): AvifInfo | undefined {
  const r = new Reader(bytes, false);
  return attempt(() => {
    if (!r.starts(4, 'ftyp')) {
      return undefined;
    }
    // A size past the file ends in a short read below, which `attempt` turns into `undefined`.
    const size = r.u32(0);
    if (size < 16) {
      return undefined;
    }
    // The major brand, then (after the minor version) the compatible brands.
    const brands = [typeAt(r, 8)];
    // Stryker disable next-line ArithmeticOperator: with `at - 4 <= size` one more brand is read, the four bytes after the box: the size of the next box, which would have to spell "avif" or "avis" (over 1.6 GB) and be followed by a `meta` box that this size would make unreachable.
    for (let at = 16; at + 4 <= size; at += 4) {
      brands.push(typeAt(r, at));
    }
    return brands.some((brand) => BRANDS.includes(brand)) ? properties(r) : undefined;
  });
}

/** What the converter reads: the formats of `sniffImage`, and AVIF. */
export function sniffAnyImage(bytes: Uint8Array): AnyImageInfo | undefined {
  return sniffImage(bytes) ?? sniffAvif(bytes);
}
