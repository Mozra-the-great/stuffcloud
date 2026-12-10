import { describe, expect, it } from 'vitest';
import {
  CROP_PRESETS,
  flip,
  isOrientation,
  isUnchanged,
  orientedSize,
  ratioOf,
  rotate,
  sourcePoint,
  turnAngle,
  UNCHANGED,
  type Orientation,
  type Turns,
} from '../../src/tools/image-edit/geometry.ts';

const every: Orientation[] = [0, 1, 2, 3].flatMap((turns) =>
  [false, true].map((mirrored) => ({ turns: turns as Turns, mirrored })),
);

describe('rotate and flip (the group of eight)', () => {
  it('turns a quarter clockwise or anticlockwise and keeps the mirror', () => {
    expect(rotate(UNCHANGED, 'clockwise')).toEqual({ turns: 1, mirrored: false });
    expect(rotate(UNCHANGED, 'anticlockwise')).toEqual({ turns: 3, mirrored: false });
    expect(rotate({ turns: 3, mirrored: true }, 'clockwise')).toEqual({ turns: 0, mirrored: true });
    expect(rotate({ turns: 0, mirrored: true }, 'anticlockwise')).toEqual({
      turns: 3,
      mirrored: true,
    });
  });

  it('mirrors left to right: the turns run the other way', () => {
    expect(flip(UNCHANGED, 'horizontal')).toEqual({ turns: 0, mirrored: true });
    expect(flip({ turns: 1, mirrored: false }, 'horizontal')).toEqual({ turns: 3, mirrored: true });
    expect(flip({ turns: 2, mirrored: true }, 'horizontal')).toEqual({ turns: 2, mirrored: false });
  });

  it('mirrors top to bottom: a half turn and a mirror', () => {
    expect(flip(UNCHANGED, 'vertical')).toEqual({ turns: 2, mirrored: true });
    expect(flip({ turns: 1, mirrored: false }, 'vertical')).toEqual({ turns: 1, mirrored: true });
    expect(flip({ turns: 3, mirrored: true }, 'vertical')).toEqual({ turns: 3, mirrored: false });
  });

  it('is undone by four turns and by two flips of the same kind', () => {
    for (const start of every) {
      let turned = start;
      for (let n = 0; n < 4; n += 1) {
        turned = rotate(turned, 'clockwise');
      }
      expect(turned).toEqual(start);
      expect(rotate(rotate(start, 'clockwise'), 'anticlockwise')).toEqual(start);
      expect(flip(flip(start, 'horizontal'), 'horizontal')).toEqual(start);
      expect(flip(flip(start, 'vertical'), 'vertical')).toEqual(start);
    }
  });

  it('makes a half turn of the two flips together, in either order', () => {
    for (const start of every) {
      const both = flip(flip(start, 'horizontal'), 'vertical');
      expect(both).toEqual(flip(flip(start, 'vertical'), 'horizontal'));
      expect(both).toEqual(rotate(rotate(start, 'clockwise'), 'clockwise'));
    }
  });

  it('reaches all eight states from the start with turns and one flip', () => {
    const seen = new Set<string>();
    let state: Orientation = UNCHANGED;
    for (const mirror of [false, true]) {
      for (let n = 0; n < 4; n += 1) {
        seen.add(JSON.stringify(state));
        state = rotate(state, 'clockwise');
      }
      state = flip(state, 'horizontal');
      expect(mirror || seen.size === 4).toBe(true);
    }
    expect(seen.size).toBe(8);
  });

  it('says what is unchanged', () => {
    expect(every.filter(isUnchanged)).toEqual([UNCHANGED]);
  });
});

describe('orientedSize', () => {
  it('swaps the sides on an odd number of quarter turns', () => {
    expect(orientedSize({ turns: 0, mirrored: false }, 30, 20)).toEqual({ width: 30, height: 20 });
    expect(orientedSize({ turns: 1, mirrored: false }, 30, 20)).toEqual({ width: 20, height: 30 });
    expect(orientedSize({ turns: 2, mirrored: true }, 30, 20)).toEqual({ width: 30, height: 20 });
    expect(orientedSize({ turns: 3, mirrored: true }, 30, 20)).toEqual({ width: 20, height: 30 });
  });
});

