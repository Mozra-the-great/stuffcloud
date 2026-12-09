import type { LayoutOptions } from './layout.ts';
import type { ImageFormat } from '../../images/sniff.ts';

/**
 * The messages between the Images to PDF tool and its worker. Everything here must survive
 * `postMessage` (structured clone): plain data, `Blob`s and typed arrays.
 */

/** Why an image cannot be used. Shown to the visitor as a sentence of the tool. */
export type ImageIssue =
  /** Not a JPEG, PNG, WebP, GIF or BMP, damaged, or a kind of JPEG no viewer reads. */
  | 'unsupported'
  /** The files together are over the memory guard. */
  | 'too-large'
  /** More pixels than the memory guard allows. */
  | 'too-many-pixels'
  | 'out-of-memory'
  /** The browser could not decode it. */
  | 'failed';

export interface InspectImageInput {
  readonly kind: 'inspect';
  readonly file: Blob;
}

export interface BuildPdfInput {
  readonly kind: 'build';
  /** The images, one page each, in this order. */
  readonly files: readonly Blob[];
  readonly options: LayoutOptions;
}

export type ImagesInput = InspectImageInput | BuildPdfInput;

export type InspectImageOutput =
  | {
      readonly kind: 'inspect';
      readonly ok: true;
      readonly format: ImageFormat;
      /** Pixels as the picture is shown (a JPEG stored sideways is turned). */
      readonly width: number;
      readonly height: number;
    }
  | { readonly kind: 'inspect'; readonly ok: false; readonly issue: ImageIssue };

export type BuildPdfOutput =
  | {
      readonly kind: 'build';
      readonly ok: true;
      readonly bytes: Uint8Array<ArrayBuffer>;
      readonly pageCount: number;
    }
  | {
      readonly kind: 'build';
      readonly ok: false;
      readonly issue: ImageIssue;
      /** Position of the image the problem is in, when it is one image. */
      readonly index?: number;
    };

export type ImagesOutput = InspectImageOutput | BuildPdfOutput;

/** A decoded picture: 8-bit RGB, and its opacity when it is not fully opaque. */
export interface DecodedImage {
  readonly width: number;
  readonly height: number;
  /** `width * height * 3` bytes, row by row. */
  readonly rgb: Uint8Array;
  /** `width * height` bytes; `undefined` when every pixel is opaque. */
  readonly alpha: Uint8Array | undefined;
}
