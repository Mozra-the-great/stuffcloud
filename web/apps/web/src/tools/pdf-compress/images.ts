import {
  PDFArray,
  type PDFContext,
  type PDFDict,
  PDFHexString,
  PDFName,
  PDFNumber,
  PDFRawStream,
  PDFRef,
  PDFString,
  type PDFObject,
} from 'pdf-lib';
import { fitsPixels } from '../../images/limits.ts';
import { sniffImage, startsWith } from '../../images/sniff.ts';
import { isBool, isName, isNumber, isStream, lookupAs } from '../../pdf/graph.ts';
import { inflate } from './inflate.ts';
import { GREYSCALE, readJpeg2000Header, SRGB } from './jpeg2000.ts';

/**
 * Which pictures of a PDF the compressor takes on (ADR 0022 and its addendum on issue #294): JPEG
 * (`DCTDecode`), JPEG 2000 (`JPXDecode`) and samples in a Flate stream (8-bit grey, RGB and CMYK, and
 * indexed ones of 2, 4 or 8 bits), in a colour space whose colours the new picture can keep, without
 * a mask or a transfer function. Everything else (black-and-white scans in CCITT or JBIG2 and every
 * other picture of one bit, CMYK in a JPEG, stencils, 16 bits) is left as it is, byte for byte.
 */

/** The colours of an indexed picture. */
export interface Palette {
  /** Bytes a colour: 1 (grey) or 3 (red, green, blue). */
  readonly components: 1 | 3;
  /** How many colours there are. */
  readonly count: number;
  /** Their bytes, or the Flate stream that holds them. */
  readonly lookup: Uint8Array | PDFRawStream;
}

