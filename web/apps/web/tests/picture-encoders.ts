/**
 * Encoders for the picture kinds a PDF can hold and Node cannot write (issue #294): CCITT group 4,
 * JBIG2 and JPEG 2000. They make the test pictures of the PDF compressor, so no document or picture
 * of somebody else is needed. They are small on purpose: the decoders of pdf.js read what they
 * write (tests/picture-encoders.test.ts), and nothing of this is part of the app.
 */

/** A black-and-white picture, one byte a pixel: 1 is black. */
export interface Bilevel {
  readonly width: number;
  readonly height: number;
  readonly data: Uint8Array;
}

const at = (data: ArrayLike<number>, index: number): number => data[index] ?? 0;

// ---- bits ------------------------------------------------------------------------------------------

/** Writes bits, the highest first; with `stuffing` a byte after 0xFF carries only seven (JPEG 2000 packet headers). */
class BitWriter {
  readonly #bytes: number[] = [];
  readonly #stuffing: boolean;
  #current = 0;
  #free = 8;

  constructor(stuffing = false) {
    this.#stuffing = stuffing;
  }

  put(value: number, count: number): void {
    for (let bit = count - 1; bit >= 0; bit -= 1) {
      this.#free -= 1;
      this.#current |= ((value >>> bit) & 1) << this.#free;
      if (this.#free === 0) {
        this.#flushByte();
      }
    }
  }

  code(bits: string): void {
    this.put(Number.parseInt(bits, 2), bits.length);
  }

  finish(): number[] {
    if (this.#free < 8) {
      this.#flushByte();
    }
    if (this.#stuffing && this.#bytes.at(-1) === 0xff) {
      this.#bytes.push(0);
    }
    return this.#bytes;
  }

  #flushByte(): void {
    this.#bytes.push(this.#current);
    this.#free = this.#stuffing && this.#current === 0xff ? 7 : 8;
    this.#current = 0;
  }
}

// ---- CCITT group 4 (ITU-T T.6) ------------------------------------------------------------------------

const WHITE_ENDS =
  '00110101 000111 0111 1000 1011 1100 1110 1111 10011 10100 00111 01000 001000 000011 110100 110101 101010 101011 0100111 0001100 0001000 0010111 0000011 0000100 0101000 0101011 0010011 0100100 0011000 00000010 00000011 00011010 00011011 00010010 00010011 00010100 00010101 00010110 00010111 00101000 00101001 00101010 00101011 00101100 00101101 00000100 00000101 00001010 00001011 01010010 01010011 01010100 01010101 00100100 00100101 01011000 01011001 01011010 01011011 01001010 01001011 00110010 00110011 00110100'.split(
    ' ',
  );
const BLACK_ENDS =
  '0000110111 010 11 10 011 0011 0010 00011 000101 000100 0000100 0000101 0000111 00000100 00000111 000011000 0000010111 0000011000 0000001000 00001100111 00001101000 00001101100 00000110111 00000101000 00000010111 00000011000 000011001010 000011001011 000011001100 000011001101 000001101000 000001101001 000001101010 000001101011 000011010010 000011010011 000011010100 000011010101 000011010110 000011010111 000001101100 000001101101 000011011010 000011011011 000001010100 000001010101 000001010110 000001010111 000001100100 000001100101 000001010010 000001010011 000000100100 000000110111 000000111000 000000100111 000000101000 000001011000 000001011001 000000101011 000000101100 000001011010 000001100110 000001100111'.split(
    ' ',
  );
/** Make-up codes for 64, 128, ... 1728 pixels. */
const WHITE_MAKE_UPS =
  '11011 10010 010111 0110111 00110110 00110111 01100100 01100101 01101000 01100111 011001100 011001101 011010010 011010011 011010100 011010101 011010110 011010111 011011000 011011001 011011010 011011011 010011000 010011001 010011010 011000 010011011'.split(
    ' ',
  );
const BLACK_MAKE_UPS =
  '0000001111 000011001000 000011001001 000001011011 000000110011 000000110100 000000110101 0000001101100 0000001101101 0000001001010 0000001001011 0000001001100 0000001001101 0000001110010 0000001110011 0000001110100 0000001110101 0000001110110 0000001110111 0000001010010 0000001010011 0000001010100 0000001010101 0000001011010 0000001011011 0000001100100 0000001100101'.split(
    ' ',
  );
