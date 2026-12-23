import { deflateSync } from 'node:zlib';
import type { Bilevel } from './picture-encoders.ts';
import { random, type Pixels } from './pdf-compress-fixtures.ts';

/**
 * Pictures of the kinds of issue #294 (black and white, indexed, CMYK), made from the pictures of
 * the fixed test set by code. The measurement (perf/pdf-compress-kinds.ts) and the tests share them.
 */

const at = (data: ArrayLike<number>, index: number): number => data[index] ?? 0;

function grey(pixels: Pixels, pixel: number): number {
  const { data } = pixels;
  return (
    (at(data, pixel * 4) * 299 + at(data, pixel * 4 + 1) * 587 + at(data, pixel * 4 + 2) * 114) /
    1000
  );
}

/** What a scanner in black-and-white mode makes: dark is black, light is white. */
export function threshold(pixels: Pixels, limit = 128): Bilevel {
  const { width, height } = pixels;
  const data = Uint8Array.from({ length: width * height }, (_, n) =>
    grey(pixels, n) < limit ? 1 : 0,
  );
  return { width, height, data };
}

/** The colours of a palette, three bytes each. */
export type Palette = Uint8Array;

/** An even palette of `red` x `green` x `blue` steps. */
export function evenPalette(red: number, green: number, blue: number): Palette {
  const step = (index: number, count: number): number =>
    count === 1 ? 128 : Math.round((index * 255) / (count - 1));
  const colours: number[] = [];
  for (let r = 0; r < red; r += 1) {
    for (let g = 0; g < green; g += 1) {
      for (let b = 0; b < blue; b += 1) {
        colours.push(step(r, red), step(g, green), step(b, blue));
      }
    }
  }
  return Uint8Array.from(colours);
}

/** `count` greys from black to white. */
export function greyPalette(count: number): Palette {
  return Uint8Array.from({ length: count * 3 }, (_, n) =>
    Math.round((Math.floor(n / 3) * 255) / (count - 1)),
  );
}

/** `count` colours taken from the picture itself: a palette that fits it, as a program that reduces colours makes one. */
export function ownPalette(pixels: Pixels, count: number): Palette {
  const buckets = new Map<number, number[]>();
  for (let n = 0; n < pixels.width * pixels.height; n += 7) {
    const colour = [0, 1, 2].map((c) => at(pixels.data, n * 4 + c));
    const key = colour.reduce((all, value) => all * 32 + (value >> 3), 0);
    const bucket = buckets.get(key) ?? [0, 0, 0, 0];
    buckets.set(key, [at(bucket, 0) + 1, ...colour.map((value, c) => at(bucket, c + 1) + value)]);
  }
  // Half of the places go to the most frequent colours, the others are spread over the rest.
  const sorted = [...buckets.values()].sort((a, b) => at(b, 0) - at(a, 0));
  const half = Math.ceil(count / 2);
  const rest = sorted.slice(half);
  const chosen = sorted.slice(0, half);
  for (let n = 0; n < count - half; n += 1) {
    const bucket = rest[Math.floor((n * rest.length) / (count - half))];
    if (bucket !== undefined) {
      chosen.push(bucket);
    }
  }
  return Uint8Array.from(
    chosen.flatMap((bucket) => [1, 2, 3].map((c) => Math.round(at(bucket, c) / at(bucket, 0)))),
  );
}

