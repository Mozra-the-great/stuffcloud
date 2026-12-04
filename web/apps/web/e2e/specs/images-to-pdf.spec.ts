import type { Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import { downloaded } from '../support/pdf.ts';
import {
  imageSample,
  inflatedImage,
  makePicture,
  pdfPages,
  withOrientation,
} from '../support/images.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// Images to PDF in the built app, in Chromium and Firefox: the pictures go into one PDF in a worker, in
// the order the list shows, and nothing leaves the page (the privacy check of the fixtures runs at the
// end of every test; every upload is registered with `net.watch`).

const NAME = 'Images to PDF';
const LIST = 'Images, one per page, in this order';
const RED = 'rgb(255,0,0)';
const GREEN = 'rgb(0,255,0)';
const BLUE = 'rgb(0,0,255)';
const WHITE = 'rgb(255,255,255)';

function status(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="alert"]');
}

function names(page: Page): ReturnType<Page['locator']> {
  return page.getByRole('list', { name: LIST }).locator('.name');
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/images-to-pdf');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

async function upload(page: Page, ...files: ReturnType<typeof imageSample>[]): Promise<void> {
  await page.locator('input[type="file"]').setInputFiles(files);
}

async function make(page: Page, name = 'images.pdf'): Promise<Buffer> {
  await page.getByRole('button', { name: 'Make PDF', exact: true }).click();
  const link = page.getByRole('link', { name: `Download ${name}` });
  await expect(link).toBeVisible();
  const download = page.waitForEvent('download');
  await link.click();
  return downloaded(await download);
}

test.describe('images-to-pdf', () => {
  test('opens with one heading and passes the accessibility gate', async ({ page, a11y }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await expect(page.getByRole('button', { name: 'Make PDF', exact: true })).toBeDisabled();
    await expect(page.getByText('Add at least one image to make a PDF.')).toBeVisible();
    await a11y.check(page, 'images-to-pdf empty');
  });

  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expectKeyboardOnly(page, 'images-to-pdf');
  });

  test('puts a JPEG in as it is and a PNG decoded, in the order of the list, on A4 pages', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const photo = await makePicture(page, 'image/jpeg', 120, 80, [RED, GREEN, BLUE, WHITE]);
    const shot = await makePicture(page, 'image/png', 60, 90, [BLUE, BLUE, RED, RED]);
    net.watch(photo);
    net.watch(shot);
    await upload(
      page,
      imageSample('photo.jpg', 'image/jpeg', photo),
      imageSample('shot.png', 'image/png', shot),
    );
    await expect(names(page)).toHaveText(['photo.jpg', 'shot.png']);
    await expect(page.getByText(/^120 × 80 px · /)).toBeVisible();
    await expect(page.getByText(/^60 × 90 px · /)).toBeVisible();
    await expect(status(page)).toHaveText('2 images added.');
    await a11y.check(page, 'images-to-pdf two images');

    // Keyboard route: the button of shot.png, pressed with Enter, puts it first.
    const up = page.getByRole('button', { name: 'Move shot.png up' });
    await up.focus();
    await page.keyboard.press('Enter');
    await expect(names(page)).toHaveText(['shot.png', 'photo.jpg']);
    await expect(status(page)).toHaveText('shot.png is now number 1 of 2.');

    const pdf = await make(page);
    await expect(status(page)).toContainText('PDF made: 2 pages, ');
    await a11y.check(page, 'images-to-pdf done');
    const pages = await pdfPages(pdf);
    expect(pages).toHaveLength(2);
    // The PNG: decoded and stored as RGB; the page is portrait A4 (595 x 842 points).
    expect(pages[0]?.filter).toBe('FlateDecode');
    expect([pages[0]?.imageWidth, pages[0]?.imageHeight]).toEqual([60, 90]);
    expect(Math.round(pages[0]?.width ?? 0)).toBe(595);
    expect(Math.round(pages[0]?.height ?? 0)).toBe(842);
    expect(pages[0]?.hasMask).toBe(false);
    // The JPEG: the picture data of the file as it is, without its header segments (JFIF and the like), on a landscape page.
    expect(pages[1]?.filter).toBe('DCTDecode');
    const stored = Buffer.from(pages[1]?.stored ?? new Uint8Array());
    expect(stored.length).toBeLessThanOrEqual(photo.length);
    expect(stored.subarray(0, 2).toString('hex')).toBe('ffd8');
    expect(stored.subarray(-2).toString('hex')).toBe('ffd9');
    expect(stored.toString('latin1')).not.toContain('JFIF');
    expect([pages[1]?.imageWidth, pages[1]?.imageHeight]).toEqual([120, 80]);
    expect(Math.round(pages[1]?.width ?? 0)).toBe(842);
    expect(Math.round(pages[1]?.height ?? 0)).toBe(595);
    // The decoded pixels are the picture's: top half blue, bottom half red.
    const rgb = await inflatedImage(pdf, 0);
    expect([...rgb.subarray(0, 3)]).toEqual([0, 0, 255]);
    expect([...rgb.subarray((60 * 89 + 30) * 3, (60 * 89 + 30) * 3 + 3)]).toEqual([255, 0, 0]);
  });

  test('keeps the transparency of a PNG as a mask', async ({ page, net }) => {
    await open(page);
    const picture = await page.evaluate(async () => {
      const canvas = document.createElement('canvas');
      canvas.width = 20;
      canvas.height = 20;
      const context = canvas.getContext('2d');
      context?.clearRect(0, 0, 20, 20);
      if (context !== null) {
        context.fillStyle = 'rgba(255, 0, 0, 1)';
        context.fillRect(0, 0, 10, 20);
      }
      const blob = await new Promise<Blob | null>((resolve) => {
        canvas.toBlob(resolve, 'image/png');
      });
      const data = new Uint8Array((await blob?.arrayBuffer()) ?? new ArrayBuffer(0));
      let text = '';
      for (const byte of data) {
        text += String.fromCharCode(byte);
      }
      return btoa(text);
    });
    const file = Buffer.from(picture, 'base64');
    net.watch(file);
    await upload(page, imageSample('clear.png', 'image/png', file));
    const pdf = await make(page, 'clear.pdf');
    const [first] = await pdfPages(pdf);
    expect(first?.hasMask).toBe(true);
  });

  test('turns a photo upright by its EXIF orientation and leaves its bytes alone', async ({
    page,
    net,
  }) => {
    await open(page);
    const flat = await makePicture(page, 'image/jpeg', 80, 40, [RED, RED, BLUE, BLUE]);
    const turned = withOrientation(flat, 6);
    net.watch(turned);
    await upload(page, imageSample('tilted.jpg', 'image/jpeg', turned));
    // Stored 80 x 40, shown 40 x 80: the list says what the page will hold.
    await expect(page.getByText(/^40 × 80 px · /)).toBeVisible();
    await page.getByLabel('Page size').selectOption('fit');
    await page.getByLabel('Margin (mm)').fill('0');
    await page.getByLabel('Resolution of a fitted page').selectOption('72');
    const pdf = await make(page, 'tilted.pdf');
    const [first] = await pdfPages(pdf);
    expect([first?.width, first?.height]).toEqual([40, 80]);
    // The tag that turned the photo is not in the file: the page turns it.
    const stored = Buffer.from(first?.stored ?? new Uint8Array());
    expect(stored.toString('latin1')).not.toContain('Exif');
    expect(stored.length).toBeLessThan(turned.length);
    expect([first?.imageWidth, first?.imageHeight]).toEqual([80, 40]);
  });

  test('sets the page size, the orientation, the margin and the resolution of a fitted page', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const wide = await makePicture(page, 'image/png', 300, 100, [RED, GREEN, BLUE, WHITE]);
    net.watch(wide);
    await upload(page, imageSample('wide.png', 'image/png', wide));

    await page.getByLabel('Page size').selectOption('letter');
    await page.getByLabel('Orientation').selectOption('portrait');
    await page.getByLabel('Margin (mm)').fill('25');
    let pages = await pdfPages(await make(page, 'wide.pdf'));
    expect([pages[0]?.width, pages[0]?.height]).toEqual([612, 792]);

    await page.getByLabel('Orientation').selectOption('landscape');
    pages = await pdfPages(await make(page, 'wide.pdf'));
    expect([pages[0]?.width, pages[0]?.height]).toEqual([792, 612]);

    await page.getByLabel('Page size').selectOption('fit');
    // A fitted page has the shape of its image: there is no orientation to choose.
    await expect(page.getByLabel('Orientation')).toHaveCount(0);
    await page.getByLabel('Margin (mm)').fill('0');
    await page.getByLabel('Resolution of a fitted page').selectOption('300');
    await a11y.check(page, 'images-to-pdf fitted page');
    pages = await pdfPages(await make(page, 'wide.pdf'));
    expect([pages[0]?.width, pages[0]?.height]).toEqual([72, 24]);
    await page.getByLabel('Resolution of a fitted page').selectOption('72');
    pages = await pdfPages(await make(page, 'wide.pdf'));
    expect([pages[0]?.width, pages[0]?.height]).toEqual([300, 100]);
  });

  test('says what is wrong with a file and what is wrong with the margin', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const good = await makePicture(page, 'image/png', 30, 20, [RED, RED, RED, RED]);
    const text = Buffer.from('this is not a picture at all');
    net.watch(good);
    net.watch(text);
    await upload(
      page,
      imageSample('good.png', 'image/png', good),
      imageSample('words.png', 'image/png', text),
    );
    await expect(alert(page)).toContainText('words.png is not an image this tool can read');
    await expect(names(page)).toHaveText(['good.png', 'words.png']);
    await a11y.check(page, 'images-to-pdf unreadable file');
    const button = page.getByRole('button', { name: 'Make PDF', exact: true });
    await expect(button).toBeEnabled();
    await page.getByLabel('Margin (mm)').fill('51');
    await expect(page.getByText('Enter a whole number from 0 to 50.')).toBeVisible();
    await expect(button).toBeDisabled();
    await a11y.check(page, 'images-to-pdf bad margin');
  });

  test('refuses a file that is not an image at the drop zone', async ({ page, net }) => {
    await open(page);
    const note = Buffer.from('plain text');
    net.watch(note);
    await upload(page, imageSample('note.txt', 'text/plain', note));
    await expect(alert(page)).toHaveText(
      '1 file was skipped because it is not a supported image (JPEG, PNG, WebP, GIF or BMP).',
    );
  });

  test('fits a phone (390 pixels) and a 320-pixel window without a horizontal scroll bar', async ({
    page,
    net,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 30, 20, [RED, GREEN, BLUE, WHITE]);
    net.watch(picture);
    await upload(
      page,
      imageSample('a-rather-long-name-for-a-picture-from-a-phone.png', 'image/png', picture),
    );
    await page.getByLabel('Page size').selectOption('fit');
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      await expectNoHorizontalScroll(page);
      await expect(page.getByRole('button', { name: 'Make PDF', exact: true })).toBeVisible();
    }
  });

  test('works in German', async ({ page, net, a11y }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    await page.goto('/tools/images-to-pdf');
    await expect(page.getByRole('heading', { level: 1, name: 'Bilder zu PDF' })).toBeVisible();
    const picture = await makePicture(page, 'image/jpeg', 40, 30, [RED, GREEN, BLUE, WHITE]);
    net.watch(picture);
    await upload(page, imageSample('foto.jpg', 'image/jpeg', picture));
    await expect(page.getByText(/^40 × 30 px · /)).toBeVisible();
    await a11y.check(page, 'images-to-pdf German');
    await page.getByRole('button', { name: 'PDF erstellen', exact: true }).click();
    await expect(status(page)).toContainText('PDF erstellt: 1 Seite, ');
    await expect(page.getByRole('link', { name: 'foto.pdf herunterladen' })).toBeVisible();
    await a11y.check(page, 'images-to-pdf German done');
  });
});
