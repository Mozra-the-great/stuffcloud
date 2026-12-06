import {
  decodePDFRawStream,
  ParseSpeeds,
  PDFArray,
  PDFBool,
  type PDFContext,
  PDFDict,
  PDFDocument,
  PDFHexString,
  PDFName,
  PDFNumber,
  PDFRawStream,
  PDFRef,
  PDFStream,
  PDFString,
  type PDFObject,
} from 'pdf-lib';
import { classify } from '../../pdf/engine.ts';
import { fitsInputLimit } from '../../pdf/limits.ts';
import { formatPdfDate } from './date.ts';
import {
  MAX_FIELD_CHARS,
  type DateText,
  type EditInput,
  type Fields,
  type InfoEntry,
  type ReadOutput,
  type Report,
  type StripInput,
  type WriteOutput,
  type XmpReport,
} from './types.ts';
import { buildXmp, readXmp } from './xmp.ts';

/**
 * The metadata work on top of pdf-lib (MIT), in a worker and in unit tests (ADR 0018). A file is
 * edited in place, not rebuilt: pages, bookmarks, forms and everything else stay as they are, only
 * the places that describe the document change.
 */

/** As the PDF page tools open files: no pauses between objects, and the file's own dates are not touched. */
const LOAD_OPTIONS = { parseSpeed: ParseSpeeds.Fastest, updateMetadata: false } as const;

/** The entries of the information dictionary that have a field, and their keys. */
const FIELD_KEYS = {
  title: 'Title',
  author: 'Author',
  subject: 'Subject',
  keywords: 'Keywords',
  creator: 'Creator',
  producer: 'Producer',
} as const satisfies Record<keyof Fields, string>;

const DATE_KEYS = ['CreationDate', 'ModDate'] as const;

/** The most other entries of the information dictionary the report lists, and the longest text of one. */
export const MAX_OTHER_ENTRIES = 100;
export const MAX_VALUE_CHARS = 1000;

/** Keys that only describe the document and are removed wherever they stand when the metadata is stripped. */
const STRIPPED_KEYS = ['Metadata', 'PieceInfo', 'LastModified'] as const;

function lookup<T extends PDFObject>(
  context: PDFContext,
  value: PDFObject | undefined,
  is: (candidate: PDFObject | undefined) => candidate is T,
): T | undefined {
  const found = context.lookup(value);
  return is(found) ? found : undefined;
}

const isDict = (value: PDFObject | undefined): value is PDFDict => value instanceof PDFDict;
const isStream = (value: PDFObject | undefined): value is PDFStream => value instanceof PDFStream;

function clip(text: string): string {
  const chars = Array.from(text);
  return chars.length > MAX_VALUE_CHARS ? `${chars.slice(0, MAX_VALUE_CHARS).join('')}…` : text;
}

/** The text of an entry of the information dictionary: strings decoded, names and numbers spelled, anything else empty. */
export function textOf(value: PDFObject | undefined): string {
  if (value instanceof PDFString || value instanceof PDFHexString) {
    return value.decodeText();
  }
  if (value instanceof PDFName) {
    return value.decodeText();
  }
  if (value instanceof PDFNumber) {
    return String(value.asNumber());
  }
  if (value instanceof PDFBool) {
    return value.asBoolean() ? 'true' : 'false';
  }
  return '';
}

function infoOf(document: PDFDocument): PDFDict | undefined {
  return lookup(document.context, document.context.trailerInfo.Info, isDict);
}

/** At most `MAX_FIELD_CHARS` code points: the page must never hand the worker a field it refuses (a longer existing value is cut). */
function limitField(text: string): string {
  return Array.from(text).slice(0, MAX_FIELD_CHARS).join('');
}

function readFields(info: PDFDict | undefined, context: PDFContext): Fields {
  const read = (key: string): string =>
    info === undefined ? '' : limitField(textOf(context.lookup(info.get(PDFName.of(key)))));
  return {
    title: read(FIELD_KEYS.title),
    author: read(FIELD_KEYS.author),
    subject: read(FIELD_KEYS.subject),
    keywords: read(FIELD_KEYS.keywords),
    creator: read(FIELD_KEYS.creator),
    producer: read(FIELD_KEYS.producer),
  };
}

function dateOf(info: PDFDict | undefined, context: PDFContext, key: string): string | undefined {
  const raw = info === undefined ? '' : textOf(context.lookup(info.get(PDFName.of(key))));
  return raw === '' ? undefined : raw;
}

