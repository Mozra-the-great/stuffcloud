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

/** The end of the entropy-coded data that starts at `from`: the first 0xFF that begins a real marker, or the end of the file. */
function endOfScan(view: DataView, from: number): number {
  let at = from;
  while (at + 1 < view.byteLength) {
    if (view.getUint8(at) !== 0xff) {
      at += 1;
    } else if (isInsideScan(view.getUint8(at + 1))) {
      at += 2;
    } else if (view.getUint8(at + 1) === 0xff) {
      // A fill byte before the marker.
      at += 1;
    } else {
      return at;
    }
  }
  return view.byteLength;
}

/**
 * The JPEG in `bytes` without its metadata and without anything after its end. Throws when the file
 * holds no scan at all (nothing to show). A file that is cut off keeps what is there and gets an end
 * marker.
 */
export function stripJpeg(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const pieces: Uint8Array[] = [Uint8Array.from(SOI)];
  let scanned = false;
  let at = 2;
  while (at + 2 <= bytes.length && view.getUint8(at) === 0xff) {
    const marker = view.getUint8(at + 1);
    if (marker === 0xff) {
      // A fill byte before a marker.
      at += 1;
    } else if (marker === 0xd9) {
      break;
    } else if (isStandalone(marker)) {
      at += 2;
    } else {
      const length = at + 4 <= bytes.length ? view.getUint16(at + 2) : 0;
      if (length < 2 || at + 2 + length > bytes.length) {
        break;
      }
      const end = at + 2 + length;
      if (KEEP.has(marker)) {
        pieces.push(bytes.subarray(at, end));
      }
      at = end;
      if (marker === START_OF_SCAN) {
        scanned = true;
        const finish = endOfScan(view, at);
        pieces.push(bytes.subarray(at, finish));
        at = finish;
      }
    }
  }
  if (!scanned) {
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
