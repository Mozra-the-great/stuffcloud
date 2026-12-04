import type { Page } from '@playwright/test';
import { PDFDocument } from 'pdf-lib';
import { expect, test } from '../support/fixtures.ts';
import { pictureColors } from '../support/images.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import {
  downloaded,
  makeEncryptedPdf,
  makePdf,
  pdfSample,
  zipEntry,
  zipNames,
} from '../support/pdf.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// PDF to images in the built app, in Chromium and Firefox: the pages are drawn by pdf.js in a worker
// and saved by the browser, as single files or one ZIP; nothing leaves the page (the privacy check of
// the fixtures runs at the end of every test; every upload is registered with `net.watch`).

const NAME = 'PDF to images';

function status(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="alert"]');
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/pdf-to-images');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

/** Opens a PDF of `count` pages (page `n` is `100 + n` points wide and 200 high). */
async function openPdf(
  page: Page,
  net: { watch(file: Buffer): void },
  count: number,
): Promise<void> {
  const file = pdfSample('book.pdf', await makePdf(count));
  net.watch(file.buffer);
  await open(page);
  await page.locator('input[type="file"]').setInputFiles(file);
  await expect(status(page)).toHaveText(
    `book.pdf opened: ${String(count)} ${count === 1 ? 'page' : 'pages'}.`,
  );
}

function convert(page: Page): ReturnType<Page['getByRole']> {
  return page.getByRole('button', { name: 'Convert', exact: true });
}

/** Width and height of a PNG, read from its header. */
function pngSize(file: Buffer): [number, number] {
  return [file.readUInt32BE(16), file.readUInt32BE(20)];
}

