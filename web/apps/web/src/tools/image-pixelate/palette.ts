import { valueAt, type Raster } from '../../images/raster.ts';

/**
 * Colours as whole numbers (`red << 16 | green << 8 | blue`) and the palette of a picture: the colours
 * a limited result is made of. Everything here is integer arithmetic with fixed tie-breaks, so the
 * same picture gives the same palette in every browser, every time (ADR 0024).
 */

export type Histogram = ReadonlyMap<number, number>;

export function pack(red: number, green: number, blue: number): number {
  return (red << 16) | (green << 8) | blue;
}

export function unpack(colour: number): [number, number, number] {
  return [(colour >> 16) & 255, (colour >> 8) & 255, colour & 255];
}

/** How often each colour occurs among the opaque pixels of `grid`. */
export function histogramOf(grid: Raster): Histogram {
  const counts = new Map<number, number>();
  const { data } = grid;
  // Stryker disable next-line EqualityOperator: with `<=` the pass at `at === data.length` reads an opacity of 0 (past the end), which is not 255, and does nothing.
  for (let at = 0; at < data.length; at += 4) {
    if (valueAt(data, at + 3) === 255) {
      const colour = pack(valueAt(data, at), valueAt(data, at + 1), valueAt(data, at + 2));
      counts.set(colour, (counts.get(colour) ?? 0) + 1);
    }
  }
  return counts;
}

interface Entry {
  readonly colour: number;
  readonly count: number;
}

/** How far apart the colours of a box are in `channel` (0 red, 1 green, 2 blue). */
function spread(box: readonly Entry[], channel: number): number {
  let low = 255;
  let high = 0;
  for (const { colour } of box) {
    const value = valueAt(unpack(colour), channel);
    low = Math.min(low, value);
    high = Math.max(high, value);
  }
  return high - low;
}

/** The channel a box is widest in, and how wide; the first of equally wide channels wins (red, green, blue). */
function widest(box: readonly Entry[]): { readonly channel: number; readonly range: number } {
  const ranges = [0, 1, 2].map((channel) => spread(box, channel));
  const range = Math.max(...ranges);
  return { channel: ranges.indexOf(range), range };
}

/** Cuts a box in two along `channel`, so that each half holds about half of the pixels. */
function split(box: readonly Entry[], channel: number): [Entry[], Entry[]] {
  const sorted = box.toSorted(
    (a, b) =>
      valueAt(unpack(a.colour), channel) - valueAt(unpack(b.colour), channel) ||
      a.colour - b.colour,
  );
  const total = sorted.reduce((sum, { count }) => sum + count, 0);
  let seen = 0;
  // Both halves keep at least one colour, so the cut is never before the second or after the last colour.
  let cut = sorted.length - 1;
  for (const [at, { count }] of sorted.slice(0, -1).entries()) {
    seen += count;
    if (seen * 2 >= total) {
      cut = at + 1;
      break;
    }
  }
  return [sorted.slice(0, cut), sorted.slice(cut)];
}

/** The average colour of a box, each colour as often as it occurs. */
function mean(box: readonly Entry[]): number {
  let weight = 0;
  let red = 0;
  let green = 0;
  let blue = 0;
  for (const { colour, count } of box) {
    const [r, g, b] = unpack(colour);
    weight += count;
    red += r * count;
    green += g * count;
    blue += b * count;
  }
  return pack(Math.round(red / weight), Math.round(green / weight), Math.round(blue / weight));
}

/**
 * At most `limit` colours that stand for the colours of `histogram` (median cut: the colours are
 * put in one box, and the box that is widest in some channel is cut in two at the middle pixel,
 * until there are `limit` boxes; each box becomes its average). Colours that fit within the limit
 * are kept as they are. The palette is sorted, and the same histogram always gives the same one.
 */
export function buildPalette(histogram: Histogram, limit: number): number[] {
  const entries: Entry[] = [...histogram]
    .map(([colour, count]) => ({ colour, count }))
    .toSorted((a, b) => a.colour - b.colour);
  // Stryker disable next-line EqualityOperator: with `<` a picture of exactly `limit` colours is cut into `limit` boxes of one colour each, whose averages are those colours: the same palette.
  if (entries.length <= limit) {
    return entries.map(({ colour }) => colour);
  }
  let boxes: Entry[][] = [entries];
  while (boxes.length < limit) {
    // The first of equally wide boxes is cut. A box of one colour is 0 wide and every box of more colours is wider.
    const ranges = boxes.map((box) => widest(box).range);
    const pick = ranges.indexOf(Math.max(...ranges));
    const box = boxes[pick];
    // Stryker disable next-line ConditionalExpression,BlockStatement: there are fewer boxes than colours here, so one box holds two colours and `pick` is a box; the check only narrows the type.
    if (box === undefined) {
      break;
    }
    const [low, high] = split(box, widest(box).channel);
    boxes = [...boxes.slice(0, pick), low, high, ...boxes.slice(pick + 1)];
  }
  return boxes.map(mean).toSorted((a, b) => a - b);
}

/** The index of the palette colour closest to (`red`, `green`, `blue`): the first one wins a tie. */
export function nearest(
  palette: readonly number[],
  red: number,
  green: number,
  blue: number,
): number {
  let best = 0;
  let bestDistance = Infinity;
  palette.forEach((colour, at) => {
    const [r, g, b] = unpack(colour);
    const distance = (r - red) ** 2 + (g - green) ** 2 + (b - blue) ** 2;
    if (distance < bestDistance) {
      best = at;
      bestDistance = distance;
    }
  });
  return best;
}
