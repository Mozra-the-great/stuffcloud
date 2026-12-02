import { describe, expect, it } from 'vitest';
import { STICKER_NAMES } from '../src/index.ts';

describe('STICKER_NAMES', () => {
  // The files and the catalogue are kern's (ADR 0014, #199): `apps/web/tests/stickers.test.ts` keeps
  // this list and kern's `STICKER_NAMES` equal in both directions and checks the file of every name.
  it('has 42 unique names, sorted', () => {
    expect(STICKER_NAMES).toHaveLength(42);
    expect(new Set(STICKER_NAMES).size).toBe(STICKER_NAMES.length);
    expect([...STICKER_NAMES]).toEqual([...STICKER_NAMES].toSorted());
  });
});