/** Make-up codes for 1792, 1856, ... 2560 pixels, the same for both colours. */
const LONG_MAKE_UPS =
  '00000001000 00000001100 00000001101 000000010010 000000010011 000000010100 000000010101 000000010110 000000010111 000000011100 000000011101 000000011110 000000011111'.split(
    ' ',
  );
/** The vertical modes: the change lies -3 ... 3 pixels from the one of the row above. */
const VERTICAL = ['0000010', '000010', '010', '1', '011', '000011', '0000011'];

function putRun(out: BitWriter, black: number, run: number): void {
  let rest = run;
  while (rest >= 2560) {
    out.code(LONG_MAKE_UPS[12] ?? '');
    rest -= 2560;
  }
  if (rest >= 1792) {
    out.code(LONG_MAKE_UPS[Math.floor(rest / 64) - 28] ?? '');
  } else if (rest >= 64) {
    out.code((black === 1 ? BLACK_MAKE_UPS : WHITE_MAKE_UPS)[Math.floor(rest / 64) - 1] ?? '');
  }
  out.code((black === 1 ? BLACK_ENDS : WHITE_ENDS)[rest % 64] ?? '');
}

/** The picture in CCITT group 4 coding (`/K -1`), black as 0 as a PDF expects it by default. */
export function encodeG4(picture: Bilevel): Uint8Array<ArrayBuffer> {
  const { width, height, data } = picture;
  const out = new BitWriter();
  let above = new Uint8Array(width);
  // The next place after `from` where `row` changes colour.
  const change = (row: Uint8Array, from: number, colour: number): number => {
    let x = from;
    while (x < width && at(row, x) === colour) {
      x += 1;
    }
    return x;
  };
  for (let y = 0; y < height; y += 1) {
    const row = Uint8Array.from(data.subarray(y * width, (y + 1) * width));
    let a0 = -1;
    let colour = 0;
    while (a0 < width) {
      const start = Math.max(a0, 0);
      const a1 = change(row, start, colour);
      // b1: the first change of the row above right of a0, to the colour opposite to the current one.
      let b1 = a0 + 1;
      while (
        b1 < width &&
        !(at(above, b1) !== colour && (b1 === 0 ? 0 : at(above, b1 - 1)) === colour)
      ) {
        b1 += 1;
      }
      const b2 = change(above, b1, 1 - colour);
      if (b2 < a1) {
        out.code('0001');
        a0 = b2;
      } else if (Math.abs(a1 - b1) <= 3) {
        out.code(VERTICAL[a1 - b1 + 3] ?? '');
        a0 = a1;
        colour = 1 - colour;
      } else {
        const a2 = change(row, a1, 1 - colour);
        out.code('001');
        putRun(out, colour, a1 - start);
        putRun(out, 1 - colour, a2 - a1);
        a0 = a2;
      }
    }
    above = row;
  }
  out.code('000000000001000000000001');
  return Uint8Array.from(out.finish());
}

// ---- the MQ arithmetic coder of JBIG2 and JPEG 2000 (ITU-T T.88 annex E) --------------------------------

/** Probability of the less likely symbol, next state after the more and the less likely one, and whether they swap. */
const STATES = (
  '5601,1,1,1 3401,2,6,0 1801,3,9,0 0ac1,4,12,0 0521,5,29,0 0221,38,33,0 5601,7,6,1 5401,8,14,0 4801,9,14,0 3801,10,14,0 ' +
  '3001,11,17,0 2401,12,18,0 1c01,13,20,0 1601,29,21,0 5601,15,14,1 5401,16,14,0 5101,17,15,0 4801,18,16,0 3801,19,17,0 ' +
  '3401,20,18,0 3001,21,19,0 2801,22,19,0 2401,23,20,0 2201,24,21,0 1c01,25,22,0 1801,26,23,0 1601,27,24,0 1401,28,25,0 ' +
  '1201,29,26,0 1101,30,27,0 0ac1,31,28,0 09c1,32,29,0 08a1,33,30,0 0521,34,31,0 0441,35,32,0 02a1,36,33,0 0221,37,34,0 ' +
  '0141,38,35,0 0111,39,36,0 0085,40,37,0 0049,41,38,0 0025,42,39,0 0015,43,40,0 0009,44,41,0 0005,45,42,0 0001,45,43,0 5601,46,46,0'
)
  .split(' ')
  .map((entry) => {
    const [estimate = '', more, less, swap] = entry.split(',');
    return {
      estimate: Number.parseInt(estimate, 16),
      more: Number(more),
      less: Number(less),
      swap: Number(swap),
    };
  });

