import type { Raster } from '../../images/raster.ts';

/**
 * A baseline JPEG with one component (ITU-T T.81), which the encoders of the browsers do not write: they turn
 * every picture into three. A grey picture whose colour space has one component (a profile, `CalGray`)
 * can only keep it with a file like this (ADR 0022, addendum on issue #353). The quantisation and the
 * Huffman codes are the example tables for luminance of annex K, scaled by the quality as libjpeg does.
 */

/** The order in which the 64 coefficients of a block are stored: from the coarsest to the finest detail. */
const ZIGZAG: readonly number[] = Array.from({ length: 64 }, (_, at) => at).sort((a, b) => {
  const [diagonalA, diagonalB] = [(a >> 3) + (a & 7), (b >> 3) + (b & 7)];
  // Every other diagonal runs up; the rest stay in the order they are in, which is down.
  return diagonalA - diagonalB || (diagonalA % 2 === 0 ? b - a : 0);
});

/** Table K.1, row by row. */
const QUANTISATION = [
  16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
  14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
  92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];

/** A Huffman table as the file stores it: how many codes of 1 to 16 bits there are, and what they stand for. */
interface HuffmanTable {
  readonly counts: readonly number[];
  readonly symbols: Uint8Array;
}

// The tables are read while the module loads: tests/modules-load.test.ts loads this module within a test.
const hex = (text: string): Uint8Array =>
  Uint8Array.from({ length: text.length / 2 }, (_, at) =>
    Number.parseInt(text.slice(at * 2, at * 2 + 2), 16),
  );

