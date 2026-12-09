import type { PdfIssue } from '../../pdf/types.ts';
import type { OutputFormat } from '../../images/formats.ts';

/** The messages between the PDF to images tool and its worker (structured clone: plain data and `Blob`s). */

export type RenderIssue =
  | PdfIssue
  /** A page would be larger than the memory guard allows at this resolution. */
  | 'page-too-large'
  /** The browser cannot save the chosen format (it gave another one back). */
  | 'format-unsupported'
  /** The pictures together are over the memory guard. */
  | 'output-too-large';

export interface RenderInput {
  readonly file: Blob;
  /** Zero-based pages, ascending, each once. */
  readonly pages: readonly number[];
  /** Pixels per inch. */
  readonly dpi: number;
  readonly format: OutputFormat;
  /** 1 to 100; only formats with a quality setting use it. */
  readonly quality: number;
}

/** One finished picture. `crc32` is the checksum the ZIP writer needs, computed where the bytes are. */
export interface RenderedPage {
  /** Zero-based page number. */
  readonly page: number;
  readonly width: number;
  readonly height: number;
  readonly blob: Blob;
  readonly crc32: number;
}

export type RenderOutput =
  | { readonly ok: true; readonly images: readonly RenderedPage[] }
  | {
      readonly ok: false;
      readonly issue: RenderIssue;
      /** Zero-based page the problem is in, when it is one page. */
      readonly page?: number;
      /** For `page-too-large`: the highest resolution at which that page fits. */
      readonly maxDpi?: number;
    };