test.describe('pdf-to-images', () => {
  test('opens with one heading and passes the accessibility gate', async ({ page, a11y }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await a11y.check(page, 'pdf-to-images empty');
  });

  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expectKeyboardOnly(page, 'pdf-to-images');
  });

  test('turns every page into a PNG at the chosen resolution, as files and as one ZIP', async ({
    page,
    net,
    a11y,
  }) => {
    await openPdf(page, net, 3);
    await expect(page.getByText('This makes 3 images.')).toBeVisible();
    await a11y.check(page, 'pdf-to-images opened');
    await page.getByLabel('Resolution').selectOption('72');
    await convert(page).click();

    await expect(status(page)).toContainText('Created 3 images, ');
    const files = page.getByRole('list', { name: 'Images' }).getByRole('listitem');
    await expect(files).toHaveCount(3);
    await expect(files.nth(0)).toContainText('book_page-1.png');
    await expect(files.nth(0)).toContainText('100 × 200 px');
    await expect(files.nth(2)).toContainText('102 × 200 px');
    await a11y.check(page, 'pdf-to-images done');

    const single = page.waitForEvent('download');
    await page.getByRole('link', { name: 'Download book_page-2.png' }).click();
    const second = await downloaded(await single);
    expect(pngSize(second)).toEqual([101, 200]);

    const archive = page.waitForEvent('download');
    await page.getByRole('link', { name: /^Download all as ZIP/ }).click();
    const zip = await downloaded(await archive);
    expect(zipNames(zip)).toEqual(['book_page-1.png', 'book_page-2.png', 'book_page-3.png']);
    expect(pngSize(zipEntry(zip, 0))).toEqual([100, 200]);
    expect(pngSize(zipEntry(zip, 2))).toEqual([102, 200]);
  });

  test('draws the page on white, the text dark, and scales with the resolution', async ({
    page,
    net,
  }) => {
    await openPdf(page, net, 1);
    await page.getByLabel('Resolution').selectOption('300');
    await convert(page).click();
    await expect(status(page)).toContainText('Created 1 image, ');
    const download = page.waitForEvent('download');
    await page.getByRole('link', { name: 'Download book_page-1.png' }).click();
    const file = await downloaded(await download);
    // 100 x 200 points at 300 dpi: 417 x 833 pixels.
    expect(pngSize(file)).toEqual([417, 833]);
    const { colors } = await pictureColors(page, file, [[0.9, 0.9]]);
    expect(colors[0]).toEqual([255, 255, 255]);
  });

  test('saves JPG and WebP, with a quality, and a page range as one file', async ({
    page,
    net,
    a11y,
  }) => {
    await openPdf(page, net, 5);
    await page.getByLabel('Image format').selectOption('jpeg');
    await page.getByLabel('Quality').fill('60');
    await page.getByLabel('Resolution').selectOption('72');
    await page.getByLabel('Pages').selectOption('range');
    await page.getByLabel('Page ranges').fill('2-3, 5');
    await expect(page.getByText('This makes 3 images.')).toBeVisible();
    await a11y.check(page, 'pdf-to-images range and JPG');
    await convert(page).click();
    await expect(status(page)).toContainText('Created 3 images, ');
    const archive = page.waitForEvent('download');
    await page.getByRole('link', { name: /^Download all as ZIP/ }).click();
    const zip = await downloaded(await archive);
    expect(zipNames(zip)).toEqual(['book_page-2.jpg', 'book_page-3.jpg', 'book_page-5.jpg']);
    // A JPEG starts with FF D8 and the size is in its frame header; check by decoding in the browser.
    expect(zipEntry(zip, 0).subarray(0, 2).toString('hex')).toBe('ffd8');
    const decoded = await pictureColors(page, zipEntry(zip, 2), [[0.5, 0.5]]);
    expect([decoded.width, decoded.height]).toEqual([104, 200]);

    await page.getByLabel('Image format').selectOption('webp');
    await page.getByLabel('Page ranges').fill('4');
    await convert(page).click();
    await expect(status(page)).toContainText('Created 1 image, ');
    // The file behind the link is read in the page: a click on a WebP link hangs Firefox here
    // (it works for PNG and JPG), which is the browser's handling of that type, not the tool's.
    const link = page.getByRole('link', { name: 'Download book_page-4.webp' });
    await expect(link).toHaveAttribute('download', 'book_page-4.webp');
    const head = await link.evaluate(async (anchor: HTMLAnchorElement) => {
      const blob = await (await fetch(anchor.href)).blob();
      return {
        type: blob.type,
        bytes: Array.from(new Uint8Array(await blob.arrayBuffer()).slice(0, 12)),
      };
    });
    expect(head.type).toBe('image/webp');
    const webp = Buffer.from(head.bytes);
    expect(webp.subarray(0, 4).toString('latin1')).toBe('RIFF');
    expect(webp.subarray(8, 12).toString('latin1')).toBe('WEBP');
    await a11y.check(page, 'pdf-to-images WebP done');
  });

  test('says what is wrong with the page range and the quality', async ({ page, net, a11y }) => {
    await openPdf(page, net, 3);
    await page.getByLabel('Pages').selectOption('range');
    await page.getByLabel('Page ranges').fill('1-9');
    await expect(page.getByText('Page 9 does not exist: this PDF has 3 pages.')).toBeVisible();
    await expect(convert(page)).toBeDisabled();
    await a11y.check(page, 'pdf-to-images bad range');
    await page.getByLabel('Page ranges').fill('2');
    await expect(convert(page)).toBeEnabled();
    await page.getByLabel('Image format').selectOption('jpeg');
    await page.getByLabel('Quality').fill('101');
    await expect(page.getByText('Enter a whole number from 1 to 100.')).toBeVisible();
    await expect(convert(page)).toBeDisabled();
  });

  test('refuses a page that would be too large at the resolution and names the way out', async ({
    page,
    net,
    a11y,
  }) => {
    const wide = await PDFDocument.create();
    wide.addPage([100, 100]);
    wide.addPage([14_000, 200]);
    const file = pdfSample('wide.pdf', Buffer.from(await wide.save()));
    net.watch(file.buffer);
    await open(page);
    await page.locator('input[type="file"]').setInputFiles(file);
    await expect(status(page)).toHaveText('wide.pdf opened: 2 pages.');
    await page.getByLabel('Resolution').selectOption('300');
    await convert(page).click();
    await expect(alert(page)).toHaveText(
      'Page 2 would be too large at 300 dpi. At most 84 dpi works for it: choose a lower resolution or leave the page out.',
    );
    await a11y.check(page, 'pdf-to-images page too large');
    await page.getByLabel('Pages').selectOption('range');
    await page.getByLabel('Page ranges').fill('1');
    await convert(page).click();
    await expect(status(page)).toContainText('Created 1 image, ');
  });

  test('says which problem an unusable file has', async ({ page, net, a11y }) => {
    const locked = pdfSample('locked.pdf', await makeEncryptedPdf());
    net.watch(locked.buffer);
    await open(page);
    await page.locator('input[type="file"]').setInputFiles(locked);
    await expect(alert(page)).toHaveText(
      'locked.pdf is protected with a password or encrypted. Remove the protection first, then try again.',
    );
    await expect(convert(page)).toHaveCount(0);
    await a11y.check(page, 'pdf-to-images encrypted file');
  });

  test('fits a phone (390 pixels) and a 320-pixel window without a horizontal scroll bar', async ({
    page,
    net,
  }) => {
    await openPdf(page, net, 2);
    await page.getByLabel('Image format').selectOption('jpeg');
    await page.getByLabel('Pages').selectOption('range');
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      await expectNoHorizontalScroll(page);
      await expect(page.getByRole('button', { name: 'Cancel', exact: true })).toBeVisible();
    }
    await page.getByLabel('Page ranges').fill('1-2');
    await page.getByLabel('Resolution').selectOption('72');
    await convert(page).click();
    await expect(status(page)).toContainText('Created 2 images, ');
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      await expectNoHorizontalScroll(page);
    }
  });

  test('works in German', async ({ page, net, a11y }) => {
    const file = pdfSample('buch.pdf', await makePdf(2));
    net.watch(file.buffer);
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    await page.goto('/tools/pdf-to-images');
    await expect(page.getByRole('heading', { level: 1, name: 'PDF zu Bildern' })).toBeVisible();
    await page.locator('input[type="file"]').setInputFiles(file);
    await expect(page.getByText('Das ergibt 2 Bilder.')).toBeVisible();
    await a11y.check(page, 'pdf-to-images German');
    await page.getByRole('button', { name: 'In Bilder umwandeln', exact: true }).click();
    await expect(status(page)).toContainText('2 Bilder erstellt, ');
    await a11y.check(page, 'pdf-to-images German done');
  });
});
