import type { OutputFormat } from './formats.ts';
import { stripJpegSegments } from './jpeg-segments.ts';
import { stripPngChunks } from './png-chunks.ts';
import { stripWebpChunks } from './webp-chunks.ts';

/**
 * The file of an encoder of the browser with everything removed that is not the picture: EXIF,
 * XMP, colour profiles, comments, time stamps, text and what a browser adds of its own (ADR 0020).
 * The browser's encoders are given pixels and nothing else, yet Chromium writes an sRGB profile
 * into JPEG and WebP files and Firefox a private chunk into PNG files, so every file the tool
 * saves goes through this. Throws when the file is not what its format says.
 */
export function stripMetadata(bytes: Uint8Array, format: OutputFormat): Uint8Array<ArrayBuffer> {
  switch (format) {
    case 'png':
      return stripPngChunks(bytes);
    case 'jpeg':
      return stripJpegSegments(bytes);
    case 'webp':
      return stripWebpChunks(bytes);
  }
}