describe('sourcePoint', () => {
  // The stored picture is 3 wide and 2 high; the corners of the shown one are asked for.
  const corners = (orientation: Orientation): [number, number][] => {
    const { width, height } = orientedSize(orientation, 3, 2);
    return (
      [
        [0, 0],
        [width - 1, 0],
        [0, height - 1],
        [width - 1, height - 1],
      ] as const
    ).map(([x, y]) => {
      const point = sourcePoint(orientation, 3, 2, x, y);
      return [point.x, point.y];
    });
  };

  it.each([
    [
      { turns: 0, mirrored: false },
      [
        [0, 0],
        [2, 0],
        [0, 1],
        [2, 1],
      ],
    ],
    [
      { turns: 1, mirrored: false },
      [
        [0, 1],
        [0, 0],
        [2, 1],
        [2, 0],
      ],
    ],
    [
      { turns: 2, mirrored: false },
      [
        [2, 1],
        [0, 1],
        [2, 0],
        [0, 0],
      ],
    ],
    [
      { turns: 3, mirrored: false },
      [
        [2, 0],
        [2, 1],
        [0, 0],
        [0, 1],
      ],
    ],
    [
      { turns: 0, mirrored: true },
      [
        [2, 0],
        [0, 0],
        [2, 1],
        [0, 1],
      ],
    ],
    [
      { turns: 1, mirrored: true },
      [
        [2, 1],
        [2, 0],
        [0, 1],
        [0, 0],
      ],
    ],
    [
      { turns: 2, mirrored: true },
      [
        [0, 1],
        [2, 1],
        [0, 0],
        [2, 0],
      ],
    ],
    [
      { turns: 3, mirrored: true },
      [
        [0, 0],
        [0, 1],
        [2, 0],
        [2, 1],
      ],
    ],
  ] as [Orientation, [number, number][]][])(
    'finds the corners of the picture shown as %j',
    (orientation, expected) => {
      expect(corners(orientation)).toEqual(expected);
    },
  );

  it('visits every pixel of the stored picture exactly once', () => {
    for (const orientation of every) {
      const shown = orientedSize(orientation, 5, 3);
      const seen = new Set<string>();
      for (let y = 0; y < shown.height; y += 1) {
        for (let x = 0; x < shown.width; x += 1) {
          const point = sourcePoint(orientation, 5, 3, x, y);
          expect(point.x).toBeGreaterThanOrEqual(0);
          expect(point.x).toBeLessThan(5);
          expect(point.y).toBeGreaterThanOrEqual(0);
          expect(point.y).toBeLessThan(3);
          seen.add(`${String(point.x)},${String(point.y)}`);
        }
      }
      expect(seen.size).toBe(15);
    }
  });
});

describe('isOrientation', () => {
  it('accept what the tool makes', () => {
    for (const orientation of every) {
      expect(isOrientation(orientation)).toBe(true);
    }
  });

  it('refuse everything else', () => {
    for (const value of [
      undefined,
      null,
      'x',
      4,
      {},
      { turns: 4, mirrored: false },
      { turns: -1, mirrored: false },
      { turns: 1.5, mirrored: false },
      { turns: '1', mirrored: false },
      { turns: 1, mirrored: 'no' },
      { turns: 1 },
      { mirrored: true },
    ]) {
      expect(isOrientation(value), JSON.stringify(value)).toBe(false);
    }
  });
});

describe('turnAngle', () => {
  it('is a quarter turn clockwise for every turn, whatever the mirror', () => {
    expect(
      [0, 1, 2, 3].map((turns) => turnAngle({ turns: turns as Turns, mirrored: false })),
    ).toEqual([0, 90, 180, 270]);
    expect(turnAngle({ turns: 3, mirrored: true })).toBe(270);
    expect(turnAngle({ turns: 0, mirrored: true })).toBe(0);
  });

  it('follows rotate: four quarter turns clockwise count 90, 180, 270 and 0 again', () => {
    let at: Orientation = UNCHANGED;
    const seen: number[] = [];
    for (let n = 0; n < 4; n += 1) {
      at = rotate(at, 'clockwise');
      seen.push(turnAngle(at));
    }
    expect(seen).toEqual([90, 180, 270, 0]);
  });
});

describe('crop presets', () => {
  it('lists the six presets, four of them with a ratio', () => {
    expect(CROP_PRESETS).toEqual(['free', 'original', '1:1', '4:3', '3:2', '16:9']);
    expect(ratioOf('free')).toBeUndefined();
    expect(ratioOf('original')).toBeUndefined();
    expect(ratioOf('1:1')).toEqual({ width: 1, height: 1 });
    expect(ratioOf('4:3')).toEqual({ width: 4, height: 3 });
    expect(ratioOf('3:2')).toEqual({ width: 3, height: 2 });
    expect(ratioOf('16:9')).toEqual({ width: 16, height: 9 });
  });
});
