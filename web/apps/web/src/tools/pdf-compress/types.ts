import type { PdfIssue } from '../../pdf/types.ts';
import type { PresetId } from './presets.ts';

/**
 * The messages between the PDF compression tool and its worker (ADR 0022). Everything here must
 * survive `postMessage` (structured clone): plain data, `Blob`s and typed arrays.
 */

/** Opens the file and reports what in it can be made smaller. */
export interface InspectInput {
  readonly kind: 'inspect';
  readonly file: Blob;
}

/** Writes a smaller copy of the file. */
export interface CompressInput {
  readonly kind: 'compress';
  readonly file: Blob;
  readonly preset: PresetId;
}

export type CompressJob = InspectInput | CompressInput;

/** What the file holds, before anything is changed. */
export interface Survey {
  readonly pageCount: number;
  /** Pictures the compressor can read (JPEG and raw samples), and the bytes they take in the file. */
  readonly readable: number;
  readonly readableBytes: number;
  /** Pictures of any kind. */
  readonly pictures: number;
  /** The file holds a digital signature: a new file has none that is valid. */
  readonly signed: boolean;
}

/** What a compression did to the pictures of the file. */
export interface Report {
  readonly pageCount: number;
  /** Pictures of any kind in the file. */
  readonly pictures: number;
  /** Pictures that were saved anew, smaller. */
  readonly recompressed: number;
  /** Pictures that were read and kept: the new one was not smaller enough, or not good enough. */
  readonly kept: number;
  /** Pictures of a kind the compressor leaves alone. */
  readonly untouched: number;
  /** Bytes the pictures that were saved anew took before and after. */
  readonly picturesBefore: number;
  readonly picturesAfter: number;
  /** The lowest PSNR (dB) of a picture saved anew against the picture at the same size before; `Infinity` when none was saved. */
  readonly worstPsnr: number;
  readonly signed: boolean;
}

export type SurveyOutput =
  | { readonly kind: 'inspect'; readonly ok: true; readonly survey: Survey }
  | { readonly kind: 'inspect'; readonly ok: false; readonly issue: PdfIssue };

export type CompressOutput =
  | {
      readonly kind: 'compress';
      readonly ok: true;
      readonly bytes: Uint8Array<ArrayBuffer>;
      readonly report: Report;
    }
  | { readonly kind: 'compress'; readonly ok: false; readonly issue: PdfIssue };

export type CompressResult = SurveyOutput | CompressOutput;
