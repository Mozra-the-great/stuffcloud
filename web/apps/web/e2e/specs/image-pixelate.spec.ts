import type { Download, Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import { imageSample, makePicture, type Quadrants } from '../support/images.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { downloaded } from '../support/pdf.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';
import { readMetadata } from '../../tests/metadata-reader.ts';
import { decodePng } from '../../tests/png-decode.ts';

// The pixel-art filter in the built app, in Chromium and Firefox (T-16, #21). The picture is made
// into a grid in a worker, and nothing leaves the page (the privacy check of the fixtures runs at the
// end of every test; every upload is registered with `net.watch`). The PNG the tool saves is decoded
// here, by a reader that shares no code with the tool.

const NAME = 'Pixel art filter';
const RED = [255, 0, 0] as const;
const GREEN = [0, 255, 0] as const;
const BLUE = [0, 0, 255] as const;
const WHITE = [255, 255, 255] as const;
const css = (color: readonly [number, number, number]): string => `rgb(${color.join(',')})`;
const QUARTERS: Quadrants['colors'] = [css(RED), css(GREEN), css(BLUE), css(WHITE)];

function status(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="alert"]');
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/image-pixelate');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

async function upload(page: Page, name: string, picture: Buffer): Promise<void> {
  await page.locator('input[type="file"]').setInputFiles([imageSample(name, 'image/png', picture)]);
}

/** A square picture of four coloured quarters, 80 pixels a side: with 8 cells across every cell is one colour. */
async function quarters(page: Page): Promise<Buffer> {
  return makePicture(page, 'image/png', 80, 80, QUARTERS);
}

async function choose(page: Page, label: string, value: string): Promise<void> {
  const select = page.getByLabel(label, { exact: true });
  await select.focus();
  await select.selectOption(value);
}

async function setColumns(page: Page, columns: number): Promise<void> {
  const slider = page.getByRole('slider', { name: /Cells across/ });
  await slider.focus();
  await slider.fill(String(columns));
}

/** Presses a button with the keyboard: focus, then Enter (the keyboard route of every action). */
async function press(page: Page, name: string): Promise<void> {
  const button = page.getByRole('button', { name, exact: true });
  await expect(button).toBeEnabled();
  await button.focus();
  await page.keyboard.press('Enter');
}

async function savedPng(page: Page, name: string): Promise<Buffer> {
  const link = page.getByRole('link', { name: `Download ${name}` });
  await expect(link).toBeVisible({ timeout: 30_000 });
  await expect(link).toHaveAttribute('download', name);
  const download: Promise<Download> = page.waitForEvent('download');
  await link.click();
  return downloaded(await download);
}

function pixel(
  picture: ReturnType<typeof decodePng>,
  x: number,
  y: number,
): [number, number, number, number] {
  const at = (y * picture.width + x) * 4;
  return [
    picture.data[at] ?? -1,
    picture.data[at + 1] ?? -1,
    picture.data[at + 2] ?? -1,
    picture.data[at + 3] ?? -1,
  ];
}

test.describe('image-pixelate', () => {
  test('opens with one heading and passes the accessibility gate', async ({ page, a11y }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await expect(page.getByRole('button', { name: 'Make PNG', exact: true })).toBeDisabled();
    await expect(page.getByText('Add an image to begin.')).toBeVisible();
    await a11y.check(page, 'image-pixelate empty');
  });

  // One walk to a page: Firefox visits the last link twice on a second round of Tab through the same document (pdf-merge and image-convert do it too), so each state gets a fresh page.
  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expectKeyboardOnly(page, 'image-pixelate empty');
  });

  test('can be used with the keyboard alone with a picture', async ({ page, net }) => {
    await open(page);
    const picture = await quarters(page);
    net.watch(picture);
    await upload(page, 'quarters.png', picture);
    await expect(status(page)).toContainText('Preview updated');
    await expectKeyboardOnly(page, 'image-pixelate with a picture');
  });

  test('shows a preview, saves a PNG of the grid with the palette, and makes the same file every time', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const picture = await quarters(page);
    net.watch(picture);
    await upload(page, 'quarters.png', picture);
    await expect(status(page)).toHaveText('quarters.png added.');
    await expect(page.getByRole('heading', { level: 2, name: 'Settings' })).toBeVisible();
    await expect(page.getByText('The PNG will be 80 × 80 px.')).toBeVisible();
    await expect(status(page)).toContainText('Preview updated: 64 × 64 cells');
    await a11y.check(page, 'image-pixelate loaded');

    await setColumns(page, 8);
    await choose(page, 'Colours', '4');
    await choose(page, 'Dithering', 'ordered');
    await expect(page.getByRole('img', { name: /8 × 8 cells, 4 colours$/ })).toBeVisible({
      timeout: 10_000,
    });
    await expect(status(page)).toHaveText('Preview updated: 8 × 8 cells, 4 colours.');
    await a11y.check(page, 'image-pixelate settings');

    await press(page, 'Make PNG');
    await expect(status(page)).toContainText('Done: quarters_pixel.png is ready, 80 × 80 px, ');
    await a11y.check(page, 'image-pixelate done');
    const first = await savedPng(page, 'quarters_pixel.png');
    const made = decodePng(first);
    expect([made.width, made.height]).toEqual([80, 80]);
    // Each quarter is one of the four colours of the palette, solid across the quarter, and the cells are 10 pixels wide.
    expect([
      pixel(made, 5, 5),
      pixel(made, 75, 5),
      pixel(made, 5, 75),
      pixel(made, 75, 75),
    ]).toEqual([
      [...RED, 255],
      [...GREEN, 255],
      [...BLUE, 255],
      [...WHITE, 255],
    ]);
    expect(pixel(made, 0, 0)).toEqual(pixel(made, 39, 39));
    // The file has nothing but the picture in it.
    const metadata = readMetadata(first);
    expect(metadata.kind).toBe('png');
    expect(metadata.found).toEqual([]);

    // The same picture and settings give the same file, byte for byte.
    await press(page, 'Make PNG');
    await expect(status(page)).toContainText('Done: quarters_pixel.png is ready');
    const second = await savedPng(page, 'quarters_pixel.png');
    expect(second.equals(first)).toBe(true);
  });

  test('saves the grid itself at one pixel a cell, and says so when a change makes the PNG out of date', async ({
    page,
    net,
  }) => {
    await open(page);
    const picture = await quarters(page);
    net.watch(picture);
    await upload(page, 'quarters.png', picture);
    await expect(status(page)).toContainText('Preview updated');
    await setColumns(page, 8);
    await choose(page, 'Size of the PNG', '1');
    await expect(page.getByText('The PNG will be 8 × 8 px.')).toBeVisible();
    await press(page, 'Make PNG');
    const file = await savedPng(page, 'quarters_pixel.png');
    const made = decodePng(file);
    expect([made.width, made.height]).toEqual([8, 8]);
    expect([pixel(made, 0, 0), pixel(made, 7, 0), pixel(made, 0, 7), pixel(made, 7, 7)]).toEqual([
      [...RED, 255],
      [...GREEN, 255],
      [...BLUE, 255],
      [...WHITE, 255],
    ]);
    await choose(page, 'Colours', '2');
    // Still said when the preview of the same change is on the page.
    await expect(status(page)).toHaveText(
      'The settings or the picture changed, so the PNG is out of date. Make it again. Preview updated: 8 × 8 cells, 2 colours.',
    );
    await expect(page.getByRole('link', { name: /^Download/ })).toHaveCount(0);
  });

  test('enlarges the grid in whole steps without blurring it', async ({ page, net }) => {
    await open(page);
    const picture = await quarters(page);
    net.watch(picture);
    await upload(page, 'quarters.png', picture);
    await expect(status(page)).toContainText('Preview updated');
    await setColumns(page, 4);
    await choose(page, 'Size of the PNG', '4');
    await expect(page.getByText('The PNG will be 16 × 16 px.')).toBeVisible();
    await press(page, 'Make PNG');
    const made = decodePng(await savedPng(page, 'quarters_pixel.png'));
    expect([made.width, made.height]).toEqual([16, 16]);
    // Four cells across, each four pixels wide and solid; the quarters meet at the middle.
    expect(pixel(made, 0, 0)).toEqual(pixel(made, 7, 7));
    expect(pixel(made, 0, 0)).toEqual([...RED, 255]);
    expect(pixel(made, 8, 0)).toEqual([...GREEN, 255]);
    expect(pixel(made, 0, 8)).toEqual([...BLUE, 255]);
    expect(pixel(made, 15, 15)).toEqual([...WHITE, 255]);
  });

  test('names a file that is not a picture, and refuses a size that is too large', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const text = Buffer.from('this is not a picture');
    net.watch(text);
    await page
      .locator('input[type="file"]')
      .setInputFiles([{ name: 'notes.png', mimeType: 'image/png', buffer: text }]);
    await expect(alert(page)).toContainText('notes.png is not an image this tool can read');
    await expect(page.getByRole('button', { name: 'Make PNG', exact: true })).toBeDisabled();
    await a11y.check(page, 'image-pixelate unreadable');

    const picture = await makePicture(page, 'image/png', 4000, 3000, QUARTERS);
    net.watch(picture);
    await upload(page, 'big.png', picture);
    await expect(page.getByRole('heading', { level: 2, name: 'Settings' })).toBeVisible();
    await setColumns(page, 512);
    await choose(page, 'Size of the PNG', '16');
    await expect(page.getByText(/This size is too large: at most 50 megapixels/)).toBeVisible();
    await expect(page.getByRole('button', { name: 'Make PNG', exact: true })).toBeDisabled();
  });

  test('removes the picture and gives the focus back to the picker', async ({ page, net }) => {
    await open(page);
    const picture = await quarters(page);
    net.watch(picture);
    await upload(page, 'quarters.png', picture);
    await expect(status(page)).toContainText('Preview updated');
    await press(page, 'Remove quarters.png');
    await expect(status(page)).toHaveText('quarters.png removed.');
    await expect(page.getByText('Add an image to begin.')).toBeVisible();
    await expect(page.locator('[data-pick]').first()).toBeFocused();
  });

  test('fits a window of 320 pixels with a picture loaded', async ({ page, net, a11y }) => {
    await open(page);
    const picture = await quarters(page);
    net.watch(picture);
    await upload(page, 'quarters.png', picture);
    await expect(status(page)).toContainText('Preview updated');
    await press(page, 'Make PNG');
    await expect(page.getByRole('link', { name: 'Download quarters_pixel.png' })).toBeVisible({
      timeout: 30_000,
    });
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      await expectNoHorizontalScroll(page);
      await expect(page.getByRole('button', { name: 'Make PNG', exact: true })).toBeVisible();
    }
    await a11y.check(page, 'image-pixelate 320 px');
  });

  test('works in German', async ({ page, net }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    await page.goto('/tools/image-pixelate');
    await expect(page.getByRole('heading', { level: 1, name: 'Pixelart-Filter' })).toBeVisible();
    const picture = await quarters(page);
    net.watch(picture);
    await upload(page, 'foto.png', picture);
    await expect(page.getByRole('heading', { level: 2, name: 'Einstellungen' })).toBeVisible();
    await expect(page.getByLabel('Farben', { exact: true })).toBeVisible();
    await press(page, 'PNG erstellen');
    await expect(page.getByRole('link', { name: 'foto_pixel.png herunterladen' })).toBeVisible({
      timeout: 30_000,
    });
  });
});

test.describe('image-pixelate with prefers-reduced-motion: reduce', () => {
  test.use({ reducedMotion: 'reduce' });

  test('shows the whole flow without motion and passes the accessibility gate', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    expect(await page.evaluate(() => matchMedia('(prefers-reduced-motion: reduce)').matches)).toBe(
      true,
    );
    const picture = await quarters(page);
    net.watch(picture);
    await upload(page, 'quarters.png', picture);
    await expect(status(page)).toContainText('Preview updated');
    await press(page, 'Make PNG');
    await expect(page.getByRole('link', { name: 'Download quarters_pixel.png' })).toBeVisible({
      timeout: 30_000,
    });
    expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
    await a11y.check(page, 'image-pixelate reduced motion');
  });
});
