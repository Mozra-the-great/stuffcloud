import { describe, expect, it } from 'vitest';
import type { Raster } from '../../src/images/raster.ts';
import { previewSize } from '../../src/images/header.ts';
import { compareRasters, psnrOf } from '../../src/tools/image-convert/compare.ts';
import { describeChange } from '../../src/tools/image-convert/change.ts';
import { noise, random, rasterOf, whole } from '../raster-helpers.ts';

/** Seeded property tests: the same numbers on every run, so a failure can be reproduced. */
const RUNS = 150;

describe('compareRasters (properties)', () => {
  it('finds nothing to tell apart in a picture and itself, whatever it holds', () => {
    const next = random(1_001);
    for (let run = 0; run < RUNS; run += 1) {
      const picture = noise(next, whole(next, 1, 20), whole(next, 1, 20), next() < 0.5);
      const comparison = compareRasters(picture, picture, whole(next, 1, 25));
      expect(comparison.psnr).toBeNull();
      expect(
        comparison.difference.data.every((value, at) =>
          at % 4 === 3 ? value === 255 : value === 0,
        ),
      ).toBe(true);
    }
  });

  it('measures the same from either side, and sizes the pictures by the same rule as the page', () => {
    const next = random(1_002);
    for (let run = 0; run < RUNS; run += 1) {
      const width = whole(next, 1, 24);
      const height = whole(next, 1, 24);
      const a = noise(next, width, height, next() < 0.5);
      const b = noise(next, width, height, next() < 0.5);
      const side = whole(next, 1, 30);
      const forward = compareRasters(a, b, side);
      const backward = compareRasters(b, a, side);
      expect(backward.psnr).toBe(forward.psnr);
      expect(Array.from(backward.difference.data)).toEqual(Array.from(forward.difference.data));
      const small = previewSize(width, height, side);
      for (const picture of [forward.original, forward.result, forward.difference]) {
        expect([picture.width, picture.height]).toEqual([small.width, small.height]);
        expect(picture.data).toHaveLength(small.width * small.height * 4);
      }
      expect(forward.psnr === null || forward.psnr >= 0).toBe(true);
      // Every cell of the difference is a grey, opaque.
      for (let at = 0; at < forward.difference.data.length; at += 4) {
        const [r, g, bl, alpha] = forward.difference.data.subarray(at, at + 4);
        expect(r === g && g === bl && alpha === 255).toBe(true);
      }
    }
  });

  it('gets a lower PSNR the more a picture is disturbed', () => {
    const next = random(1_003);
    for (let run = 0; run < 60; run += 1) {
      const width = whole(next, 2, 16);
      const height = whole(next, 2, 16);
      const base = noise(next, width, height);
      const by = (amount: number): Raster =>
        rasterOf(width, height, (x, y) => {
          const at = (y * width + x) * 4;
          return [
            Math.min(255, (base.data[at] ?? 0) + amount),
            base.data[at + 1] ?? 0,
            base.data[at + 2] ?? 0,
            255,
          ];
        });
      const opaque = rasterOf(width, height, (x, y) => {
        const at = (y * width + x) * 4;
        return [base.data[at] ?? 0, base.data[at + 1] ?? 0, base.data[at + 2] ?? 0, 255];
      });
      const small = compareRasters(opaque, by(2), 8).psnr;
      const large = compareRasters(opaque, by(20), 8).psnr;
      // Where the disturbed channel is already near the top, the amounts clip; a clipped picture can be equal.
      if (small !== null && large !== null) {
        expect(large).toBeLessThanOrEqual(small);
      }
    }
  });
});

describe('psnrOf (properties)', () => {
  it('falls as the error grows, and is 10 log10 of the ratio', () => {
    const next = random(1_004);
    for (let run = 0; run < RUNS; run += 1) {
      const low = next() * 100 + 0.001;
      const high = low + next() * 1000 + 0.001;
      expect(psnrOf(high) ?? 0).toBeLessThan(psnrOf(low) ?? 0);
      expect(psnrOf(low)).toBeCloseTo(10 * Math.log10(65_025 / low), 9);
    }
  });
});

describe('describeChange (properties)', () => {
  it('names the direction of the change, never "same" for a change of more than a percent', () => {
    const next = random(1_005);
    for (let run = 0; run < RUNS; run += 1) {
      const before = whole(next, 1, 1_000_000);
      const after = whole(next, 0, 2_000_000);
      const change = describeChange(before, after);
      const percent = Math.abs(after - before) / before;
      if (percent >= 0.01) {
        expect(change.kind).toBe(after < before ? 'smaller' : 'larger');
      }
      if (change.kind !== 'same') {
        expect(change.percent).toBeGreaterThanOrEqual(1);
        expect(change.percent).toBe(Math.round(percent * 100));
      } else {
        expect(percent).toBeLessThan(0.005);
      }
    }
  });
});
