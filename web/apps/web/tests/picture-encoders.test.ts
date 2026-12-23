import { describe, expect, it } from 'vitest';
import { encodeG4, encodeJbig2, encodeJpeg2000, type Bilevel } from './picture-encoders.ts';
import { packSamples } from './picture-kinds.ts';
import { decodeG4, decodeJbig2, decodeJpeg2000 } from './pdfjs-decoders.ts';
import { random, whole } from './raster-helpers.ts';

/**
 * The encoders that make the test pictures of issue #294 are only worth something when another
 * program reads what they write: here the decoders of pdf.js do, and every pixel must come back.
 */

/** Rows of runs of random lengths, short and long ones, so that every table of the codes is used. */
function runs(width: number, height: number, seed: number): Bilevel {
  const next = random(seed);
  const data = new Uint8Array(width * height);
  for (let y = 0; y < height; y += 1) {
    let x = 0;
    let colour = 0;
    while (x < width) {
      const length = Math.floor(next() ** 3 * width) + (x === 0 ? 0 : 1);
      data.fill(colour, y * width + x, y * width + Math.min(width, x + length));
      x += length;
      colour = 1 - colour;
    }
  }
  return { width, height, data };
}

describe('the encoders of the test pictures', () => {
  it('write black-and-white pictures that come back bit for bit from CCITT group 4 and JBIG2', async () => {
    for (const [width, height, seed] of [
      [3000, 120, 1],
      [333, 77, 2],
      [32, 32, 3],
    ] as const) {
      const picture = runs(width, height, seed);
      const packed = packSamples(picture.data, width, height, 1);
      expect(Buffer.from(await decodeG4(encodeG4(picture), width, height)).equals(packed)).toBe(
        true,
      );
      const white = await decodeJbig2(encodeJbig2(picture), width, height);
      expect(Buffer.from(white.map((byte) => 255 - byte)).equals(packed)).toBe(true);
    }
  });

  it('write JPEG 2000 without loss, as a bare stream and as a file, in one, three and four components', async () => {
    const next = random(4);
    for (const [width, height, components, colour] of [
      [150, 70, 3, undefined],
      [150, 70, 3, 16],
      [97, 33, 1, 17],
      [40, 40, 4, undefined],
    ] as const) {
      const samples = Uint8Array.from({ length: width * height * components }, (_, at) =>
        at % 3 === 0 ? whole(next, 0, 255) : at & 255,
      );
      const file = encodeJpeg2000(samples, width, height, {
        components,
        ...(colour === undefined ? {} : { colour }),
      });
      expect(Buffer.from(await decodeJpeg2000(file, components)).equals(samples)).toBe(true);
    }
  });
});
