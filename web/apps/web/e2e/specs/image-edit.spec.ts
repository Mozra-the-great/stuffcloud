import type { Download, Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import { imageSample, makePicture, pictureColors, type Quadrants } from '../support/images.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { downloaded, zipEntry, zipNames } from '../support/pdf.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// Resize, crop, rotate images in the built app, in Chromium and Firefox: the pictures are turned,
// cropped and resized in a worker, and nothing leaves the page (the privacy check of the fixtures runs
// at the end of every test; every upload is registered with `net.watch`).

const NAME = 'Resize, crop, rotate images';
const RED = 'rgb(255,0,0)';
const GREEN = 'rgb(0,255,0)';
const BLUE = 'rgb(0,0,255)';
const WHITE = 'rgb(255,255,255)';
const QUARTERS: Quadrants['colors'] = [RED, GREEN, BLUE, WHITE];
/** The middle of each quarter, as shares of the width and the height. */
const SPOTS = [
  [0.25, 0.25],
  [0.75, 0.25],
  [0.25, 0.75],
  [0.75, 0.75],
] as const;

function status(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="alert"]');
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/image-edit');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

async function upload(page: Page, ...files: ReturnType<typeof imageSample>[]): Promise<void> {
  await page.locator('input[type="file"]').setInputFiles(files);
}

/** Presses a button with the keyboard: focus, then Enter (the keyboard route of every action). */
async function press(page: Page, name: string): Promise<void> {
  const button = page.getByRole('button', { name, exact: true });
  await button.focus();
  await page.keyboard.press('Enter');
}

/** Types into a number field and commits it with Enter, as a keyboard user does. */
async function enter(page: Page, label: string, value: string): Promise<void> {
  const field = page.getByLabel(label, { exact: true });
  await field.focus();
  await field.fill(value);
  await page.keyboard.press('Enter');
}

async function save(page: Page, name: string): Promise<Buffer> {
  await page.getByRole('button', { name: 'Apply changes', exact: true }).click();
  const link = page.getByRole('link', { name: `Download ${name}` });
  await expect(link).toBeVisible();
  return downloadOf(page, link);
}

async function downloadOf(page: Page, link: ReturnType<Page['locator']>): Promise<Buffer> {
  const download: Promise<Download> = page.waitForEvent('download');
  await link.click();
  return downloaded(await download);
}

test.describe('image-edit', () => {
  test('opens with one heading and passes the accessibility gate', async ({ page, a11y }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await expect(page.getByRole('button', { name: 'Apply changes', exact: true })).toBeDisabled();
    await expect(page.getByText('Add at least one image to start.')).toBeVisible();
    await a11y.check(page, 'image-edit empty');
  });

  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expectKeyboardOnly(page, 'image-edit');
  });

  test('drags a corner of the crop frame with the pointer; the frame is no tab stop, the number fields are the keyboard route', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 120, 80, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('quarters.png', 'image/png', picture));
    const preview = page.getByRole('img', { name: 'Preview of quarters.png, 120 × 80 px' });
    await expect(preview).toBeVisible();
    await page.getByLabel('Crop to', { exact: true }).selectOption('free');
    const frame = page.locator('.k-selection-frame .box');
    await expect(frame).toBeVisible();
    // Pointer only (kern's SelectionFrame is `decorative` here): hidden from assistive technology, no tab stop.
    await expect(frame).not.toHaveAttribute('tabindex', /.*/);
    await expect(page.locator('.k-selection-frame .layer')).toHaveAttribute('aria-hidden', 'true');
    const area = await preview.boundingBox();
    const handle = await page.locator('[data-corner="bottom-right"]').boundingBox();
    if (area === null || handle === null) {
      throw new Error('the preview or the handle has no box');
    }
    // From the bottom right corner to the middle of the picture: about half of each side is left.
    await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
    await page.mouse.down();
    await page.mouse.move(area.x + area.width / 2, area.y + area.height / 2, { steps: 6 });
    await page.mouse.up();
    const width = Number(await page.getByLabel('Width', { exact: true }).inputValue());
    const height = Number(await page.getByLabel('Height', { exact: true }).inputValue());
    expect(width).toBeGreaterThanOrEqual(50);
    expect(width).toBeLessThanOrEqual(70);
    expect(height).toBeGreaterThanOrEqual(30);
    expect(height).toBeLessThanOrEqual(50);
    await expect(page.getByLabel('Left', { exact: true })).toHaveValue('0');
    await expect(status(page)).toHaveText(
      `Crop area: ${String(width)} × ${String(height)} px, 0 from the left, 0 from the top.`,
    );
    await expect(page.getByText(`Result: ${String(width)} × ${String(height)} px`)).toBeVisible();
    await a11y.check(page, 'image-edit frame dragged');
  });

  test('walks from the crop preset through the four number fields; the frame is no stop on the way', async ({
    page,
    net,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 120, 80, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('quarters.png', 'image/png', picture));
    await expect(page.getByRole('img', { name: /^Preview of quarters.png/ })).toBeVisible();
    const crop = page.getByLabel('Crop to', { exact: true });
    await crop.focus();
    await crop.selectOption('free');
    await expect(status(page)).toHaveText(
      'Crop area: 120 × 80 px, 0 from the left, 0 from the top.',
    );
    for (const label of ['Left', 'Top', 'Width', 'Height']) {
      await page.keyboard.press('Tab');
      await expect(page.getByLabel(label, { exact: true })).toBeFocused();
      expect(await page.evaluate(() => document.activeElement?.closest('.k-selection-frame'))).toBe(
        null,
      );
    }
  });

  test('turns, crops to a ratio and resizes, with the keyboard, and saves exactly those pixels', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 120, 80, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('quarters.png', 'image/png', picture));
    await expect(page.getByText(/^120 × 80 px · /).first()).toBeVisible();
    await expect(status(page)).toHaveText('1 image added.');
    await expect(
      page.getByRole('img', { name: 'Preview of quarters.png, 120 × 80 px' }),
    ).toBeVisible();
    await expect(page.getByText('Result: 120 × 80 px')).toBeVisible();
    await a11y.check(page, 'image-edit loaded');

    // Turn right: the picture is 80 wide and 120 high, and the quarters moved a corner on.
    await press(page, 'Rotate right');
    await expect(status(page)).toHaveText('Rotated right. Now turned 90° clockwise.');
    await expect(page.getByText('Result: 80 × 120 px')).toBeVisible();
    await a11y.check(page, 'image-edit turned');

    // The largest square in the middle, by keyboard: the select takes the letters of its options.
    const crop = page.getByLabel('Crop to', { exact: true });
    await crop.focus();
    await crop.selectOption('1:1');
    await expect(page.getByLabel('Width', { exact: true })).toHaveValue('80');
    await expect(page.getByLabel('Height', { exact: true })).toHaveValue('80');
    await expect(page.getByLabel('Left', { exact: true })).toHaveValue('0');
    await expect(page.getByLabel('Top', { exact: true })).toHaveValue('20');
    await expect(page.getByText('Result: 80 × 80 px')).toBeVisible();
    await a11y.check(page, 'image-edit cropped');

    // Typed numbers move and shrink the frame; the ratio follows.
    await enter(page, 'Width', '60');
    await expect(status(page)).toHaveText(
      'Crop area: 60 × 60 px, 0 from the left, 20 from the top.',
    );
    await expect(page.getByLabel('Height', { exact: true })).toHaveValue('60');
    await enter(page, 'Width', '80');
    await expect(page.getByLabel('Height', { exact: true })).toHaveValue('80');

    // Half the size, the proportions kept.
    await page.getByLabel('Resize', { exact: true }).selectOption('pixels');
    await enter(page, 'Width (px)', '40');
    await expect(page.getByText('Result: 40 × 40 px')).toBeVisible();
    await a11y.check(page, 'image-edit resized');

    const file = await save(page, 'quarters_edited.png');
    await expect(status(page)).toContainText('Done: 1 image edited, ');
    await a11y.check(page, 'image-edit done');
    const made = await pictureColors(page, file, SPOTS);
    expect([made.width, made.height]).toEqual([40, 40]);
    // Turned right, the quarters are blue, red / white, green; the square in the middle keeps them.
    expect(made.colors.map((color) => `rgb(${color.join(',')})`)).toEqual([
      BLUE,
      RED,
      WHITE,
      GREEN,
    ]);
    // The name the file is saved under.
    await expect(page.getByRole('link', { name: 'Download quarters_edited.png' })).toHaveAttribute(
      'download',
      'quarters_edited.png',
    );
  });

  test('keeps a click on a button when the preview arrives while it is pressed', async ({
    page,
    net,
    a11y,
  }) => {
    // The answer of the preview job is held back until the test lets it in.
    await page.addInitScript(() => {
      const waiting: (() => void)[] = [];
      let released = false;
      window.addEventListener('test-release-preview', () => {
        released = true;
        for (const deliver of waiting) {
          deliver();
        }
      });
      window.Worker = class extends Worker {
        override addEventListener(
          type: string,
          listener: EventListenerOrEventListenerObject,
        ): void {
          super.addEventListener(type, (event: Event) => {
            const deliver = (): void => {
              if (typeof listener === 'function') {
                listener.call(this, event);
              } else {
                listener.handleEvent(event);
              }
            };
            const data = (event as MessageEvent<{ output?: { kind?: string } } | undefined>).data;
            if (!released && data?.output?.kind === 'preview') {
              waiting.push(deliver);
            } else {
              deliver();
            }
          });
        }
      };
    });
    await open(page);
    const picture = await makePicture(page, 'image/png', 600, 400, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('late.png', 'image/png', picture));
    await expect(page.getByText('Drawing the preview…')).toBeVisible();
    await a11y.check(page, 'image-edit preview being drawn');
    const rotate = page.getByRole('button', { name: 'Rotate right', exact: true });
    await rotate.hover();
    const before = await rotate.boundingBox();
    await page.mouse.down();
    await page.evaluate(() => window.dispatchEvent(new Event('test-release-preview')));
    await expect(page.getByRole('img', { name: /^Preview of late.png/ })).toBeVisible();
    expect(await rotate.boundingBox()).toEqual(before);
    await page.mouse.up();
    await expect(status(page)).toHaveText('Rotated right. Now turned 90° clockwise.');
  });

  test('says something different at every press of Rotate, so a screen reader reads each one out', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 120, 80, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('quarters.png', 'image/png', picture));
    await expect(page.getByRole('img', { name: /^Preview of quarters.png/ })).toBeVisible();
    await expect(status(page)).toHaveText('1 image added.');
    const said: string[] = [];
    const steps: readonly [string, string][] = [
      ['Rotate right', 'Rotated right. Now turned 90° clockwise.'],
      ['Rotate right', 'Rotated right. Now turned 180° clockwise.'],
      ['Rotate right', 'Rotated right. Now turned 270° clockwise.'],
      ['Rotate right', 'Rotated right. Now in its original position.'],
      ['Rotate left', 'Rotated left. Now turned 270° clockwise.'],
      ['Rotate left', 'Rotated left. Now turned 180° clockwise.'],
      ['Flip left to right', 'Flipped left to right. Now mirrored and turned 180° clockwise.'],
      ['Flip left to right', 'Flipped left to right. Now turned 180° clockwise.'],
    ];
    for (const [name, text] of steps) {
      // The keyboard route: the button is focused and pressed with Enter.
      await press(page, name);
      await expect(status(page)).toHaveText(text);
      said.push(text);
      await a11y.check(page, `image-edit after "${text}"`);
    }
    // No two presses of the same button in a row gave the same words.
    for (let at = 1; at < said.length; at += 1) {
      expect(said[at]).not.toBe(said[at - 1]);
    }
  });

  test('flips and saves as a JPG that has no transparency', async ({ page, net, a11y }) => {
    await open(page);
    const picture = await page.evaluate(async () => {
      const canvas = document.createElement('canvas');
      canvas.width = 40;
      canvas.height = 20;
      const context = canvas.getContext('2d');
      if (context === null) {
        throw new Error('no 2D context');
      }
      context.fillStyle = 'rgb(255, 0, 0)';
      context.fillRect(0, 0, 20, 20);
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
    await upload(page, imageSample('half.png', 'image/png', file));
    await expect(page.getByText(/^40 × 20 px · /).first()).toBeVisible();
    await press(page, 'Flip left to right');
    await expect(status(page)).toHaveText('Flipped left to right. Now mirrored.');
    await page.getByLabel('Save as', { exact: true }).selectOption('jpeg');
    await expect(
      page.getByText('A JPG cannot be transparent: transparent parts become white.'),
    ).toBeVisible();
    await expect(page.getByLabel('Quality', { exact: true })).toBeVisible();
    await a11y.check(page, 'image-edit jpg');
    const jpg = await save(page, 'half_edited.jpg');
    expect(jpg.subarray(0, 2).toString('hex')).toBe('ffd8');
    const made = await pictureColors(page, jpg, [
      [0.25, 0.5],
      [0.75, 0.5],
    ]);
    expect([made.width, made.height]).toEqual([40, 20]);
    const [left, right] = made.colors as [[number, number, number], [number, number, number]];
    // The transparent half is now on the left and white; the red half on the right.
    expect(left.every((value) => value > 245)).toBe(true);
    expect(right[0]).toBeGreaterThan(230);
    expect(right[1]).toBeLessThan(40);
    expect(right[2]).toBeLessThan(40);
  });

  test('edits several pictures with one setting and offers a ZIP', async ({ page, net, a11y }) => {
    await open(page);
    const wide = await makePicture(page, 'image/png', 60, 40, QUARTERS);
    const tall = await makePicture(page, 'image/png', 40, 60, QUARTERS);
    net.watch(wide);
    net.watch(tall);
    await upload(
      page,
      imageSample('wide.png', 'image/png', wide),
      imageSample('tall.png', 'image/png', tall),
    );
    await expect(status(page)).toHaveText('2 images added.');
    await expect(page.getByText(/The settings apply to all 2 images\./)).toBeVisible();
    const crop = page.getByLabel('Crop to', { exact: true });
    await expect(crop.locator('option[value="free"]')).toBeDisabled();
    await crop.selectOption('1:1');
    await expect(page.getByLabel('Left', { exact: true })).toHaveCount(0);
    await page.getByLabel('Resize', { exact: true }).selectOption('percent');
    await enter(page, 'Percent', '50');
    await a11y.check(page, 'image-edit batch');
    await page.getByRole('button', { name: 'Apply changes', exact: true }).click();
    const archive = page.getByRole('link', { name: /^Download all as ZIP/ });
    await expect(archive).toBeVisible();
    await expect(status(page)).toContainText('Done: 2 images edited, ');
    const zip = await downloadOf(page, archive);
    expect(zipNames(zip)).toEqual(['wide_edited.png', 'tall_edited.png']);
    // Both squares are 20 x 20: the largest square of each, half the size.
    for (const index of [0, 1]) {
      const made = await pictureColors(page, zipEntry(zip, index), [[0.25, 0.25]]);
      expect([made.width, made.height]).toEqual([20, 20]);
    }
    await a11y.check(page, 'image-edit batch done');
  });

  test('says why a file cannot be used and keeps the page working', async ({ page, net, a11y }) => {
    await open(page);
    const note = Buffer.from('plain text');
    net.watch(note);
    await upload(page, imageSample('note.txt', 'text/plain', note));
    await expect(alert(page)).toHaveText(
      '1 file was skipped because it is not a supported image (JPEG, PNG, WebP, GIF or BMP).',
    );
    const damaged = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);
    net.watch(damaged);
    await upload(page, imageSample('damaged.png', 'image/png', damaged));
    await expect(alert(page)).toContainText('damaged.png');
    await expect(page.getByRole('button', { name: 'Apply changes', exact: true })).toBeDisabled();
    await a11y.check(page, 'image-edit refused');
    await press(page, 'Remove all');
    await expect(status(page)).toHaveText('All images removed.');
    // The focus went back to the choose button.
    await expect(page.getByRole('button', { name: 'Choose images' })).toBeFocused();
  });

  test('cancels nothing it has not started and refuses a result that is too large', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 30, 20, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('small.png', 'image/png', picture));
    await expect(page.getByText('Result: 30 × 20 px')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Cancel', exact: true })).toBeDisabled();
    await page.getByLabel('Resize', { exact: true }).selectOption('pixels');
    await expect(page.getByText('Enter a width or a height.')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Apply changes', exact: true })).toBeDisabled();
    await page.getByLabel('Keep the proportions').uncheck();
    await enter(page, 'Width (px)', '9000');
    await enter(page, 'Height (px)', '9000');
    await expect(page.getByText(/The result would be too large/)).toBeVisible();
    await expect(page.getByRole('button', { name: 'Apply changes', exact: true })).toBeDisabled();
    await a11y.check(page, 'image-edit too large');
  });

  test('forgets a finished result when a setting changes', async ({ page, net }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 30, 20, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('small.png', 'image/png', picture));
    await expect(page.getByText('Result: 30 × 20 px')).toBeVisible();
    await page.getByRole('button', { name: 'Apply changes', exact: true }).click();
    const link = page.getByRole('link', { name: 'Download small_edited.png' });
    await expect(link).toBeVisible();
    await press(page, 'Flip top to bottom');
    await expect(link).toHaveCount(0);
    await expect(status(page)).toContainText('the results are not up to date');
  });

  test('fits a phone (390 pixels) and a 320-pixel window without a horizontal scroll bar', async ({
    page,
    net,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 300, 200, QUARTERS);
    net.watch(picture);
    await upload(
      page,
      imageSample('a-rather-long-name-for-a-picture-from-a-phone.png', 'image/png', picture),
    );
    await expect(page.getByRole('img', { name: /^Preview of/ })).toBeVisible();
    await page.getByLabel('Crop to', { exact: true }).selectOption('free');
    await page.getByLabel('Resize', { exact: true }).selectOption('pixels');
    await page.getByLabel('Save as', { exact: true }).selectOption('webp');
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      await expectNoHorizontalScroll(page);
      await expect(page.getByRole('button', { name: 'Apply changes', exact: true })).toBeVisible();
    }
  });

  test('differs at every press in German too', async ({ page, net }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    await page.goto('/tools/image-edit');
    const picture = await makePicture(page, 'image/png', 40, 30, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('foto.png', 'image/png', picture));
    await expect(page.getByRole('img', { name: /^Vorschau von foto.png/ })).toBeVisible();
    await press(page, 'Nach rechts drehen');
    await expect(status(page)).toHaveText(
      'Nach rechts gedreht. Jetzt um 90° im Uhrzeigersinn gedreht.',
    );
    await press(page, 'Nach rechts drehen');
    await expect(status(page)).toHaveText(
      'Nach rechts gedreht. Jetzt um 180° im Uhrzeigersinn gedreht.',
    );
  });

  test('works in German', async ({ page, net, a11y }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    await page.goto('/tools/image-edit');
    await expect(
      page.getByRole('heading', { level: 1, name: 'Bilder skalieren, zuschneiden, drehen' }),
    ).toBeVisible();
    const picture = await makePicture(page, 'image/png', 40, 30, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('foto.png', 'image/png', picture));
    await expect(page.getByText(/^40 × 30 px · /).first()).toBeVisible();
    // What the browser says about a typed number comes from kern and is in German too.
    await page.getByLabel('Größe ändern', { exact: true }).selectOption('pixels');
    const width = page.getByLabel('Breite (px)', { exact: true });
    await width.fill('abc');
    await expect(width).toHaveJSProperty('validationMessage', 'Gib eine Zahl ein.');
    await a11y.check(page, 'image-edit German, text that is no number');
    // Leaving the field puts the last number back (none here).
    await page.keyboard.press('Tab');
    await expect(width).toHaveValue('');
    await expect(width).toHaveJSProperty('validationMessage', '');
  });
});

