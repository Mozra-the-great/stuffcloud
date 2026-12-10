import type { ImageIssue } from '../../images/issues.ts';
import type { Raster } from '../../images/raster.ts';
import type { ImageFormat } from '../../images/sniff.ts';
import type { Edges } from './limits.ts';

/**
 * The messages between the background remover and its worker. Everything here must survive
 * `postMessage` (structured clone): plain data, `Blob`s and typed arrays.
 */

/** Why a picture cannot be cut out. Shown to the visitor as a sentence of the tool. */
export type CutIssue = ImageIssue | 'model-unavailable';

export interface CutSettings {
  readonly edges: Edges;
}

export interface InspectInput {
  readonly kind: 'inspect';
  readonly file: Blob;
}

/** A small copy of the picture for the page to draw. */
export interface PreviewInput {
  readonly kind: 'preview';
  readonly file: Blob;
  /** The longest side of the copy, in pixels. */
  readonly maxSide: number;
}

export interface CutInput {
  readonly kind: 'cut';
  readonly file: Blob;
  readonly settings: CutSettings;
}

export type CutJob = InspectInput | PreviewInput | CutInput;

export type InspectOutput =
  | {
      readonly kind: 'inspect';
      readonly ok: true;
      readonly format: ImageFormat;
      readonly width: number;
      readonly height: number;
    }
  | { readonly kind: 'inspect'; readonly ok: false; readonly issue: CutIssue };

export type PreviewOutput =
  | {
      readonly kind: 'preview';
      readonly ok: true;
      readonly raster: Raster;
      readonly width: number;
      readonly height: number;
    }
  | { readonly kind: 'preview'; readonly ok: false; readonly issue: CutIssue };

export type CutOutput =
  | {
      readonly kind: 'cut';
      readonly ok: true;
      /** The picture with the background transparent, as a PNG. */
      readonly blob: Blob;
      readonly width: number;
      readonly height: number;
      /** The same picture made smaller for the page to draw. */
      readonly preview: Raster;
    }
  | { readonly kind: 'cut'; readonly ok: false; readonly issue: CutIssue };

export type CutResult = InspectOutput | PreviewOutput | CutOutput;
