/**
 * What of a PNG file may stay: the chunks without which it is not the same picture. A PNG is a
 * signature and a list of chunks (length, type, data, checksum). The critical ones (`IHDR`,
 * `PLTE`, `IDAT`, `IEND`) and the transparency of a palette picture (`tRNS`) carry the pixels;
 * every other chunk is ancillary and may carry something else: EXIF (`eXIf`), text (`tEXt`,
 * `zTXt`, `iTXt`, which also hold XMP), a colour profile (`iCCP`), a time (`tIME`), a thumbnail
 * of a kind. The tool drops all of them from what it writes, whoever put them there (the browser's
 * encoder, the optimiser), so that "no metadata" holds by construction (ADR 0021).
 */

const SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/** The chunks that stay. */
const KEPT = ['IHDR', 'PLTE', 'tRNS', 'IDAT'];

/** The end chunk as every PNG writes it: no data, and its checksum. */
const IEND = new Uint8Array([0, 0, 0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82]);

/** The file is not a PNG, or a chunk reaches past its end. */
export class PngStructureError extends Error {
  constructor() {
    super('the file is not a well-formed PNG');
    this.name = 'PngStructureError';
  }
}

/** The PNG `bytes` without its ancillary chunks and without anything after its end (the kept chunks are copied as they are, checksums included). */
export function stripPngChunks(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  // A file shorter than the signature has `undefined` where a byte is missing, which is no byte of it.
  if (SIGNATURE.some((byte, at) => bytes[at] !== byte)) {
    throw new PngStructureError();
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const kept: Uint8Array[] = [];
  let size = SIGNATURE.length;
  let at = SIGNATURE.length;
  let ended = false;
  // What follows the end chunk is not part of the picture (and could hold anything): it is dropped.
  // At the end of the file the next chunk does not fit, so a file with no end chunk is refused inside the loop.
  while (!ended) {
    // A chunk is 4 bytes of length, 4 of type, the data, and 4 of checksum.
    if (at + 12 > bytes.length) {
      throw new PngStructureError();
    }
    const end = at + 12 + view.getUint32(at);
    if (end > bytes.length) {
      throw new PngStructureError();
    }
    const type = String.fromCharCode(...bytes.subarray(at + 4, at + 8));
    if (type === 'IEND') {
      // The end chunk has no data: what a file puts in it is not read and is not passed on.
      kept.push(IEND);
      size += IEND.length;
    } else if (KEPT.includes(type)) {
      kept.push(bytes.subarray(at, end));
      size += end - at;
    }
    ended = type === 'IEND';
    at = end;
  }
  const out = new Uint8Array(size);
  out.set(SIGNATURE, 0);
  let offset = SIGNATURE.length;
  for (const chunk of kept) {
    out.set(chunk, offset);
    offset += chunk.length;
  }
  return out;
}
