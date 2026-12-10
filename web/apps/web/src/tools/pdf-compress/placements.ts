import {
  decodePDFRawStream,
  PDFArray,
  type PDFContext,
  PDFDict,
  type PDFDocument,
  PDFName,
  PDFNumber,
  PDFRawStream,
  PDFRef,
  PDFStream,
  type PDFObject,
} from 'pdf-lib';
import { isArray, isDict, isName, keyOf, lookupAs } from '../../pdf/graph.ts';
import { IDENTITY, isMatrix, multiply, readContent, type Matrix } from './content.ts';

/**
 * How large on the page every picture of a document is drawn (ADR 0022). A picture of 3000 pixels
 * that is drawn 10 cm wide has 760 dpi; the compressor needs that number to know how far it may
 * shrink the picture. The pages and the forms they draw (a form is a stored piece of page that
 * draws pictures of its own) are read for `cm` and `Do`.
 *
 * A picture is only given a size when the file mentions it nowhere else than in the resources of
 * the pages and forms that were read: a picture that a pattern, an annotation, a mask or a font
 * also uses may be drawn larger there, and is left alone.
 */

/** What a reading of the pages may take on; a document beyond any of it is not analysed (its pictures keep their size). */
export interface ReadLimits {
  /** How deep forms may draw forms. */
  readonly depth: number;
  /** Bytes of page descriptions, decoded streams not counted twice. */
  readonly bytes: number;
  /** Places the document draws pictures at (a form drawn thousands of times with pictures in it adds up). */
  readonly placements: number;
}

export const READ_LIMITS: ReadLimits = {
  depth: 16,
  bytes: 256 * 1024 * 1024,
  placements: 500_000,
};

/** The size the unit square of a picture gets on the page, in points (1/72 inch), at its widest and tallest use. */
export interface PlacedSize {
  readonly width: number;
  readonly height: number;
}

/** A picture drawn with `matrix` in the coordinates of whatever drew it. */
interface Drawn {
  readonly key: string;
  readonly matrix: Matrix;
}

/** The page description of a stream or of an array of streams, decoded, one entry per stream. */
function contentStreams(context: PDFContext, contents: PDFObject | undefined): PDFStream[] {
  const found = context.lookup(contents);
  if (found instanceof PDFStream) {
    return [found];
  }
  if (found instanceof PDFArray) {
    return found
      .asArray()
      .map((entry) => context.lookup(entry))
      .filter((entry): entry is PDFStream => entry instanceof PDFStream);
  }
  return [];
}

/** The numbers of a `Matrix` entry, or the identity when it is missing or not six numbers. */
function matrixOf(context: PDFContext, value: PDFObject | undefined): Matrix {
  const array = lookupAs(context, value, isArray);
  if (array === undefined) {
    return IDENTITY;
  }
  const numbers = array
    .asArray()
    .map((entry) => context.lookup(entry))
    .map((entry) => (entry instanceof PDFNumber ? entry.asNumber() : Number.NaN));
  return isMatrix(numbers) && numbers.every(Number.isFinite) ? numbers : IDENTITY;
}

/** Reading stopped before the whole document was read: the sizes are not trustworthy. */
class Incomplete extends Error {}

class Scanner {
  /** The resource dictionaries that were read, to compare with what the file says elsewhere. */
  readonly resources = new Set<PDFDict>();
  /** What every form drew; a form being read has an empty entry, so one that draws itself adds nothing. */
  readonly #forms = new Map<string, readonly Drawn[]>();
  #bytes = 0;
  #placements = 0;

  readonly #context: PDFContext;
  readonly #limits: ReadLimits;

  constructor(context: PDFContext, limits: ReadLimits) {
    this.#context = context;
    this.#limits = limits;
  }

  /** The pictures a list of page descriptions draws, in the coordinates of its start. */
  read(
    streams: readonly PDFStream[],
    resources: PDFDict | undefined,
    depth: number,
  ): readonly Drawn[] {
    if (resources !== undefined) {
      this.resources.add(resources);
    }
    const xobjects =
      resources === undefined
        ? undefined
        : lookupAs(this.#context, resources.get(PDFName.of('XObject')), isDict);
    const drawn: Drawn[] = [];
    const stack: Matrix[] = [];
    let current: Matrix = IDENTITY;
    for (const stream of streams) {
      const bytes = this.#decode(stream);
      readContent(bytes, (event) => {
        if (event.kind === 'save') {
          stack.push(current);
        } else if (event.kind === 'restore') {
          current = stack.pop() ?? current;
        } else if (event.kind === 'concat') {
          current = multiply(event.matrix, current);
        } else if (xobjects !== undefined) {
          const entry = xobjects.get(PDFName.of(event.name));
          // Stryker disable next-line ConditionalExpression: a direct object is never a stream (streams are indirect), so `#draw` returns at its first check for it.
          if (entry instanceof PDFRef) {
            this.#draw(entry, current, depth, resources, drawn);
          }
        }
      });
    }
    return drawn;
  }

  #decode(stream: PDFStream): Uint8Array {
    // Stryker disable next-line ConditionalExpression,BlockStatement: a stream made in memory is no raw stream and its contents are not Flate data, so the decoder below throws for it and the catch gives the same answer.
    if (!(stream instanceof PDFRawStream)) {
      // Stryker disable next-line CallExpression: without the throw the decoder below gets the in-memory stream and throws a TypeError (it has no `contents`), which the catch turns into the same `Incomplete`.
      throw new Incomplete();
    }
    let decoded: Uint8Array;
    try {
      decoded = decodePDFRawStream(stream).decode();
    } catch {
      throw new Incomplete();
    }
    this.#bytes += decoded.length;
    if (this.#bytes > this.#limits.bytes) {
      throw new Incomplete();
    }
    return decoded;
  }