// #474: the number fields took the notation of the browser, so "1,000" was 1 on the English page of a German browser.
const NOTATIONS = {
  en: {
    mode: 'Resize',
    side: 'Width (px)',
    thousand: '1,000',
    decimal: '12.5',
    results: ['Result: 1,000 × 750 px', 'Result: 13 × 10 px'],
  },
  de: {
    mode: 'Größe ändern',
    side: 'Breite (px)',
    thousand: '1.000',
    decimal: '12,5',
    results: ['Ergebnis: 1.000 × 750 px', 'Ergebnis: 13 × 10 px'],
  },
} as const;

// The season layer tells kern the language too, but late: in one case its first request is never answered, so it does not start.
for (const { browser, first, second, change, layer } of [
  { browser: 'de-DE', first: 'en', second: 'de', change: 'Deutsch', layer: true },
  { browser: 'en-US', first: 'de', second: 'en', change: 'English', layer: false },
] as const) {
  test.describe(`image-edit in a browser with the language ${browser}`, () => {
    test.use({ locale: browser });

    test(`reads numbers as the page (${first}) writes them, and follows it to ${second}`, async ({
      page,
      net,
      a11y,
    }) => {
      await page.addInitScript((locale) => {
        window.localStorage.setItem('stuffcloud.locale', locale);
      }, first);
      if (!layer) {
        await page.route('**/api/v1/settings/appearance', () => undefined);
      }
      await page.goto('/tools/image-edit');
      expect(await page.evaluate(() => new Intl.NumberFormat().resolvedOptions().locale)).toBe(
        browser,
      );
      const picture = await makePicture(page, 'image/png', 40, 30, QUARTERS);
      net.watch(picture);
      await upload(page, imageSample('quarters.png', 'image/png', picture));
      await page.getByLabel(NOTATIONS[first].mode, { exact: true }).selectOption('pixels');

      const reads = async (language: keyof typeof NOTATIONS): Promise<void> => {
        const { side, thousand, decimal, results } = NOTATIONS[language];
        await enter(page, side, thousand);
        await expect(page.getByText(results[0], { exact: true })).toBeVisible();
        await enter(page, side, decimal);
        await expect(page.getByText(results[1], { exact: true })).toBeVisible();
        await expect(page.getByLabel(side, { exact: true })).toHaveValue(decimal);
      };
      await reads(first);
      // The number on screen changes its notation with the page, and what is typed next is read in it.
      await page.getByRole('button', { name: change, exact: true }).click();
      const { side, decimal } = NOTATIONS[second];
      await expect(page.getByLabel(side, { exact: true })).toHaveValue(decimal);
      await reads(second);
      await a11y.check(page, `image-edit ${second} in a ${browser} browser`);
    });
  });
}

