/**
 * What a file is, read from its first bytes and nothing else: the name and the type the browser
 * guessed are the visitor's claims, the bytes are the file. Only the header is read, never the
 * pixels, so the size of an image is known before anything is decoded (a decompression bomb is a
 * small file with a huge header).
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

const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

function startsWith(bytes: Uint8Array, at: number, text: readonly number[] | string): boolean {
  const expected = typeof text === 'string' ? Array.from(text, (char) => char.charCodeAt(0)) : text;
  return (
    at + expected.length <= bytes.length && expected.every((byte, n) => bytes[at + n] === byte)
  );
}

function view(bytes: Uint8Array): DataView {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

function info(
  format: ImageFormat,
  width: number,
  height: number,
  extra: { orientation?: ExifOrientation; channels?: number } = {},
): ImageInfo | undefined {
  if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height) || width < 1 || height < 1) {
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

function png(bytes: Uint8Array): ImageInfo | undefined {
  // Signature, then the IHDR chunk: length 13, its name, width and height as big-endian integers.
  if (bytes.length < 24 || !startsWith(bytes, 12, 'IHDR')) {
    return undefined;
  }
  const data = view(bytes);
  if (data.getUint32(8) !== 13) {
    return undefined;
  }
  return info('png', data.getUint32(16), data.getUint32(20));
}

/** Where the first image of a GIF starts: after the header, the colour table and any extension blocks; `undefined` when the data ends first. */
function firstFrame(bytes: Uint8Array): { right: number; bottom: number } | undefined {
  const data = view(bytes);
  if (bytes.length < 13) {
    return undefined;
  }
  const packed = data.getUint8(10);
  let at = 13 + (packed >= 0x80 ? 3 * 2 ** ((packed & 7) + 1) : 0);
  while (at < bytes.length) {
    const block = data.getUint8(at);
    if (block === 0x2c) {
      if (at + 10 > bytes.length) {
        return undefined;
      }
      return {
        right: data.getUint16(at + 1, true) + data.getUint16(at + 5, true),
        bottom: data.getUint16(at + 3, true) + data.getUint16(at + 7, true),
      };
    }
    if (block !== 0x21) {
      return undefined;
    }
    // An extension: a label, then data in sub-blocks that end with a block of length 0.
    at += 2;
    while (at < bytes.length && data.getUint8(at) !== 0) {
      at += 1 + data.getUint8(at);
    }
    at += 1;
  }
  return undefined;
}

/**
 * The size of a GIF: the logical screen, or the first frame when that reaches further (some decoders
 * grow the picture to the frame, so the larger of the two is what has to fit the memory guard).
 */
function gif(bytes: Uint8Array): ImageInfo | undefined {
  if (bytes.length < 10) {
    return undefined;
  }
  const data = view(bytes);
  const frame = firstFrame(bytes);
  return info(
    'gif',
    Math.max(data.getUint16(6, true), frame?.right ?? 0),
    Math.max(data.getUint16(8, true), frame?.bottom ?? 0),
  );
}

function bmp(bytes: Uint8Array): ImageInfo | undefined {
  if (bytes.length < 26) {
    return undefined;
  }
  const data = view(bytes);
  const headerSize = data.getUint32(14, true);
  if (headerSize === 12) {
    // The old OS/2 header: unsigned 16-bit sizes.
    return info('bmp', data.getUint16(18, true), data.getUint16(20, true));
  }
  if (headerSize < 40) {
    return undefined;
  }
  // A negative height means the rows are stored top-down; the size is its size.
  return info('bmp', data.getInt32(18, true), Math.abs(data.getInt32(22, true)));
}

function webp(bytes: Uint8Array): ImageInfo | undefined {
  if (!startsWith(bytes, 8, 'WEBP')) {
    return undefined;
  }
  const data = view(bytes);
  // The size sits at a different place in each of the three kinds; every one needs its own length.
  if (startsWith(bytes, 12, 'VP8X') && bytes.length >= 30) {
    const width = (data.getUint16(24, true) | (data.getUint8(26) << 16)) + 1;
    const height = (data.getUint16(27, true) | (data.getUint8(29) << 16)) + 1;
    return info('webp', width, height);
  }
  if (startsWith(bytes, 12, 'VP8L') && bytes.length >= 25 && data.getUint8(20) === 0x2f) {
    const bits = data.getUint32(21, true);
    return info('webp', (bits & 0x3fff) + 1, ((bits >>> 14) & 0x3fff) + 1);
  }
  if (
    startsWith(bytes, 12, 'VP8 ') &&
    bytes.length >= 30 &&
    startsWith(bytes, 23, [0x9d, 0x01, 0x2a])
  ) {
    return info('webp', data.getUint16(26, true) & 0x3fff, data.getUint16(28, true) & 0x3fff);
  }
  return undefined;
}

