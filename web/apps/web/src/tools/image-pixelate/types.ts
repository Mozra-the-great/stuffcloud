import type { ImageIssue } from '../../images/issues.ts';
import type { Raster } from '../../images/raster.ts';
import type { ImageFormat } from '../../images/sniff.ts';
import type { Dither, Scale } from './limits.ts';

/**
 * The messages between the pixel-art tool and its worker. Everything here must survive
 * `postMessage` (structured clone): plain data, `Blob`s and typed arrays.
 */

/** Why a picture cannot be used. Shown to the visitor as a sentence of the tool. */
export type PixelIssue = ImageIssue | 'output-too-large';

export interface PixelSettings {
  /** Cells across the picture (the grid is as many cells as this, or the picture's width if that is fewer). */
  readonly columns: number;
  /** The most colours in the result; 0 keeps every colour. */
  readonly colours: number;
  readonly dither: Dither;
  readonly scale: Scale;
}

export interface InspectInput {
  readonly kind: 'inspect';
  readonly file: Blob;
}

/** Makes the grid of cells for the page to draw. */
export interface RenderInput {
  readonly kind: 'render';
  readonly file: Blob;
  readonly settings: PixelSettings;
}

/** Makes the PNG the visitor saves. */
export interface SaveInput {
  readonly kind: 'save';
  readonly file: Blob;
  readonly settings: PixelSettings;
}

export type PixelJob = InspectInput | RenderInput | SaveInput;

export type InspectOutput =
  | {
      readonly kind: 'inspect';
      readonly ok: true;
      readonly format: ImageFormat;
      readonly width: number;
      readonly height: number;
    }
  | { readonly kind: 'inspect'; readonly ok: false; readonly issue: PixelIssue };

export type RenderOutput =
  | {
      readonly kind: 'render';
      readonly ok: true;
      /** One pixel for each cell. */
      readonly grid: Raster;
      /** How many different colours the opaque cells use. */
      readonly colours: number;
    }
  | { readonly kind: 'render'; readonly ok: false; readonly issue: PixelIssue };

export type SaveOutput =
  | {
      readonly kind: 'save';
      readonly ok: true;
      readonly blob: Blob;
      readonly width: number;
      readonly height: number;
      readonly colours: number;
    }
  | { readonly kind: 'save'; readonly ok: false; readonly issue: PixelIssue };

export type PixelResult = InspectOutput | RenderOutput | SaveOutput;
