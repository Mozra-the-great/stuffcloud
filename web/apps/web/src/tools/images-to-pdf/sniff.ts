/**
 * What a file is, read from its first bytes and nothing else: the name and the type the browser
 * guessed are the visitor's claims, the bytes are the file. Only the header is read, never the
 * pixels, so the size of an image is known before anything is decoded (a decompression bomb is a
 * small file with a huge header).
 *
 * Every number is read through a `Reader`, which answers `undefined` for a read that does not fit
 * the bytes it has. A header that is cut off, or lies about its own length, therefore ends in
 * `undefined` (not an image) and never in an exception or a read past the end.
 */

export type ImageFormat = 'jpeg' | 'png' | 'webp' | 'gif' | 'bmp';

/** EXIF orientation: where the first row and column of the stored picture sit when it is shown. */
export type ExifOrientation = 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8;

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

class Reader {
  readonly #view: DataView;

  constructor(
    readonly bytes: Uint8Array,
    readonly little: boolean,
  ) {
    this.#view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  }

  get length(): number {
    return this.bytes.length;
  }

  u8(at: number): number | undefined {
    return at < this.length ? this.#view.getUint8(at) : undefined;
  }

  u16(at: number): number | undefined {
    return at + 2 <= this.length ? this.#view.getUint16(at, this.little) : undefined;
  }

  /** Three bytes, least significant first (the WebP size fields). */
  u24(at: number): number | undefined {
    const low = this.u16(at);
    const high = this.u8(at + 2);
    return low === undefined || high === undefined ? undefined : low | (high << 16);
  }

  u32(at: number): number | undefined {
    return at + 4 <= this.length ? this.#view.getUint32(at, this.little) : undefined;
  }

  i32(at: number): number | undefined {
    return at + 4 <= this.length ? this.#view.getInt32(at, this.little) : undefined;
  }

  /** Whether the bytes from `at` on are `text` (characters) or the given byte values. */
  starts(at: number, text: readonly number[] | string): boolean {
    const expected =
      typeof text === 'string' ? Array.from(text, (char) => char.charCodeAt(0)) : text;
    return expected.every((byte, n) => this.bytes[at + n] === byte);
  }
}

function info(
  format: ImageFormat,
  width: number | undefined,
  height: number | undefined,
  extra: { orientation?: ExifOrientation; channels?: number } = {},
): ImageInfo | undefined {
  if (width === undefined || height === undefined || width < 1 || height < 1) {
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

function plusOne(value: number | undefined): number | undefined {
  return value === undefined ? undefined : value + 1;
}

function low14(value: number | undefined): number | undefined {
  return value === undefined ? undefined : value & 0x3fff;
}

function png(r: Reader): ImageInfo | undefined {
  // Right after the signature: the IHDR chunk, 13 bytes long, with the size as two integers.
  if (!r.starts(12, 'IHDR') || r.u32(8) !== 13) {
    return undefined;
  }
  return info('png', r.u32(16), r.u32(20));
}

/** The corner of the first frame of a GIF, found after the colour table and the extension blocks; `undefined` when the data ends first. */
function firstFrame(r: Reader): { right: number; bottom: number } | undefined {
  const packed = r.u8(10);
  if (packed === undefined) {
    return undefined;
  }
  let at = 13 + (packed >= 0x80 ? 3 * 2 ** ((packed & 7) + 1) : 0);
  for (;;) {
    const block = r.u8(at);
    if (block === 0x2c) {
      const left = r.u16(at + 1);
      const top = r.u16(at + 3);
      const width = r.u16(at + 5);
      const height = r.u16(at + 7);
      return left === undefined || top === undefined || width === undefined || height === undefined
        ? undefined
        : { right: left + width, bottom: top + height };
    }
    if (block !== 0x21) {
      return undefined;
    }
    // An extension: a label, then data in sub-blocks that end with a block of length 0.
    at += 2;
    for (;;) {
      const size = r.u8(at);
      if (size === undefined) {
        return undefined;
      }
      at += 1 + size;
      if (size === 0) {
        break;
      }
    }
  }
}

/**
 * The size of a GIF: the logical screen, or the first frame when that reaches further (some decoders
 * grow the picture to the frame, so the larger of the two is what has to fit the memory guard).
 */
function gif(r: Reader): ImageInfo | undefined {
  const width = r.u16(6);
  const height = r.u16(8);
  if (width === undefined || height === undefined) {
    return undefined;
  }
  const frame = firstFrame(r);
  return info('gif', Math.max(width, frame?.right ?? 0), Math.max(height, frame?.bottom ?? 0));
}

function bmp(r: Reader): ImageInfo | undefined {
  const header = r.u32(14);
  if (header === 12) {
    // The old OS/2 header: unsigned 16-bit sizes.
    return info('bmp', r.u16(18), r.u16(20));
  }
  if (header === undefined || header < 40) {
    return undefined;
  }
  // A negative height means the rows are stored top-down; the size is its size.
  const height = r.i32(22);
  return info('bmp', r.i32(18), height === undefined ? undefined : Math.abs(height));
}

function webp(r: Reader): ImageInfo | undefined {
  if (!r.starts(8, 'WEBP')) {
    return undefined;
  }
  // The size sits at a different place in each of the three kinds.
  if (r.starts(12, 'VP8X')) {
    return info('webp', plusOne(r.u24(24)), plusOne(r.u24(27)));
  }
  if (r.starts(12, 'VP8L') && r.u8(20) === 0x2f) {
    const bits = r.u32(21);
    return bits === undefined
      ? undefined
      : info('webp', (bits & 0x3fff) + 1, ((bits >>> 14) & 0x3fff) + 1);
  }
  if (r.starts(12, 'VP8 ') && r.starts(23, [0x9d, 0x01, 0x2a])) {
    return info('webp', low14(r.u16(26)), low14(r.u16(28)));
  }
  return undefined;
}

/** Reads the orientation tag (0x0112) from the payload of an EXIF segment; 1 when it is not there or not sane. */
function exifOrientation(payload: Uint8Array): ExifOrientation {
  const head = new Reader(payload, false);
  if (!head.starts(0, 'Exif\0\0')) {
    return 1;
  }
  // The TIFF header follows: a byte order mark, 42, and where the first directory starts.
  const little = head.starts(6, 'II');
  if (!little && !head.starts(6, 'MM')) {
    return 1;
  }
  const tiff = new Reader(payload.subarray(6), little);
  const directory = tiff.u32(4);
  const count = directory === undefined ? undefined : tiff.u16(directory);
  if (tiff.u16(2) !== 42 || directory === undefined || count === undefined) {
    return 1;
  }
  for (let n = 0; n < count; n += 1) {
    const entry = directory + 2 + n * 12;
    const tag = tiff.u16(entry);
    if (tag === undefined) {
      return 1;
    }
    if (tag === 0x0112) {
      // Type 3 (a 16-bit integer), one value.
      const value = tiff.u16(entry + 8);
      const sane = tiff.u16(entry + 2) === 3 && tiff.u32(entry + 4) === 1;
      return sane && value !== undefined && value >= 1 && value <= 8
        ? (value as ExifOrientation)
        : 1;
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
    const marker = r.u8(at + 1);
    if (r.u8(at) !== 0xff || marker === undefined) {
      return undefined;
    }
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
    if (length === undefined || length < 2 || at + 2 + length > r.length) {
      return undefined;
    }
    if (marker === 0xe1 && orientation === 1) {
      orientation = exifOrientation(r.bytes.subarray(at + 4, at + 2 + length));
    }
    if (isOtherFrame(marker)) {
      return undefined;
    }
    if (isDecodableFrame(marker)) {
      const channels = r.u8(at + 9);
      // Only 8 bits per sample, and a frame header that holds height, width and the channel count.
      if (length < 8 || r.u8(at + 4) !== 8 || channels === undefined) {
        return undefined;
      }
      return info('jpeg', r.u16(at + 7), r.u16(at + 5), { orientation, channels });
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
  if (big.starts(0, 'RIFF')) {
    return webp(little);
  }
  return undefined;
}
