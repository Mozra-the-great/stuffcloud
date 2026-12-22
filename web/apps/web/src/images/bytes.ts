import { ShortRead, type Reader } from './sniff.ts';

/** Small helpers to take blocks out of a file and to write new ones (ADR 0028). */

/** `length` bytes from `at` on (a view, not a copy); throws `ShortRead` when they are not all there. */
export function take(r: Reader, at: number, length: number): Uint8Array {
  if (at + length > r.length) {
    throw new ShortRead();
  }
  return r.bytes.subarray(at, at + length);
}

/** `value` as `size` bytes, the most significant first. */
export function big(value: number, size: 2 | 4): number[] {
  const bytes = [value >>> 24, value >>> 16, value >>> 8, value].map((byte) => byte & 0xff);
  return bytes.slice(4 - size);
}

/** `value` as `size` bytes, the least significant first. */
export function small(value: number, size: 2 | 3 | 4): number[] {
  return big(value, 4).reverse().slice(0, size);
}

/** The character codes of an ASCII text. */
export function ascii(text: string): number[] {
  return Array.from(text, (char) => char.charCodeAt(0));
}

export function join(
  ...parts: readonly (Uint8Array | readonly number[])[]
): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}
