import { PDFArray, PDFDocument, PDFName, PDFRawStream, PDFStream } from 'pdf-lib';
import { describe, expect, it, vi } from 'vitest';
import { sniffImage } from '../../src/images/sniff.ts';
import { compressPdf } from '../../src/tools/pdf-compress/compress.ts';
import type { Report } from '../../src/tools/pdf-compress/types.ts';
import { iccProfile, SRGB, WIDE } from '../metadata-builders.ts';
import { nodeCodec } from '../pdf-compress-codec.ts';
import {
  colourPdf,
  distance,
  greyProfile,
  shownColours,
  type Coding,
  type Colour,
  type ColourPicture,
} from '../pdf-compress-colours.ts';
import { random } from '../raster-helpers.ts';

// The colours a page shows before and after, read by pdf.js with its colour engine (issue #345). The
// codec of these tests never looks at the profile of a JPEG; what a browser does with one is in
// e2e/specs/pdf-compress-colour.spec.ts.

/** What a saved JPEG may move the mean of a quarter by, in levels of 255. */
const CLOSE = 3;
/** A shift a person sees: more than any JPEG here causes. */
const FAR = 8;

const wide = iccProfile(WIDE);
const srgb = iccProfile();
const CODINGS: readonly Coding[] = ['jpeg', 'raw', 'jpeg2000', 'indexed'];

async function run(
  original: Uint8Array<ArrayBuffer>,
): Promise<{ readonly bytes: Uint8Array<ArrayBuffer>; readonly report: Report }> {
  const output = await compressPdf(new Blob([original]), 'medium', { codec: nodeCodec }, vi.fn());
  if (!output.ok) {
    throw new Error(output.issue);
  }
  return { bytes: Uint8Array.from(output.bytes), report: output.report };
}

async function picturesOf(bytes: Uint8Array): Promise<readonly PDFRawStream[]> {
  const document = await PDFDocument.load(bytes, { updateMetadata: false });
  return document.context
    .enumerateIndirectObjects()
    .flatMap(([, object]) =>
      object instanceof PDFRawStream &&
      object.dict.get(PDFName.of('Subtype')) === PDFName.of('Image')
        ? [object]
        : [],
    );
}

describe('colours of a picture with a profile', () => {
  /** Compresses the pictures and says how far the colours of each moved, and which it showed before. */
  async function moved(pictures: readonly ColourPicture[]): Promise<{
    readonly before: readonly (readonly Colour[])[];
    readonly distances: readonly number[];
  }> {
    const original = await colourPdf(pictures);
    const { bytes, report } = await run(original);
    expect(report).toMatchObject({ recompressed: pictures.length, untouched: 0 });
    const before = await shownColours(original);
    const after = await shownColours(bytes);
    expect(after).toHaveLength(pictures.length);
    return { before, distances: before.map((colours, at) => distance(colours, after[at])) };
  }

  it.each(CODINGS)('shows the same colours after the compression: %s', async (coding) => {
    const { before, distances } = await moved([
      { coding },
      { coding, profile: srgb },
      { coding, profile: wide },
    ]);
    expect(Math.max(...distances), distances.join(', ')).toBeLessThanOrEqual(CLOSE);
    // The reader does use the profile: without it the same numbers are other colours.
    expect(distance(before[0], before[2])).toBeGreaterThan(FAR);
  });

  it('leaves a picture alone whose profile does not fit its components or is broken, and counts it', async () => {
    const original = await colourPdf([
      { coding: 'jpeg', profile: greyProfile() },
      { coding: 'raw', profile: greyProfile() },
      { coding: 'jpeg', profile: wide.slice(0, 10) },
      { coding: 'raw', profile: new Uint8Array(0) },
      { coding: 'raw', components: 1, profile: srgb },
      { coding: 'jpeg', components: 1, profile: greyProfile().slice(0, 10) },
    ]);
    const { bytes, report } = await run(original);
    expect(report).toMatchObject({ pictures: 6, recompressed: 0, kept: 0, untouched: 6 });
    expect(await shownColours(bytes)).toEqual(await shownColours(original));
  });

  it('holds for any primaries between those of sRGB and Display P3', async () => {
    // (Not beyond: a colour outside sRGB is cut off by the reader, and then the mean of its grain moves.)
    const next = random(345);
    const pictures = Array.from({ length: 8 }, (_, n): ColourPicture => {
      const primaries = SRGB.map(([x, y, z], at) => {
        const share = next();
        const [wideX, wideY, wideZ] = WIDE[at] ?? [x, y, z];
        return [x + share * (wideX - x), y + share * (wideY - y), z + share * (wideZ - z)] as const;
      });
      return { coding: n % 2 === 0 ? 'jpeg' : 'raw', profile: iccProfile(primaries) };
    });
    const { distances } = await moved(pictures);
    expect(Math.max(...distances), distances.join(', ')).toBeLessThanOrEqual(CLOSE);
  });

  it.each(CODINGS)('shows the same greys after the compression: %s', async (coding) => {
    const grey = { coding, components: 1 } as const;
    const pictures = [
      { ...grey, coding: 'raw' },
      { ...grey, profile: greyProfile() },
      { ...grey, gamma: 1.4 },
    ] as const;
    const { before, distances } = await moved(pictures);
    expect(Math.max(...distances), distances.join(', ')).toBeLessThanOrEqual(CLOSE);
    // As device grey (what the first picture is) the same numbers are shown much lighter or darker.
    expect(distance(before[0], before[1])).toBeGreaterThan(FAR);
    expect(distance(before[0], before[2])).toBeGreaterThan(FAR);
  });

  it('writes a grey picture with a profile with one component, and one in device grey with three', async () => {
    const original = await colourPdf([
      { coding: 'raw', components: 1, profile: greyProfile() },
      { coding: 'raw', components: 1 },
    ]);
    const { bytes } = await run(original);
    const saved = await picturesOf(bytes);
    expect(saved.map(({ dict }) => dict.get(PDFName.of('Filter')))).toEqual([
      PDFName.of('DCTDecode'),
      PDFName.of('DCTDecode'),
    ]);
    expect(saved.map(({ contents }) => sniffImage(contents)?.channels)).toEqual([1, 3]);
  });

  it('refers to the profile the file had, and writes nothing of it anew', async () => {
    const original = await colourPdf([{ coding: 'jpeg', profile: wide }]);
    const { bytes } = await run(original);
    const document = await PDFDocument.load(bytes, { updateMetadata: false });
    const [picture] = await picturesOf(bytes);
    const space = picture?.dict.get(PDFName.of('ColorSpace'));
    const entries = document.context.lookup(space, PDFArray);
    expect(entries.get(0)).toBe(PDFName.of('ICCBased'));
    const profile = document.context.lookup(entries.get(1), PDFStream);
    expect(Buffer.from(profile.getContents()).equals(wide)).toBe(true);
  });
});

describe('distance', () => {
  it('is the largest difference of one channel, and endless when a colour is missing', () => {
    const four = (level: number): Colour[] =>
      Array.from({ length: 4 }, () => [level, 5, 5] as const);
    expect(distance(four(5), four(5))).toBe(0);
    expect(distance(four(5), four(9))).toBe(4);
    expect(distance(four(5), [])).toBe(Number.POSITIVE_INFINITY);
    expect(distance(undefined, four(5))).toBe(Number.POSITIVE_INFINITY);
  });
});
