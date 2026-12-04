import { afterEach, describe, expect, it, vi } from 'vitest';
import { MAX_IMAGE_BYTES, readPixels, scaledSize } from '../../src/tools/color/image-pixels.ts';
import {
  extractPalette,
  parseColorCount,
  type PaletteColor,
  type Pixels,
} from '../../src/tools/color/palette.ts';

// What the other palette tests leave open (issue #162, StrykerJS survivors): a palette checked against a
// plain second reading of the rule on many small images, with only one channel that varies, the order
// of equal shares, white space in a count, and what `readPixels` asks of the canvas.

type Rgba = readonly [number, number, number, number];

function image(width: number, height: number, colors: readonly Rgba[]): Pixels {
  const data = new Uint8ClampedArray(width * height * 4);
  colors.forEach((color, index) => {
    data.set(color, index * 4);
  });
  return { data, width, height };
}

const opaque = (r: number, g: number, b: number): Rgba => [r, g, b, 255];

/** A seeded generator (xorshift32), so a failing image can be rebuilt. */
function random(seed: number): () => number {
  let state = seed >>> 0 || 1;
  return () => {
    state ^= state << 13;
    state >>>= 0;
    state ^= state >>> 17;
    state ^= state << 5;
    state >>>= 0;
    return state;
  };
}

type Triple = readonly [number, number, number];

/**
 * The rule of `extractPalette` as the documentation words it, written plainly and independently: boxes
 * of colours, the box with the most pixels that has more than one colour is cut in the middle of its
 * widest channel (the first channel wins a tie, the first box a tie in size), at the place between two
 * values nearest to the median that is at or after it, else the last one before it.
 */
function reference(pixels: Pixels, count: number): PaletteColor[] {
  const wanted = Math.min(12, Math.max(1, Math.round(count)));
  const visible: Triple[] = [];
  for (let index = 0; index < pixels.width * pixels.height; index += 1) {
    const at = index * 4;
    if (at + 3 >= pixels.data.length) {
      break;
    }
    if ((pixels.data[at + 3] ?? 0) >= 128) {
      visible.push([pixels.data[at] ?? 0, pixels.data[at + 1] ?? 0, pixels.data[at + 2] ?? 0]);
    }
  }
  if (visible.length === 0) {
    return [];
  }
  const spread = (box: readonly Triple[], channel: 0 | 1 | 2): number => {
    const values = box.map((color) => color[channel]);
    return Math.max(...values) - Math.min(...values);
  };
  let boxes: Triple[][] = [visible];
  while (boxes.length < wanted) {
    let chosen = -1;
    boxes.forEach((box, position) => {
      const splittable = ([0, 1, 2] as const).some((channel) => spread(box, channel) > 0);
      const bigger = chosen === -1 || box.length > (boxes[chosen]?.length ?? 0);
      if (splittable && bigger) {
        chosen = position;
      }
    });
    if (chosen === -1) {
      break;
    }
    const box = boxes[chosen] ?? [];
    let channel: 0 | 1 | 2 = 0;
    for (const candidate of [1, 2] as const) {
      if (spread(box, candidate) > spread(box, channel)) {
        channel = candidate;
      }
    }
    const sorted = [...box].sort((a, b) => a[channel] - b[channel]);
    const median = Math.floor(sorted.length / 2);
    let cut = -1;
    for (let at = median; at < sorted.length; at += 1) {
      if ((sorted[at]?.[channel] ?? 0) !== (sorted[at - 1]?.[channel] ?? 0)) {
        cut = at;
        break;
      }
    }
    if (cut === -1) {
      for (let at = median - 1; at > 0; at -= 1) {
        if ((sorted[at]?.[channel] ?? 0) !== (sorted[at - 1]?.[channel] ?? 0)) {
          cut = at;
          break;
        }
      }
    }
    boxes = [
      ...boxes.slice(0, chosen),
      sorted.slice(0, cut),
      sorted.slice(cut),
      ...boxes.slice(chosen + 1),
    ];
  }
  const merged = new Map<string, { rgb: Triple; size: number }>();
  for (const box of boxes) {
    const mean = ([0, 1, 2] as const).map((channel) =>
      Math.round(box.reduce((sum, color) => sum + color[channel], 0) / box.length),
    ) as unknown as Triple;
    const key = mean.join(',');
    merged.set(key, { rgb: mean, size: (merged.get(key)?.size ?? 0) + box.length });
  }
  return [...merged.values()]
    .sort(
      (a, b) =>
        b.size - a.size ||
        (a.rgb[0] - b.rgb[0]) * 65536 + (a.rgb[1] - b.rgb[1]) * 256 + (a.rgb[2] - b.rgb[2]),
    )
    .map(({ rgb, size }) => ({
      rgb: { r: rgb[0], g: rgb[1], b: rgb[2] },
      share: size / visible.length,
    }));
}