/** Every pixel as the number of its nearest colour; `dither` spreads the error over the neighbours (Floyd-Steinberg). */
export function toIndexed(pixels: Pixels, palette: Palette, dither: boolean): Uint8Array {
  const { width, height } = pixels;
  const out = new Uint8Array(width * height);
  const error = new Float32Array((width + 2) * (height + 1) * 3);
  const near = new Map<number, number>();
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const place = (y * (width + 2) + x + 1) * 3;
      const wanted = [0, 1, 2].map((c) =>
        Math.min(
          255,
          Math.max(0, Math.round(at(pixels.data, (y * width + x) * 4 + c) + at(error, place + c))),
        ),
      );
      const key = at(wanted, 0) * 65536 + at(wanted, 1) * 256 + at(wanted, 2);
      let best = near.get(key);
      if (best === undefined) {
        let distance = Number.POSITIVE_INFINITY;
        best = 0;
        for (let n = 0; n < palette.length / 3; n += 1) {
          const now =
            (at(palette, n * 3) - at(wanted, 0)) ** 2 +
            (at(palette, n * 3 + 1) - at(wanted, 1)) ** 2 +
            (at(palette, n * 3 + 2) - at(wanted, 2)) ** 2;
          if (now < distance) {
            distance = now;
            best = n;
          }
        }
        near.set(key, best);
      }
      out[y * width + x] = best;
      if (dither) {
        for (const c of [0, 1, 2]) {
          const off = at(wanted, c) - at(palette, best * 3 + c);
          const below = place + (width + 2) * 3;
          error[place + 3 + c] = at(error, place + 3 + c) + (off * 7) / 16;
          error[below - 3 + c] = at(error, below - 3 + c) + (off * 3) / 16;
          error[below + c] = at(error, below + c) + (off * 5) / 16;
          error[below + 3 + c] = at(error, below + 3 + c) + off / 16;
        }
      }
    }
  }
  return out;
}

/** One sample a pixel packed into `bits` (1, 2, 4 or 8) each, every row filled up to a whole byte, as a PDF stores them. */
export function packSamples(
  samples: ArrayLike<number>,
  width: number,
  height: number,
  bits: number,
): Uint8Array<ArrayBuffer> {
  const row = Math.ceil((width * bits) / 8);
  const out = new Uint8Array(row * height);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const place = y * row + ((x * bits) >> 3);
      out[place] = at(out, place) | (at(samples, y * width + x) << (8 - bits - ((x * bits) % 8)));
    }
  }
  return out;
}

/** A drawing as an office program or a plotting library exports one: flat areas, thin lines, small letters, few colours. */
export function drawing(width: number, height: number, seed: number): Pixels {
  const next = random(seed);
  const data = new Uint8Array(width * height * 4).fill(255);
  const paint = (x: number, y: number, w: number, h: number, colour: readonly number[]): void => {
    for (let row = Math.max(0, y); row < Math.min(height, y + h); row += 1) {
      for (let column = Math.max(0, x); column < Math.min(width, x + w); column += 1) {
        data.set(colour, (row * width + column) * 4);
      }
    }
  };
  const colours = [
    [31, 119, 180],
    [255, 127, 14],
    [44, 160, 44],
    [214, 39, 40],
    [148, 103, 189],
  ];
  const base = Math.round(height * 0.6);
  for (let line = 0; line < 8; line += 1) {
    paint(60, Math.round((base * line) / 8), width - 80, 2, [204, 204, 204]);
  }
  const bars = Math.floor((width - 120) / 60);
  for (let bar = 0; bar < bars; bar += 1) {
    const tall = Math.round(next() * base * 0.9);
    paint(70 + bar * 60, base - tall, 40, tall, colours[bar % colours.length] ?? []);
  }
  for (let y = base + 40; y < height - 40; y += 36) {
    for (let x = 60; x < width - 40; x += 16) {
      if (next() < 0.8) {
        paint(x, y, 3, 22, [30, 30, 30]);
        paint(x + 3, y + Math.floor(next() * 3) * 9, 8, 3, [30, 30, 30]);
      }
    }
  }
  return { width, height, data };
}

/** The picture as cyan, magenta, yellow and black (0: no ink), the black taken out of the three colours. */
export function toCmyk(pixels: Pixels): Uint8Array<ArrayBuffer> {
  const count = pixels.width * pixels.height;
  const out = new Uint8Array(count * 4);
  for (let n = 0; n < count; n += 1) {
    const rgb = [0, 1, 2].map((c) => at(pixels.data, n * 4 + c));
    const most = Math.max(...rgb);
    for (const c of [0, 1, 2]) {
      out[n * 4 + c] = most === 0 ? 0 : Math.round((255 * (most - at(rgb, c))) / most);
    }
    out[n * 4 + 3] = 255 - most;
  }
  return out;
}

export const flate = (data: Uint8Array): Uint8Array<ArrayBuffer> =>
  new Uint8Array(deflateSync(data, { level: 6 }));
