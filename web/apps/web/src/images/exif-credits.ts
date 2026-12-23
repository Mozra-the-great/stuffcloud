import { ascii, join, small, take } from './bytes.ts';
import { creditsOf, decodeText, type CreditField, type Credits } from './credits.ts';
import { attempt, Reader } from './sniff.ts';

/**
 * Author and copyright in an EXIF block (a TIFF structure: a header, then directories of 12-byte
 * entries). Reading looks at the first directory only and follows no pointer to another one, so the
 * directories for GPS, device and thumbnail are never opened and a chain that runs in a circle
 * cannot be entered. Writing makes a new block with one directory that holds these entries and nothing else.
 */

/** The tags, in the order a directory needs (ascending). */
const TAGS: readonly (readonly [tag: number, field: CreditField])[] = [
  [0x013b, 'author'],
  [0x8298, 'copyright'],
];

/** Entry types that are text: ASCII, and the UTF-8 type of EXIF 3.0. */
const TEXT_TYPES = [2, 129];
const TEXT = 2;
const ENTRY = 12;
/** Header (8 bytes), then the number of entries (2). */
const FIRST_ENTRY = 10;

/** The texts of an entry: its value ends at a zero byte, and only the copyright has a second part (photographer, then editor). */
function textsOf(r: Reader, entry: number, field: CreditField): string[] {
  const length = r.u32(entry + 4);
  // A value of up to four bytes stands in the entry, a longer one where the entry points to.
  const value = take(r.bytes, length <= 4 ? entry + 8 : r.u32(entry + 8), length);
  return decodeText(value)
    .split('\0')
    .slice(0, field === 'copyright' ? 2 : 1);
}

/** What the EXIF `block` (a TIFF header and what follows) says about author and copyright. */
export function readExifCredits(block: Uint8Array): Credits {
  const texts: Record<CreditField, string[]> = { author: [], copyright: [] };
  const little = block[0] === 0x49;
  const r = new Reader(block, little);
  if (r.starts(0, little ? 'II*\0' : 'MM\0*')) {
    // A directory that is cut off gives what stands before the cut.
    attempt(() => {
      const directory = r.u32(4);
      const count = r.u16(directory);
      for (let n = 0; n < count; n += 1) {
        const entry = directory + 2 + n * ENTRY;
        const tag = r.u16(entry);
        const field = TAGS.find(([known]) => known === tag)?.[1];
        if (
          field !== undefined &&
          texts[field].length === 0 &&
          TEXT_TYPES.includes(r.u16(entry + 2))
        ) {
          // A value that lies outside the block is no value; the other field may still be fine.
          texts[field] = attempt(() => textsOf(r, entry, field)) ?? [];
        }
      }
    });
  }
  return creditsOf(texts);
}

/**
 * A new EXIF block (little-endian TIFF) with the given fields and nothing else, or `undefined` when
 * there is none. The text is UTF-8 under the ASCII type: what other programs write and read
 * (the UTF-8 type of EXIF 3.0 is unknown to most of them).
 */
export function writeExifCredits(credits: Credits): Uint8Array<ArrayBuffer> | undefined {
  const fields = TAGS.flatMap(([tag, field]) => {
    const text = credits[field];
    return text === undefined ? [] : [{ tag, value: new TextEncoder().encode(`${text}\0`) }];
  });
  if (fields.length === 0) {
    return undefined;
  }
  const entries: number[] = [];
  const values: Uint8Array[] = [];
  // The values follow the directory, which ends with four zero bytes: no further directory.
  let at = FIRST_ENTRY + fields.length * ENTRY + 4;
  for (const { tag, value } of fields) {
    entries.push(...small(tag, 2), ...small(TEXT, 2), ...small(value.length, 4));
    if (value.length <= 4) {
      entries.push(...join(value, [0, 0, 0]).subarray(0, 4));
    } else {
      entries.push(...small(at, 4));
      // Values start at even positions.
      const padded = join(value, value.length % 2 === 1 ? [0] : []);
      values.push(padded);
      at += padded.length;
    }
  }
  return join(
    ascii('II*\0'),
    small(8, 4),
    small(fields.length, 2),
    entries,
    small(0, 4),
    ...values,
  );
}
