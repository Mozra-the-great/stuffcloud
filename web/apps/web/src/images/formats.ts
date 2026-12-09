import type { ImageFormat } from './sniff.ts';

/** What the browser can save a picture as (`OffscreenCanvas.convertToBlob`). */
export type OutputFormat = 'png' | 'jpeg' | 'webp';

export const OUTPUT_FORMATS: readonly OutputFormat[] = ['png', 'jpeg', 'webp'];

interface FormatInfo {
  readonly mime: string;
  readonly extension: string;
  /** Whether the file size follows a quality setting. */
  readonly lossy: boolean;
  /** Whether the format can hold transparency (a JPEG cannot: the picture is flattened onto white). */
  readonly alpha: boolean;
}

export const FORMAT_INFO: Readonly<Record<OutputFormat, FormatInfo>> = {
  png: { mime: 'image/png', extension: 'png', lossy: false, alpha: true },
  jpeg: { mime: 'image/jpeg', extension: 'jpg', lossy: true, alpha: false },
  webp: { mime: 'image/webp', extension: 'webp', lossy: true, alpha: true },
};

export const DEFAULT_QUALITY = 90;

/**
 * The format a picture keeps when the visitor does not choose one: a JPEG stays a JPEG and a WebP a
 * WebP; PNG, GIF and BMP become PNG (a browser cannot save the other two, and PNG loses nothing).
 */
export function sameFormat(input: ImageFormat): OutputFormat {
  return input === 'jpeg' || input === 'webp' ? input : 'png';
}
