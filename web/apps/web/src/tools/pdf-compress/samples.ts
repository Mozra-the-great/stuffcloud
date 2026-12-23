import {
  decodePDFRawStream,
  PDFArray,
  type PDFContext,
  type PDFDict,
  PDFName,
  type PDFRawStream,
} from 'pdf-lib';
import type { Raster } from '../../images/raster.ts';
import { isDict, lookupAs } from '../../pdf/graph.ts';
import { numberOf, type Candidate } from './images.ts';

/**
 * The pixels of the pictures whose samples the PDF stores itself, in one Flate stream (ADR 0022):
 * 8-bit grey and RGB, the indexed pictures (a number of a colour a pixel, 2, 4 or 8 bits each) and
 * CMYK. What a file says about its pictures is not trusted: a stream may hold more than it says.
 */

/** A stream inflates to more than its picture can need (a decompression bomb, or a broken file). */
export class TooMuchDataError extends Error {
  constructor() {
    super('the stream holds more than the picture needs');
    this.name = 'TooMuchDataError';
  }
}

/** The part of pdf-lib's decoders that makes room for what they write. */
interface Growing {
  ensureBuffer: (size: number) => Uint8Array;
}

/**
 * What the stream holds once its Flate coding is undone, as long as that is about `limit` bytes:
 * the decoder is stopped when it asks for a buffer larger than that, so a few kilobytes that
 * inflate to gigabytes never do. (The buffer doubles as it grows, so a little more may get through;
 * the callers check the exact length.)
 */
export function inflate(stream: PDFRawStream, limit: number): Uint8Array {
  const decoder = decodePDFRawStream(stream);
  const growing = decoder as unknown as Growing;
  const grow = growing.ensureBuffer.bind(decoder);
  growing.ensureBuffer = (size) => {
    if (size > limit) {
      throw new TooMuchDataError();
    }
    return grow(size);
  };
  return decoder.decode();
}

/** The most a stream of colours may inflate to: 256 colours of three bytes, and room for what some programs write behind them. */
export const MAX_PALETTE_BYTES = 1024;

