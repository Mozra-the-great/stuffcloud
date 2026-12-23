/**
 * What a file is, read from its first bytes and nothing else: the name and the type the browser
 * guessed are the visitor's claims, the bytes are the file. Only the header is read, never the
 * pixels, so the size of an image is known before anything is decoded (a decompression bomb is a
 * small file with a huge header).
 *
 * Every number is read through a `Reader`, which throws a `ShortRead` for a read that does not fit
 * the bytes it has; `sniffImage` turns that into "not an image". A header that is cut off, or lies
 * about its own length, therefore never reads past the end and never leaks an exception.
 */

export type ImageFormat = 'jpeg' | 'png' | 'webp' | 'gif' | 'bmp';

/** EXIF orientation: where the first row and column of the stored picture sit when it is shown. */
const ORIENTATIONS = [1, 2, 3, 4, 5, 6, 7, 8] as const;
export type ExifOrientation = (typeof ORIENTATIONS)[number];

export interface ImageInfo {
  readonly format: ImageFormat;
  /** Pixels as stored in the file (a turned JPEG is stored sideways). */
  readonly width: number;
  readonly height: number;
  /** The EXIF orientation of a JPEG; 1 for every other format (the browser turns those while decoding). */
  readonly orientation: ExifOrientation;
  /** Colour channels of a JPEG (1 grey, 3 colour, 4 CMYK); 0 for every other format. */
  readonly channels: number;
}

/** A read past the end of the bytes. */
export class ShortRead extends Error {}

export class Reader {
  readonly bytes: Uint8Array;
  readonly little: boolean;
  readonly #view: DataView;

  // Plain fields, not parameter properties: Node runs the scripts in perf/ without a TypeScript build.
  constructor(bytes: Uint8Array, little: boolean) {
    this.bytes = bytes;
    this.little = little;
    this.#view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  }

  get length(): number {
    return this.bytes.length;
  }

  #need(at: number, size: number): void {
    if (at + size > this.length) {
      throw new ShortRead();
    }
  }

  u8(at: number): number {
    this.#need(at, 1);
    return this.#view.getUint8(at);
  }

  u16(at: number): number {
    this.#need(at, 2);
    return this.#view.getUint16(at, this.little);
  }

  /** Three bytes, least significant first (the WebP size fields). */
  u24(at: number): number {
    return this.u16(at) | (this.u8(at + 2) << 16);
  }

  u32(at: number): number {
    this.#need(at, 4);
    return this.#view.getUint32(at, this.little);
  }

  i32(at: number): number {
    this.#need(at, 4);
    return this.#view.getInt32(at, this.little);
  }

  /** Whether the bytes from `at` on are `text` (characters) or the given byte values. */
  starts(at: number, text: readonly number[] | string): boolean {
    return startsWith(this.bytes, at, text);
  }
}

/** Whether the bytes from `at` on are `text` (characters) or the given byte values. */
export function startsWith(
  bytes: Uint8Array,
  at: number,
  text: readonly number[] | string,
): boolean {
  const expected = typeof text === 'string' ? Array.from(text, (char) => char.charCodeAt(0)) : text;
  return expected.every((byte, n) => bytes[at + n] === byte);
}

/** Runs a reader of a header: what runs past the end of the bytes gives `undefined`. */
export function attempt<T>(read: () => T): T | undefined {
  try {
    return read();
  } catch (error: unknown) {
    if (error instanceof ShortRead) {
      return undefined;
    }
    throw error;
  }
}

function info(
  format: ImageFormat,
  width: number,
  height: number,
  extra: { orientation?: ExifOrientation; channels?: number } = {},
): ImageInfo | undefined {
  if (width < 1 || height < 1) {
    return undefined;
  }
  return {
    format,
    width,
    height,
    orientation: extra.orientation ?? 1,
    channels: extra.channels ?? 0,
  };
}

function png(r: Reader): ImageInfo | undefined {
  // Right after the signature: the IHDR chunk, 13 bytes long, with the size as two integers.
  if (!r.starts(12, 'IHDR') || r.u32(8) !== 13) {
    return undefined;
  }
  return info('png', r.u32(16), r.u32(20));
}

/** The corner of the first frame of a GIF, found after the colour table and the extension blocks. */
function firstFrame(r: Reader): { right: number; bottom: number } | undefined {
  const packed = r.u8(10);
  let at = 13 + (packed >= 0x80 ? 3 * 2 ** ((packed & 7) + 1) : 0);
  for (;;) {
    const block = r.u8(at);
    if (block === 0x2c) {
      return {
        right: r.u16(at + 1) + r.u16(at + 5),
        bottom: r.u16(at + 3) + r.u16(at + 7),
      };
    }
    if (block !== 0x21) {
      return undefined;
    }
    // An extension: a label, then data in sub-blocks that end with a block of length 0.
    at += 2;
    let size = r.u8(at);
    while (size !== 0) {
      at += 1 + size;
      size = r.u8(at);
    }
    at += 1;
  }
}

/**
 * The size of a GIF: the logical screen, or the first frame when that reaches further (some decoders
 * grow the picture to the frame, so the larger of the two is what has to fit the memory guard).
 */
function gif(r: Reader): ImageInfo | undefined {
  const frame = attempt(() => firstFrame(r));
  return info('gif', Math.max(r.u16(6), frame?.right ?? 0), Math.max(r.u16(8), frame?.bottom ?? 0));
}