describe('extractPalette against a plain reading of its rule', () => {
  const LEVELS = [0, 3, 10, 64, 200, 255];
  const ALPHAS = [255, 255, 255, 255, 128, 127, 0];

  /** A small image of few distinct colours; `varying` limits which channels differ. */
  function randomImage(next: () => number, varying: readonly (0 | 1 | 2)[]): Pixels {
    const width = 1 + (next() % 6);
    const height = 1 + (next() % 6);
    const kinds = 1 + (next() % 9);
    const palette: Rgba[] = [];
    for (let kind = 0; kind < kinds; kind += 1) {
      const color: [number, number, number, number] = [
        LEVELS[0] ?? 0,
        LEVELS[1] ?? 0,
        LEVELS[2] ?? 0,
        ALPHAS[next() % ALPHAS.length] ?? 255,
      ];
      for (const channel of varying) {
        color[channel] = LEVELS[next() % LEVELS.length] ?? 0;
      }
      palette.push(color);
    }
    const colors: Rgba[] = [];
    for (let index = 0; index < width * height; index += 1) {
      colors.push(palette[next() % kinds] ?? [0, 0, 0, 255]);
    }
    return image(width, height, colors);
  }

  it.each([
    ['all channels', [0, 1, 2] as const],
    ['red only', [0] as const],
    ['green only', [1] as const],
    ['blue only', [2] as const],
    ['green and blue', [1, 2] as const],
    ['red and blue', [0, 2] as const],
  ])('gives the palette of the rule for images that vary in %s', (_, varying) => {
    const next = random(7919 + varying.reduce<number>((sum, channel) => sum * 3 + channel + 1, 0));
    for (let round = 0; round < 700; round += 1) {
      const pixels = randomImage(next, varying);
      const wanted = [1, 2, 3, 4, 5, 6, 8, 12, 13, 2.5, 0.4][next() % 11] ?? 6;
      const actual = extractPalette(pixels, wanted);
      const expected = reference(pixels, wanted);
      expect(
        actual,
        `round ${String(round)}: ${JSON.stringify(Array.from(pixels.data))} for ${String(wanted)}`,
      ).toEqual(expected);
    }
  });

  it('skips the pixels past the data and the bytes that are not there', () => {
    const pixels: Pixels = {
      data: [10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90],
      width: 5,
      height: 5,
    };
    expect(extractPalette(pixels, 4)).toEqual(reference(pixels, 4));
    expect(extractPalette(pixels, 4)).toHaveLength(2);
    const sparse: number[] = [];
    sparse[3] = 255;
    sparse[7] = 255;
    expect(extractPalette({ data: sparse, width: 2, height: 1 }, 3)).toEqual([
      { rgb: { r: 0, g: 0, b: 0 }, share: 1 },
    ]);
  });
});