class MqEncoder {
  readonly #out: number[] = [0];
  readonly #state: Uint8Array;
  readonly #likely: Uint8Array;
  #a = 0x8000;
  #c = 0;
  #ct = 12;

  constructor(contexts: number, start: Readonly<Record<number, number>> = {}) {
    this.#state = new Uint8Array(contexts);
    this.#likely = new Uint8Array(contexts);
    for (const [context, state] of Object.entries(start)) {
      this.#state[Number(context)] = state;
    }
  }

  encode(context: number, bit: number): void {
    const state = STATES[at(this.#state, context)];
    if (state === undefined) {
      throw new Error('no such state');
    }
    this.#a -= state.estimate;
    if (bit === at(this.#likely, context)) {
      if ((this.#a & 0x8000) !== 0) {
        this.#c += state.estimate;
        return;
      }
      if (this.#a < state.estimate) {
        this.#a = state.estimate;
      } else {
        this.#c += state.estimate;
      }
      this.#state[context] = state.more;
    } else {
      if (this.#a < state.estimate) {
        this.#c += state.estimate;
      } else {
        this.#a = state.estimate;
      }
      if (state.swap === 1) {
        this.#likely[context] = 1 - bit === 1 ? 0 : 1;
      }
      this.#state[context] = state.less;
    }
    do {
      this.#a <<= 1;
      this.#c *= 2;
      this.#ct -= 1;
      if (this.#ct === 0) {
        this.#byteOut();
      }
    } while ((this.#a & 0x8000) === 0);
  }

  finish(): number[] {
    const limit = this.#c + this.#a;
    this.#c = Math.floor(this.#c / 0x10000) * 0x10000 + 0xffff;
    if (this.#c >= limit) {
      this.#c -= 0x8000;
    }
    this.#c *= 2 ** this.#ct;
    this.#byteOut();
    this.#c *= 2 ** this.#ct;
    this.#byteOut();
    if (this.#out.at(-1) === 0xff) {
      this.#out.pop();
    }
    return this.#out.slice(1);
  }

  #byteOut(): void {
    const last = this.#out.length - 1;
    if (this.#out[last] !== 0xff && this.#c >= 0x8000000) {
      this.#out[last] = at(this.#out, last) + 1;
      this.#c -= 0x8000000;
    }
    const shift = this.#out[last] === 0xff ? 20 : 19;
    this.#out.push(Math.floor(this.#c / 2 ** shift) & 0xff);
    this.#c %= 2 ** shift;
    this.#ct = shift === 20 ? 7 : 8;
  }
}

// ---- JBIG2 (ITU-T T.88): one page with one generic region ---------------------------------------------------

const u32 = (value: number): number[] => [
  (value >>> 24) & 255,
  (value >>> 16) & 255,
  (value >>> 8) & 255,
  value & 255,
];
const u16 = (value: number): number[] => [(value >>> 8) & 255, value & 255];

/** The picture as the JBIG2 stream a PDF holds (segments without a file header). */
export function encodeJbig2(picture: Bilevel): Uint8Array<ArrayBuffer> {
  const { width, height, data } = picture;
  const pixel = (x: number, y: number): number =>
    x < 0 || y < 0 || x >= width ? 0 : at(data, y * width + x);
  const coder = new MqEncoder(65536);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      // Template 0 with the usual places of its four adaptive pixels.
      let context = pixel(x - 2, y - 2);
      for (const near of [-1, 0, 1]) {
        context = context * 2 + pixel(x + near, y - 2);
      }
      context = context * 2 + pixel(x + 2, y - 2);
      for (const near of [-3, -2, -1, 0, 1, 2, 3]) {
        context = context * 2 + pixel(x + near, y - 1);
      }
      for (const near of [-4, -3, -2, -1]) {
        context = context * 2 + pixel(x + near, y);
      }
      coder.encode(context, pixel(x, y));
    }
  }
  const segment = (number: number, type: number, body: readonly number[]): number[] => [
    ...u32(number),
    type,
    0,
    1,
    ...u32(body.length),
    ...body,
  ];
  const page = segment(0, 48, [...u32(width), ...u32(height), ...u32(0), ...u32(0), 0, 0, 0]);
  const region = [
    ...[width, height, 0, 0].flatMap(u32),
    0,
    0,
    // The adaptive pixels: (3,-1), (-3,-1), (2,-2), (-2,-2).
    ...[3, 255, 253, 255, 2, 254, 254, 254],
  ];
  const coded = [...coder.finish(), 0xff, 0xac];
  const head = [...u32(1), 38, 0, 1, ...u32(region.length + coded.length), ...region];
  return Uint8Array.from(page.concat(head, coded));
}

// ---- JPEG 2000 (ITU-T T.800): one tile, one layer, the reversible 5/3 wavelet -------------------------------

export interface Jpeg2000Options {
  /** 1 (grey), 3 (red, green, blue) or 4 samples a pixel, 8 bits each, interleaved. */
  readonly components: number;
  /** Bits of detail thrown away: 0 keeps every pixel; 1, 2, ... each make the file smaller and the picture coarser. */
  readonly loss?: number;
  /** Puts the codestream into a JP2 file whose colour box names this space (16: sRGB, 17: grey, 18: sYCC). */
  readonly colour?: number;
}

const LEVELS = 5;
const BLOCK = 64;
const GUARD_BITS = 2;

interface Band {
  readonly width: number;
  readonly height: number;
  readonly data: Int32Array;
  /** 0: LL, 1: HL (detail along the rows), 2: LH, 3: HH. */
  readonly kind: 0 | 1 | 2 | 3;
  /** Least significant bit planes that are not written. */
  readonly drop: number;
}

/** One step of the 5/3 wavelet on `length` values `stride` apart: the averages go to the front, the details behind them. */
function lift(data: Int32Array, start: number, stride: number, length: number): void {
  if (length === 1) {
    return;
  }
  const line = new Int32Array(length);
  for (let i = 0; i < length; i += 1) {
    line[i] = at(data, start + i * stride);
  }
  const value = (i: number): number =>
    at(line, i < 0 ? -i : i >= length ? 2 * (length - 1) - i : i);
  for (let i = 1; i < length; i += 2) {
    line[i] = at(line, i) - ((value(i - 1) + value(i + 1)) >> 1);
  }
  for (let i = 0; i < length; i += 2) {
    line[i] = at(line, i) + ((value(i - 1) + value(i + 1) + 2) >> 2);
  }
  const low = Math.ceil(length / 2);
  for (let i = 0; i < length; i += 1) {
    data[start + (i % 2 === 0 ? i / 2 : low + (i - 1) / 2) * stride] = at(line, i);
  }
}

/** The bands of one component, by resolution: the first list has the smallest picture, the others three bands of detail. */
function bandsOf(data: Int32Array, width: number, height: number, loss: number): Band[][] {
  const resolutions: Band[][] = [];
  const cut = (
    x: number,
    y: number,
    w: number,
    h: number,
    kind: Band['kind'],
    drop: number,
  ): Band => {
    const band = new Int32Array(w * h);
    for (let row = 0; row < h; row += 1) {
      band.set(data.subarray((y + row) * width + x, (y + row) * width + x + w), row * w);
    }
    return { width: w, height: h, data: band, kind, drop: Math.max(0, drop) };
  };
  let w = width;
  let h = height;
  for (let level = 0; level < LEVELS; level += 1) {
    for (let x = 0; x < w; x += 1) {
      lift(data, x, width, h);
    }
    for (let y = 0; y < h; y += 1) {
      lift(data, y * width, 1, w);
    }
    const lowW = Math.ceil(w / 2);
    const lowH = Math.ceil(h / 2);
    // Detail of the finest level is worth the least: it loses the most bits.
    const drop = loss === 0 ? 0 : loss - level;
    resolutions.unshift([
      cut(lowW, 0, w - lowW, lowH, 1, drop),
      cut(0, lowH, lowW, h - lowH, 2, drop),
      cut(lowW, lowH, w - lowW, h - lowH, 3, loss === 0 ? 0 : drop + 1),
    ]);
    w = lowW;
    h = lowH;
  }
  resolutions.unshift([cut(0, 0, w, h, 0, 0)]);
  return resolutions;
}

interface Block {
  readonly planes: number;
  readonly passes: number;
  readonly bytes: readonly number[];
}

const RUN_LENGTH = 17;
const UNIFORM = 18;

/** The context of "is this coefficient significant now", from its significant neighbours (table D.1). */
function zeroContext(kind: Band['kind'], sides: number, ends: number, corners: number): number {
  if (kind === 3) {
    const near = sides + ends;
    if (corners >= 3) {
      return 8;
    }
    return corners === 2
      ? near >= 1
        ? 7
        : 6
      : corners === 1
        ? 3 + Math.min(2, near)
        : Math.min(2, near);
  }
  const h = kind === 1 ? ends : sides;
  const v = kind === 1 ? sides : ends;
  if (h === 2) {
    return 8;
  }
  if (h === 1) {
    return v >= 1 ? 7 : corners >= 1 ? 6 : 5;
  }
  return v > 0 ? 2 + v : Math.min(2, corners);
}

/** Codes one block of coefficients bit plane by bit plane (annex D). */
function encodeBlock(band: Band, left: number, top: number): Block {
  const width = Math.min(BLOCK, band.width - left);
  const height = Math.min(BLOCK, band.height - top);
  // A border of one coefficient on every side saves the edge tests.
  const stride = width + 2;
  const size = new Int32Array(stride * (height + 2));
  const sign = new Int8Array(size.length);
  const significant = new Uint8Array(size.length);
  const refined = new Uint8Array(size.length);
  const visited = new Uint8Array(size.length);
  let largest = 0;
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const value = at(band.data, (top + y) * band.width + left + x);
      const place = (y + 1) * stride + x + 1;
      size[place] = Math.abs(value);
      sign[place] = value < 0 ? -1 : 1;
      largest = Math.max(largest, Math.abs(value));
    }
  }
  const planes = 32 - Math.clz32(largest);
  if (planes <= band.drop) {
    return { planes, passes: 0, bytes: [] };
  }
  const coder = new MqEncoder(19, { 0: 4, [RUN_LENGTH]: 3, [UNIFORM]: 46 });
  const zero = (p: number): number =>
    zeroContext(
      band.kind,
      at(significant, p - 1) + at(significant, p + 1),
      at(significant, p - stride) + at(significant, p + stride),
      at(significant, p - stride - 1) +
        at(significant, p - stride + 1) +
        at(significant, p + stride - 1) +
        at(significant, p + stride + 1),
    );
  const direction = (one: number, other: number): number =>
    Math.sign(at(significant, one) * at(sign, one) + at(significant, other) * at(sign, other));
  const putSign = (p: number): void => {
    const h = direction(p - 1, p + 1);
    const v = direction(p - stride, p + stride);
    const flip = h < 0 || (h === 0 && v < 0) ? 1 : 0;
    const context = 9 + (h === 0 ? Math.abs(v) : 3 + h * v);
    coder.encode(context, (at(sign, p) < 0 ? 1 : 0) ^ flip);
    significant[p] = 1;
  };
  const columns = (visit: (x: number, y: number, rows: number) => void): void => {
    for (let y = 0; y < height; y += 4) {
      for (let x = 0; x < width; x += 1) {
        visit(x, y, Math.min(4, height - y));
      }
    }
  };
  for (let plane = planes - 1; plane >= band.drop; plane -= 1) {
    const bit = (p: number): number => (at(size, p) >> plane) & 1;
    if (plane !== planes - 1) {
      columns((x, y, rows) => {
        for (let row = 0; row < rows; row += 1) {
          const p = (y + row + 1) * stride + x + 1;
          const context = zero(p);
          if (at(significant, p) === 0 && context > 0) {
            coder.encode(context, bit(p));
            visited[p] = 1;
            if (bit(p) === 1) {
              putSign(p);
            }
          }
        }
      });
      columns((x, y, rows) => {
        for (let row = 0; row < rows; row += 1) {
          const p = (y + row + 1) * stride + x + 1;
          if (at(significant, p) === 1 && at(visited, p) === 0) {
            coder.encode(at(refined, p) === 1 ? 16 : zero(p) > 0 ? 15 : 14, bit(p));
            refined[p] = 1;
            visited[p] = 1;
          }
        }
      });
    }
    columns((x, y, rows) => {
      let row = 0;
      const places = Array.from({ length: rows }, (_, n) => (y + n + 1) * stride + x + 1);
      if (
        rows === 4 &&
        places.every((p) => at(significant, p) === 0 && at(visited, p) === 0 && zero(p) === 0)
      ) {
        const first = places.findIndex((p) => bit(p) === 1);
        coder.encode(RUN_LENGTH, first === -1 ? 0 : 1);
        if (first === -1) {
          return;
        }
        coder.encode(UNIFORM, first >> 1);
        coder.encode(UNIFORM, first & 1);
        putSign(at(places, first));
        row = first + 1;
      }
      for (; row < rows; row += 1) {
        const p = at(places, row);
        if (at(significant, p) === 0 && at(visited, p) === 0) {
          coder.encode(zero(p), bit(p));
          if (bit(p) === 1) {
            putSign(p);
          }
        }
      }
    });
    visited.fill(0);
  }
  return { planes, passes: 3 * (planes - band.drop) - 2, bytes: coder.finish() };
}

/** The tree that codes one small number for each block of a grid (annex B.10.2). */
class TagTree {
  readonly #levels: { width: number; values: number[]; low: number[]; known: boolean[] }[] = [];

