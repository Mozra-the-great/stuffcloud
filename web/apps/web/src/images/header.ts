import { fitsPixels, HEADER_BYTES, MAX_FILE_BYTES } from './limits.ts';
import type { ExifOrientation } from './sniff.ts';

/**
 * What every image tool does first with a file: read its header (never its pixels) and decide
 * whether the picture can be used. The format readers (`sniffImage`, `sniffAvif`) come in as a
 * parameter, so a tool decides which formats it takes.
 */

/** What a reader of headers finds out about a picture. */
export interface HeaderInfo {
  /** Pixels as stored in the file. */
  readonly width: number;
  readonly height: number;
  /** EXIF orientation 1 to 8; 5 to 8 show the picture on its side. */
  readonly orientation: ExifOrientation;
}

/** Why a file is refused before anything is decoded. */
export type HeaderIssue = 'unsupported' | 'too-large' | 'too-many-pixels';

export type HeaderCheck<Info> =
  | { readonly ok: true; readonly info: Info }
  | { readonly ok: false; readonly issue: HeaderIssue };

/** What a file's header says about a picture a tool can use, or why it cannot be used. */
export async function checkHeader<Info extends HeaderInfo>(
  file: Blob,
  sniff: (bytes: Uint8Array) => Info | undefined,
): Promise<HeaderCheck<Info>> {
  if (file.size > MAX_FILE_BYTES) {
    return { ok: false, issue: 'too-large' };
  }
  const info = sniff(new Uint8Array(await file.slice(0, HEADER_BYTES).arrayBuffer()));
  if (info === undefined) {
    return { ok: false, issue: 'unsupported' };
  }
  return fitsPixels(info.width, info.height)
    ? { ok: true, info }
    : { ok: false, issue: 'too-many-pixels' };
}

/** The size of a picture as it is shown: EXIF orientations 5 to 8 show it on its side. */
export function shownSize(info: HeaderInfo): { readonly width: number; readonly height: number } {
  return info.orientation >= 5
    ? { width: info.height, height: info.width }
    : { width: info.width, height: info.height };
}

/** The size of a picture that is made to fit `maxSide` pixels on its longer side (never larger than it is). */
export function previewSize(
  width: number,
  height: number,
  maxSide: number,
): { readonly width: number; readonly height: number } {
  const scale = Math.min(1, maxSide / Math.max(width, height));
  return {
    width: Math.max(1, Math.round(width * scale)),
    height: Math.max(1, Math.round(height * scale)),
  };
}
