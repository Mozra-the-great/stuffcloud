import type { PdfIssue } from '../../pdf/types.ts';

/**
 * The messages between the PDF metadata tool and its worker (ADR 0018). Everything here must
 * survive `postMessage` (structured clone): plain data, `Blob`s and typed arrays.
 */

/** The six text entries of the document information dictionary a visitor can edit. */
export interface Fields {
  readonly title: string;
  readonly author: string;
  readonly subject: string;
  readonly keywords: string;
  /** The program that made the original document. */
  readonly creator: string;
  /** The program that wrote the PDF. */
  readonly producer: string;
}

export const FIELD_NAMES = [
  'title',
  'author',
  'subject',
  'keywords',
  'creator',
  'producer',
] as const;

export type FieldName = (typeof FIELD_NAMES)[number];

/** The longest text of one field the tool writes. */
export const MAX_FIELD_CHARS = 2000;

/** An entry of the information dictionary the tool has no field for (a custom key of the program that made the file). */
export interface InfoEntry {
  readonly key: string;
  readonly value: string;
}

/** A property found in the XMP packet, flattened to text. */
export interface XmpProperty {
  readonly name: string;
  readonly value: string;
}

export interface XmpReport {
  /** Size of the packet in bytes. */
  readonly bytes: number;
  /** The properties, as far as the packet could be read; empty when it could not. */
  readonly properties: readonly XmpProperty[];
  /** The packet is not XML the tool can read (or too large to read): only its size is known. */
  readonly unreadable: boolean;
  /** There were more properties than the list holds. */
  readonly truncated: boolean;
}

/** What a PDF carries about itself. */
export interface Report {
  readonly pageCount: number;
  readonly fields: Fields;
  /** The creation date as the file says it (`D:2024...`) and as people read it. */
  readonly created: DateText | undefined;
  readonly modified: DateText | undefined;
  /** Other entries of the information dictionary. */
  readonly other: readonly InfoEntry[];
  readonly xmp: XmpReport | undefined;
  /** How many places carry private data of the program that made the file (`PieceInfo`). */
  readonly privateData: number;
  /** The file has an ID (two strings that tell copies of a document apart). */
  readonly hasId: boolean;
  /** The file holds a digital signature: any change to it makes the signature invalid. */
  readonly signed: boolean;
}

export interface DateText {
  readonly raw: string;
  /** `2024-05-03 14:22:10 +02:00`, or the raw text when it is not a PDF date. */
  readonly text: string;
}

export interface ReadInput {
  readonly kind: 'read';
  readonly file: Blob;
}

/** Writes a copy with the given fields; an empty field is removed. The XMP packet, if any, is rewritten to match. */
export interface EditInput {
  readonly kind: 'edit';
  readonly file: Blob;
  readonly fields: Fields;
}

/** Writes a copy without the information dictionary, the XMP packet, the private data and the file ID. */
export interface StripInput {
  readonly kind: 'strip';
  readonly file: Blob;
}

export type MetadataInput = ReadInput | EditInput | StripInput;

export type ReadOutput =
  | { readonly kind: 'read'; readonly ok: true; readonly report: Report }
  | { readonly kind: 'read'; readonly ok: false; readonly issue: PdfIssue };

export type WriteOutput =
  | {
      readonly kind: 'edit' | 'strip';
      readonly ok: true;
      readonly bytes: Uint8Array<ArrayBuffer>;
    }
  | { readonly kind: 'edit' | 'strip'; readonly ok: false; readonly issue: PdfIssue };

export type MetadataOutput = ReadOutput | WriteOutput;