function dateText(raw: string | undefined): DateText | undefined {
  return raw === undefined ? undefined : { raw, text: formatPdfDate(raw) };
}

function otherEntries(info: PDFDict | undefined, context: PDFContext): InfoEntry[] {
  if (info === undefined) {
    return [];
  }
  const known = new Set<string>([...Object.values(FIELD_KEYS), ...DATE_KEYS]);
  const entries: InfoEntry[] = [];
  for (const [name, value] of info.entries()) {
    const key = name.decodeText();
    if (!known.has(key) && entries.length < MAX_OTHER_ENTRIES) {
      entries.push({ key: clip(key), value: clip(textOf(context.lookup(value))) });
    }
  }
  return entries;
}

/** The XMP stream of the catalog and its bytes, when there is one that can be decoded. */
function xmpBytes(document: PDFDocument): Uint8Array | undefined {
  const stream = lookup(document.context, document.catalog.get(PDFName.of('Metadata')), isStream);
  if (stream === undefined) {
    return undefined;
  }
  try {
    return stream instanceof PDFRawStream
      ? decodePDFRawStream(stream).decode()
      : stream.getContents();
  } catch {
    return new Uint8Array();
  }
}

function xmpReport(document: PDFDocument): XmpReport | undefined {
  const bytes = xmpBytes(document);
  return bytes === undefined ? undefined : readXmp(bytes);
}

/**
 * The dictionaries of every object of the file, streams through their dictionary, and the
 * dictionaries written directly inside them (an annotation inside an `Annots` array has no number).
 */
function dictionaries(context: PDFContext): PDFDict[] {
  const found: PDFDict[] = [];
  const pending: PDFObject[] = context.enumerateIndirectObjects().map(([, object]) => object);
  while (pending.length > 0) {
    const next = pending.pop();
    if (next instanceof PDFStream) {
      pending.push(next.dict);
    } else if (next instanceof PDFDict) {
      found.push(next);
      for (const value of next.values()) {
        pending.push(value);
      }
    } else if (next instanceof PDFArray) {
      for (const item of next.asArray()) {
        pending.push(item);
      }
    }
  }
  return found;
}

function countPrivateData(document: PDFDocument): number {
  return dictionaries(document.context).filter((dict) => dict.has(PDFName.of('PieceInfo'))).length;
}

function hasSignature(document: PDFDocument): boolean {
  return dictionaries(document.context).some((dict) => dict.has(PDFName.of('ByteRange')));
}

async function loadDocument(file: Blob): Promise<PDFDocument> {
  return PDFDocument.load(new Uint8Array(await file.arrayBuffer()), LOAD_OPTIONS);
}

/** What the PDF `file` says about itself. */
export async function readMetadata(file: Blob): Promise<ReadOutput> {
  if (!fitsInputLimit(file.size)) {
    return { kind: 'read', ok: false, issue: 'too-large' };
  }
  try {
    const document = await loadDocument(file);
    const { context } = document;
    const info = infoOf(document);
    const xmp = xmpReport(document);
    const report: Report = {
      pageCount: document.getPageCount(),
      fields: readFields(info, context),
      created: dateText(dateOf(info, context, 'CreationDate')),
      modified: dateText(dateOf(info, context, 'ModDate')),
      other: otherEntries(info, context),
      ...(xmp === undefined ? { xmp: undefined } : { xmp }),
      privateData: countPrivateData(document),
      hasId: context.lookup(context.trailerInfo.ID) instanceof PDFArray,
      signed: hasSignature(document),
    };
    return { kind: 'read', ok: true, report };
  } catch (error: unknown) {
    return { kind: 'read', ok: false, issue: classify(error) };
  }
}

/** Sets or removes one entry of the information dictionary. */
function setEntry(info: PDFDict, key: string, value: string): void {
  if (value === '') {
    info.delete(PDFName.of(key));
  } else {
    info.set(PDFName.of(key), PDFHexString.fromText(value));
  }
}

function ensureInfo(document: PDFDocument): PDFDict {
  const existing = infoOf(document);
  if (existing !== undefined) {
    return existing;
  }
  const created = document.context.obj({});
  document.context.trailerInfo.Info = document.context.register(created);
  return created;
}

