/**
 * Reads the header of a JPEG 2000 picture (ISO/IEC 15444-1, annexes A and I): its size, its samples
 * and what its file says about the colours, before anything is decoded (ADR 0022). Only the plain
 * case is described: 8 bits a sample, every component at full size, no palette and no opacity
 * channel. Everything else is `undefined` and stays as it is in the PDF.
 */

export interface Jpeg2000Header {
  readonly width: number;
  readonly height: number;
  readonly components: number;
  /** The colours the file names: a number of the standard (16: sRGB, 17: grey), `profile` for an ICC profile, `none` when it says nothing. */
  readonly colour: number | 'profile' | 'none';
}

/** The colour numbers of the standard that the compressor knows. */
export const SRGB = 16;
export const GREYSCALE = 17;

const SIGNATURE = [0, 0, 0, 12, 0x6a, 0x50, 0x20, 0x20, 0x0d, 0x0a, 0x87, 0x0a] as const;

/** Start of the codestream, and right behind it the marker of the size segment. */
const START = 0xff4fff51;

/** Bytes from the start of the codestream to the first component of the size segment. */
const SIZE_BYTES = 42;

interface Box {
  readonly type: string;
  readonly start: number;
  readonly end: number;
}

/** The boxes between `from` and `to`; `undefined` when one does not fit (or has a 64-bit length, which no picture of a PDF needs). */
function boxesOf(view: DataView, from: number, to: number): Box[] | undefined {
  // Stryker disable next-line ArrayDeclaration: a first entry that is no box has no `type`, and the callers only look for boxes by theirs, so none ever finds it.
  const boxes: Box[] = [];
  let at = from;
  while (at + 8 <= to) {
    const length = view.getUint32(at);
    // The last box may leave its length open.
    const end = length === 0 ? to : at + length;
    if (end < at + 8 || end > to) {
      return undefined;
    }
    const type = String.fromCharCode(...[4, 5, 6, 7].map((byte) => view.getUint8(at + byte)));
    boxes.push({ type, start: at + 8, end });
    at = end;
  }
  return boxes;
}

/** What the header box says about the colours; `undefined` for a palette, an opacity channel or a colour box that is not whole. */
function colourOf(view: DataView, header: Box): Jpeg2000Header['colour'] | undefined {
  const boxes = boxesOf(view, header.start, header.end);
  if (boxes?.every(({ type }) => !['pclr', 'cmap', 'cdef'].includes(type)) !== true) {
    return undefined;
  }
  const box = boxes.find(({ type }) => type === 'colr');
  if (box === undefined) {
    return 'none';
  }
  // Method (1: a number, 2: a profile), precedence, approximation, then the number or the profile.
  if (box.end - box.start < 7) {
    return undefined;
  }
  const method = view.getUint8(box.start);
  return method === 1 ? view.getUint32(box.start + 3) : method === 2 ? 'profile' : undefined;
}

/** The size segment of the codestream that starts at `at`. */
function sizeOf(view: DataView, at: number): Omit<Jpeg2000Header, 'colour'> | undefined {
  if (at + SIZE_BYTES > view.byteLength || view.getUint32(at) !== START) {
    return undefined;
  }
  const components = view.getUint16(at + 40);
  if (at + SIZE_BYTES + components * 3 > view.byteLength) {
    return undefined;
  }
  for (let index = 0; index < components; index += 1) {
    const entry = at + SIZE_BYTES + index * 3;
    // Depth less one (the highest bit is a sign), then the horizontal and vertical spacing of the samples.
    if (
      view.getUint8(entry) !== 7 ||
      view.getUint8(entry + 1) !== 1 ||
      view.getUint8(entry + 2) !== 1
    ) {
      return undefined;
    }
  }
  return {
    width: view.getUint32(at + 8) - view.getUint32(at + 16),
    height: view.getUint32(at + 12) - view.getUint32(at + 20),
    components,
  };
}

/** The header of the picture in `bytes` (a JP2 file or a bare codestream), or `undefined` when it is not a plain one. */
export function readJpeg2000Header(bytes: Uint8Array): Jpeg2000Header | undefined {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (!SIGNATURE.every((byte, at) => bytes[at] === byte)) {
    const size = sizeOf(view, 0);
    return size && { ...size, colour: 'none' };
  }
  const boxes = boxesOf(view, 0, bytes.length);
  const header = boxes?.find(({ type }) => type === 'jp2h');
  const stream = boxes?.find(({ type }) => type === 'jp2c');
  if (header === undefined || stream === undefined) {
    return undefined;
  }
  const colour = colourOf(view, header);
  const size = sizeOf(view, stream.start);
  return colour === undefined || size === undefined ? undefined : { ...size, colour };
}
