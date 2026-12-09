/**
 * What of a WebP file may stay: the chunks without which it is not the same picture. A WebP is a
 * RIFF container of chunks: `VP8 ` or `VP8L` hold the picture, `ALPH` its transparency next to a
 * lossy `VP8 `, `VP8X` (extended header) says which of the others are there. `ICCP` (colour
 * profile), `EXIF` and `XMP ` are something else, and so is every chunk this reader does not
 * know. The tool drops all of them from what it writes, whoever put them there (Chromium's canvas
 * encoder embeds an sRGB profile, ADR 0020), so that "no metadata" holds by construction. The flags
 * of the `VP8X` header are rewritten to match, and a file that needs no extended header gets a
 * plain one.
 */

/** The file is not a WebP, or a chunk reaches past its end. */
export class WebpStructureError extends Error {
  constructor() {
    super('the file is not a well-formed WebP');
    this.name = 'WebpStructureError';
  }
}

/** The chunks that are the picture. */
const PICTURE = ['VP8 ', 'VP8L'];

/** `VP8X` flag bits that matter here: transparency (the `ALPH` chunk stays) and animation (refused). */
const ALPHA = 0x10;
const ANIMATION = 0x02;
/** The `VP8X` data: four bytes of flags, three of width and three of height. */
const HEADER_DATA = 10;

interface Chunk {
  readonly name: string;
  /** The whole chunk: name, size, data and the padding byte of an odd size. */
  readonly bytes: Uint8Array;
  readonly data: Uint8Array;
}

function nameAt(bytes: Uint8Array, at: number): string {
  return String.fromCharCode(...bytes.subarray(at, at + 4));
}

function chunksOf(bytes: Uint8Array): Chunk[] {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (bytes.length < 12 || nameAt(bytes, 0) !== 'RIFF' || nameAt(bytes, 8) !== 'WEBP') {
    throw new WebpStructureError();
  }
  // The size field counts everything after itself; bytes beyond it are not part of the file.
  const end = view.getUint32(4, true) + 8;
  if (end > bytes.length || end < 12) {
    throw new WebpStructureError();
  }
  const chunks: Chunk[] = [];
  let at = 12;
  while (at < end) {
    if (at + 8 > end) {
      throw new WebpStructureError();
    }
    const length = view.getUint32(at + 4, true);
    const next = at + 8 + length + (length % 2);
    if (next > end) {
      throw new WebpStructureError();
    }
    chunks.push({
      name: nameAt(bytes, at),
      bytes: bytes.subarray(at, next),
      data: bytes.subarray(at + 8, at + 8 + length),
    });
    at = next;
  }
  return chunks;
}

function riff(chunks: readonly Uint8Array[]): Uint8Array<ArrayBuffer> {
  const body = chunks.reduce((sum, chunk) => sum + chunk.length, 4);
  const out = new Uint8Array(8 + body);
  out.set([0x52, 0x49, 0x46, 0x46], 0);
  new DataView(out.buffer).setUint32(4, body, true);
  out.set([0x57, 0x45, 0x42, 0x50], 8);
  let offset = 12;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.length;
  }
  return out;
}

/** The WebP `bytes` without its profile, EXIF and XMP chunks, and without chunks it does not know. */
export function stripWebpChunks(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  const chunks = chunksOf(bytes);
  const header = chunks.find((chunk) => chunk.name === 'VP8X');
  const flags = header?.data[0] ?? 0;
  if ((flags & ANIMATION) !== 0) {
    // The canvas never writes an animation, and a frame holds chunks of its own: not handled, not passed on.
    throw new WebpStructureError();
  }
  const pictures = chunks.filter((chunk) => PICTURE.includes(chunk.name));
  const alpha = chunks.filter((chunk) => chunk.name === 'ALPH');
  if (
    pictures.length !== 1 ||
    alpha.length > 1 ||
    (alpha.length === 1 && pictures[0]?.name !== 'VP8 ')
  ) {
    throw new WebpStructureError();
  }
  const picture = pictures[0]?.bytes ?? new Uint8Array(0);
  const [transparency] = alpha;
  if (transparency === undefined) {
    // Only the picture is left: the plain form says all there is to say (an extended header with no flags is not needed).
    return riff([picture]);
  }
  // Transparency next to a lossy picture needs the extended header, with the canvas size it had and no other flag.
  if (header === undefined || header.data.length < HEADER_DATA) {
    throw new WebpStructureError();
  }
  const kept = new Uint8Array(header.bytes);
  kept[8] = ALPHA;
  kept.fill(0, 9, 12);
  return riff([kept, transparency.bytes, picture]);
}
