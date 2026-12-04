import {
  concatTransformationMatrix,
  drawObject,
  PDFDocument,
  popGraphicsState,
  pushGraphicsState,
  type PDFRef,
} from 'pdf-lib';
import { ownBuffer } from '../../pdf/engine.ts';
import { imageMatrix, isSideways, layoutImage } from './layout.ts';
import {
  fitsImageBytes,
  MAX_DECODED_PIXELS,
  MAX_DECODED_SIDE,
  ImageTooLargeError,
  MAX_EMBEDDED_BYTES,
  MAX_IMAGES,
  MAX_JPEG_PIXELS,
  MAX_TOTAL_DECODED_PIXELS,
} from './limits.ts';
import { sniffImage, type ExifOrientation, type ImageInfo } from './sniff.ts';
import { stripJpeg } from './strip.ts';
import type {
  BuildPdfInput,
  BuildPdfOutput,
  DecodedImage,
  ImageIssue,
  InspectImageOutput,
} from './types.ts';

/**
 * Images to PDF on top of pdf-lib (MIT). It runs in a worker (`worker.ts`) and in unit tests; the
 * only thing that needs a browser, decoding a picture, comes in through `BuildDeps`. A JPEG goes
 * into the file as it is, minus its metadata (no new loss, small); every other format is decoded by the browser and
 * stored as 8-bit RGB with an opacity mask. The turn an EXIF tag asks for is part of the page
 * (a matrix), so a photo is shown the right way up and its picture data is untouched.
 */

export interface BuildDeps {
  /** Decodes an image the way the browser shows it (EXIF turn applied); throws when it cannot. */
  decode: (file: Blob) => Promise<DecodedImage>;
}

/** The memory errors of the browsers: V8 ("Array buffer allocation failed"), SpiderMonkey ("allocation size overflow"). */
const MEMORY_ERROR = /alloc|memory|array length|buffer length/i;

function isMemoryError(error: unknown): boolean {
  return error instanceof RangeError && MEMORY_ERROR.test(error.message);
}

/** The memory guard for one image, from what its header says. */
function guardPixels(info: ImageInfo): ImageIssue | undefined {
  const pixels = info.width * info.height;
  if (passesThrough(info)) {
    return pixels > MAX_JPEG_PIXELS ? 'too-many-pixels' : undefined;
  }
  return pixels > MAX_DECODED_PIXELS || Math.max(info.width, info.height) > MAX_DECODED_SIDE
    ? 'too-many-pixels'
    : undefined;
}

/** A grey or colour JPEG is written into the PDF as it is; CMYK and everything else is decoded. */
function passesThrough(info: ImageInfo): boolean {
  return info.format === 'jpeg' && (info.channels === 1 || info.channels === 3);
}

/** What a header says about an image the tool can use, or why it cannot be used. */
export function checkImage(
  bytes: Uint8Array,
):
  | { readonly ok: true; readonly info: ImageInfo }
  | { readonly ok: false; readonly issue: ImageIssue } {
  const info = sniffImage(bytes);
  if (info === undefined) {
    return { ok: false, issue: 'unsupported' };
  }
  const issue = guardPixels(info);
  return issue === undefined ? { ok: true, info } : { ok: false, issue };
}

/** Reads a file's header and reports what the picture is, as it will be shown. */
export async function inspectImage(file: Blob): Promise<InspectImageOutput> {
  if (!fitsImageBytes(file.size)) {
    return { kind: 'inspect', ok: false, issue: 'too-large' };
  }
  try {
    const checked = checkImage(new Uint8Array(await file.arrayBuffer()));
    if (!checked.ok) {
      return { kind: 'inspect', ok: false, issue: checked.issue };
    }
    const { info } = checked;
    const sideways = isSideways(info.orientation);
    return {
      kind: 'inspect',
      ok: true,
      format: info.format,
      width: sideways ? info.height : info.width,
      height: sideways ? info.width : info.height,
    };
  } catch (error: unknown) {
    return { kind: 'inspect', ok: false, issue: isMemoryError(error) ? 'out-of-memory' : 'failed' };
  }
}

interface Embedded {
  readonly ref: PDFRef;
  /** What the picture adds to the file in memory. */
  readonly bytes: number;
  /** The picture as it is shown. */
  readonly width: number;
  readonly height: number;
  readonly orientation: ExifOrientation;
}

/** A JPEG goes in as it is, minus its metadata (location, camera, thumbnail, comments): see `stripJpeg`. */
function embedJpeg(document: PDFDocument, file: Uint8Array, info: ImageInfo): Embedded {
  const { context } = document;
  const picture = context.stream(stripJpeg(file), {
    Type: 'XObject',
    Subtype: 'Image',
    Width: info.width,
    Height: info.height,
    ColorSpace: info.channels === 1 ? 'DeviceGray' : 'DeviceRGB',
    BitsPerComponent: 8,
    Filter: 'DCTDecode',
  });
  const ref = context.register(picture);
  const sideways = isSideways(info.orientation);
  return {
    ref,
    bytes: picture.contents.length,
    width: sideways ? info.height : info.width,
    height: sideways ? info.width : info.height,
    orientation: info.orientation,
  };
}

