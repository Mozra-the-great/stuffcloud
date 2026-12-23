import { ParseSpeeds, PDFDict, PDFDocument, PDFName, PDFNumber, PDFRawStream } from 'pdf-lib';
import { resizeRaster } from '../../images/resample.ts';
import type { Raster } from '../../images/raster.ts';
import { classify } from '../../pdf/engine.ts';
import { hasSignature, keyOf, removeUnreachable } from '../../pdf/graph.ts';
import { fitsInputLimit, MAX_TOTAL_PAGES } from '../../pdf/limits.ts';
import type { PdfIssue } from '../../pdf/types.ts';
import type { PictureCodec } from './codec.ts';
import { encodeGreyJpeg } from './grey-jpeg.ts';
import { candidateOf, maskTargets, type Candidate } from './images.ts';
import { placedSizes, type PlacedSize } from './placements.ts';
import { PRESETS, SHRINK_MARGIN, type Preset, type PresetId } from './presets.ts';
import { psnr } from './quality.ts';
import { indexedRaster, joinInks, rasterOf, rawRaster, readInks } from './samples.ts';
import type { CompressOutput, Report, Survey, SurveyOutput } from './types.ts';

/**
 * The compression itself, on top of pdf-lib (MIT), in a worker and in unit tests (ADR 0022). It
 * does two things to a file: every picture it can read is shrunk to the resolution of the preset
 * and saved again as a JPEG (one in CMYK without loss, with its inks), when that is clearly smaller
 * and not visibly worse; and the file is
 * written anew with its objects packed into compressed object streams, without what nothing
 * reaches any more. Pages, text, fonts, links, forms and bookmarks are not touched.
 */

/** As the PDF tools open files: no pauses between objects, and the file's own dates are not touched. */
const LOAD_OPTIONS = { parseSpeed: ParseSpeeds.Fastest, updateMetadata: false } as const;

/** The side of the smallest picture a shrink makes (a picture drawn tiny is not shrunk to nothing). */
export const MIN_SHRUNK_SIDE = 16;

/** The entries of a picture's dictionary that describe its coding: the new stream has its own. */
const CODING_KEYS = [
  'Filter',
  'DecodeParms',
  'ColorSpace',
  'Width',
  'Height',
  'BitsPerComponent',
  'Length',
  'DL',
  'Decode',
  'F',
  'FFilter',
  'FDecodeParms',
  'SMaskInData',
] as const;

export interface Deps {
  readonly codec: PictureCodec;
}

/** The size in pixels a picture drawn `placed` points wide and high gets at the resolution of `preset`; its own size when it has not more than the margin allows. */
export function targetSize(
  width: number,
  height: number,
  placed: PlacedSize | undefined,
  preset: Preset,
): { readonly width: number; readonly height: number } {
  if (placed === undefined) {
    return { width, height };
  }
  const axis = (pixels: number, points: number): number => {
    const inches = points / 72;
    // A picture drawn with no size (a hidden one) is not shrunk by a division by zero.
    if (inches <= 0 || pixels / inches <= preset.dpi * SHRINK_MARGIN) {
      return pixels;
    }
    return Math.min(pixels, Math.max(MIN_SHRUNK_SIDE, Math.round(inches * preset.dpi)));
  };
  return { width: axis(width, placed.width), height: axis(height, placed.height) };
}

async function loadDocument(file: Blob): Promise<PDFDocument> {
  return PDFDocument.load(new Uint8Array(await file.arrayBuffer()), LOAD_OPTIONS);
}

/** Every picture of the document, and those of them the compressor can read. */
function pictures(document: PDFDocument): {
  readonly all: number;
  readonly candidates: readonly Candidate[];
} {
  const { context } = document;
  let all = 0;
  const candidates: Candidate[] = [];
  // A mask of another picture is a picture too (it counts), but it stays as it is.
  const masks = maskTargets(context);
  for (const [ref, object] of context.enumerateIndirectObjects()) {
    if (
      object instanceof PDFRawStream &&
      object.dict.get(PDFName.of('Subtype')) === PDFName.of('Image')
    ) {
      all += 1;
      const candidate = masks.has(ref) ? undefined : candidateOf(context, ref, object);
      if (candidate !== undefined) {
        candidates.push(candidate);
      }
    }
  }
  return { all, candidates };
}

/** Opens the file and says what is in it, or why it cannot be used. */
export async function surveyPdf(file: Blob): Promise<SurveyOutput> {
  if (!fitsInputLimit(file.size)) {
    return { kind: 'inspect', ok: false, issue: 'too-large' };
  }
  try {
    const document = await loadDocument(file);
    const pageCount = document.getPageCount();
    const issue = pageIssue(pageCount);
    if (issue !== undefined) {
      return { kind: 'inspect', ok: false, issue };
    }
    const { all, candidates } = pictures(document);
    const survey: Survey = {
      pageCount,
      pictures: all,
      readable: candidates.length,
      readableBytes: candidates.reduce((sum, item) => sum + item.stream.getContentsSize(), 0),
      signed: hasSignature(document.context),
    };
    return { kind: 'inspect', ok: true, survey };
  } catch (error: unknown) {
    return { kind: 'inspect', ok: false, issue: classify(error) };
  }
}