describe('extractPalette by hand', () => {
  it('cuts the widest channel, whichever it is', () => {
    // Only green varies: 10, 10, 10, 200. The cut falls between 10 and 200.
    const green = image(4, 1, [
      opaque(5, 10, 5),
      opaque(5, 10, 5),
      opaque(5, 10, 5),
      opaque(5, 200, 5),
    ]);
    expect(extractPalette(green, 2)).toEqual([
      { rgb: { r: 5, g: 10, b: 5 }, share: 0.75 },
      { rgb: { r: 5, g: 200, b: 5 }, share: 0.25 },
    ]);
    const blue = image(4, 1, [
      opaque(5, 5, 200),
      opaque(5, 5, 10),
      opaque(5, 5, 10),
      opaque(5, 5, 10),
    ]);
    expect(extractPalette(blue, 2)).toEqual([
      { rgb: { r: 5, g: 5, b: 10 }, share: 0.75 },
      { rgb: { r: 5, g: 5, b: 200 }, share: 0.25 },
    ]);
  });

  it('takes the channel with the widest spread, not the one with the largest values', () => {
    // Red spreads over 10 (0 to 10); green over 5 but with large values (200 to 205).
    const pixels = image(4, 1, [
      opaque(0, 200, 0),
      opaque(0, 205, 0),
      opaque(10, 200, 0),
      opaque(10, 205, 0),
    ]);
    expect(extractPalette(pixels, 2)).toEqual([
      { rgb: { r: 0, g: 203, b: 0 }, share: 0.5 },
      { rgb: { r: 10, g: 203, b: 0 }, share: 0.5 },
    ]);
  });

  it('takes the first channel of two with the same spread', () => {
    const pixels = image(3, 1, [opaque(0, 0, 10), opaque(10, 0, 0), opaque(10, 0, 5)]);
    // By red: [0,0,10] | [10,0,0], [10,0,5]; by blue it would be [10,0,0] | [10,0,5], [0,0,10].
    expect(extractPalette(pixels, 2)).toEqual([
      { rgb: { r: 10, g: 0, b: 3 }, share: 2 / 3 },
      { rgb: { r: 0, g: 0, b: 10 }, share: 1 / 3 },
    ]);
  });

  it('cuts the box with the most pixels next, the first one of equal size', () => {
    const red = (value: number, times: number): Rgba[] =>
      Array.from({ length: times }, () => opaque(value, 0, 0));
    const pixels = image(10, 1, [...red(0, 1), ...red(100, 1), ...red(200, 4), ...red(250, 4)]);
    // 2 colours: [0, 100] | [200 x4, 250 x4]? The median of the 10 pixels is the sixth: cut before 250.
    const three = extractPalette(pixels, 3);
    expect(three).toEqual(reference(pixels, 3));
    expect(three.map((color) => color.share)).toEqual([0.4, 0.4, 0.2]);
  });

  it('lists equal shares by colour, the smaller one first', () => {
    const pixels = image(2, 1, [opaque(9, 9, 9), opaque(1, 1, 1)]);
    expect(extractPalette(pixels, 2).map((color) => color.rgb)).toEqual([
      { r: 1, g: 1, b: 1 },
      { r: 9, g: 9, b: 9 },
    ]);
    const three = image(3, 1, [opaque(30, 0, 0), opaque(20, 0, 0), opaque(10, 0, 0)]);
    expect(extractPalette(three, 3).map((color) => color.rgb.r)).toEqual([10, 20, 30]);
  });

  it('puts the cut at the median when a value starts there, and after it when it does not', () => {
    // Values 1 1 1 5 5 5 (cut before the 4th) and 1 1 5 5 5 5 (the median 5 starts at the 3rd).
    const even = image(
      6,
      1,
      [1, 1, 1, 5, 5, 5].map((v) => opaque(v, 0, 0)),
    );
    expect(extractPalette(even, 2).map((color) => color.share)).toEqual([0.5, 0.5]);
    const early = image(
      6,
      1,
      [1, 1, 5, 5, 5, 5].map((v) => opaque(v, 0, 0)),
    );
    expect(extractPalette(early, 2)).toEqual([
      { rgb: { r: 5, g: 0, b: 0 }, share: 4 / 6 },
      { rgb: { r: 1, g: 0, b: 0 }, share: 2 / 6 },
    ]);
    // 1 1 1 1 1 5: the first change at or after the median (3) is at 5; the cut goes there.
    const late = image(
      6,
      1,
      [1, 1, 1, 1, 1, 5].map((v) => opaque(v, 0, 0)),
    );
    expect(extractPalette(late, 2)).toEqual([
      { rgb: { r: 1, g: 0, b: 0 }, share: 5 / 6 },
      { rgb: { r: 5, g: 0, b: 0 }, share: 1 / 6 },
    ]);
    // 1 5 5 5 5 5: the median (3) is inside the run of 5; no change at or after it, so the last one before it.
    const before = image(
      6,
      1,
      [1, 5, 5, 5, 5, 5].map((v) => opaque(v, 0, 0)),
    );
    expect(extractPalette(before, 2)).toEqual([
      { rgb: { r: 5, g: 0, b: 0 }, share: 5 / 6 },
      { rgb: { r: 1, g: 0, b: 0 }, share: 1 / 6 },
    ]);
  });

  it('stops when no box has two colours left', () => {
    const pixels = image(4, 1, [
      opaque(1, 2, 3),
      opaque(1, 2, 3),
      opaque(9, 9, 9),
      opaque(9, 9, 9),
    ]);
    expect(extractPalette(pixels, 12)).toHaveLength(2);
  });
});

describe('parseColorCount', () => {
  it.each([
    [' 5 ', 5],
    ['\t7\n', 7],
    ['5.5', 6],
    ['5.4', 5],
    ['1', 2],
    ['99', 12],
    ['-3', 2],
    ['', 6],
    ['   ', 6],
    ['abc', 6],
    ['Infinity', 6],
    ['NaN', 6],
    ['1e1', 10],
    ['0x5', 5],
  ])('reads %j as %i', (text, expected) => {
    expect(parseColorCount(text)).toBe(expected);
  });
});

describe('readPixels asks the canvas for what it needs', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('opens a 2D context that is read often, and reads the whole copy', async () => {
    const asked: unknown[][] = [];
    const reads: number[][] = [];
    vi.stubGlobal(
      'createImageBitmap',
      vi.fn(() => Promise.resolve({ width: 10, height: 20, close: vi.fn() })),
    );
    class FakeCanvas {
      constructor(
        readonly width: number,
        readonly height: number,
      ) {}

      getContext(...args: unknown[]): unknown {
        asked.push(args);
        return {
          drawImage: vi.fn(),
          getImageData: (...area: number[]) => {
            reads.push(area);
            return { data: new Uint8ClampedArray(10 * 20 * 4) };
          },
        };
      }
    }
    vi.stubGlobal('OffscreenCanvas', FakeCanvas);
    await readPixels(new Blob(['x']));
    expect(asked).toEqual([['2d', { willReadFrequently: true }]]);
    expect(reads).toEqual([[0, 0, 10, 20]]);
  });

  it('takes 50 MiB and not a byte more', async () => {
    expect(MAX_IMAGE_BYTES).toBe(52_428_800);
    await expect(readPixels({ size: 52_428_801 } as Blob)).rejects.toMatchObject({
      code: 'too-large',
    });
  });

  it('keeps a copy of at most 96 pixels on the longer side', () => {
    expect(scaledSize(96, 96)).toEqual({ width: 96, height: 96 });
    expect(scaledSize(97, 97)).toEqual({ width: 96, height: 96 });
    expect(scaledSize(960, 480)).toEqual({ width: 96, height: 48 });
  });
});