/**
 * Writes a copy of `input.file` with the fields of `input.fields` (an empty field is removed; the
 * other entries and the dates stay). A file that has an XMP packet gets a new one that says the
 * same as the information dictionary: viewers that prefer XMP would show the old text otherwise.
 */
export async function editMetadata(input: EditInput): Promise<WriteOutput> {
  if (!fitsInputLimit(input.file.size)) {
    return { kind: 'edit', ok: false, issue: 'too-large' };
  }
  try {
    const document = await loadDocument(input.file);
    const { context } = document;
    const info = ensureInfo(document);
    for (const name of Object.keys(FIELD_KEYS) as (keyof Fields)[]) {
      setEntry(info, FIELD_KEYS[name], input.fields[name]);
    }
    const previous = document.catalog.get(PDFName.of('Metadata'));
    if (previous !== undefined) {
      const packet = buildXmp({
        fields: readFields(info, context),
        created: dateOf(info, context, 'CreationDate'),
        modified: dateOf(info, context, 'ModDate'),
      });
      // pdf-lib writes a string as its UTF-16 code units cut to one byte each, so the bytes are made
      // here (XMP is UTF-8); `from` copies them into an array of the realm pdf-lib checks against.
      const stream = context.stream(Uint8Array.from(new TextEncoder().encode(packet)), {
        Type: 'Metadata',
        Subtype: 'XML',
      });
      document.catalog.set(PDFName.of('Metadata'), context.register(stream));
      if (previous instanceof PDFRef) {
        context.delete(previous);
      }
    }
    // Older versions of the file (incremental updates) are in the context too: what they hold
    // (a former author, an old XMP packet) must not stay behind as an object nothing points at.
    removeUnreachable(context);
    const bytes = await document.save();
    return { kind: 'edit', ok: true, bytes: new Uint8Array(bytes) };
  } catch (error: unknown) {
    return { kind: 'edit', ok: false, issue: classify(error) };
  }
}

/** `12 0` for the reference `12 0 R`. */
const keyOf = (ref: PDFRef): string =>
  `${String(ref.objectNumber)} ${String(ref.generationNumber)}`;

/**
 * Removes every object that the page tree, the catalog and the other roots of the file no longer
 * reach (what a stripped entry pointed at, and whatever older versions of a file left behind).
 * Returns how many objects went.
 */
export function removeUnreachable(context: PDFContext): number {
  const reached = new Set<string>();
  const pending: PDFObject[] = [
    context.trailerInfo.Root,
    context.trailerInfo.Encrypt,
    context.trailerInfo.Info,
  ].filter((root): root is PDFRef => root instanceof PDFRef);
  while (pending.length > 0) {
    const next = pending.pop();
    if (next instanceof PDFRef) {
      const key = keyOf(next);
      if (!reached.has(key)) {
        reached.add(key);
        pending.push(
          ...[context.lookup(next)].filter((found): found is PDFObject => found !== undefined),
        );
      }
    } else if (next instanceof PDFDict) {
      for (const value of next.values()) {
        pending.push(value);
      }
    } else if (next instanceof PDFArray) {
      for (const item of next.asArray()) {
        pending.push(item);
      }
    } else if (next instanceof PDFStream) {
      pending.push(next.dict);
    }
  }
  const gone = context
    .enumerateIndirectObjects()
    .map(([ref]) => ref)
    .filter((ref) => !reached.has(keyOf(ref)));
  for (const ref of gone) {
    context.delete(ref);
  }
  return gone.length;
}

/**
 * Writes a copy of `input.file` without the information dictionary, the XMP packets, the private
 * data of programs (`PieceInfo`), the last-modified entries and the file ID. The objects they were
 * in are removed from the file, not just unlinked.
 */
export async function stripMetadata(input: StripInput): Promise<WriteOutput> {
  if (!fitsInputLimit(input.file.size)) {
    return { kind: 'strip', ok: false, issue: 'too-large' };
  }
  try {
    const document = await loadDocument(input.file);
    const { context } = document;
    delete context.trailerInfo.Info;
    delete context.trailerInfo.ID;
    for (const dict of dictionaries(context)) {
      for (const key of STRIPPED_KEYS) {
        dict.delete(PDFName.of(key));
      }
    }
    removeUnreachable(context);
    const bytes = await document.save();
    return { kind: 'strip', ok: true, bytes: new Uint8Array(bytes) };
  } catch (error: unknown) {
    return { kind: 'strip', ok: false, issue: classify(error) };
  }
}