function bmp(r: Reader): ImageInfo | undefined {
  const header = r.u32(14);
  if (header === 12) {
    // The old OS/2 header: unsigned 16-bit sizes.
    return info('bmp', r.u16(18), r.u16(20));
  }
  if (header < 40) {
    return undefined;
  }
  // A negative height means the rows are stored top-down; the size is its size.
  return info('bmp', r.i32(18), Math.abs(r.i32(22)));
}

function webp(r: Reader): ImageInfo | undefined {
  if (!r.starts(0, 'RIFF') || !r.starts(8, 'WEBP')) {
    return undefined;
  }
  // The size sits at a different place in each of the three kinds.
  if (r.starts(12, 'VP8X')) {
    return info('webp', r.u24(24) + 1, r.u24(27) + 1);
  }
  if (r.starts(12, 'VP8L') && r.u8(20) === 0x2f) {
    const bits = r.u32(21);
    return info('webp', (bits & 0x3fff) + 1, ((bits >>> 14) & 0x3fff) + 1);
  }
  if (r.starts(12, 'VP8 ') && r.starts(23, [0x9d, 0x01, 0x2a])) {
    return info('webp', r.u16(26) & 0x3fff, r.u16(28) & 0x3fff);
  }
  return undefined;
}

/** Reads the orientation tag (0x0112) from the payload of an EXIF segment; 1 when it is not there or not sane. */
function exifOrientation(payload: Uint8Array): ExifOrientation {
  return attempt(() => readOrientation(payload)) ?? 1;
}

function readOrientation(payload: Uint8Array): ExifOrientation {
  if (!startsWith(payload, 0, 'Exif\0\0')) {
    return 1;
  }
  // The TIFF header follows: a byte order mark, 42, and where the first directory starts.
  const little = startsWith(payload, 6, 'II');
  if (!little && !startsWith(payload, 6, 'MM')) {
    return 1;
  }
  const tiff = new Reader(payload.subarray(6), little);
  if (tiff.u16(2) !== 42) {
    return 1;
  }
  const directory = tiff.u32(4);
  const count = tiff.u16(directory);
  for (let n = 0; n < count; n += 1) {
    const entry = directory + 2 + n * 12;
    if (tiff.u16(entry) === 0x0112) {
      // Type 3 (a 16-bit integer), one value.
      const value = tiff.u16(entry + 8);
      const sane = tiff.u16(entry + 2) === 3 && tiff.u32(entry + 4) === 1;
      return sane ? (ORIENTATIONS.find((orientation) => orientation === value) ?? 1) : 1;
    }
  }
  return 1;
}

/** Start-of-frame markers of the JPEGs every viewer decodes: baseline (C0, C1) and progressive (C2). */
function isDecodableFrame(marker: number): boolean {
  return marker >= 0xc0 && marker <= 0xc2;
}

/** The other start-of-frame markers: lossless, arithmetic coding, hierarchical (no viewer or browser reads them). */
function isOtherFrame(marker: number): boolean {
  return marker >= 0xc3 && marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker);
}

/** Markers that stand alone, without a length. */
function isStandalone(marker: number): boolean {
  return marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8);
}

function jpeg(r: Reader): ImageInfo | undefined {
  let orientation: ExifOrientation = 1;
  let at = 2;
  for (;;) {
    if (r.u8(at) !== 0xff) {
      return undefined;
    }
    const marker = r.u8(at + 1);
    if (marker === 0xff) {
      // A fill byte before a marker.
      at += 1;
      continue;
    }
    if (isStandalone(marker)) {
      at += 2;
      continue;
    }
    if (marker === 0xd9 || marker === 0xda) {
      // The end, or the start of the scan, before any frame.
      return undefined;
    }
    const length = r.u16(at + 2);
    // (A length below 2 cannot be a segment either; it ends the markers at the next read.)
    if (at + 2 + length > r.length) {
      return undefined;
    }
    if (marker === 0xe1 && orientation === 1) {
      orientation = exifOrientation(r.bytes.subarray(at + 4, at + 2 + length));
    }
    if (isOtherFrame(marker)) {
      return undefined;
    }
    if (isDecodableFrame(marker)) {
      // Only 8 bits per sample, and a frame header that holds height, width and the channel count.
      if (length < 8 || r.u8(at + 4) !== 8) {
        return undefined;
      }
      return info('jpeg', r.u16(at + 7), r.u16(at + 5), { orientation, channels: r.u8(at + 9) });
    }
    at += 2 + length;
  }
}

/**
 * The format and size of the image in `bytes` (the whole file, or at least its header: a JPEG with
 * a large profile or thumbnail needs a few hundred kilobytes), or `undefined` when it is not a
 * JPEG, PNG, WebP, GIF or BMP, is damaged, or is of a kind no viewer or browser reads.
 */
export function sniffImage(bytes: Uint8Array): ImageInfo | undefined {
  const big = new Reader(bytes, false);
  const little = new Reader(bytes, true);
  return attempt(() => {
    if (big.starts(0, [0xff, 0xd8])) {
      return jpeg(big);
    }
    if (big.starts(0, [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) {
      return png(big);
    }
    if (big.starts(0, 'GIF87a') || big.starts(0, 'GIF89a')) {
      return gif(little);
    }
    if (big.starts(0, 'BM')) {
      return bmp(little);
    }
    return webp(little);
  });
}