/** Why a document with `pageCount` pages cannot be used, if it cannot. */
export function pageIssue(pageCount: number): PdfIssue | undefined {
  if (pageCount === 0) {
    return 'empty';
  }
  return pageCount > MAX_TOTAL_PAGES ? 'too-large' : undefined;
}

/** What became of one picture; `undefined` for one that was left alone (it could not be read, or what was read is not what the file says). */
type Outcome =
  | {
      readonly kind: 'recompressed';
      readonly before: number;
      readonly after: number;
      readonly psnr: number;
    }
  | { readonly kind: 'kept' }
  | undefined;

/** A picture in its new coding. */
interface Saved {
  readonly bytes: Uint8Array;
  readonly filter: 'DCTDecode' | 'FlateDecode';
  readonly width: number;
  readonly height: number;
  readonly psnr: number;
}

/** The pixels of a picture that is saved as a JPEG, or `undefined` when they are not what the file says. */
async function readPixels(
  document: PDFDocument,
  candidate: Candidate,
  codec: PictureCodec,
): Promise<Raster | undefined> {
  const { stream, coding, components } = candidate;
  if (coding === 'jpeg') {
    return codec.decodeJpeg(Uint8Array.from(stream.getContents()));
  }
  if (coding === 'jpeg2000') {
    const samples = await codec.decodeJpeg2000(stream.getContents(), components);
    return rasterOf(candidate, samples, components);
  }
  return coding === 'indexed'
    ? indexedRaster(candidate, document.context)
    : rawRaster(candidate, document.context);
}

/** What a picture becomes at the size and quality of `preset`: `undefined` when it could not be read, and the reason `kept` when the new one is not good enough to use. */
type Attempt = Saved | 'kept' | undefined;

/** The picture shrunk and saved as a JPEG. */
async function saveAsJpeg(
  document: PDFDocument,
  candidate: Candidate,
  placed: PlacedSize | undefined,
  preset: Preset,
  codec: PictureCodec,
): Promise<Attempt> {
  const source = await readable(() => readPixels(document, candidate, codec));
  // What the stream says about its size must be what the pixels are.
  if (source?.width !== candidate.width || source.height !== candidate.height) {
    return undefined;
  }
  const { width, height } = targetSize(source.width, source.height, placed, preset);
  const shrunk = resizeRaster(source, width, height);
  // The browser writes three components only. What is written here is read back by the browser's decoder below, so a mistake in it would show.
  const bytes = candidate.grey
    ? encodeGreyJpeg(shrunk, preset.quality)
    : await codec.encodeJpeg(shrunk, preset.quality);
  if (!isSmaller(bytes, candidate, preset)) {
    return 'kept';
  }
  const quality = psnr(shrunk, await codec.decodeJpeg(bytes));
  return quality >= preset.minPsnr
    ? { bytes, filter: 'DCTDecode', width, height, psnr: quality }
    : 'kept';
}

/**
 * A CMYK picture shrunk with its inks as they are, and packed without loss: every reader and printer
 * makes the same colours of it as before. Turned into RGB it would be smaller, but no two programs
 * agree on the colours of the same inks.
 */
async function saveInks(
  document: PDFDocument,
  candidate: Candidate,
  placed: PlacedSize | undefined,
  preset: Preset,
): Promise<Attempt> {
  const { context } = document;
  const inks = await readable(() => readInks(candidate, context));
  if (inks === undefined) {
    return undefined;
  }
  const { width, height } = targetSize(candidate.width, candidate.height, placed, preset);
  const bytes = context
    .flateStream(
      joinInks({
        colours: resizeRaster(inks.colours, width, height),
        black: resizeRaster(inks.black, width, height),
      }),
    )
    .getContents();
  return isSmaller(bytes, candidate, preset)
    ? { bytes, filter: 'FlateDecode', width, height, psnr: Number.POSITIVE_INFINITY }
    : 'kept';
}

/** What `read` gives; `undefined` when it fails, unless the memory of the browser is used up. */
async function readable<T>(read: () => T | Promise<T>): Promise<T | undefined> {
  try {
    return await read();
  } catch (error: unknown) {
    if (isMemoryFailure(error)) {
      throw error;
    }
    return undefined;
  }
}

