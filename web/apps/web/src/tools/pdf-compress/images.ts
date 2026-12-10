import {
  decodePDFRawStream,
  PDFArray,
  type PDFContext,
  type PDFDict,
  PDFName,
  PDFNumber,
  PDFRawStream,
  PDFRef,
  type PDFObject,
} from 'pdf-lib';
import { fitsPixels } from '../../images/limits.ts';
import { isBool, isDict, isName, isNumber, isStream, lookupAs } from '../../pdf/graph.ts';
import type { Raster } from '../../images/raster.ts';

/**
 * Which pictures of a PDF the compressor takes on, and how it reads their pixels (ADR 0022). It
 * takes the two kinds that make up almost all the weight of a scanned or exported document: a
 * JPEG (`DCTDecode`) and raw 8-bit grey or RGB pixels in a Flate stream (with or without a
 * predictor), in a plain colour space, without a mask or a transfer function. Everything else
 * (black-and-white scans in CCITT or JBIG2, JPEG 2000, indexed colours, CMYK, stencils, 16 bits)
 * is left as it is, byte for byte.
 */

/** A picture the compressor can read. */
export interface Candidate {
  /** The object number of the picture, to put the new stream where the old one was. */
  readonly ref: PDFRef;
  readonly stream: PDFRawStream;
  readonly width: number;
  readonly height: number;
  /** `jpeg`: the stream is a JPEG file; `raw`: the stream holds `components` bytes a pixel after its Flate coding is undone. */
  readonly coding: 'jpeg' | 'raw';
  /** Samples a pixel: 1 (grey) or 3 (red, green, blue). */
  readonly components: 1 | 3;
}

/** Streams below this size are not worth a decode and an encode: the most they can give is a few KiB. */
export const MIN_STREAM_BYTES = 16 * 1024;

/** Pictures with a side below this many pixels (rules, bullets, gradients stripes) are left alone. */
export const MIN_SIDE = 32;

/** The filter names of a stream, in order; `undefined` for an entry that is no name (a stream without a filter has one such entry). */
function filtersOf(context: PDFContext, dict: PDFDict): (string | undefined)[] {
  const value = context.lookup(dict.get(PDFName.of('Filter')));
  const entries = value instanceof PDFArray ? value.asArray() : [value];
  return entries.map((entry) => lookupAs(context, entry, isName)?.decodeText());
}

/** The number of samples a pixel of a colour space has when the compressor can read it: 1 for grey, 3 for red-green-blue. */
function componentsOf(context: PDFContext, dict: PDFDict): 1 | 3 | undefined {
  const space = context.lookup(dict.get(PDFName.of('ColorSpace')));
  if (space instanceof PDFName) {
    const name = space.decodeText();
    return name === 'DeviceRGB' ? 3 : name === 'DeviceGray' ? 1 : undefined;
  }
  if (!(space instanceof PDFArray)) {
    return undefined;
  }
  const kind = lookupAs(context, space.get(0), isName)?.decodeText();
  if (kind === 'CalRGB') {
    return 3;
  }
  if (kind === 'CalGray') {
    return 1;
  }
  if (kind === 'ICCBased') {
    const profile = lookupAs(context, space.get(1), isStream);
    const count = lookupAs(context, profile?.dict.get(PDFName.of('N')), isNumber)?.asNumber();
    return count === 3 ? 3 : count === 1 ? 1 : undefined;
  }
  return undefined;
}

/** Whether the `Decode` array maps the samples straight (`[0 1]` per component), which is what a missing one means. */
function decodeIsDefault(context: PDFContext, dict: PDFDict, components: number): boolean {
  const entry = context.lookup(dict.get(PDFName.of('Decode')));
  if (entry === undefined) {
    return true;
  }
  if (!(entry instanceof PDFArray) || entry.size() !== components * 2) {
    return false;
  }
  return entry.asArray().every((item, at) => {
    const number = context.lookup(item);
    return number instanceof PDFNumber && number.asNumber() === at % 2;
  });
}

/**
 * The streams some other stream names as its `SMask` or its `Mask`: a soft mask must stay an 8-bit
 * `DeviceGray` stream (ISO 32000-1, 11.6.5.3) and an explicit mask a 1-bit stencil, so a new JPEG in
 * RGB would break them and, as lossy data, would put artefacts into the alpha.
 */
