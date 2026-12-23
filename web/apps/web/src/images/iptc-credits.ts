import { take } from './bytes.ts';
import { creditsOf, decodeText, type CreditField, type Credits } from './credits.ts';
import { attempt, Reader } from './sniff.ts';

/**
 * Author (by-line, 2:80) and copyright notice (2:116) in the IPTC data of a JPEG: an `APP13` segment
 * of Photoshop resource blocks, one of which (0x0404) is a list of IPTC data sets. Every step of both
 * lists moves forward by at least the size of its header, and a read past the end stops the reader.
 */

const HEADER = 'Photoshop 3.0\0';
const IPTC = 0x0404;
/** An IPTC data set starts with this byte, then record, number and a length of two bytes. */
const DATA_SET = 0x1c;
/** A length with this bit set is the length of a longer length field: no text of ours needs that. */
const EXTENDED = 0x8000;

const FIELDS: ReadonlyMap<number, CreditField> = new Map([
  [0x0250, 'author'],
  [0x0274, 'copyright'],
]);

/** Resource names and data are padded to an even length. */
function even(length: number): number {
  return length + (length % 2);
}

/** The IPTC data of the segment; throws `ShortRead` when it has none. */
function iptcOf(r: Reader): Uint8Array {
  let at = HEADER.length;
  for (;;) {
    const type = r.u16(at + 4);
    // The name: a length byte and that many characters.
    const sizeAt = at + 6 + even(1 + r.u8(at + 6));
    const size = r.u32(sizeAt);
    if (type === IPTC) {
      return take(r.bytes, sizeAt + 4, size);
    }
    at = sizeAt + 4 + even(size);
  }
}

/** What the `APP13` segment `body` (without marker and length) says about author and copyright. */
export function readIptcCredits(body: Uint8Array): Credits {
  const texts: Record<CreditField, string[]> = { author: [], copyright: [] };
  const segment = new Reader(body, false);
  if (segment.starts(0, HEADER)) {
    attempt(() => {
      const r = new Reader(iptcOf(segment), false);
      let at = 0;
      while (r.u8(at) === DATA_SET) {
        const length = r.u16(at + 3);
        if (length >= EXTENDED) {
          return;
        }
        const value = take(r.bytes, at + 5, length);
        const field = FIELDS.get(r.u16(at + 1));
        if (field !== undefined) {
          texts[field].push(decodeText(value));
        }
        at += 5 + length;
      }
    });
  }
  return creditsOf(texts);
}
