import type { Raster } from '../src/images/raster.ts';

/**
 * The fixed test set of the background remover (ADR 0024): five pictures of 512 x 384 pixels, an
 * object of a known shape with a textured fill on a gradient, a noisy or a checkered background. They
 * are generated here from a seeded random source, so there is nothing to license and the set is
 * the same on every machine. `mask` is the truth: 1 inside the object.
 */

export const SET_WIDTH = 512;
export const SET_HEIGHT = 384;

export interface SetPicture {
  readonly name: string;
  readonly raster: Raster;
  readonly mask: Uint8Array;
}

/** mulberry32: the same numbers for the same seed. */
function random(seed: number): () => number {
  let state = seed >>> 0;
  return (): number => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

type Shape = (x: number, y: number) => boolean;

const SHAPES: Readonly<Record<string, Shape>> = {
  blob: (x, y) =>
    ((x - 256) / 140) ** 2 + ((y - 200) / 110) ** 2 < 1 ||
    ((x - 330) / 60) ** 2 + ((y - 110) / 55) ** 2 < 1,
  star: (x, y) => {
    const dx = x - 256;
    const dy = y - 192;
    return Math.hypot(dx, dy) < 70 + 80 * (0.5 + 0.5 * Math.cos(5 * Math.atan2(dy, dx)));
  },
  figure: (x, y) => {
    const head = ((x - 256) / 40) ** 2 + ((y - 90) / 40) ** 2 < 1;
    const body = Math.abs(x - 256) < 50 && y > 125 && y < 270;
    const arms = y > 140 && y < 170 && Math.abs(x - 256) < 120;
    const legs = y >= 270 && y < 360 && (Math.abs(x - 226) < 20 || Math.abs(x - 286) < 20);
    return head || body || arms || legs;
  },
  ring: (x, y) => {
    const r = Math.hypot(x - 256, y - 192);
    return r < 140 && r > 70;
  },
  rounded: (x, y) =>
    Math.hypot(Math.max(Math.abs(x - 256) - 100, 0), Math.max(Math.abs(y - 192) - 60, 0)) < 60,
};

const BACKGROUNDS = ['gradient', 'noise', 'checker', 'gradient', 'noise'] as const;

/** The five pictures of the set. */
export function backgroundSet(): SetPicture[] {
  return Object.entries(SHAPES).map(([name, shape], index) => {
    const next = random(index + 1);
    const kind = BACKGROUNDS[index] ?? 'gradient';
    const from = [next() * 255, next() * 255, next() * 255];
    const to = [next() * 255, next() * 255, next() * 255];
    const fill = [next() * 255, next() * 255, next() * 255];
    const data = new Uint8ClampedArray(SET_WIDTH * SET_HEIGHT * 4);
    const mask = new Uint8Array(SET_WIDTH * SET_HEIGHT);
    for (let y = 0; y < SET_HEIGHT; y += 1) {
      for (let x = 0; x < SET_WIDTH; x += 1) {
        const inside = shape(x, y);
        mask[y * SET_WIDTH + x] = inside ? 1 : 0;
        let t = 0.5;
        if (kind === 'gradient') {
          t = x / SET_WIDTH;
        } else if (kind === 'checker') {
          t = (((x >> 5) + (y >> 5)) & 1) * 0.6 + 0.2;
        }
        for (let channel = 0; channel < 3; channel += 1) {
          const background =
            (from[channel] ?? 0) * (1 - t) +
            (to[channel] ?? 0) * t +
            (kind === 'noise' ? (next() - 0.5) * 90 : 0);
          const object =
            0.75 * (fill[channel] ?? 0) +
            0.25 * 255 * (0.5 + 0.5 * Math.sin((x + y * 1.3) / 9 + channel)) +
            (next() - 0.5) * 20;
          data[(y * SET_WIDTH + x) * 4 + channel] = inside ? object : background;
        }
        data[(y * SET_WIDTH + x) * 4 + 3] = 255;
      }
    }
    return {
      name: `${name}-${kind}`,
      raster: { width: SET_WIDTH, height: SET_HEIGHT, data },
      mask,
    };
  });
}

/** How well `alpha` (0 to 255 for each pixel) finds the object: the overlap of the two areas over their union (at 50 %), and the average distance from the truth. */
export function scoreMatte(
  alpha: ArrayLike<number>,
  mask: Uint8Array,
): { readonly iou: number; readonly error: number } {
  let both = 0;
  let either = 0;
  let distance = 0;
  for (let at = 0; at < mask.length; at += 1) {
    const value = (alpha[at] ?? 0) / 255;
    const truth = mask[at] ?? 0;
    const found = value >= 0.5 ? 1 : 0;
    both += found & truth;
    either += found | truth;
    distance += Math.abs(value - truth);
  }
  return { iou: both / either, error: distance / mask.length };
}