/** Reads the orientation tag (0x0112) from an EXIF segment `bytes[start..end)`; 1 when it is not there or not sane. */
function exifOrientation(bytes: Uint8Array, start: number, end: number): ExifOrientation {
  const tiff = start + 6;
  if (end - tiff < 8 || !startsWith(bytes, start, 'Exif\0\0')) {
    return 1;
  }
  const data = view(bytes);
  const little = startsWith(bytes, tiff, 'II');
  if (!little && !startsWith(bytes, tiff, 'MM')) {
    return 1;
  }
  if (data.getUint16(tiff + 2, little) !== 42) {
    return 1;
  }
  const directory = tiff + data.getUint32(tiff + 4, little);
  if (directory + 2 > end) {
    return 1;
  }
  const count = data.getUint16(directory, little);
  for (let n = 0; n < count; n += 1) {
    const entry = directory + 2 + n * 12;
    if (entry + 12 > end) {
      return 1;
    }
    if (data.getUint16(entry, little) === 0x0112) {
      // Type 3 (a 16-bit integer), one value.
      const value = data.getUint16(entry + 8, little);
      const sane =
        data.getUint16(entry + 2, little) === 3 && data.getUint32(entry + 4, little) === 1;
      return sane && value >= 1 && value <= 8 ? (value as ExifOrientation) : 1;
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

function jpeg(bytes: Uint8Array): ImageInfo | undefined {
  const data = view(bytes);
  let orientation: ExifOrientation = 1;
  let at = 2;
  while (at + 4 <= bytes.length) {
    if (bytes[at] !== 0xff) {
      return undefined;
    }
    const marker = bytes[at + 1] ?? 0;
    if (marker === 0xff) {
      // Fill byte before a marker.
      at += 1;
      continue;
    }
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) {
      // Markers without a length.
      at += 2;
      continue;
    }
    const length = data.getUint16(at + 2);
    if (marker === 0xd9 || marker === 0xda || length < 2 || at + 2 + length > bytes.length) {
      // The end, the start of the scan before any frame, or a segment that runs past the file.
      return undefined;
    }
    if (marker === 0xe1 && orientation === 1) {
      orientation = exifOrientation(bytes, at + 4, at + 2 + length);
    }
    if (isOtherFrame(marker)) {
      return undefined;
    }
    if (isDecodableFrame(marker)) {
      if (length < 8 || data.getUint8(at + 4) !== 8) {
        // Only 8 bits per sample.
        return undefined;
      }
      return info('jpeg', data.getUint16(at + 7), data.getUint16(at + 5), {
        orientation,
        channels: data.getUint8(at + 9),
      });
    }
    at += 2 + length;
  }
  return undefined;
}

/**
 * The format and size of the image in `bytes` (the whole file, or at least its header: a JPEG with
 * a large profile or thumbnail needs a few hundred kilobytes), or `undefined` when it is not a
 * JPEG, PNG, WebP, GIF or BMP, is damaged, or is of a kind no viewer or browser reads.
 */
export function sniffImage(bytes: Uint8Array): ImageInfo | undefined {
  if (startsWith(bytes, 0, [0xff, 0xd8])) {
    return jpeg(bytes);
  }
  if (startsWith(bytes, 0, PNG_SIGNATURE)) {
    return png(bytes);
  }
  if (startsWith(bytes, 0, 'GIF87a') || startsWith(bytes, 0, 'GIF89a')) {
    return gif(bytes);
  }
  if (startsWith(bytes, 0, 'BM')) {
    return bmp(bytes);
  }
  if (startsWith(bytes, 0, 'RIFF')) {
    return webp(bytes);
  }
  return undefined;
}
