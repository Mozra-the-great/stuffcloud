import type { SelectionRatio, SelectionRect } from '@mozra-the-great/kern';
import type { OutputFormat } from '../../images/formats.ts';
import type { Raster } from '../../images/raster.ts';
import type { ImageFormat } from '../../images/sniff.ts';
import type { Orientation } from './geometry.ts';

/**
 * The messages between the image editor and its worker. Everything here must survive
 * `postMessage` (structured clone): plain data, `Blob`s and typed arrays.
 */

/** Why a picture cannot be used. Shown to the visitor as a sentence of the tool. */
export type EditIssue =
  /** Not a JPEG, PNG, WebP, GIF or BMP, damaged, or a kind of JPEG no browser reads. */
  | 'unsupported'
  /** A file over the size limit. */
  | 'too-large'
  /** More pixels than the memory guard allows. */
  | 'too-many-pixels'
  /** The result would have more pixels than the memory guard allows. */
  | 'output-too-large'
  | 'out-of-memory'
  /** The browser cannot save the chosen format. */
  | 'format-unsupported'
  /** The browser could not decode or save it. */
  | 'failed';

/** Which part of the picture is kept. */
export type CropSetting =
  | { readonly kind: 'none' }
  /** The largest rectangle of this ratio in the middle of each picture (what a batch can do). */
  | { readonly kind: 'ratio'; readonly ratio: SelectionRatio }
  /** A rectangle of the turned picture (one picture). */
  | { readonly kind: 'rect'; readonly rect: SelectionRect };

/** What size the result gets. */
export type ResizeSetting =
  | { readonly mode: 'none' }
  | { readonly mode: 'percent'; readonly percent: number }
  | {
      readonly mode: 'pixels';
      /** `null`: not given. */
      readonly width: number | null;
      readonly height: number | null;
      /** Keep the proportions: the pictures are scaled to fit the given sides. */
      readonly lock: boolean;
    };

export interface EditSettings {
  readonly orientation: Orientation;
  readonly crop: CropSetting;
  readonly resize: ResizeSetting;
  /** `same`: the format of the picture (a JPEG stays a JPEG; PNG, GIF and BMP give PNG). */
  readonly format: OutputFormat | 'same';
  /** 1 to 100; only the lossy formats use it. */
  readonly quality: number;
}

export interface InspectInput {
  readonly kind: 'inspect';
  readonly file: Blob;
}

/** A small copy of the picture for the page to show. */
export interface PreviewInput {
  readonly kind: 'preview';
  readonly file: Blob;
  /** The longest side of the copy, in pixels. */
  readonly maxSide: number;
}

export interface EditInput {
  readonly kind: 'edit';
  readonly file: Blob;
  readonly settings: EditSettings;
}

export type EditJob = InspectInput | PreviewInput | EditInput;

export type InspectOutput =
  | {
      readonly kind: 'inspect';
      readonly ok: true;
      readonly format: ImageFormat;
      /** Pixels as the picture is shown (a JPEG stored sideways is turned). */
      readonly width: number;
      readonly height: number;
    }
  | { readonly kind: 'inspect'; readonly ok: false; readonly issue: EditIssue };

export type PreviewOutput =
  | {
      readonly kind: 'preview';
      readonly ok: true;
      /** The picture as it is shown, made smaller to fit `maxSide`. */
      readonly raster: Raster;
      /** The size of the whole picture. */
      readonly width: number;
      readonly height: number;
    }
  | { readonly kind: 'preview'; readonly ok: false; readonly issue: EditIssue };

export type EditOutput =
  | {
      readonly kind: 'edit';
      readonly ok: true;
      readonly blob: Blob;
      readonly format: OutputFormat;
      readonly width: number;
      readonly height: number;
      /** The checksum the ZIP writer needs, computed where the bytes are. */
      readonly crc32: number;
    }
  | { readonly kind: 'edit'; readonly ok: false; readonly issue: EditIssue };

export type EditResult = InspectOutput | PreviewOutput | EditOutput;