  constructor(width: number, height: number, leaves: readonly number[]) {
    let level = { width, height, values: [...leaves] };
    for (;;) {
      this.#levels.push({
        width: level.width,
        values: level.values,
        low: level.values.map(() => 0),
        known: level.values.map(() => false),
      });
      if (level.values.length <= 1) {
        break;
      }
      const w = Math.ceil(level.width / 2);
      const h = Math.ceil(level.height / 2);
      const values = new Array<number>(w * h).fill(Number.POSITIVE_INFINITY);
      for (const [index, value] of level.values.entries()) {
        const parent =
          Math.floor(Math.floor(index / level.width) / 2) * w +
          Math.floor((index % level.width) / 2);
        values[parent] = Math.min(at(values, parent), value);
      }
      level = { width: w, height: h, values };
    }
  }

  /** Writes what is still missing to tell whether the number of the block is below `limit`, and which it is then. */
  put(out: BitWriter, x: number, y: number, limit: number): void {
    let low = 0;
    for (let depth = this.#levels.length - 1; depth >= 0; depth -= 1) {
      const level = this.#levels[depth];
      if (level === undefined) {
        return;
      }
      const node = (y >> depth) * level.width + (x >> depth);
      low = Math.max(low, at(level.low, node));
      const value = at(level.values, node);
      while (low < limit) {
        if (low >= value) {
          if (level.known[node] !== true) {
            out.put(1, 1);
            level.known[node] = true;
          }
          break;
        }
        out.put(0, 1);
        low += 1;
      }
      level.low[node] = low;
    }
  }
}

