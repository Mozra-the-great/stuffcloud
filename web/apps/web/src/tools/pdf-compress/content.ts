/**
 * A reader of the page description language that knows four operators: `q` and `Q` (save and
 * restore the graphics state), `cm` (change the coordinate system) and `Do` (draw an object). It
 * is all that is needed to tell how large on the page a picture is drawn (ADR 0022). Everything
 * else (text, paths, colours, inline images, marked content) is read past, never interpreted.
 */

/** `[a b c d e f]`, a PDF transformation matrix: a point is multiplied by it from the left (row vectors). */
export type Matrix = readonly [number, number, number, number, number, number];

export const IDENTITY: Matrix = [1, 0, 0, 1, 0, 0];

/** The matrix that applies `first` and then `then` (PDF: `first x then`). */
export function multiply(first: Matrix, then: Matrix): Matrix {
  const [a1, b1, c1, d1, e1, f1] = first;
  const [a2, b2, c2, d2, e2, f2] = then;
  return [
    a1 * a2 + b1 * c2,
    a1 * b2 + b1 * d2,
    c1 * a2 + d1 * c2,
    c1 * b2 + d1 * d2,
    e1 * a2 + f1 * c2 + e2,
    e1 * b2 + f1 * d2 + f2,
  ];
}

/** What the reader reports to its caller, in the order it happens. */
export type ContentEvent =
  | { readonly kind: 'save' }
  | { readonly kind: 'restore' }
  | { readonly kind: 'concat'; readonly matrix: Matrix }
  | { readonly kind: 'draw'; readonly name: string };

const NUMBER = /^[+-]?(?:\d+\.?\d*|\.\d+)$/;

/** Whitespace of the PDF syntax: NUL, tab, line feed, form feed, carriage return, space. */
function isSpace(byte: number): boolean {
  return byte === 0 || byte === 9 || byte === 10 || byte === 12 || byte === 13 || byte === 32;
}

/** The delimiter characters `( ) < > [ ] { } / %`. */
function isDelimiter(byte: number): boolean {
  return (
    byte === 0x28 ||
    byte === 0x29 ||
    byte === 0x3c ||
    byte === 0x3e ||
    byte === 0x5b ||
    byte === 0x5d ||
    byte === 0x7b ||
    byte === 0x7d ||
    byte === 0x2f ||
    byte === 0x25
  );
}

function isRegular(byte: number): boolean {
  return !isSpace(byte) && !isDelimiter(byte);
}

function text(bytes: Uint8Array, from: number, to: number): string {
  let result = '';
  for (let at = from; at < to; at += 1) {
    result += String.fromCharCode(bytes[at] ?? 0);
  }
  return result;
}

/** `#41` in a name is the letter A. */
function decodeName(raw: string): string {
  return raw.replace(/#([0-9a-fA-F]{2})/g, (_, hex: string) =>
    String.fromCharCode(parseInt(hex, 16)),
  );
}

/** The position after the string that starts at `at` (a `(`), nested parentheses and `\` escapes included. */
function skipString(bytes: Uint8Array, at: number): number {
  let depth = 0;
  let position = at;
  // Stryker disable next-line EqualityOperator: a read at `bytes.length` gives `undefined`, which no branch takes; the loop ends one step later with the same answer.
  while (position < bytes.length) {
    const byte = bytes[position];
    if (byte === 0x5c) {
      position += 2;
      continue;
    }
    if (byte === 0x28) {
      depth += 1;
    } else if (byte === 0x29) {
      depth -= 1;
      if (depth === 0) {
        return position + 1;
      }
    }
    position += 1;
  }
  return bytes.length;
}

/** The position after the inline image that starts after `BI`: its binary data ends at `EI` between white space. */
function skipInlineImage(bytes: Uint8Array, at: number): number {
  for (let found = bytes.indexOf(0x45, at); found !== -1; found = bytes.indexOf(0x45, found + 1)) {
    // The end of the stream counts as white space after `EI` (a NUL, which is white space, stands in for it).
    if (
      bytes[found + 1] === 0x49 &&
      isSpace(bytes[found - 1] ?? 0) &&
      isSpace(bytes[found + 2] ?? 0)
    ) {
      return found + 2;
    }
  }
  return bytes.length;
}

/** The end of the word (a name or an operator) whose first character is at `from - 1`. */
function wordEnd(bytes: Uint8Array, from: number): number {
  let end = from;
  // The end of the stream reads as NUL, which is white space and so ends the word.
  while (isRegular(bytes[end] ?? 0)) {
    end += 1;
  }
  return end;
}

function isNumber(value: number | string | undefined): value is number {
  return typeof value === 'number';
}

/** Whether `values` are the six numbers of a matrix. */
export function isMatrix(values: readonly number[]): values is Matrix {
  return values.length === 6;
}

/**
 * Reads `bytes` and calls `visit` for each of the four operators. Operands that are not numbers or
 * names (strings, arrays, dictionaries) are read past; a `cm` without six numbers, or a `Do`
 * without a name, is ignored, as a viewer would. Hexadecimal strings and the brackets of
 * dictionaries and arrays need no case of their own: what is inside them is read as words, and a
 * valid hexadecimal string holds only the characters 0-9, A-F and white space, none of which spells
 * an operator.
 */
export function readContent(bytes: Uint8Array, visit: (event: ContentEvent) => void): void {
  const operands: (number | string)[] = [];
  let at = 0;
  // Stryker disable next-line EqualityOperator: at `bytes.length` the byte reads as NUL (white space) and the loop ends one step later with the same events.
  while (at < bytes.length) {
    const byte = bytes[at] ?? 0;
    if (isSpace(byte)) {
      at += 1;
    } else if (byte === 0x25) {
      // Stryker disable next-line EqualityOperator: at `bytes.length` the read is `undefined`, which is not a line end; the loop then ends one step later with the same events.
      while (at < bytes.length && bytes[at] !== 10 && bytes[at] !== 13) {
        at += 1;
      }
    } else if (byte === 0x28) {
      at = skipString(bytes, at);
    } else if (byte === 0x2f) {
      const end = wordEnd(bytes, at + 1);
      operands.push(decodeName(text(bytes, at + 1, end)));
      at = end;
    } else if (isDelimiter(byte)) {
      // `[`, `]`, `<`, `>`, `{`, `}` and a stray `)`: the operands inside stay in the list, a later operator clears it.
      at += 1;
    } else {
      const end = wordEnd(bytes, at + 1);
      const word = text(bytes, at, end);
      at = end;
      if (NUMBER.test(word)) {
        operands.push(Number(word));
        continue;
      }
      if (word === 'q') {
        visit({ kind: 'save' });
      } else if (word === 'Q') {
        visit({ kind: 'restore' });
      } else if (word === 'cm') {
        const numbers = operands.slice(-6).filter(isNumber);
        if (isMatrix(numbers)) {
          visit({ kind: 'concat', matrix: numbers });
        }
      } else if (word === 'Do') {
        const name = operands[operands.length - 1];
        if (typeof name === 'string') {
          visit({ kind: 'draw', name });
        }
      } else if (word === 'BI') {
        at = skipInlineImage(bytes, at);
      }
      operands.length = 0;
    }
  }
}
