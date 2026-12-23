import { crc32 } from '../pdf/crc32.ts';
import { insertAvifExif } from './avif-exif.ts';
import { ascii, big, join, small } from './bytes.ts';
import type { OutputFormat } from './formats.ts';

/**
 * Puts a new EXIF block into a finished file. The files come from our own encoders and, but for AVIF, out of
 * the filter that leaves nothing but the picture (`strip.ts`), so their layout is known; the picture data is copied as it is.
 */

interface Size {
  readonly width: number;
  readonly height: number;
}

type Attach = (bytes: Uint8Array, exif: Uint8Array, size: Size) => Uint8Array<ArrayBuffer>;

/** `APP1` after the start marker, or after the JFIF header, which has to be the first segment. */
const jpeg: Attach = (bytes, exif) => {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const at = view.getUint16(2) === 0xffe0 ? 4 + view.getUint16(4) : 2;
  const body = join(ascii('Exif\0\0'), exif);
  return join(
    bytes.subarray(0, at),
    [0xff, 0xe1],
    big(body.length + 2, 2),
    body,
    bytes.subarray(at),
  );
};

/** The signature and the `IHDR` chunk, which comes first and is always as long. */
const PNG_HEADER = 8 + 25;

const png: Attach = (bytes, exif) => {
  const body = join(ascii('eXIf'), exif);
  return join(
    bytes.subarray(0, PNG_HEADER),
    big(exif.length, 4),
    body,
    big(crc32(body), 4),
    bytes.subarray(PNG_HEADER),
  );
};

/** Flags of the extended header. */
const HAS_EXIF = 0x08;
const HAS_ALPHA = 0x10;
/** Where the first chunk of a WebP file starts, and where the one after an extended header does. */
const FIRST_CHUNK = 12;
const AFTER_HEADER = 30;

/** The `EXIF` chunk comes last; it needs the extended header, which says that it is there. */
const webp: Attach = (bytes, exif, { width, height }) => {
  const type = String.fromCharCode(...bytes.subarray(FIRST_CHUNK, FIRST_CHUNK + 4));
  let flags = HAS_EXIF;
  let picture = bytes.subarray(FIRST_CHUNK);
  if (type === 'VP8X') {
    // The filter keeps an extended header only for transparency.
    flags |= HAS_ALPHA;
    picture = bytes.subarray(AFTER_HEADER);
  } else if (type === 'VP8L') {
    // A lossless picture says in its own header (bit 28 after the signature byte) whether it is transparent.
    flags |= (bytes[FIRST_CHUNK + 12] ?? 0) & HAS_ALPHA;
  }
  const body = join(
    ascii('WEBPVP8X'),
    small(10, 4),
    [flags, 0, 0, 0],
    small(width - 1, 3),
    small(height - 1, 3),
    picture,
    ascii('EXIF'),
    small(exif.length, 4),
    exif,
  );
  return join(ascii('RIFF'), small(body.length, 4), body);
};

const ATTACH: Readonly<Record<OutputFormat | 'avif', Attach>> = {
  jpeg,
  png,
  webp,
  avif: insertAvifExif,
};

/** `bytes` (a file of `format` that shows a picture of this `size`) with the EXIF block `exif`, of an even length. */
export function attachExif(
  bytes: Uint8Array,
  format: OutputFormat | 'avif',
  exif: Uint8Array,
  size: Size,
): Uint8Array<ArrayBuffer> {
  return ATTACH[format](bytes, exif, size);
}