function putPasses(out: BitWriter, passes: number): void {
  if (passes === 1) {
    out.put(0, 1);
  } else if (passes === 2) {
    out.put(2, 2);
  } else if (passes <= 5) {
    out.put(3, 2);
    out.put(passes - 3, 2);
  } else if (passes <= 36) {
    out.put(15, 4);
    out.put(passes - 6, 5);
  } else {
    out.put(511, 9);
    out.put(passes - 37, 7);
  }
}

/** One packet: the blocks of all bands of a resolution of a component (annex B.10). */
function packetOf(bands: readonly Band[]): number[] {
  const out = new BitWriter(true);
  const body: number[] = [];
  out.put(1, 1);
  for (const band of bands) {
    const across = Math.ceil(band.width / BLOCK);
    const down = Math.ceil(band.height / BLOCK);
    if (across * down === 0) {
      continue;
    }
    const gain = band.kind === 0 ? 0 : band.kind === 3 ? 2 : 1;
    const most = GUARD_BITS + 8 + gain - 1;
    const blocks = Array.from({ length: across * down }, (_, n) =>
      encodeBlock(band, (n % across) * BLOCK, Math.floor(n / across) * BLOCK),
    );
    const included = new TagTree(
      across,
      down,
      blocks.map((block) => (block.passes > 0 ? 0 : 1)),
    );
    const missing = new TagTree(
      across,
      down,
      blocks.map((block) => most - block.planes),
    );
    for (const [n, block] of blocks.entries()) {
      const x = n % across;
      const y = Math.floor(n / across);
      included.put(out, x, y, 1);
      if (block.passes > 0) {
        missing.put(out, x, y, Number.POSITIVE_INFINITY);
        putPasses(out, block.passes);
        const extra = Math.floor(Math.log2(block.passes));
        const needed = 32 - Math.clz32(block.bytes.length);
        const more = Math.max(0, needed - 3 - extra);
        out.put(2 ** (more + 1) - 2, more + 1);
        out.put(block.bytes.length, 3 + more + extra);
        for (const byte of block.bytes) {
          body.push(byte);
        }
      }
    }
  }
  return out.finish().concat(body);
}

