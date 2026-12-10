import { FORMAT_INFO, type OutputFormat } from '../../images/formats.ts';
import type { AnyImageInfo } from '../../images/avif.ts';

/** What the converter can save a picture as: what the browser saves, and AVIF (a WebAssembly encoder, ADR 0020). */
export type ConvertFormat = OutputFormat | 'avif';

export const CONVERT_FORMATS: readonly ConvertFormat[] = ['png', 'jpeg', 'webp', 'avif'];

/** What the converter reads: a header reader's answer names one of these. */
export type InputFormat = AnyImageInfo['format'];

interface ConvertFormatInfo {
  readonly mime: string;
  readonly extension: string;
  /** Whether the file size follows a quality setting. */
  readonly lossy: boolean;
  /** Whether the format can hold transparency (a JPEG cannot: the picture is flattened onto white). */
  readonly alpha: boolean;
}

export const CONVERT_FORMAT_INFO: Readonly<Record<ConvertFormat, ConvertFormatInfo>> = {
  ...FORMAT_INFO,
  avif: { mime: 'image/avif', extension: 'avif', lossy: true, alpha: true },
};

/** The quality JPEG, WebP and "same as the picture" start with. */
export const DEFAULT_QUALITY = 80;

/** The quality AVIF starts with: its scale is its own (60 is about what 80 is for JPEG and WebP, ADR 0020). */
export const DEFAULT_AVIF_QUALITY = 60;

/** The format a picture keeps when the visitor does not choose one: JPEG, WebP and AVIF stay; PNG, GIF and BMP give PNG. */
export function sameConvertFormat(input: InputFormat): ConvertFormat {
  return input === 'jpeg' || input === 'webp' || input === 'avif' ? input : 'png';
}

/** The quality a format starts with, when the visitor chooses it. */
export function defaultQualityFor(format: ConvertFormat | 'same'): number {
  return format === 'avif' ? DEFAULT_AVIF_QUALITY : DEFAULT_QUALITY;
}
