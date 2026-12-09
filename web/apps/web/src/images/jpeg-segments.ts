/**
 * What of a JPEG file may stay: the segments without which it is not the same picture. A JPEG is
 * a list of segments, each a marker (`FF xx`) with a length, followed by the entropy-coded data of
 * a scan. The tables, the frame header and the scans are the picture. The application segments
 * (`APP1` to `APP15`: EXIF with its GPS position and thumbnail, XMP, ICC colour profiles, IPTC,
 * vendor data) and the comments (`COM`) are something else, and so is everything after the end
 * marker. The tool drops all of them from what it writes, whoever put them there (Chromium's canvas
 * encoder embeds an sRGB profile, ADR 0020), so that "no metadata" holds by construction.
 * `APP0` stays when it is a plain JFIF header (version and pixel density, no thumbnail), and
 * `APP14` when it is Adobe's colour transform flag: both only say how to read the pixels.
 */

/** The file is not a JPEG, or a segment reaches past its end. */
export class JpegStructureError extends Error {
  constructor() {
    super('the file is not a well-formed JPEG');
    this.name = 'JpegStructureError';
  }
}

const SOI = 0xd8;
const EOI = 0xd9;
const SOS = 0xda;
const TEM = 0x01;
const APP0 = 0xe0;
const APP14 = 0xee;
const JFIF = 'JFIF\0';
const ADOBE = 'Adobe';
/** A JFIF header with no thumbnail: length 16 (2 for itself, 5 for the name, 9 of data). */
const JFIF_LENGTH = 16;
/** Adobe's header: length 14 (2, 5 for the name, 7 of data). */
const ADOBE_LENGTH = 14;

function startsWith(bytes: Uint8Array, at: number, text: string): boolean {
  for (let n = 0; n < text.length; n += 1) {
    if (bytes[at + n] !== text.charCodeAt(n)) {
      return false;
    }
  }
  return true;
}

/** Whether the segment with this marker, at `at` (its length field), stays. */
function keeps(bytes: Uint8Array, marker: number, at: number, length: number): boolean {
  if (marker === APP0) {
    return length === JFIF_LENGTH && startsWith(bytes, at + 2, JFIF);
  }
  if (marker === APP14) {
    return length === ADOBE_LENGTH && startsWith(bytes, at + 2, ADOBE);
  }
  // `APP1` to `APP13`, `APP15` and `COM` go; every other segment is part of the picture.
  return !((marker >= 0xe1 && marker <= 0xef) || marker === 0xfe);
}

/** The position after the entropy-coded data that starts at `from`: the next marker that is not a restart marker or a stuffed `FF 00`. */
function endOfScan(bytes: Uint8Array, from: number): number {
  let at = from;
  while (at + 1 < bytes.length) {
    if (bytes[at] === 0xff) {
      const next = bytes[at + 1] ?? 0;
      if (next === 0xff) {
        // Fill bytes before a marker.
        at += 1;
        continue;
      }
      if (next !== 0 && !(next >= 0xd0 && next <= 0xd7)) {
        return at;
      }
      at += 2;
      continue;
    }
    at += 1;
  }
  throw new JpegStructureError();
}

/** The JPEG `bytes` without its application segments, comments and anything after the end marker. */
export function stripJpegSegments(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  if (bytes.length < 4 || bytes[0] !== 0xff || bytes[1] !== SOI) {
    throw new JpegStructureError();
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const kept: Uint8Array[] = [bytes.subarray(0, 2)];
  let size = 2;
  let at = 2;
  let ended = false;
  while (!ended) {
    // A marker is `FF xx`; any number of `FF` fill bytes may come before the `xx`.
    if (at + 1 >= bytes.length || bytes[at] !== 0xff) {
      throw new JpegStructureError();
    }
    const marker = bytes[at + 1] ?? 0;
    if (marker === 0xff) {
      at += 1;
      continue;
    }
    if (marker === EOI) {
      kept.push(bytes.subarray(at, at + 2));
      size += 2;
      ended = true;
      continue;
    }
    if (marker === 0 || marker === SOI) {
      // `FF 00` is only valid inside a scan, and a second start marker never is.
      throw new JpegStructureError();
    }
    if (marker === TEM || (marker >= 0xd0 && marker <= 0xd7)) {
      // Markers without a length (a stray restart marker or `TEM` between segments).
      kept.push(bytes.subarray(at, at + 2));
      size += 2;
      at += 2;
      continue;
    }
    if (at + 4 > bytes.length) {
      throw new JpegStructureError();
    }
    const length = view.getUint16(at + 2);
    const end = at + 2 + length;
    if (length < 2 || end > bytes.length) {
      throw new JpegStructureError();
    }
    const scan = marker === SOS ? endOfScan(bytes, end) : end;
    if (marker === SOS || keeps(bytes, marker, at + 2, length)) {
      kept.push(bytes.subarray(at, scan));
      size += scan - at;
    }
    at = scan;
  }
  const out = new Uint8Array(size);
  let offset = 0;
  for (const part of kept) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}