export function maskTargets(context: PDFContext): ReadonlySet<PDFRef> {
  const found = new Set<PDFRef>();
  for (const [, object] of context.enumerateIndirectObjects()) {
    if (object instanceof PDFRawStream) {
      for (const key of ['SMask', 'Mask']) {
        const target = object.dict.get(PDFName.of(key));
        if (target instanceof PDFRef) {
          found.add(target);
        }
      }
    }
  }
  return found;
}

/** Whether a soft mask of the picture has a `Matte` (its colours are premultiplied: a re-encode would break them). */
function hasMatte(context: PDFContext, dict: PDFDict): boolean {
  const mask = lookupAs(context, dict.get(PDFName.of('SMask')), isStream);
  return mask?.dict.has(PDFName.of('Matte')) === true;
}

function isWhole(value: number | undefined): value is number {
  return Number.isInteger(value);
}

/** The whole number an entry holds, `undefined` when it is missing, no number or not whole. */
function numberOf(context: PDFContext, dict: PDFDict, key: string): number | undefined {
  const value = lookupAs(context, dict.get(PDFName.of(key)), isNumber)?.asNumber();
  return isWhole(value) ? value : undefined;
}

/**
 * The picture, or `undefined` when the compressor leaves it alone: not an image, too small to
 * matter, of a kind it does not read, or with a part (stencil, mask, transfer function, matte)
 * that a new encoding would not carry over.
 */
export function candidateOf(
  context: PDFContext,
  ref: PDFRef,
  stream: PDFObject,
): Candidate | undefined {
  if (!(stream instanceof PDFRawStream)) {
    return undefined;
  }
  const { dict } = stream;
  if (lookupAs(context, dict.get(PDFName.of('Subtype')), isName) !== PDFName.of('Image')) {
    return undefined;
  }
  // A missing size is 0, which is below the smallest side.
  const width = numberOf(context, dict, 'Width') ?? 0;
  const height = numberOf(context, dict, 'Height') ?? 0;
  if (
    width < MIN_SIDE ||
    height < MIN_SIDE ||
    !fitsPixels(width, height) ||
    stream.getContentsSize() < MIN_STREAM_BYTES
  ) {
    return undefined;
  }
  const stencil = lookupAs(context, dict.get(PDFName.of('ImageMask')), isBool);
  if (stencil?.asBoolean() === true || dict.has(PDFName.of('Mask')) || hasMatte(context, dict)) {
    return undefined;
  }
  const depth = numberOf(context, dict, 'BitsPerComponent');
  const components = componentsOf(context, dict);
  if (depth !== 8 || components === undefined || !decodeIsDefault(context, dict, components)) {
    return undefined;
  }
  const filters = filtersOf(context, dict);
  const [only] = filters;
  if (filters.length !== 1) {
    return undefined;
  }
  if (only === 'DCTDecode') {
    // Parameters of a JPEG (`ColorTransform`) change how its samples are read: not handled.
    return dict.has(PDFName.of('DecodeParms'))
      ? undefined
      : { ref, stream, width, height, coding: 'jpeg', components };
  }
  return only === 'FlateDecode'
    ? { ref, stream, width, height, coding: 'raw', components }
    : undefined;
}

/** The `DecodeParms` of a Flate stream: a dictionary, or an array of one (the shape of a filter array with one filter). */
function parametersOf(context: PDFContext, dict: PDFDict): PDFDict | undefined {
  const entry = context.lookup(dict.get(PDFName.of('DecodeParms')));
  return lookupAs(context, entry instanceof PDFArray ? entry.get(0) : entry, isDict);
}

/** The Paeth predictor of PNG: the neighbour (left, above, upper left) closest to `left + above - upperLeft`. */
function paeth(left: number, above: number, upperLeft: number): number {
  const estimate = left + above - upperLeft;
  const toLeft = Math.abs(estimate - left);
  const toAbove = Math.abs(estimate - above);
  const toUpperLeft = Math.abs(estimate - upperLeft);
  // Stryker disable next-line EqualityOperator: `toLeft === toAbove` with different values means the upper left value is the estimate itself (distance 0), so `toLeft <= toUpperLeft` fails; with equal values the answer is the same either way.
  if (toLeft <= toAbove && toLeft <= toUpperLeft) {
    return left;
  }
  return toAbove <= toUpperLeft ? above : upperLeft;
}