/** Whether the new stream is clearly smaller than the old one. */
function isSmaller(bytes: Uint8Array, { stream }: Candidate, preset: Preset): boolean {
  return bytes.length <= stream.getContentsSize() * preset.maxShare;
}

/**
 * Reads, shrinks and saves one picture; puts the new stream in the place of the old one when it is
 * clearly smaller and its PSNR against the shrunken original is at least `preset.minPsnr`.
 * A picture that cannot be decoded, or that is too large for its reader, stays as it is.
 */
async function shrinkPicture(
  document: PDFDocument,
  candidate: Candidate,
  placed: PlacedSize | undefined,
  preset: Preset,
  codec: PictureCodec,
): Promise<Outcome> {
  const { stream } = candidate;
  const saved =
    candidate.coding === 'cmyk'
      ? await saveInks(document, candidate, placed, preset)
      : await saveAsJpeg(document, candidate, placed, preset, codec);
  if (saved === undefined) {
    return undefined;
  }
  if (saved === 'kept') {
    return { kind: 'kept' };
  }
  const { context } = document;
  const dict = PDFDict.withContext(context);
  for (const [key, value] of stream.dict.entries()) {
    if (!(CODING_KEYS as readonly string[]).includes(key.decodeText())) {
      dict.set(key, value);
    }
  }
  dict.set(PDFName.of('Width'), PDFNumber.of(saved.width));
  dict.set(PDFName.of('Height'), PDFNumber.of(saved.height));
  dict.set(PDFName.of('ColorSpace'), candidate.space);
  dict.set(PDFName.of('BitsPerComponent'), PDFNumber.of(8));
  dict.set(PDFName.of('Filter'), PDFName.of(saved.filter));
  context.assign(candidate.ref, PDFRawStream.of(dict, saved.bytes));
  return {
    kind: 'recompressed',
    before: stream.getContentsSize(),
    after: saved.bytes.length,
    psnr: saved.psnr,
  };
}

/** Memory errors of the browsers: V8 ("Array buffer allocation failed", "Invalid array length"), SpiderMonkey ("allocation size overflow"). */
function isMemoryFailure(error: unknown): boolean {
  return error instanceof RangeError;
}

/** Writes the smaller copy of `file` for `presetId`, and what was done to its pictures. `progress` is told after every picture. */
export async function compressPdf(
  file: Blob,
  chosen: PresetId | Preset,
  deps: Deps,
  progress: (completed: number, total: number) => void,
): Promise<CompressOutput> {
  if (!fitsInputLimit(file.size)) {
    return { kind: 'compress', ok: false, issue: 'too-large' };
  }
  const preset = typeof chosen === 'string' ? PRESETS[chosen] : chosen;
  try {
    const document = await loadDocument(file);
    const pageCount = document.getPageCount();
    const issue = pageIssue(pageCount);
    if (issue !== undefined) {
      return { kind: 'compress', ok: false, issue };
    }
    const signed = hasSignature(document.context);
    // What the file keeps but nothing reaches (older versions, leftovers) goes before the pictures are counted.
    removeUnreachable(document.context);
    const sizes = placedSizes(document);
    const { all, candidates } = pictures(document);
    const total = candidates.length + 1;
    let recompressed = 0;
    let kept = 0;
    let picturesBefore = 0;
    let picturesAfter = 0;
    let worstPsnr = Number.POSITIVE_INFINITY;
    for (const [index, candidate] of candidates.entries()) {
      progress(index, total);
      const outcome = await shrinkPicture(
        document,
        candidate,
        sizes?.get(keyOf(candidate.ref)),
        preset,
        deps.codec,
      );
      if (outcome?.kind === 'recompressed') {
        recompressed += 1;
        picturesBefore += outcome.before;
        picturesAfter += outcome.after;
        worstPsnr = Math.min(worstPsnr, outcome.psnr);
      } else if (outcome?.kind === 'kept') {
        kept += 1;
      }
    }
    // What only the old coding of a replaced picture used (the table of colours of an indexed one) has no reader now.
    removeUnreachable(document.context);
    // The document has pages (checked above), so no page is added.
    // Stryker disable next-line ObjectLiteral: `useObjectStreams` is true by default in pdf-lib, and `objectsPerTick` only decides how often `save` yields to the event loop, so the bytes are the same without both.
    const saved = await document.save({
      useObjectStreams: true,
      objectsPerTick: Number.POSITIVE_INFINITY,
    });
    progress(total, total);
    const report: Report = {
      pageCount,
      pictures: all,
      recompressed,
      kept,
      untouched: all - recompressed - kept,
      picturesBefore,
      picturesAfter,
      worstPsnr,
      signed,
    };
    return { kind: 'compress', ok: true, bytes: new Uint8Array(saved), report };
  } catch (error: unknown) {
    return { kind: 'compress', ok: false, issue: classify(error) };
  }
}