/** Bytes of one row of samples: a row ends with a whole byte. */
function rowBytes({ width, components, bits }: Candidate): number {
  return Math.ceil((width * components * bits) / 8);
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
 * longer needs: none, TIFF 2 (each sample is the difference to the one a pixel to the left; only for
 * samples of whole bytes) and the PNG ones (10 to 15, a filter byte in front of every row, which
 * work on bytes whatever the depth). `undefined` for a predictor or a layout that is not one of
 * these, or a PNG stream of the wrong length (the caller checks the length of the rest).
 */
function unpredict(
  parameters: PDFDict,
  context: PDFContext,
  data: Uint8Array,
  candidate: Candidate,
): Uint8Array | undefined {
  const { width, height, components, bits } = candidate;
  const predictor = numberOf(context, parameters, 'Predictor') ?? 1;
  if (predictor === 1) {
    return data;
  }
  const columns = numberOf(context, parameters, 'Columns') ?? 1;
  const colors = numberOf(context, parameters, 'Colors') ?? 1;
  const depth = numberOf(context, parameters, 'BitsPerComponent') ?? 8;
  if (columns !== width || colors !== components || depth !== bits) {
    return undefined;
  }
  const row = rowBytes(candidate);
  if (predictor === 2) {
    if (bits !== 8) {
      return undefined;
    }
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
 * The samples of a picture as the file stores them, rows of whole bytes. `undefined` when the stream does not
 * hold exactly the bytes the picture has once the predictor is undone (a predictor of another
 * kind, a layout that differs from the picture's). A stream that does not inflate throws.
 */
function samplesOf(candidate: Candidate, context: PDFContext): Uint8Array | undefined {
  const length = rowBytes(candidate) * candidate.height;
  // A PNG predictor puts one byte in front of every row.
  const inflated = inflate(candidate.stream, length + candidate.height);
  const parameters = parametersOf(context, candidate.stream.dict);
  const samples =
    parameters === undefined ? inflated : unpredict(parameters, context, inflated, candidate);
  return samples?.length === length ? samples : undefined;
}

/** `count` pixels made by `colour`, which gives the place of the red sample of a pixel in `from`. */
function paint(
  { width, height }: Pick<Candidate, 'width' | 'height'>,
  from: ArrayLike<number>,
  components: number,
  place: (pixel: number) => number,
): Raster {
  const data = new Uint8ClampedArray(width * height * 4);
  // In a grey picture the one sample is all three colours.
  const next = components === 1 ? 0 : 1;
  // Stryker disable next-line EqualityOperator: a write past the end of a typed array is ignored.
  for (let pixel = 0; pixel < width * height; pixel += 1) {
    const at = place(pixel);
    const to = pixel * 4;
    data[to] = from[at] ?? 0;
    data[to + 1] = from[at + next] ?? 0;
    data[to + 2] = from[at + 2 * next] ?? 0;
    data[to + 3] = 255;
  }
  return { width, height, data };
}

/** `components` interleaved bytes a pixel (1: grey, 3: red, green, blue) as a picture; `undefined` when there are not exactly as many as it needs. */
export function rasterOf(
  size: Pick<Candidate, 'width' | 'height'>,
  samples: ArrayLike<number>,
  components: number,
): Raster | undefined {
  return samples.length === size.width * size.height * components
    ? paint(size, samples, components, (pixel) => pixel * components)
    : undefined;
}

/** The pixels of a grey or RGB picture stored as raw samples; `undefined` when the stream does not hold them. */
export function rawRaster(candidate: Candidate, context: PDFContext): Raster | undefined {
  const samples = samplesOf(candidate, context);
  return samples && rasterOf(candidate, samples, candidate.components);
}

/**
 * The pixels of an indexed picture, each number replaced by its colour. `undefined` when the
 * samples or the colours are not all there, or a pixel has a number without a colour (readers do not agree on
 * what it shows).
 */
export function indexedRaster(candidate: Candidate, context: PDFContext): Raster | undefined {
  const { width, bits, palette } = candidate;
  const samples = samplesOf(candidate, context);
  if (samples === undefined || palette === undefined) {
    return undefined;
  }
  const { components, count, lookup } = palette;
  const colours = lookup instanceof Uint8Array ? lookup : inflate(lookup, MAX_PALETTE_BYTES);
  if (colours.length < count * components) {
    return undefined;
  }
  const row = rowBytes(candidate);
  const mask = 2 ** bits - 1;
  let highest = 0;
  const raster = paint(candidate, colours, components, (pixel) => {
    const x = pixel % width;
    const byte = samples[Math.floor(pixel / width) * row + ((x * bits) >> 3)] ?? 0;
    const index = (byte >> (8 - bits - ((x * bits) & 7))) & mask;
    highest = Math.max(highest, index);
    return index * components;
  });
  return highest < count ? raster : undefined;
}

/** A CMYK picture as two rasters the resampler can work on: cyan, magenta and yellow as the colours of one, black as the grey of the other. */
export interface Inks {
  readonly colours: Raster;
  readonly black: Raster;
}

/** The inks of a CMYK picture stored as raw samples; `undefined` when the stream does not hold them. */
export function readInks(candidate: Candidate, context: PDFContext): Inks | undefined {
  const samples = samplesOf(candidate, context);
  return (
    samples && {
      colours: paint(candidate, samples, 3, (pixel) => pixel * 4),
      black: paint(candidate, samples, 1, (pixel) => pixel * 4 + 3),
    }
  );
}

/** The four samples of every pixel in one row after the other, as a CMYK picture stores them. */
export function joinInks({ colours, black }: Inks): Uint8Array<ArrayBuffer> {
  // The colours fill three of the four bytes of a pixel, and the opacity between them is the place of the black.
  const joined = new Uint8Array(colours.data);
  // Stryker disable next-line EqualityOperator: a write past the end of a typed array is ignored.
  for (let at = 0; at < joined.length; at += 4) {
    joined[at + 3] = black.data[at] ?? 0;
  }
  return joined;
}