  #draw(
    ref: PDFRef,
    at: Matrix,
    depth: number,
    inherited: PDFDict | undefined,
    into: Drawn[],
  ): void {
    const object = this.#context.lookup(ref);
    if (!(object instanceof PDFStream)) {
      return;
    }
    const subtype = lookupAs(this.#context, object.dict.get(PDFName.of('Subtype')), isName);
    const key = keyOf(ref);
    if (subtype === PDFName.of('Image')) {
      this.#count(1);
      into.push({ key, matrix: at });
    } else if (subtype === PDFName.of('Form')) {
      for (const inner of this.#form(ref, object, depth + 1, inherited)) {
        this.#count(1);
        into.push({ key: inner.key, matrix: multiply(inner.matrix, at) });
      }
    }
  }

  /** The pictures of a form, in the coordinates the form is drawn in (its own `Matrix` applied). */
  #form(
    ref: PDFRef,
    stream: PDFStream,
    depth: number,
    inherited: PDFDict | undefined,
  ): readonly Drawn[] {
    const key = keyOf(ref);
    const known = this.#forms.get(key);
    if (known !== undefined) {
      return known;
    }
    if (depth > this.#limits.depth) {
      throw new Incomplete();
    }
    this.#forms.set(key, []);
    const own = lookupAs(this.#context, stream.dict.get(PDFName.of('Resources')), isDict);
    const inside = this.read([stream], own ?? inherited, depth);
    const matrix = matrixOf(this.#context, stream.dict.get(PDFName.of('Matrix')));
    const result = inside.map((drawn) => ({
      key: drawn.key,
      matrix: multiply(drawn.matrix, matrix),
    }));
    this.#forms.set(key, result);
    return result;
  }

  #count(places: number): void {
    this.#placements += places;
    if (this.#placements > this.#limits.placements) {
      throw new Incomplete();
    }
  }
}

/** How often each object is the target of a reference anywhere in the file. */
export function countReferences(context: PDFContext): Map<string, number> {
  const counts = new Map<string, number>();
  const pending: PDFObject[] = context.enumerateIndirectObjects().map(([, object]) => object);
  while (pending.length > 0) {
    const next = pending.pop();
    if (next instanceof PDFRef) {
      const key = keyOf(next);
      counts.set(key, (counts.get(key) ?? 0) + 1);
    } else if (next instanceof PDFStream) {
      pending.push(next.dict);
    } else if (next instanceof PDFDict) {
      for (const value of next.values()) {
        pending.push(value);
      }
    } else if (next instanceof PDFArray) {
      for (const item of next.asArray()) {
        pending.push(item);
      }
    }
  }
  return counts;
}

/** The references the `XObject` dictionaries of `resources` make, by target; a dictionary shared by several resources counts once. */
function xobjectReferences(
  context: PDFContext,
  resources: ReadonlySet<PDFDict>,
): Map<string, number> {
  const counts = new Map<string, number>();
  const dictionaries = new Set<PDFDict>();
  for (const entry of resources) {
    const xobjects = lookupAs(context, entry.get(PDFName.of('XObject')), isDict);
    if (xobjects !== undefined) {
      dictionaries.add(xobjects);
    }
  }
  for (const xobjects of dictionaries) {
    for (const value of xobjects.values()) {
      // Stryker disable next-line ConditionalExpression: a direct object gets the key `undefined undefined`, which no picture has.
      if (value instanceof PDFRef) {
        const key = keyOf(value);
        counts.set(key, (counts.get(key) ?? 0) + 1);
      }
    }
  }
  return counts;
}

/**
 * The size at which every picture is drawn on the pages of `document`, by the key of the picture's
 * object (`12 0`). A picture the document uses anywhere that was not read is not in the answer.
 * `undefined` when the page descriptions could not be read to the end (a stream that does not
 * decode, too many bytes, forms nested too deep).
 */
export function placedSizes(
  document: PDFDocument,
  limits: ReadLimits = READ_LIMITS,
): Map<string, PlacedSize> | undefined {
  const { context } = document;
  const scanner = new Scanner(context, limits);
  const drawn: Drawn[] = [];
  try {
    for (const page of document.getPages()) {
      const streams = contentStreams(context, page.node.get(PDFName.of('Contents')));
      drawn.push(...scanner.read(streams, page.node.Resources(), 0));
    }
  } catch (error: unknown) {
    if (error instanceof Incomplete) {
      return undefined;
    }
    throw error;
  }
  const mentioned = countReferences(context);
  const read = xobjectReferences(context, scanner.resources);
  const sizes = new Map<string, PlacedSize>();
  for (const { key, matrix } of drawn) {
    if (read.get(key) !== mentioned.get(key)) {
      continue;
    }
    const [a, b, c, d] = matrix;
    const width = Math.hypot(a, b);
    const height = Math.hypot(c, d);
    const before = sizes.get(key);
    sizes.set(key, {
      width: Math.max(width, before?.width ?? 0),
      height: Math.max(height, before?.height ?? 0),
    });
  }
  return sizes;
}