/**
 * Undoes the predictor of a Flate stream (PDF 32000-1, 7.4.4.4) in `data`, which the caller no
 * longer needs: none, TIFF 2 (each sample is the difference to the one a pixel to the left) and the
 * PNG ones (10 to 15, a filter byte in front of every row). `undefined` for a predictor or a layout
 * that is not one of these, or a PNG stream of the wrong length (the caller checks the length of
 * the rest).
 */
function unpredict(
  parameters: PDFDict,
  context: PDFContext,
  data: Uint8Array,
  width: number,
  height: number,
  components: number,
): Uint8Array | undefined {
  const predictor = numberOf(context, parameters, 'Predictor') ?? 1;
  if (predictor === 1) {
    return data;
  }
  const columns = numberOf(context, parameters, 'Columns') ?? 1;
  const colors = numberOf(context, parameters, 'Colors') ?? 1;
  const depth = numberOf(context, parameters, 'BitsPerComponent') ?? 8;
  if (columns !== width || colors !== components || depth !== 8) {
    return undefined;
  }
  const row = width * components;
  if (predictor === 2) {
    // Stryker disable next-line EqualityOperator: a write past the end of a typed array is ignored.
    for (let at = 0; at < data.length; at += 1) {
      if (at % row >= components) {
        data[at] = ((data[at] ?? 0) + (data[at - components] ?? 0)) & 255;
      }
    }
    return data;
  }
  if (predictor < 10 || predictor > 15 || data.length !== (row + 1) * height) {
    return undefined;
  }
  const out = new Uint8Array(row * height);
  for (let y = 0; y < height; y += 1) {
    const kind = data[y * (row + 1)];
    // Stryker disable next-line EqualityOperator: at `x = row` the write goes to the first sample of the next row, which that row writes again, or past the end of the array, where it is ignored.
    for (let x = 0; x < row; x += 1) {
      const raw = data[y * (row + 1) + 1 + x] ?? 0;
      const left = x >= components ? (out[y * row + x - components] ?? 0) : 0;
      // In the first row the index is negative: no such element, so 0.
      const above = out[(y - 1) * row + x] ?? 0;
      const upperLeft = x >= components ? (out[(y - 1) * row + x - components] ?? 0) : 0;
      let predicted: number;
      if (kind === 0) {
        predicted = 0;
      } else if (kind === 1) {
        predicted = left;
      } else if (kind === 2) {
        predicted = above;
      } else if (kind === 3) {
        predicted = (left + above) >> 1;
      } else if (kind === 4) {
        predicted = paeth(left, above, upperLeft);
      } else {
        return undefined;
      }
      out[y * row + x] = (raw + predicted) & 255;
    }
  }
  return out;
}

/**
 * The pixels of a picture the stream stores as raw samples. `undefined` when what the stream holds
 * is not `width x height x components` bytes once the predictor is undone (a predictor of another
 * kind, a layout that differs from the picture's). A stream that does not inflate throws.
 */
export function rawRaster(candidate: Candidate, context: PDFContext): Raster | undefined {
  const { width, height, components } = candidate;
  const inflated = decodePDFRawStream(candidate.stream).decode();
  const parameters = parametersOf(context, candidate.stream.dict);
  const samples =
    parameters === undefined
      ? inflated
      : unpredict(parameters, context, inflated, width, height, components);
  if (samples?.length !== width * height * components) {
    return undefined;
  }
  const data = new Uint8ClampedArray(width * height * 4);
  // Stryker disable next-line EqualityOperator: a write past the end of a typed array is ignored.
  for (let pixel = 0; pixel < width * height; pixel += 1) {
    const from = pixel * components;
    const to = pixel * 4;
    const red = samples[from] ?? 0;
    data[to] = red;
    data[to + 1] = components === 3 ? (samples[from + 1] ?? 0) : red;
    data[to + 2] = components === 3 ? (samples[from + 2] ?? 0) : red;
    data[to + 3] = 255;
  }
  return { width, height, data };
}