function embedDecoded(document: PDFDocument, image: DecodedImage): Embedded {
  const { context } = document;
  const base = { Type: 'XObject', Subtype: 'Image', Width: image.width, Height: image.height };
  const opacity =
    image.alpha === undefined
      ? undefined
      : context.flateStream(image.alpha, {
          ...base,
          ColorSpace: 'DeviceGray',
          BitsPerComponent: 8,
        });
  const mask = opacity === undefined ? undefined : context.register(opacity);
  const colour = context.flateStream(image.rgb, {
    ...base,
    ColorSpace: 'DeviceRGB',
    BitsPerComponent: 8,
    ...(mask === undefined ? {} : { SMask: mask }),
  });
  return {
    ref: context.register(colour),
    bytes: colour.contents.length + (opacity?.contents.length ?? 0),
    width: image.width,
    height: image.height,
    orientation: 1,
  };
}

function issueOf(error: unknown): ImageIssue {
  if (error instanceof ImageFailure) {
    return error.issue;
  }
  if (error instanceof ImageTooLargeError) {
    return 'too-many-pixels';
  }
  return isMemoryError(error) ? 'out-of-memory' : 'failed';
}

/** An image the tool refuses, and why. */
class ImageFailure extends Error {
  constructor(readonly issue: ImageIssue) {
    super(issue);
    this.name = 'ImageFailure';
  }
}

/** What the images of a job have taken so far: the memory guard of the whole job. */
interface Totals {
  /** Pixels of the images that were decoded. */
  pixels: number;
  /** Bytes the images added to the file in memory. */
  bytes: number;
}

async function prepare(
  document: PDFDocument,
  file: Blob,
  deps: BuildDeps,
  totals: Totals,
): Promise<Embedded> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const checked = checkImage(bytes);
  if (!checked.ok) {
    throw new ImageFailure(checked.issue);
  }
  const { info } = checked;
  let embedded: Embedded;
  if (passesThrough(info)) {
    embedded = embedJpeg(document, bytes, info);
  } else {
    // Every decoded picture stays in memory as RGB until the file is written, so all of them count.
    totals.pixels += info.width * info.height;
    if (totals.pixels > MAX_TOTAL_DECODED_PIXELS) {
      throw new ImageFailure('too-many-pixels');
    }
    embedded = embedDecoded(document, await deps.decode(file));
  }
  totals.bytes += embedded.bytes;
  if (totals.bytes > MAX_EMBEDDED_BYTES) {
    throw new ImageFailure('too-large');
  }
  return embedded;
}

/**
 * Makes the PDF: one page per image, in order. Progress counts the images and the final write.
 * A problem with an image names it (`index`); a memory error ends the job with `out-of-memory`.
 */
export async function buildPdf(
  input: BuildPdfInput,
  deps: BuildDeps,
  progress: (completed: number, total: number) => void,
): Promise<BuildPdfOutput> {
  const total = input.files.length + 1;
  if (input.files.length === 0 || input.files.length > MAX_IMAGES) {
    return { kind: 'build', ok: false, issue: 'too-large' };
  }
  if (!fitsImageBytes(input.files.reduce((sum, file) => sum + file.size, 0))) {
    return { kind: 'build', ok: false, issue: 'too-large' };
  }
  // The image being worked on; `undefined` once all are in and the file is written.
  let current: number | undefined;
  const totals: Totals = { pixels: 0, bytes: 0 };
  try {
    const document = await PDFDocument.create({ updateMetadata: false });
    for (const [index, file] of input.files.entries()) {
      current = index;
      const embedded = await prepare(document, file, deps, totals);
      const placement = layoutImage(embedded.width, embedded.height, input.options);
      const page = document.addPage([placement.pageWidth, placement.pageHeight]);
      const name = page.node.newXObject('Image', embedded.ref);
      page.pushOperators(
        pushGraphicsState(),
        concatTransformationMatrix(...imageMatrix(placement, embedded.orientation)),
        drawObject(name),
        popGraphicsState(),
      );
      progress(index + 1, total);
    }
    current = undefined;
    const bytes = ownBuffer(await document.save());
    progress(total, total);
    return { kind: 'build', ok: true, bytes, pageCount: input.files.length };
  } catch (error: unknown) {
    const issue = issueOf(error);
    return current === undefined
      ? { kind: 'build', ok: false, issue }
      : { kind: 'build', ok: false, issue, index: current };
  }
}
