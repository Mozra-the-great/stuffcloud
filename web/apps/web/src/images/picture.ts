import { checkHeader, previewSize, shownSize } from './header.ts';
import { imageIssueOf, type ImageIssue } from './issues.ts';
import type { Raster } from './raster.ts';
import { resizeRaster } from './resample.ts';
import { sniffImage, type ImageFormat } from './sniff.ts';

/**
 * What a tool that works on one picture does first with a file: read the header (what it is, how
 * large), and decode it for real (ADR 0024). The browser's decoder comes in as a parameter, so the
 * jobs run in unit tests without a browser.
 */

export type InspectOutcome =
  | {
      readonly ok: true;
      readonly format: ImageFormat;
      /** Pixels as the picture is shown (a JPEG stored sideways is turned). */
      readonly width: number;
      readonly height: number;
    }
  | { readonly ok: false; readonly issue: ImageIssue };

/** Reads a file's header and says what the picture is, or why it cannot be used (JPEG, PNG, WebP, GIF, BMP). */
export async function inspectPicture(file: Blob): Promise<InspectOutcome> {
  try {
    const checked = await checkHeader(file, sniffImage);
    if (!checked.ok) {
      return { ok: false, issue: checked.issue };
    }
    return { ok: true, format: checked.info.format, ...shownSize(checked.info) };
  } catch (error: unknown) {
    return { ok: false, issue: imageIssueOf(error) };
  }
}

export type ReadOutcome =
  | { readonly ok: true; readonly raster: Raster }
  | { readonly ok: false; readonly issue: ImageIssue };

/**
 * Checks the header, then decodes the picture the way the browser shows it. A picture whose header
 * is fine but whose pixels are too many (a file can look smaller than it is) fails in `decode`.
 */
export async function readPicture(
  file: Blob,
  decode: (file: Blob) => Promise<Raster>,
): Promise<ReadOutcome> {
  try {
    const checked = await checkHeader(file, sniffImage);
    if (!checked.ok) {
      return { ok: false, issue: checked.issue };
    }
    return { ok: true, raster: await decode(file) };
  } catch (error: unknown) {
    return { ok: false, issue: imageIssueOf(error) };
  }
}

export type PreviewOutcome =
  | {
      readonly ok: true;
      /** The picture, made smaller to fit `maxSide`. */
      readonly raster: Raster;
      /** The size of the whole picture. */
      readonly width: number;
      readonly height: number;
    }
  | { readonly ok: false; readonly issue: ImageIssue };

/** A copy of the picture of at most `maxSide` pixels on its longer side, for the page to draw. */
export async function previewPicture(
  file: Blob,
  maxSide: number,
  decode: (file: Blob) => Promise<Raster>,
): Promise<PreviewOutcome> {
  const read = await readPicture(file, decode);
  if (!read.ok) {
    return read;
  }
  const { raster } = read;
  const small = previewSize(raster.width, raster.height, maxSide);
  return {
    ok: true,
    raster: resizeRaster(raster, small.width, small.height),
    width: raster.width,
    height: raster.height,
  };
}