function box(type: string, body: readonly number[]): number[] {
  return [...u32(body.length + 8), ...Array.from(type, (c) => c.charCodeAt(0)), ...body];
}

/** `samples` (`components` interleaved bytes a pixel) as JPEG 2000: a bare codestream, or a JP2 file when `colour` is given. */
export function encodeJpeg2000(
  samples: ArrayLike<number>,
  width: number,
  height: number,
  options: Jpeg2000Options,
): Uint8Array<ArrayBuffer> {
  const { components, loss = 0 } = options;
  const planes = Array.from({ length: components }, (_, c) =>
    Int32Array.from(
      { length: width * height },
      (_unused, n) => at(samples, n * components + c) - 128,
    ),
  );
  const [red, green, blue] = planes;
  const mixed = components === 3;
  if (mixed && red !== undefined && green !== undefined && blue !== undefined) {
    // The reversible colour transform: the last two are differences.
    for (let n = 0; n < width * height; n += 1) {
      const [r, g, b] = [at(red, n), at(green, n), at(blue, n)];
      red[n] = (r + 2 * g + b) >> 2;
      green[n] = b - g;
      blue[n] = r - g;
    }
  }
  const resolutions = planes.map((plane, c) =>
    bandsOf(plane, width, height, mixed && c > 0 && loss > 0 ? loss + 1 : loss),
  );
  const packets: number[] = [];
  for (let resolution = 0; resolution <= LEVELS; resolution += 1) {
    for (const bands of resolutions) {
      for (const byte of packetOf(bands[resolution] ?? [])) {
        packets.push(byte);
      }
    }
  }
  const marker = (code: number, body: readonly number[]): number[] => [
    0xff,
    code,
    ...u16(body.length + 2),
    ...body,
  ];
  const exponents = [8, ...Array.from({ length: LEVELS }, () => [9, 9, 10]).flat()];
  const head = [
    0xff,
    0x4f,
    ...marker(0x51, [
      ...u16(0),
      ...[width, height, 0, 0, width, height, 0, 0].flatMap(u32),
      ...u16(components),
      ...Array.from({ length: components }, () => [7, 1, 1]).flat(),
    ]),
    ...marker(0x52, [0, 0, ...u16(1), mixed ? 1 : 0, LEVELS, 4, 4, 0, 1]),
    ...marker(0x5c, [GUARD_BITS << 5, ...exponents.map((exponent) => exponent << 3)]),
    ...marker(0x90, [...u16(0), ...u32(packets.length + 14), 0, 1]),
    0xff,
    0x93,
  ];
  const stream = head.concat(packets, [0xff, 0xd9]);
  if (options.colour === undefined) {
    return Uint8Array.from(stream);
  }
  const header = box('jp2h', [
    ...box('ihdr', [...u32(height), ...u32(width), ...u16(components), 7, 7, 0, 0]),
    ...box('colr', [1, 0, 0, ...u32(options.colour)]),
  ]);
  const start = [
    ...box('jP  ', [0x0d, 0x0a, 0x87, 0x0a]),
    ...box('ftyp', [
      ...Array.from('jp2 ', (c) => c.charCodeAt(0)),
      ...u32(0),
      ...Array.from('jp2 ', (c) => c.charCodeAt(0)),
    ]),
    ...header,
    ...u32(stream.length + 8),
    ...Array.from('jp2c', (c) => c.charCodeAt(0)),
  ];
  return Uint8Array.from(start.concat(stream));
}