test.describe('image-edit with prefers-reduced-motion: reduce', () => {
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
    const picture = await makePicture(page, 'image/png', 60, 40, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('a.png', 'image/png', picture));
    await page.getByLabel('Crop to', { exact: true }).selectOption('free');
    const running = await page.evaluate(() => document.getAnimations().length);
    expect(running).toBe(0);
    await a11y.check(page, 'image-edit reduced motion');
    await save(page, 'a_edited.png');
    await expect(status(page)).toContainText('Done: 1 image edited, ');
  });
});

/** A finger on the page, as Chromium reports it: touch down, a few moves, touch up (Playwright has no swipe). */
async function swipe(
  page: Page,
  from: { readonly x: number; readonly y: number },
  by: { readonly x: number; readonly y: number },
): Promise<void> {
  const session = await page.context().newCDPSession(page);
  const at = (step: number): { x: number; y: number }[] => [
    { x: from.x + (by.x * step) / 10, y: from.y + (by.y * step) / 10 },
  ];
  await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: at(0) });
  for (let step = 1; step <= 10; step += 1) {
    await session.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: at(step) });
  }
  await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await session.detach();
}

test.describe('image-edit on a touch screen', () => {
  // A phone-sized window on a device with a touch screen (`(any-pointer: coarse)`); the preview fills the width.
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });

  /** Opens a tall picture, so that the preview and the page both have room to scroll, and crops it to a square. */
  async function openSquare(
    page: Page,
    net: { watch: (buffer: Buffer) => void },
  ): Promise<ReturnType<Page['locator']>> {
    await open(page);
    const picture = await makePicture(page, 'image/png', 300, 600, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('tall.png', 'image/png', picture));
    const preview = page.getByRole('img', { name: 'Preview of tall.png, 300 × 600 px' });
    await expect(preview).toBeVisible();
    await page.getByLabel('Crop to', { exact: true }).selectOption('1:1');
    await expect(page.getByLabel('Top', { exact: true })).toHaveValue('150');
    return page.locator('.k-selection-frame .box');
  }

  /** Whether a finger put down in the middle of the frame lands on the frame (and so would be held by it). */
  async function frameTakesFinger(page: Page): Promise<boolean> {
    return page.evaluate(() => {
      const box = document.querySelector('.k-selection-frame .box');
      if (box === null) {
        throw new Error('no frame');
      }
      const area = box.getBoundingClientRect();
      const hit = document.elementFromPoint(area.x + area.width / 2, area.y + area.height / 2);
      return hit !== null && box.contains(hit);
    });
  }

  test('a swipe over the preview scrolls the page; the frame moves by touch only when the visitor asks', async ({
    page,
    net,
    a11y,
    browserName,
  }) => {
    const frame = await openSquare(page, net);
    const choice = page.getByRole('checkbox', { name: 'Move the frame by touch' });
    await expect(choice).not.toBeChecked();
    await expect(page.getByText(/a swipe over the preview scrolls the page/)).toBeVisible();
    await expect(
      page.getByText('Drag the frame on the preview or type the numbers below.'),
    ).toHaveCount(0);
    await frame.scrollIntoViewIfNeeded();
    // At rest the frame does not take the finger: what lies under it is the picture, and the page scrolls.
    expect(await frameTakesFinger(page)).toBe(false);
    await a11y.check(page, 'image-edit touch, frame at rest');

    if (browserName === 'chromium') {
      // Playwright can only swipe through Chromium's protocol; Firefox gets the hit test above and below.
      const area = await frame.boundingBox();
      if (area === null) {
        throw new Error('the frame has no box');
      }
      const before = await page.evaluate(() => window.scrollY);
      await swipe(
        page,
        { x: area.x + area.width / 2, y: area.y + area.height / 2 },
        { x: 0, y: -120 },
      );
      await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(before);
      await expect(page.getByLabel('Top', { exact: true })).toHaveValue('150');
    }

    // Ask for the frame by touch with the keyboard: Space on the checkbox.
    await choice.focus();
    await page.keyboard.press('Space');
    await expect(choice).toBeChecked();
    await frame.scrollIntoViewIfNeeded();
    expect(await frameTakesFinger(page)).toBe(true);
    await a11y.check(page, 'image-edit touch, frame by touch');

    if (browserName === 'chromium') {
      const area = await frame.boundingBox();
      if (area === null) {
        throw new Error('the frame has no box');
      }
      const before = await page.evaluate(() => window.scrollY);
      await swipe(
        page,
        { x: area.x + area.width / 2, y: area.y + area.height / 2 },
        { x: 0, y: -50 },
      );
      // The frame moved up with the finger and the page stayed where it was.
      await expect
        .poll(async () => Number(await page.getByLabel('Top', { exact: true }).inputValue()))
        .toBeLessThan(150);
      expect(await page.evaluate(() => window.scrollY)).toBe(before);
      await expect(status(page)).toContainText('Crop area: 300 × 300 px, 0 from the left, ');
    }

    // Off again: the page can be scrolled from the preview once more.
    await choice.focus();
    await page.keyboard.press('Space');
    await expect(choice).not.toBeChecked();
    expect(await frameTakesFinger(page)).toBe(false);
  });

  test('a mouse next to the touch screen drags the frame at once, and leaves it to the page when it goes', async ({
    page,
    net,
  }) => {
    const frame = await openSquare(page, net);
    await expect(page.getByRole('checkbox', { name: 'Move the frame by touch' })).not.toBeChecked();
    await frame.scrollIntoViewIfNeeded();
    expect(await frameTakesFinger(page)).toBe(false);
    const area = await frame.boundingBox();
    if (area === null) {
      throw new Error('the frame has no box');
    }
    const x = area.x + area.width / 2;
    const y = area.y + area.height / 2;
    await page.mouse.move(x, y);
    await expect(page.locator('.k-selection-frame .box.editable')).toBeVisible();
    await page.mouse.down();
    await page.mouse.move(x, y - 50, { steps: 5 });
    await page.mouse.up();
    await expect(status(page)).toContainText('Crop area: 300 × 300 px, 0 from the left, ');
    expect(Number(await page.getByLabel('Top', { exact: true }).inputValue())).toBeLessThan(150);
    await page.mouse.move(0, 0);
    expect(await frameTakesFinger(page)).toBe(false);
  });

  test('can be used with the keyboard alone, with the touch choice in the walk', async ({
    page,
    net,
  }) => {
    await openSquare(page, net);
    await expect(page.getByRole('checkbox', { name: 'Move the frame by touch' })).toBeVisible();
    await expectKeyboardOnly(page, 'image-edit touch');
  });
});
