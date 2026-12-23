import { PDFDocument, PDFName, PDFRawStream } from 'pdf-lib';
import { describe, expect, it, vi } from 'vitest';
import type { Raster } from '../../src/images/raster.ts';
import { resizeRaster } from '../../src/images/resample.ts';
import { compressPdf } from '../../src/tools/pdf-compress/compress.ts';
import { PRESET_IDS, PRESETS } from '../../src/tools/pdf-compress/presets.ts';
import { psnr } from '../../src/tools/pdf-compress/quality.ts';
import { nodeCodec } from '../pdf-compress-codec.ts';
import { greyProfile } from '../pdf-compress-colours.ts';
import {
  imagesOf,
  makeMixedPdf,
  makeScanPdf,
  placeImage,
  SCAN_HEAVY,
  scanPicture,
} from '../pdf-compress-fixtures.ts';
import { flate } from '../picture-kinds.ts';

/**
 * The acceptance of issue #18 on the scan-heavy test file of the spike (ADR 0022): at least one
 * preset makes it at least 30 percent smaller without visible damage, here every preset does, and
 * the PSNR of every new picture against the original at the same size stays at or above the floor of
 * its preset. One page of the spike's scan, with its photograph (the fixture is deterministic), keeps the test short.
 */
const SCAN = { ...SCAN_HEAVY, pages: 1, photograph: true };
const scanned = makeScanPdf(SCAN);

/** The pictures of a PDF as they decode: JPEG streams of the file, in object order. */
async function decodedPictures(bytes: Uint8Array): Promise<readonly Raster[]> {
  const document = await PDFDocument.load(bytes, { updateMetadata: false });
  const found: Raster[] = [];
  for (const [, object] of document.context.enumerateIndirectObjects()) {
    if (
      object instanceof PDFRawStream &&
      object.dict.get(PDFName.of('Subtype')) === PDFName.of('Image')
    ) {
      found.push(await nodeCodec.decodeJpeg(Uint8Array.from(object.getContents())));
    }
  }
  return found;
}

describe('the scan-heavy file', () => {
  it('becomes at least 30 percent smaller with every preset, and the pictures stay above the floor of their preset', async () => {
    const original = await scanned;
    const before = await decodedPictures(original);
    expect(before).toHaveLength(1);
    const sizes: number[] = [];
    for (const id of PRESET_IDS) {
      const output = await compressPdf(new Blob([original]), id, { codec: nodeCodec }, vi.fn());
      expect(output.ok, id).toBe(true);
      if (!output.ok) {
        return;
      }
      sizes.push(output.bytes.length);
      expect(output.bytes.length, id).toBeLessThanOrEqual(original.length * 0.7);
      expect(output.report, id).toMatchObject({ pictures: 1, recompressed: 1, kept: 0 });
      expect(output.report.worstPsnr, id).toBeGreaterThanOrEqual(PRESETS[id].minPsnr);
      // The same measurement, apart from the report: new picture against the old one at the new size.
      const after = await decodedPictures(output.bytes);
      expect(after, id).toHaveLength(1);
      for (const [index, picture] of after.entries()) {
        const old = before[index];
        expect(old).toBeDefined();
        if (old === undefined) {
          return;
        }
        const reference = resizeRaster(old, picture.width, picture.height);
        expect(psnr(reference, picture), id).toBeGreaterThanOrEqual(PRESETS[id].minPsnr);
        // The page is 300 dpi: the preset's resolution is what the picture now has.
        expect((picture.width / old.width) * 300, id).toBeLessThanOrEqual(PRESETS[id].dpi + 1);
      }
    }
    // The stronger the preset, the smaller the file.
    expect(sizes[0]).toBeGreaterThan(sizes[1] ?? 0);
    expect(sizes[1]).toBeGreaterThan(sizes[2] ?? 0);
    // The medium preset on this file lands near the 85 percent the spike measured.
    expect((sizes[1] ?? 0) / original.length).toBeLessThan(0.3);
  }, 120_000);

  it('keeps the pages: the same number, and the same size', async () => {
    const original = await scanned;
    const output = await compressPdf(new Blob([original]), 'medium', { codec: nodeCodec }, vi.fn());
    expect(output.ok).toBe(true);
    if (!output.ok) {
      return;
    }
    const before = await PDFDocument.load(original);
    const after = await PDFDocument.load(output.bytes);
    expect(after.getPages().map((page) => page.getSize())).toEqual(
      before.getPages().map((page) => page.getSize()),
    );
  }, 120_000);
});

describe('a scanned page of text in grey with a profile (issue #353)', () => {
  const size = { width: 620, height: 874 };

  /** The PDF with the page in it, and the page as a picture. */
  async function greyScan(): Promise<{ original: Uint8Array<ArrayBuffer>; source: Raster }> {
    const page = scanPicture({ ...size, seed: 7001, gray: true });
    const samples = page.data.filter((_, at) => at % 4 === 0);
    const document = await PDFDocument.create();
    document.addPage([595, 842]);
    const { context } = document;
    const profile = context.register(context.stream(greyProfile(), { N: 1 }));
    const picture = context.stream(flate(samples), {
      Type: 'XObject',
      Subtype: 'Image',
      Width: size.width,
      Height: size.height,
      BitsPerComponent: 8,
      Filter: 'FlateDecode',
      ColorSpace: ['ICCBased', profile],
    });
    placeImage(document, 0, 'Page', context.register(picture), {
      x: 0,
      y: 0,
      width: (size.width * 72) / 300,
      height: (size.height * 72) / 300,
    });
    const original = new Uint8Array(await document.save({ useObjectStreams: false }));
    const source: Raster = {
      ...size,
      data: new Uint8ClampedArray(page.data.length).map((_, at) =>
        at % 4 === 3 ? 255 : (samples[at >> 2] ?? 0),
      ),
    };
    return { original, source };
  }
  const scan = greyScan();

  it.each(PRESET_IDS)(
    'becomes at least 60 percent smaller with the preset %s, and the letters stay above its floor',
    async (id) => {
      const { original, source } = await scan;
      const output = await compressPdf(new Blob([original]), id, { codec: nodeCodec }, vi.fn());
      if (!output.ok) {
        throw new Error(output.issue);
      }
      expect(output.bytes.length).toBeLessThanOrEqual(original.length * 0.4);
      const [after] = await decodedPictures(output.bytes);
      expect(after).toBeDefined();
      if (after !== undefined) {
        const reference = resizeRaster(source, after.width, after.height);
        expect(psnr(reference, after)).toBeGreaterThanOrEqual(PRESETS[id].minPsnr);
        expect((after.width / size.width) * 300).toBeLessThanOrEqual(PRESETS[id].dpi + 1);
      }
    },
  );
});

describe('the mixed file', () => {
  it('shrinks both the JPEG and the Flate-coded picture, and the text pages stay', async () => {
    const original = await makeMixedPdf();
    const output = await compressPdf(new Blob([original]), 'medium', { codec: nodeCodec }, vi.fn());
    expect(output.ok).toBe(true);
    if (!output.ok) {
      return;
    }
    expect(output.report).toMatchObject({ pageCount: 4, pictures: 2, recompressed: 2, kept: 0 });
    expect(output.bytes.length).toBeLessThan(original.length * 0.5);
    const after = await imagesOf(output.bytes);
    expect(after.map((image) => image.filter)).toEqual(['/DCTDecode', '/DCTDecode']);
  }, 120_000);
});