/** Table K.3: the size of the difference of two averages. */
const DC: HuffmanTable = {
  counts: [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
  symbols: hex('000102030405060708090a0b'),
};
/** Table K.5: how many zeros stand before a coefficient, and its size. */
const AC: HuffmanTable = {
  counts: [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d],
  symbols: hex(
    '01020300041105122131410613516107227114328191a1082342b1c11552d1f02433627282090a161718191a25262728292a3435363738393a434445464748494a535455565758595a636465666768696a737475767778797a838485868788898a92939495969798999aa2a3a4a5a6a7a8a9aab2b3b4b5b6b7b8b9bac2c3c4c5c6c7c8c9cad2d3d4d5d6d7d8d9dae1e2e3e4e5e6e7e8e9eaf1f2f3f4f5f6f7f8f9fa',
  ),
};
/** Sixteen zeros, and "the rest of the block is zero". */
const ZEROS = 0xf0;
const END = 0x00;

/** The code of each symbol: `code * 32 + bits` (annex C: codes of one length count up). */
function codesOf({ counts, symbols }: HuffmanTable): Uint32Array {
  const codes = new Uint32Array(256);
  let code = 0;
  let at = 0;
  for (const [index, count] of counts.entries()) {
    for (const symbol of symbols.subarray(at, at + count)) {
      codes[symbol] = code * 32 + index + 1;
      code += 1;
    }
    at += count;
    code *= 2;
  }
  return codes;
}

/** The step of each coefficient at `quality` (1 to 100): 50 is the table itself, 100 is a step of 1. */
function stepsOf(quality: number): Uint8Array {
  // Stryker disable next-line EqualityOperator: at 50 both sides give 100.
  const percent = quality < 50 ? 5000 / quality : 200 - quality * 2;
  return Uint8Array.from(QUANTISATION, (step) =>
    Math.min(255, Math.max(1, Math.floor((step * percent + 50) / 100))),
  );
}

/** `COSINES[u * 8 + x]`: how much sample `x` of a row adds to its frequency `u`. */
const COSINES = Float64Array.from({ length: 64 }, (_, at) => {
  const [u, x] = [at >> 3, at & 7];
  return (u === 0 ? Math.SQRT1_2 : 1) * 0.5 * Math.cos(((2 * x + 1) * u * Math.PI) / 16);
});

/** The frequencies of the eight rows of `block`, turned: rows become columns, so two passes give the whole transform. */
function transform(block: Float64Array, out: Float64Array): void {
  for (let row = 0; row < 8; row += 1) {
    // Stryker disable next-line EqualityOperator: at `u = 8` the write goes past the end of the typed array, where it is ignored.
    for (let u = 0; u < 8; u += 1) {
      let sum = 0;
      for (let x = 0; x < 8; x += 1) {
        // Stryker disable next-line AssignmentOperator: the transform runs twice, so with `-=` both signs change and the result is the same.
        sum += (block[row * 8 + x] ?? 0) * (COSINES[u * 8 + x] ?? 0);
      }
      out[u * 8 + row] = sum;
    }
  }
}

/** Bytes that grow as they are written. */
class Output {
  #bytes = new Uint8Array(65_536);
  #length = 0;
  #pending = 0;
  #count = 0;

  byte(value: number): void {
    if (this.#length === this.#bytes.length) {
      const larger = new Uint8Array(this.#length * 2);
      larger.set(this.#bytes);
      this.#bytes = larger;
    }
    this.#bytes[this.#length] = value;
    this.#length += 1;
  }

  /** A marker with its length and its content. */
  segment(marker: number, ...content: readonly number[]): void {
    const length = content.length + 2;
    for (const value of [0xff, marker, length >> 8, length & 255, ...content]) {
      this.byte(value);
    }
  }

  /** The low `count` (up to 16) bits of `value`; a byte `FF` of picture data is followed by a 0. */
  bits(value: number, count: number): void {
    this.#pending = (this.#pending << count) | (value & ((1 << count) - 1));
    this.#count += count;
    while (this.#count >= 8) {
      this.#count -= 8;
      const byte = (this.#pending >> this.#count) & 255;
      this.byte(byte);
      if (byte === 255) {
        this.byte(0);
      }
    }
  }

  finish(): Uint8Array<ArrayBuffer> {
    return this.#bytes.slice(0, this.#length);
  }
}

const DC_CODES = codesOf(DC);
const AC_CODES = codesOf(AC);

/** Writes the code of `symbol` and then `value` in as many bits as the low half of the symbol says (a negative one minus 1). */
function put(out: Output, codes: Uint32Array, symbol: number, value: number): void {
  const code = codes[symbol] ?? 0;
  out.bits(code >> 5, code & 31);
  // Stryker disable next-line EqualityOperator: the symbol of a 0 asks for no bits, so what is written of it does not matter.
  out.bits(value < 0 ? value - 1 : value, symbol & 15);
}

/** How many bits the size of `value` has. */
const sizeOf = (value: number): number => 32 - Math.clz32(Math.abs(value));

/** The red samples of `raster` (a grey picture has the same in all three) as a JPEG with one component, at `quality` 1 to 100. */
export function encodeGreyJpeg(raster: Raster, quality: number): Uint8Array<ArrayBuffer> {
  const { width, height, data } = raster;
  const steps = stepsOf(quality);
  const out = new Output();
  const table = (kind: number, { counts, symbols }: HuffmanTable): void => {
    out.segment(0xc4, kind, ...counts, ...symbols);
  };
  out.byte(0xff);
  out.byte(0xd8);
  out.segment(0xe0, 0x4a, 0x46, 0x49, 0x46, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0);
  out.segment(0xdb, 0, ...ZIGZAG.map((at) => steps[at] ?? 0));
  out.segment(0xc0, 8, height >> 8, height & 255, width >> 8, width & 255, 1, 1, 0x11, 0);
  table(0x00, DC);
  table(0x10, AC);
  out.segment(0xda, 1, 1, 0, 0, 63, 0);

  const block = new Float64Array(64);
  const half = new Float64Array(64);
  let average = 0;
  for (let top = 0; top < height; top += 8) {
    for (let left = 0; left < width; left += 8) {
      // Stryker disable next-line EqualityOperator: at 64 the write goes past the end of the typed array, where it is ignored.
      for (let at = 0; at < 64; at += 1) {
        // Past the edge the last row and column go on.
        const y = Math.min(height - 1, top + (at >> 3));
        const x = Math.min(width - 1, left + (at & 7));
        block[at] = (data[(y * width + x) * 4] ?? 0) - 128;
      }
      transform(block, half);
      transform(half, block);
      let zeros = 0;
      for (const [index, at] of ZIGZAG.entries()) {
        const value = Math.round((block[at] ?? 0) / (steps[at] ?? 1));
        if (index === 0) {
          put(out, DC_CODES, sizeOf(value - average), value - average);
          average = value;
        } else if (value === 0) {
          zeros += 1;
        } else {
          for (; zeros > 15; zeros -= 16) {
            put(out, AC_CODES, ZEROS, 0);
          }
          put(out, AC_CODES, zeros * 16 + sizeOf(value), value);
          zeros = 0;
        }
      }
      if (zeros > 0) {
        put(out, AC_CODES, END, 0);
      }
    }
  }
  // Ones fill the last byte.
  out.bits(127, 7);
  out.byte(0xff);
  out.byte(0xd9);
  return out.finish();
}
