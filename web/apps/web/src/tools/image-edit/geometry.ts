/**
 * The geometry of an edit, as plain numbers: how a picture is turned and mirrored (the eight ways
 * a rectangle can be put on itself, the dihedral group D4) and which part of the turned picture is
 * kept. No pixels here; `transform.ts` applies it. Coordinates are whole pixels, `x` to the right
 * and `y` downwards, from the top-left corner. The geometry of the crop rectangle itself (clamping,
 * dragging a corner, a ratio) is kern's (`SelectionFrame`, kern#233): only what is stuffcloud's is here.
 */

import type { SelectionRatio } from '@mozra-the-great/kern';

/** Quarter turns clockwise, after the mirroring. */
export type Turns = 0 | 1 | 2 | 3;

/**
 * How the stored picture is put on screen: mirrored left to right first when `mirrored`, then turned
 * clockwise by `turns` quarters. Eight values, and every rotation and flip a visitor applies, in any
 * order, is one of them (the group is closed, `flip` and `rotate` below keep it that way).
 */
export interface Orientation {
  readonly turns: Turns;
  readonly mirrored: boolean;
}

export const UNCHANGED: Orientation = { turns: 0, mirrored: false };

const TURNS: readonly Turns[] = [0, 1, 2, 3];

function turned(turns: number): Turns {
  return (((turns % 4) + 4) % 4) as Turns;
}

/** Whether `value` is an `Orientation` (what arrives through `postMessage` is only typed by trust). */
export function isOrientation(value: unknown): value is Orientation {
  if (typeof value !== 'object' || value === null) {
    return false;
  }
  const { turns, mirrored } = value as Readonly<Record<string, unknown>>;
  return TURNS.includes(turns as Turns) && typeof mirrored === 'boolean';
}

export function isUnchanged(orientation: Orientation): boolean {
  return orientation.turns === 0 && !orientation.mirrored;
}

/** Degrees clockwise the picture is turned by (after the mirroring): 0, 90, 180 or 270. */
export function turnAngle(orientation: Orientation): 0 | 90 | 180 | 270 {
  return (orientation.turns * 90) as 0 | 90 | 180 | 270;
}

/** The picture turned a quarter further, clockwise or anticlockwise, as the visitor sees it. */
export function rotate(
  orientation: Orientation,
  direction: 'clockwise' | 'anticlockwise',
): Orientation {
  return {
    turns: turned(orientation.turns + (direction === 'clockwise' ? 1 : 3)),
    mirrored: orientation.mirrored,
  };
}

/**
 * The picture mirrored left to right or top to bottom, as the visitor sees it (after the turns
 * already made). A mirror on top of a turn turns the other way round: `F R = R⁻¹ F`; a vertical
 * flip is a horizontal one after a half turn.
 */
export function flip(orientation: Orientation, axis: 'horizontal' | 'vertical'): Orientation {
  return {
    turns: turned((axis === 'horizontal' ? 0 : 2) - orientation.turns),
    mirrored: !orientation.mirrored,
  };
}

/** Width and height of a `width` x `height` picture once it is put on screen this way. */
export function orientedSize(
  orientation: Orientation,
  width: number,
  height: number,
): { readonly width: number; readonly height: number } {
  return orientation.turns % 2 === 0 ? { width, height } : { width: height, height: width };
}

/**
 * Where the pixel at (`x`, `y`) of the picture as put on screen comes from in the stored picture of
 * `width` x `height`: the inverse of the turn, then of the mirroring.
 */
export function sourcePoint(
  orientation: Orientation,
  width: number,
  height: number,
  x: number,
  y: number,
): { readonly x: number; readonly y: number } {
  let u: number;
  let v: number;
  switch (orientation.turns) {
    case 0:
      [u, v] = [x, y];
      break;
    case 1:
      [u, v] = [y, height - 1 - x];
      break;
    case 2:
      [u, v] = [width - 1 - x, height - 1 - y];
      break;
    case 3:
      [u, v] = [width - 1 - y, x];
  }
  return { x: orientation.mirrored ? width - 1 - u : u, y: v };
}

/** The crop presets of the tool. `free` and `original` have no ratio of their own. */
export type CropPreset = 'free' | 'original' | '1:1' | '4:3' | '3:2' | '16:9';

export const CROP_PRESETS: readonly CropPreset[] = [
  'free',
  'original',
  '1:1',
  '4:3',
  '3:2',
  '16:9',
];

const RATIOS: Readonly<Partial<Record<CropPreset, SelectionRatio>>> = {
  '1:1': { width: 1, height: 1 },
  '4:3': { width: 4, height: 3 },
  '3:2': { width: 3, height: 2 },
  '16:9': { width: 16, height: 9 },
};

/** The ratio a preset fixes, or `undefined` for `free` and `original`. */
export function ratioOf(preset: CropPreset): SelectionRatio | undefined {
  return RATIOS[preset];
}