/** A picture the compressor can read. */
export interface Candidate {
  /** The object number of the picture, to put the new stream where the old one was. */
  readonly ref: PDFRef;
  readonly stream: PDFRawStream;
  readonly width: number;
  readonly height: number;
  /**
   * `jpeg`, `jpeg2000`: the stream is a file of that kind; `raw`: it holds grey or RGB samples once its
   * Flate coding is undone, `cmyk`: the four inks, `indexed`: numbers of colours in `palette`.
   */
  readonly coding: 'jpeg' | 'jpeg2000' | 'raw' | 'indexed' | 'cmyk';
  /** Samples a pixel: 1 (grey, or the number of a colour), 3 (red, green, blue) or 4 (inks). */
  readonly components: 1 | 3 | 4;
  /** Bits a sample. */
  readonly bits: 2 | 4 | 8;
  /** The colour space of the new picture: the numbers its pixels hold mean in it what they meant before. */
  readonly space: PDFObject;
  /** Whether that space has one component, so that the new picture must have one too (a grey with a profile or a curve of its own). */
  readonly grey: boolean;
  /** Only for `indexed`. */
  readonly palette?: Palette;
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

/** Where the header of a profile names its kind of colours, in four letters, and what it says for one component and for three. */
const PROFILE_COLOURS = 16;
const PROFILE_GREY = 'GRAY';
const PROFILE_RGB = 'RGB ';

/** The most that is unpacked to see the first bytes of a profile: the first block of its Flate stream, which can be all of it. */
const MAX_PROFILE_BYTES = 4 * 1024 * 1024;

/** The first bytes of a profile, as many as its kind of colours needs; none when it cannot be read. */
function profileHeader(context: PDFContext, profile: PDFObject | undefined): Uint8Array {
  const nothing = new Uint8Array(0);
  const data = bytesOf(context, profile) ?? nothing;
  if (data instanceof Uint8Array) {
    return data;
  }
  try {
    return inflate(data, MAX_PROFILE_BYTES, PROFILE_COLOURS + PROFILE_RGB.length);
  } catch {
    return nothing;
  }
}

/**
 * How many components the profile of an `ICCBased` colour space has: one or three when its header says so too (when it
 * does not, or cannot be read, a reader has to guess what the picture looks like), or four.
 */
function profileComponents(context: PDFContext, space: PDFArray): 1 | 3 | 4 | undefined {
  const profile = lookupAs(context, space.get(1), isStream);
  const count = lookupAs(context, profile?.dict.get(PDFName.of('N')), isNumber)?.asNumber();
  if (count === 1 || count === 3) {
    const kind = count === 1 ? PROFILE_GREY : PROFILE_RGB;
    return startsWith(profileHeader(context, profile), PROFILE_COLOURS, kind) ? count : undefined;
  }
  return count === 4 ? 4 : undefined;
}

/** The kind of a colour space written as an array: its first entry. */
function familyOf(context: PDFContext, space: PDFArray): string | undefined {
  return lookupAs(context, space.get(0), isName)?.decodeText();
}

/** A colour space the compressor can read, and the samples a pixel has in it: 1 for grey, 3 for red-green-blue, 4 for inks. */
interface Space {
  readonly components: 1 | 3 | 4;
  /** The entry that names it, as the file has it: a reference stays one, and nothing of a profile is copied. */
  readonly space: PDFObject;
  /** Whether it is a colour space of the device: one without a profile or a curve of its own. */
  readonly device: boolean;
}

const DEVICE_SPACES: ReadonlyMap<string | undefined, 1 | 3 | 4> = new Map([
  ['DeviceGray', 1],
  ['DeviceRGB', 3],
  ['DeviceCMYK', 4],
]);

/** The spaces with a curve and primaries of their own instead of a profile. */
const CALIBRATED_SPACES: ReadonlyMap<string | undefined, 1 | 3> = new Map([
  ['CalGray', 1],
  ['CalRGB', 3],
]);

function spaceOf(context: PDFContext, space: PDFObject): Space | undefined {
  const found = context.lookup(space);
  if (found instanceof PDFName) {
    const components = DEVICE_SPACES.get(found.decodeText());
    return components && { components, space, device: true };
  }
  if (!(found instanceof PDFArray)) {
    return undefined;
  }
  const family = familyOf(context, found);
  const components =
    family === 'ICCBased' ? profileComponents(context, found) : CALIBRATED_SPACES.get(family);
  return components && { components, space, device: false };
}

/** How the samples of a picture become those of a JPEG with one component or with three. */
interface Base {
  readonly components: 1 | 3;
  readonly space: PDFObject;
  readonly grey: boolean;
}

const RGB: Base = { components: 3, space: PDFName.of('DeviceRGB'), grey: false };
/** Device grey: an equal part of device red, green and blue, which the encoder of the browser can write. */
const GREY: Base = { components: 1, space: RGB.space, grey: false };

/**
 * The colour space the new picture is given so that every colour stays what it was: the one it had,
 * with its profile, but for a device grey, which becomes device red, green and blue.
 */
function baseOf(found: Space | undefined): Base | undefined {
  if (found === undefined || found.components === 4) {
    return undefined;
  }
  const { components, space, device } = found;
  const grey = components === 1;
  return grey && device ? GREY : { components, space, grey };
}

/** The base and the colours of an `Indexed` colour space; `undefined` for one that is not whole, or whose colours are not grey or RGB. */
function indexedOf(
  context: PDFContext,
  space: PDFObject | undefined,
): { readonly base: Base; readonly palette: Palette } | undefined {
  if (!(space instanceof PDFArray) || familyOf(context, space) !== 'Indexed') {
    return undefined;
  }
  const base = baseOf(spaceOf(context, space.get(1)));
  const highest = lookupAs(context, space.get(2), isNumber)?.asNumber() ?? -1;
  const lookup = lookupOf(context, context.lookup(space.get(3)));
  if (
    base === undefined ||
    lookup === undefined ||
    !isWhole(highest) ||
    highest < 0 ||
    highest > 255
  ) {
    return undefined;
  }
  const { components } = base;
  return { base, palette: { components, count: highest + 1, lookup } };
}

/** The bytes of a table of colours: a string, or a stream that is not coded or in Flate only. */
function lookupOf(
  context: PDFContext,
  table: PDFObject | undefined,
): Uint8Array | PDFRawStream | undefined {
  return table instanceof PDFString || table instanceof PDFHexString
    ? table.asBytes()
    : bytesOf(context, table);
}

/** What a small stream holds: its bytes, or the stream itself when they are in Flate; `undefined` for any other coding. */
function bytesOf(
  context: PDFContext,
  stream: PDFObject | undefined,
): Uint8Array | PDFRawStream | undefined {
  if (!(stream instanceof PDFRawStream)) {
    return undefined;
  }
  if (!stream.dict.has(PDFName.of('Filter'))) {
    return stream.contents;
  }
  const filters = filtersOf(context, stream.dict);
  // A predictor for a table of colours or a profile is not worth reading.
  return filters.length === 1 &&
    filters[0] === 'FlateDecode' &&
    !stream.dict.has(PDFName.of('DecodeParms'))
    ? stream
    : undefined;
}

/** Whether the `Decode` array maps the samples straight (`[0 highest]` per component), which is what a missing one means. */
function decodeIsDefault(
  context: PDFContext,
  dict: PDFDict,
  components: number,
  highest = 1,
): boolean {
  const entry = context.lookup(dict.get(PDFName.of('Decode')));
  if (entry === undefined) {
    return true;
  }
  if (!(entry instanceof PDFArray) || entry.size() !== components * 2) {
    return false;
  }
  return entry.asArray().every((item, at) => {
    const number = context.lookup(item);
    return number instanceof PDFNumber && number.asNumber() === (at % 2) * highest;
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
export function numberOf(context: PDFContext, dict: PDFDict, key: string): number | undefined {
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
  const filters = filtersOf(context, dict);
  const [only] = filters;
  if (filters.length !== 1) {
    return undefined;
  }
  const picture = { ref, stream, width, height };
  if (only === 'JPXDecode') {
    return jpeg2000Of(context, picture);
  }
  const entry = dict.get(PDFName.of('ColorSpace'));
  const depth = numberOf(context, dict, 'BitsPerComponent');
  const indexed = indexedOf(context, context.lookup(entry));
  if (indexed !== undefined) {
    const bits = depth === 2 || depth === 4 || depth === 8 ? depth : undefined;
    return only === 'FlateDecode' &&
      bits !== undefined &&
      decodeIsDefault(context, dict, 1, 2 ** bits - 1)
      ? {
          ...picture,
          coding: 'indexed',
          components: 1,
          bits,
          space: indexed.base.space,
          grey: indexed.base.grey,
          palette: indexed.palette,
        }
      : undefined;
  }
  const found = entry && spaceOf(context, entry);
  if (depth !== 8 || found === undefined || !decodeIsDefault(context, dict, found.components)) {
    return undefined;
  }
  if (only === 'FlateDecode' && found.components === 4) {
    return { ...picture, coding: 'cmyk', components: 4, bits: 8, space: found.space, grey: false };
  }
  const base = baseOf(found);
  if (base === undefined) {
    return undefined;
  }
  if (only === 'FlateDecode') {
    return { ...picture, ...base, coding: 'raw', bits: 8 };
  }
  // Parameters of a JPEG (`ColorTransform`) change how its samples are read: not handled. Nor are
  // inks: the browser turns them into RGB in a way of its own. A JPEG that has another number of
  // components than the profile is not read in the profile's space by every reader, so it stays too.
  return only === 'DCTDecode' &&
    !dict.has(PDFName.of('DecodeParms')) &&
    (found.device || sniffImage(stream.contents)?.channels === base.components)
    ? { ...picture, ...base, coding: 'jpeg', bits: 8 }
    : undefined;
}

/**
 * A JPEG 2000 picture, when its header agrees with the PDF and its colours are known: from the PDF,
 * whose colour space counts before the one of the file, or from the file when the PDF has none. A file
 * that names another kind of colours than the PDF (or luminance and colour differences) is left alone.
 */
function jpeg2000Of(
  context: PDFContext,
  picture: Pick<Candidate, 'ref' | 'stream' | 'width' | 'height'>,
): Candidate | undefined {
  const { dict, contents } = picture.stream;
  const header = readJpeg2000Header(contents);
  if (
    header?.width !== picture.width ||
    header.height !== picture.height ||
    (numberOf(context, dict, 'SMaskInData') ?? 0) !== 0
  ) {
    return undefined;
  }
  const { colour, components } = header;
  const own = colour === SRGB ? RGB : colour === GREYSCALE ? GREY : undefined;
  const named = dict.get(PDFName.of('ColorSpace'));
  const base = named === undefined ? own : baseOf(spaceOf(context, named));
  if (
    base?.components !== components ||
    (own ?? base).components !== components ||
    (typeof colour === 'number' && own === undefined) ||
    !decodeIsDefault(context, dict, components)
  ) {
    return undefined;
  }
  return {
    ...picture,
    ...base,
    coding: 'jpeg2000',
    bits: 8,
  };
}
