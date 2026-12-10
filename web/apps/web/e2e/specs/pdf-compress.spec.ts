import type { Locator, Page } from '@playwright/test';
import { PDFDocument, PDFName, PDFRawStream } from 'pdf-lib';
import { resizeRaster } from '../../src/images/resample.ts';
import { PRESETS } from '../../src/tools/pdf-compress/presets.ts';
import { psnr } from '../../src/tools/pdf-compress/quality.ts';
import { nodeCodec } from '../../tests/pdf-compress-codec.ts';
import {
  imagesOf,
  makeScanPdf,
  makeTextPdf,
  SCAN_HEAVY,
} from '../../tests/pdf-compress-fixtures.ts';
import { expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { downloaded, expectReflow, pdfSample } from '../support/pdf.ts';
import { openWithPdfJs } from '../support/viewer.ts';

// Compress PDF in the built app, in Chromium and Firefox: the pictures of a scan are saved again as
// JPEG in a worker, the copy is read by pdf.js (which shares no code with pdf-lib), and the new
// picture is compared with the old one at the same size (PSNR). The privacy check of the fixtures runs
// at the end of every test; every uploaded file is registered with `net.watch`.

const NAME = 'Compress PDF';

function status(page: Page): Locator {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): Locator {
  return page.locator('.live [role="alert"]');
}

/** One page of the scan-heavy test file of the spike (ADR 0022): a 300 dpi photograph. Made once per worker. */
let scanned: Promise<Uint8Array> | undefined;
function scan(): Promise<Uint8Array> {
  scanned ??= makeScanPdf({ ...SCAN_HEAVY, pages: 1, photograph: true });
  return scanned;
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/pdf-compress');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

async function openScan(
  page: Page,
  net: { watch(file: Buffer): void },
  name = 'scan.pdf',
): Promise<Uint8Array> {
  const bytes = await scan();
  const file = pdfSample(name, bytes);
  net.watch(file.buffer);
  await open(page);
  await page.locator('input[type="file"]').setInputFiles(file);
  await expect(status(page)).toContainText(`${name} opened: 1 page.`);
  return bytes;
}

/** Compresses with a preset and returns the downloaded copy. */
async function compress(page: Page, preset: string, copy: string): Promise<Buffer> {
  await page.getByRole('radio', { name: preset }).check();
  await page.getByRole('button', { name: 'Compress', exact: true }).click();
  // Wait for the status message before the download link is looked up (e2e/README.md, "Firefox, axe and the download link").
  await expect(status(page)).toContainText(`Compressed: ${copy}`);
  const link = page.getByRole('link', { name: `Download ${copy}` });
  await expect(link).toBeVisible();
  const download = page.waitForEvent('download');
  await link.click();
  return downloaded(await download);
}

test.describe('pdf-compress', () => {
  test('opens with one heading and passes the accessibility gate', async ({ page, a11y }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await a11y.check(page, 'pdf-compress empty');
  });

  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expectKeyboardOnly(page, 'pdf-compress');
  });

  test('says what the file holds and what the presets do', async ({ page, net, a11y }) => {
    await openScan(page, net);
    await expect(page.getByText('1 picture can be made smaller.')).toBeVisible();
    await expect(page.getByRole('radio', { name: 'Medium compression' })).toBeChecked();
    await expect(page.getByText(/reduced to 150 dpi/)).toBeVisible();
    await a11y.check(page, 'pdf-compress opened');
  });

  test('makes the scan at least 30 percent smaller without visible damage', async ({
    page,
    net,
    a11y,
  }) => {
    const original = await openScan(page, net);
    const saved = await compress(page, 'Medium compression', 'scan_compressed.pdf');
    await a11y.check(page, 'pdf-compress done');
    await expect(page.getByText(/1 picture was made smaller: /)).toBeVisible();

    expect(saved.length).toBeLessThanOrEqual(original.length * 0.7);
    const opened = await openWithPdfJs(saved);
    expect(opened.pages).toBe(1);

    const before = await imagesOf(original);
    const after = await imagesOf(saved);
    expect(after).toHaveLength(1);
    expect(after[0]?.filter).toBe('/DCTDecode');
    expect(after[0]?.width ?? Infinity).toBeLessThan(before[0]?.width ?? 0);
    // New picture against the old one at the new size, measured here and not by the tool.
    const oldPicture = await nodeCodec.decodeJpeg(await firstJpeg(original));
    const newPicture = await nodeCodec.decodeJpeg(await firstJpeg(saved));
    const reference = resizeRaster(oldPicture, newPicture.width, newPicture.height);
    expect(psnr(reference, newPicture)).toBeGreaterThanOrEqual(PRESETS.medium.minPsnr);
    // The page is 300 dpi: the picture now has what the preset says.
    expect((newPicture.width / oldPicture.width) * 300).toBeLessThanOrEqual(PRESETS.medium.dpi + 1);
  });

  test('a stronger setting makes a smaller file than a weaker one', async ({ page, net }) => {
    await openScan(page, net);
    const weak = await compress(page, 'Low compression', 'scan_compressed.pdf');
    const strong = await compress(page, 'High compression', 'scan_compressed.pdf');
    expect(strong.length).toBeLessThan(weak.length);
  });

  test('can be driven with the keyboard from the file to the copy', async ({ page, net }) => {
    await openScan(page, net);
    await page.getByRole('radio', { name: 'Medium compression' }).focus();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('radio', { name: 'High compression' })).toBeChecked();
    await page.keyboard.press('Tab');
    await expect(page.getByRole('button', { name: 'Compress', exact: true })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(status(page)).toContainText('Compressed: scan_compressed.pdf');
    // Focus is back on the button that started the work.
    await expect(page.getByRole('button', { name: 'Compress', exact: true })).toBeFocused();
    await expect(page.getByRole('link', { name: 'Download scan_compressed.pdf' })).toBeVisible();
  });

  test('says when a file is already as small as the setting can make it', async ({
    page,
    net,
    a11y,
  }) => {
    await openScan(page, net);
    const saved = await compress(page, 'High compression', 'scan_compressed.pdf');
    const again = pdfSample('small.pdf', saved);
    net.watch(again.buffer);
    await page.locator('input[type="file"]').setInputFiles(again);
    await expect(status(page)).toContainText('small.pdf opened: 1 page.');
    await page.getByRole('radio', { name: 'High compression' }).check();
    await page.getByRole('button', { name: 'Compress', exact: true }).click();
    await expect(status(page)).toContainText('small.pdf is already about as small');
    await expect(page.getByRole('link', { name: /^Download/ })).toHaveCount(0);
    await a11y.check(page, 'pdf-compress no gain');
  });

  test('says a file without pictures has little to gain', async ({ page, net, a11y }) => {
    const text = pdfSample('words.pdf', await makeTextPdf(2));
    net.watch(text.buffer);
    await open(page);
    await page.locator('input[type="file"]').setInputFiles(text);
    await expect(status(page)).toContainText('words.pdf opened: 2 pages.');
    await expect(page.getByText(/no pictures that this tool can make smaller/)).toBeVisible();
    await a11y.check(page, 'pdf-compress no pictures');
  });

  test('says a file that is damaged in the alert region', async ({ page, net, a11y }) => {
    await open(page);
    const bad = pdfSample('bad.pdf', Buffer.from('not a pdf'));
    net.watch(bad.buffer);
    await page.locator('input[type="file"]').setInputFiles(bad);
    await expect(alert(page)).toHaveText('bad.pdf could not be read: it is damaged or not a PDF.');
    await a11y.check(page, 'pdf-compress broken file');
  });

  test('fits a phone: no horizontal scroll at 320 pixels, before and after', async ({
    page,
    net,
  }) => {
    await page.setViewportSize({ width: 320, height: 800 });
    await openScan(page, net);
    await expectReflow(page);
    await compress(page, 'High compression', 'scan_compressed.pdf');
    await expectReflow(page);
  });

  test('works in German', async ({ page, net }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    const file = pdfSample('a.pdf', await scan());
    net.watch(file.buffer);
    await page.goto('/tools/pdf-compress');
    await expect(page.getByRole('heading', { level: 1, name: 'PDF komprimieren' })).toBeVisible();
    await page.locator('input[type="file"]').setInputFiles(file);
    await expect(status(page)).toContainText('a.pdf geöffnet: 1 Seite.');
    await page.getByRole('button', { name: 'Komprimieren', exact: true }).click();
    await expect(status(page)).toContainText('Komprimiert: a_compressed.pdf');
  });
});

test.describe('pdf-compress with prefers-reduced-motion: reduce', () => {
  test.use({ reducedMotion: 'reduce' });

  test('shows the whole flow without motion and passes the accessibility gate', async ({
    page,
    net,
    a11y,
  }) => {
    await openScan(page, net);
    expect(await page.evaluate(() => matchMedia('(prefers-reduced-motion: reduce)').matches)).toBe(
      true,
    );
    await compress(page, 'Medium compression', 'scan_compressed.pdf');
    expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
    await a11y.check(page, 'pdf-compress reduced motion');
  });
});

/** The bytes of the first picture of a PDF as the file stores it. */
async function firstJpeg(bytes: Uint8Array): Promise<Uint8Array<ArrayBuffer>> {
  const document = await PDFDocument.load(bytes, { updateMetadata: false });
  for (const [, object] of document.context.enumerateIndirectObjects()) {
    if (
      object instanceof PDFRawStream &&
      object.dict.get(PDFName.of('Subtype')) === PDFName.of('Image')
    ) {
      return Uint8Array.from(object.getContents());
    }
  }
  throw new Error('the PDF has no picture');
}
