import type { ImageIssue } from '../../images/issues.ts';
import type { Credits, KeepCredits } from '../../images/credits.ts';
import type { Raster } from '../../images/raster.ts';
import type { ConvertFormat, InputFormat } from './formats.ts';

/**
 * The messages between the converter and its worker. Everything here must survive `postMessage`
 * (structured clone): plain data, `Blob`s and typed arrays.
 */

/** Why a picture cannot be used or converted. Shown to the visitor as a sentence of the tool. */
export type ConvertIssue =
  | ImageIssue
  /** More pixels than the AVIF encoder takes (its memory is the limit). */
  | 'avif-too-large'
  /** More pixels than the PNG optimiser takes. */
  | 'optimise-too-large';

export interface ConvertSettings {
  /** `same`: the format of the picture (JPEG, WebP and AVIF stay; PNG, GIF and BMP give PNG). */
  readonly format: ConvertFormat | 'same';
  /** 1 to 100; only the lossy formats use it. */
  readonly quality: number;
  /** Rewrite a PNG with the optimiser (the same pixels, a smaller file, slower). */
  readonly optimisePng: boolean;
  /** The details of the original to write into the result (ADR 0029); nothing is the default. */
  readonly keep: KeepCredits;
}

export interface InspectInput {
  readonly kind: 'inspect';
  readonly file: Blob;
}

export interface ConvertInput {
  readonly kind: 'convert';
  readonly file: Blob;
  readonly settings: ConvertSettings;
  /** The longest side of the pictures to compare the result with the original on, or `null` for no comparison. */
  readonly compare: number | null;
}

export type ConvertJob = InspectInput | ConvertInput;

export type InspectOutput =
  | {
      readonly kind: 'inspect';
      readonly ok: true;
      readonly format: InputFormat;
      /** Pixels as the picture is shown (a JPEG stored sideways is turned). */
      readonly width: number;
      readonly height: number;
    }
  | { readonly kind: 'inspect'; readonly ok: false; readonly issue: ConvertIssue };

/** The original, the result and the difference between them, made to fit the page. */
export interface Comparison {
  /** What the encoder was given (a picture saved without transparency is laid on white first). */
  readonly original: Raster;
  /** What was saved, read back. */
  readonly result: Raster;
  /** Black where the two agree, lighter where they differ (`DIFFERENCE_GAIN` times stronger than the difference). */
  readonly difference: Raster;
  /** Peak signal-to-noise ratio in dB over the whole picture; `null` when the two are identical. */
  readonly psnr: number | null;
}

export type ConvertOutput =
  | {
      readonly kind: 'convert';
      readonly ok: true;
      readonly blob: Blob;
      readonly format: ConvertFormat;
      readonly width: number;
      readonly height: number;
      /** The checksum the ZIP writer needs, computed where the bytes are. */
      readonly crc32: number;
      /** What was kept of the original, as it stands in the file: empty unless the visitor asked for it and the original has it. */
      readonly kept: Credits;
      /** Only when asked for, and `undefined` when the result could not be read back. */
      readonly comparison?: Comparison | undefined;
    }
  | { readonly kind: 'convert'; readonly ok: false; readonly issue: ConvertIssue };

export type ConvertResult = InspectOutput | ConvertOutput;
