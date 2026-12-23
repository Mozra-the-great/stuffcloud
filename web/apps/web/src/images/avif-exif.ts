import { boxes, child, type Box } from './avif.ts';
import { ascii, big, join, take } from './bytes.ts';
import { attempt, Reader } from './sniff.ts';

/**
 * Puts an EXIF block into an AVIF file of our own encoder (`avif-encoder.ts`, which has no option
 * for it). An AVIF file lists its parts as items: `iinf` names them, `iloc` says where they are in the
 * file, `iref` how they belong together. The new block becomes one more item that describes the picture,
 * with its bytes in a new `mdat` box at the end; the picture data is not touched, but it moves back by
 * what the lists grow, so its offsets in `iloc` move too. Written for the one layout libavif writes; anything else is refused.
 */

/** The file is not laid out as the encoder writes it. */
export class AvifStructureError extends Error {
  constructor() {
    super('the AVIF file is not laid out as expected');
    this.name = 'AvifStructureError';
  }
}

/** Version and flags of a full box. */
const PLAIN = [0, 0, 0, 0];
/** `iloc` with offsets and lengths of four bytes and no base offset. */
const SIZES = 0x4400;
/** An entry of `iloc` in that layout: number, data reference, one piece, its offset and length. */
const LOCATION = 14;

function box(
  type: string,
  ...content: (Uint8Array | readonly number[])[]
): Uint8Array<ArrayBuffer> {
  const body = join(...content);
  return join(big(8 + body.length, 4), ascii(type), body);
}

/** What follows version and flags of a box of version 0. */
function contentOf(r: Reader, found: Box | undefined): Uint8Array {
  if (found === undefined || r.u8(found.start) !== 0) {
    throw new AvifStructureError();
  }
  return take(r.bytes, found.start + 4, found.end - found.start - 4);
}

function insert(r: Reader, exif: Uint8Array): Uint8Array<ArrayBuffer> {
  const meta = boxes(r, 0, r.length).find((candidate) => candidate.type === 'meta');
  if (meta === undefined) {
    throw new AvifStructureError();
  }
  const part = (type: string): Uint8Array => contentOf(r, child(r, meta, type, 4));
  const primary = part('pitm');
  const items = new Reader(part('iinf'), false);
  const places = new Reader(part('iloc'), false);
  const links = child(r, meta, 'iref', 4) === undefined ? [] : part('iref');
  const count = places.u16(2);
  if (places.u16(0) !== SIZES || places.length !== 4 + count * LOCATION) {
    // Also an item in several pieces, which libavif does not write.
    throw new AvifStructureError();
  }
  const numbers = Array.from({ length: count }, (_, n) => places.u16(4 + n * LOCATION));
  const id = big(Math.max(...numbers) + 1, 2);

  const iinf = box(
    'iinf',
    PLAIN,
    big(items.u16(0) + 1, 2),
    items.bytes.subarray(2),
    // Version 2: number, no protection, type, an empty name.
    box('infe', [2, 0, 0, 0], id, [0, 0], ascii('Exif\0')),
  );
  const iref = box('iref', PLAIN, links, box('cdsc', id, big(1, 2), primary));
  const iloc = (growth: number, offset: number): Uint8Array<ArrayBuffer> => {
    const moved = new Uint8Array(places.bytes);
    for (let n = 0; n < count; n += 1) {
      const at = 4 + n * LOCATION + 6;
      moved.set(big(places.u32(at) + growth, 4), at);
    }
    // The item: number, this file, one piece, where it is and how long it is (four bytes come before the block).
    const added = [...id, 0, 0, 0, 1, ...big(offset, 4), ...big(exif.length + 4, 4)];
    return box('iloc', PLAIN, moved.subarray(0, 2), big(count + 1, 2), moved.subarray(4), added);
  };
  const others = boxes(r, meta.start + 4, meta.end).filter(
    ({ type }) => type !== 'iinf' && type !== 'iloc' && type !== 'iref',
  );
  const metaWith = (locations: Uint8Array): Uint8Array<ArrayBuffer> =>
    box(
      'meta',
      PLAIN,
      // `hdlr` comes first, as it has to; the order of the others is free.
      ...others.map((found) => take(r.bytes, found.start - 8, found.end - found.start + 8)),
      locations,
      iinf,
      iref,
    );
  // The size does not depend on the numbers, so a first pass tells how far the picture data moves.
  const growth = metaWith(iloc(0, 0)).length - (meta.end - meta.start + 8);
  return join(
    take(r.bytes, 0, meta.start - 8),
    metaWith(iloc(growth, r.length + growth + 8)),
    take(r.bytes, meta.end, r.length - meta.end),
    // The distance to the TIFF header (none), then the block.
    box('mdat', PLAIN, exif),
  );
}

/** The AVIF `bytes` of our encoder with the EXIF block `exif` (from its TIFF header on) as an item of the picture. */
export function insertAvifExif(bytes: Uint8Array, exif: Uint8Array): Uint8Array<ArrayBuffer> {
  const out = attempt(() => insert(new Reader(bytes, false), exif));
  if (out === undefined) {
    throw new AvifStructureError();
  }
  return out;
}
