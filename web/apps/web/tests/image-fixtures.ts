/**
 * Image headers for the tests, written byte by byte: small, deterministic, and exactly as wrong as a
 * test needs. They are headers only (the sniffer never reads pixels); the end-to-end specs make
 * real pictures in the browser.
 */

export function bytes(
  ...parts: readonly (number | readonly number[] | Uint8Array | string)[]
): Uint8Array<ArrayBuffer> {
  const out: number[] = [];
  for (const part of parts) {
    if (typeof part === 'number') {
      out.push(part);
    } else if (typeof part === 'string') {
      out.push(...Array.from(part, (char) => char.charCodeAt(0)));
    } else {
      out.push(...part);
    }
  }
  return new Uint8Array(out);
}

export function u16(value: number, little = false): number[] {
  return little ? [value & 0xff, value >>> 8] : [value >>> 8, value & 0xff];
}

export function u32(value: number, little = false): number[] {
  const big = [(value >>> 24) & 0xff, (value >>> 16) & 0xff, (value >>> 8) & 0xff, value & 0xff];
  return little ? big.toReversed() : big;
}

export interface ExifEntry {
  readonly tag: number;
  readonly type: number;
  readonly count: number;
  readonly value: number;
}

export interface ExifOptions {
  readonly little?: boolean;
  /** Replaces the `Exif\0\0` signature. */
  readonly signature?: string;
  /** Replaces the TIFF magic number 42. */
  readonly magic?: number;
  /** Replaces the byte order mark (`II` or `MM`). */
  readonly order?: string;
  /** Offset of the first directory, from the start of the TIFF header; 8 follows it directly. */
  readonly directory?: number;
  /** The directory says it has this many entries instead of `entries.length`. */
  readonly claimed?: number;
}

/** The payload of an APP1 segment: EXIF with the given directory entries (value is a 16-bit integer). */
export function exif(
  entries: readonly ExifEntry[],
  options: ExifOptions = {},
): Uint8Array<ArrayBuffer> {
  const little = options.little ?? true;
  const order = options.order ?? (little ? 'II' : 'MM');
  const body: number[] = [];
  for (const entry of entries) {
    body.push(
      ...u16(entry.tag, little),
      ...u16(entry.type, little),
      ...u32(entry.count, little),
      ...u16(entry.value, little),
      0,
      0,
    );
  }
  return bytes(
    options.signature ?? 'Exif\0\0',
    order,
    u16(options.magic ?? 42, little),
    u32(options.directory ?? 8, little),
    u16(options.claimed ?? entries.length, little),
    body,
    u32(0, little),
  );
}

/** An EXIF payload with just the orientation tag. */
export function orientationExif(value: number, little = true): Uint8Array<ArrayBuffer> {
  return exif([{ tag: 0x0112, type: 3, count: 1, value }], { little });
}

export function segment(marker: number, payload: Uint8Array): Uint8Array<ArrayBuffer> {
  return bytes(0xff, marker, u16(payload.length + 2), payload);
}

export interface JpegOptions {
  readonly width: number;
  readonly height: number;
  readonly channels?: number;
  readonly precision?: number;
  /** Start-of-frame marker byte (0xc0 baseline). */
  readonly frame?: number;
  /** Segments between SOI and the frame. */
  readonly before?: readonly Uint8Array[];
  /** Cuts the frame segment's declared length. */
  readonly frameLength?: number;
}

/** A JPEG up to and including its frame header, a scan header and the end marker. */
export function jpeg(options: JpegOptions): Uint8Array<ArrayBuffer> {
  const channels = options.channels ?? 3;
  const components = Array.from({ length: channels }, (_, n) => [n + 1, 0x11, 0]).flat();
  const frame = bytes(
    options.precision ?? 8,
    u16(options.height),
    u16(options.width),
    channels,
    components,
  );
  const frameBytes = bytes(
    0xff,
    options.frame ?? 0xc0,
    u16(options.frameLength ?? frame.length + 2),
    frame,
  );
  return bytes(
    0xff,
    0xd8,
    ...(options.before ?? []),
    frameBytes,
    segment(0xda, bytes(1, 1, 0, 0, 63, 0)),
    0xff,
    0xd9,
  );
}

/** A JPEG that carries the EXIF orientation `value`. */
export function jpegTurned(width: number, height: number, value: number): Uint8Array<ArrayBuffer> {
  return jpeg({ width, height, before: [segment(0xe1, orientationExif(value))] });
}

export function png(width: number, height: number): Uint8Array<ArrayBuffer> {
  return bytes(
    [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a],
    u32(13),
    'IHDR',
    u32(width),
    u32(height),
    [8, 6, 0, 0, 0],
    u32(0),
  );
}

export function gif(
  width: number,
  height: number,
  version: '87a' | '89a' = '89a',
): Uint8Array<ArrayBuffer> {
  return bytes('GIF', version, u16(width, true), u16(height, true), [0, 0, 0]);
}

export function bmp(
  width: number,
  height: number,
  kind: 'info' | 'os2' = 'info',
): Uint8Array<ArrayBuffer> {
  if (kind === 'os2') {
    return bytes(
      'BM',
      u32(26, true),
      u32(0),
      u32(26, true),
      u32(12, true),
      u16(width, true),
      u16(height, true),
      u16(1, true),
      u16(24, true),
    );
  }
  return bytes(
    'BM',
    u32(54, true),
    u32(0),
    u32(54, true),
    u32(40, true),
    u32(width, true),
    u32(height >= 0 ? height : 2 ** 32 + height, true),
    u16(1, true),
    u16(24, true),
    u32(0),
    new Uint8Array(20),
  );
}

export type WebpKind = 'lossy' | 'lossless' | 'extended';

export function webp(kind: WebpKind, width: number, height: number): Uint8Array<ArrayBuffer> {
  if (kind === 'extended') {
    const dims = [...u32(width - 1, true).slice(0, 3), ...u32(height - 1, true).slice(0, 3)];
    return bytes('RIFF', u32(30, true), 'WEBP', 'VP8X', u32(10, true), [0, 0, 0, 0], dims);
  }
  if (kind === 'lossless') {
    const packed = (width - 1) | ((height - 1) << 14);
    return bytes(
      'RIFF',
      u32(30, true),
      'WEBP',
      'VP8L',
      u32(5, true),
      0x2f,
      u32(packed >>> 0, true),
      new Uint8Array(4),
    );
  }
  return bytes(
    'RIFF',
    u32(30, true),
    'WEBP',
    'VP8 ',
    u32(10, true),
    [0, 0, 0],
    [0x9d, 0x01, 0x2a],
    u16(width, true),
    u16(height, true),
    new Uint8Array(2),
  );
}
