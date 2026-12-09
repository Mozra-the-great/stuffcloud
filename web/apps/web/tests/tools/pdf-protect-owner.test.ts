import { describe, expect, it } from 'vitest';
import { OWNER_ALPHABET, OWNER_LENGTH, randomOwner } from '../../src/tools/pdf-protect/owner.ts';

describe('randomOwner', () => {
  it('is 32 letters and digits', () => {
    expect(OWNER_ALPHABET).toHaveLength(62);
    expect(OWNER_LENGTH).toBe(32);
    const password = randomOwner();
    expect(password).toHaveLength(32);
    expect(password).toMatch(/^[A-Za-z0-9]{32}$/);
  });

  it('is different every time (the system random source is used)', () => {
    const seen = new Set(Array.from({ length: 20 }, () => randomOwner()));
    expect(seen.size).toBe(20);
  });

  it('maps a byte to the alphabet by its remainder', () => {
    const password = randomOwner((bytes) => {
      bytes.fill(0);
      bytes[0] = 1;
      bytes[1] = 61;
      bytes[2] = 62;
    });
    expect(password.slice(0, 3)).toBe('B9A');
    expect(password.slice(3, 6)).toBe('AAA');
  });

  it('throws away bytes of 248 and above, so no character is likelier than another', () => {
    expect(256 % 62).toBe(8);
    const answers: Uint8Array[] = [
      Uint8Array.from({ length: 64 }, () => 248),
      Uint8Array.from({ length: 64 }, (_, index) => (index < 31 ? 247 : 255)),
      Uint8Array.from({ length: 64 }, () => 3),
    ];
    let call = 0;
    const password = randomOwner((bytes) => {
      bytes.set(answers[call] ?? new Uint8Array(64));
      call += 1;
    });
    // nothing of the first answer is used; 31 characters of the second (247 % 62 = 61 -> "9"); the rest from the third
    expect(call).toBe(3);
    expect(password).toBe('9'.repeat(31) + 'D');
  });

  it('keeps asking until it has all 32 characters', () => {
    let call = 0;
    const password = randomOwner((bytes) => {
      call += 1;
      bytes.fill(255);
      bytes[0] = call;
    });
    expect(password).toBe(OWNER_ALPHABET.slice(1, 33));
    expect(call).toBe(32);
  });
});
