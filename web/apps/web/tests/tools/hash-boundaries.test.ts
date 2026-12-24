import { describe, expect, it } from 'vitest';
import { parseExpected, toHex } from '../../src/tools/hash/digest.ts';
import { createHasher } from '../../src/tools/hash/hasher.ts';

// What the other hash tests leave open (issue #162, StrykerJS survivors): a pasted checksum with a
// character that is not hexadecimal at the front, and a hash that is fed in pieces which end exactly
// where a block ends.

describe('parseExpected, a character that is not hexadecimal at the front', () => {
  it('is invalid whatever follows, also when the length is one of a digest', () => {
    for (const length of [40, 64, 96, 128]) {
      // One character that is not hexadecimal and then `length - 1` digits: `length` characters.
      expect(parseExpected(`g${'a'.repeat(length - 1)}`)).toEqual({ kind: 'invalid' });
      expect(parseExpected(`${'a'.repeat(length - 1)}g`)).toEqual({ kind: 'invalid' });
      expect(parseExpected(`${'a'.repeat(length >> 1)}g${'a'.repeat((length >> 1) - 1)}`)).toEqual({
        kind: 'invalid',
      });
    }
  });
});

describe('a hash fed in pieces', () => {
  it('gives the digest of the whole input for pieces that end at a block boundary', () => {
    const whole = new Uint8Array(300).map((_, index) => (index * 7 + 3) & 0xff);
    for (const algorithm of ['SHA-1', 'SHA-256', 'SHA-384', 'SHA-512'] as const) {
      const once = createHasher(algorithm);
      once.update(whole);
      const expected = toHex(once.digest());
      for (const cut of [0, 1, 63, 64, 65, 127, 128, 129, 256]) {
        const hasher = createHasher(algorithm);
        hasher.update(whole.subarray(0, cut));
        hasher.update(new Uint8Array(0));
        hasher.update(whole.subarray(cut));
        expect(toHex(hasher.digest()), `${algorithm} cut at ${String(cut)}`).toBe(expected);
      }
    }
  });
});
