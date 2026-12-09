import { attempt, Reader } from '../../images/sniff.ts';

/**
 * Takes a JPEG apart and puts back only what a viewer needs to show the picture. A photo carries a
 * lot besides its pixels: EXIF (where it was taken, which camera, when, a small copy of the
 * picture as it was before it was cropped), XMP, IPTC, a colour profile, comments, and sometimes
 * bytes after the end. A PDF that shares such a photo as it is shares all of that. The entropy-coded
 * picture data is copied bit for bit, so nothing is recompressed.
 */

const SOI = [0xff, 0xd8] as const;
const EOI = [0xff, 0xd9] as const;

/**
 * Segments that stay: the frame header (baseline, extended, progressive), the Huffman and
 * quantisation tables, the restart interval, the scan header, and the Adobe segment (APP14), which
 * says whether three channels are RGB or YCbCr. Everything else (all other APPn, COM, ...) goes.
 */
const KEEP: ReadonlySet<number> = new Set([0xc0, 0xc1, 0xc2, 0xc4, 0xda, 0xdb, 0xdd, 0xee]);

const START_OF_SCAN = 0xda;

/** Markers that stand alone, without a length. */
function isStandalone(marker: number): boolean {
  return marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8);
}

/** Whether the byte after 0xFF belongs to the entropy-coded data (a stuffed zero or a restart marker). */
function isInsideScan(next: number): boolean {
  return next === 0x00 || (next >= 0xd0 && next <= 0xd7);
}

/** The first 0xFF from `from` on that begins a real marker; throws a short read where the bytes end first. */
function findMarker(r: Reader, from: number): number {
  let at = from;
  for (;;) {
    if (r.u8(at) !== 0xff) {
      at += 1;
    } else if (isInsideScan(r.u8(at + 1))) {
      at += 2;
    } else if (r.u8(at + 1) === 0xff) {
      // A fill byte before the marker.
      at += 1;
    } else {
      return at;
    }
  }
}

/** The end of the entropy-coded data that starts at `from`: the next real marker, or the end of the file. */
function endOfScan(r: Reader, from: number): number {
  return attempt(() => findMarker(r, from)) ?? r.length;
}

/**
 * The JPEG in `bytes` without its metadata and without anything after its end. Throws when the file
 * holds no scan at all (nothing to show). A file that is cut off keeps what is there and gets an end
 * marker.
 */
export function stripJpeg(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  const r = new Reader(bytes, false);
  const pieces: Uint8Array[] = [Uint8Array.from(SOI)];
  // The scans found, noted from inside the reader below.
  const scans: number[] = [];
  let at = 2;
  // The segments run until the end marker, until something that is no marker, until a segment that
  // does not fit, or until the bytes end.
  attempt(() => {
    while (r.u8(at) === 0xff) {
      const marker = r.u8(at + 1);
      if (marker === 0xff) {
        // A fill byte before a marker.
        at += 1;
      } else if (marker === 0xd9) {
        break;
      } else if (isStandalone(marker)) {
        at += 2;
      } else {
        const length = r.u16(at + 2);
        const end = at + 2 + length;
        if (length < 2 || end > r.length) {
          break;
        }
        if (KEEP.has(marker)) {
          pieces.push(bytes.subarray(at, end));
        }
        at = end;
        if (marker === START_OF_SCAN) {
          scans.push(at);
          const finish = endOfScan(r, at);
          pieces.push(bytes.subarray(at, finish));
          at = finish;
        }
      }
    }
  });
  if (scans.length === 0) {
    throw new Error('the JPEG has no picture data');
  }
  pieces.push(Uint8Array.from(EOI));
  const out = new Uint8Array(pieces.reduce((sum, piece) => sum + piece.length, 0));
  let offset = 0;
  for (const piece of pieces) {
    out.set(piece, offset);
    offset += piece.length;
  }
  return out;
}
