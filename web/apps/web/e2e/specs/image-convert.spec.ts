import type { Download, Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import {
  imageSample,
  makeNoisePicture,
  makePicture,
  pictureColors,
  type Quadrants,
} from '../support/images.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { downloaded, zipEntry, zipNames } from '../support/pdf.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';
import {
  exifWith,
  iptcWith,
  jpegBlocks,
  pngBlocks,
  PRIVATE,
  xmpWith,
} from '../../tests/credit-builders.ts';
import { jpegWith, pngWith, webpWith, type Wanted } from '../../tests/metadata-builders.ts';
import { readMetadata, type PictureKind } from '../../tests/metadata-reader.ts';
import { decodePng } from '../../tests/png-decode.ts';

// Convert and compress images in the built app, in Chromium and Firefox (T-15, #20). The pictures
// are converted in a worker, and nothing leaves the page (the privacy check of the fixtures runs at
// the end of every test; every upload is registered with `net.watch`). Whether the metadata is gone
// is decided by `tests/metadata-reader.ts`, which shares no code with the tool: it reads the bytes
// of the files the tool saved.

const NAME = 'Convert and compress images';
const RED = [255, 0, 0] as const;
const GREEN = [0, 255, 0] as const;
const BLUE = [0, 0, 255] as const;
const WHITE = [255, 255, 255] as const;
const css = (color: readonly [number, number, number]): string => `rgb(${color.join(',')})`;
const QUARTERS: Quadrants['colors'] = [css(RED), css(GREEN), css(BLUE), css(WHITE)];
/** The middle of each quarter, as shares of the width and the height. */
const SPOTS = [
  [0.25, 0.25],
  [0.75, 0.25],
  [0.25, 0.75],
  [0.75, 0.75],
] as const;

/** Everything a camera or a phone writes into a picture. */
const EVERYTHING: Wanted = {
  orientation: 6,
  gps: true,
  thumbnail: true,
  xmp: true,
  icc: true,
  text: true,
};

function status(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="alert"]');
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/image-convert');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

async function upload(page: Page, ...files: ReturnType<typeof imageSample>[]): Promise<void> {
  await page.locator('input[type="file"]').setInputFiles(files);
}

/** Presses a button with the keyboard: focus, then Enter (the keyboard route of every action). */
async function press(page: Page, name: string): Promise<void> {
  const button = page.getByRole('button', { name, exact: true });
  // A disabled button takes no key: wait until the files are read.
  await expect(button).toBeEnabled();
  await button.focus();
  await page.keyboard.press('Enter');
}

async function choose(page: Page, label: string, value: string): Promise<void> {
  const select = page.getByLabel(label, { exact: true });
  await select.focus();
  await select.selectOption(value);
}

async function downloadOf(page: Page, link: ReturnType<Page['locator']>): Promise<Buffer> {
  const download: Promise<Download> = page.waitForEvent('download');
  await link.click();
  return downloaded(await download);
}

/** The link the live conversion of the compared picture makes, and the file behind it. */
async function result(page: Page, name: string): Promise<Buffer> {
  const link = page.getByRole('link', { name: `Download ${name}` });
  await expect(link).toBeVisible({ timeout: 30_000 });
  // The link downloads under the name the page promises.
  await expect(link).toHaveAttribute('download', name);
  // Playwright's Firefox never starts a download of a WebP or AVIF blob (a plain `application/octet-stream`, PNG or JPEG
  // blob downloads at once; the click just hangs), so there the file is read from the address the link points to.
  const firefox = page.context().browser()?.browserType().name() === 'firefox';
  if (firefox && /\.(webp|avif)$/.test(name)) {
    return blobOf(link);
  }
  return downloadOf(page, link);
}

/** The bytes behind the `blob:` address of a link (the very file a click would save). */
async function blobOf(link: ReturnType<Page['locator']>): Promise<Buffer> {
  const bytes = await link.evaluate(async (anchor): Promise<number[]> => {
    if (!(anchor instanceof HTMLAnchorElement)) {
      throw new Error('not a link');
    }
    const response = await fetch(anchor.href);
    return Array.from(new Uint8Array(await response.arrayBuffer()));
  });
  return Buffer.from(bytes);
}

/** The addresses of every WebAssembly file the page has asked for so far. */
function recordWasm(page: Page): string[] {
  const seen: string[] = [];
  page.on('request', (request) => {
    if (new URL(request.url()).pathname.endsWith('.wasm')) {
      seen.push(request.url());
    }
  });
  return seen;
}

/** The file has nothing but the picture in it, by the independent reader. */
function expectNoMetadata(file: Buffer, kind: PictureKind): void {
  const report = readMetadata(file);
  expect(report.kind).toBe(kind);
  expect(report.found, `${kind}: ${report.structure.join(' ')}`).toEqual([]);
  expect(report.orientation).toBeUndefined();
}

function expectNear(
  actual: readonly (readonly number[])[],
  expected: readonly (readonly number[])[],
  tolerance: number,
): void {
  expect(actual).toHaveLength(expected.length);
  actual.forEach((color, at) => {
    color.forEach((value, channel) => {
      expect(
        Math.abs(value - (expected[at]?.[channel] ?? 0)),
        `quarter ${String(at)}, channel ${String(channel)}: ${color.join(',')} vs ${(expected[at] ?? []).join(',')}`,
      ).toBeLessThanOrEqual(tolerance);
    });
  });
}

test.describe('image-convert', () => {
  test('opens with one heading, says what happens to metadata and passes the accessibility gate', async ({
    page,
    a11y,
  }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await expect(page.getByRole('button', { name: 'Convert all', exact: true })).toBeDisabled();
    await expect(page.getByText('Add at least one image to start.')).toBeVisible();
    await expect(page.getByRole('heading', { level: 2, name: 'Metadata' })).toBeVisible();
    await expect(page.getByText(/Only what you tick here is kept/)).toBeVisible();
    const keep = page.getByRole('group', { name: 'Keep from the original' });
    await expect(keep.getByRole('checkbox')).toHaveCount(2);
    await expect(keep.getByRole('checkbox', { checked: true })).toHaveCount(0);
    await expect(page.getByText(/Colours are converted to sRGB/)).toBeVisible();
    await a11y.check(page, 'image-convert empty');
  });

  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expectKeyboardOnly(page, 'image-convert');
  });

  test('takes every kind of metadata out of a JPEG and turns it upright first', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const wasm = recordWasm(page);
    const plain = await makePicture(page, 'image/jpeg', 120, 80, QUARTERS);
    const dirty = Buffer.from(jpegWith(plain, EVERYTHING));
    // The reader finds all of it in the file that goes in: the proof below is not vacuous.
    expect(readMetadata(dirty).found).toEqual(
      expect.arrayContaining(['exif', 'gps', 'thumbnail', 'xmp', 'icc', 'comment', 'iptc']),
    );
    expect(readMetadata(dirty).orientation).toBe(6);
    net.watch(dirty);
    await upload(page, imageSample('holiday.jpg', 'image/jpeg', dirty));
    await expect(status(page)).toHaveText('1 image added.');
    await a11y.check(page, 'image-convert loaded');

    // The picture is converted as soon as it is there, with the preset; the compared size is the real one.
    const live = await result(page, 'holiday_compressed.jpg');
    await expect(page.getByText(/^Original .*, result .*: .*\.$/).first()).toBeVisible();
    await expect(
      page.getByRole('img', { name: 'Result for holiday.jpg, 80 × 120 px, JPG' }),
    ).toBeVisible();
    await a11y.check(page, 'image-convert compared');
    expectNoMetadata(live, 'jpeg');

    // The action by keyboard: Convert all, and the result is the same picture.
    await press(page, 'Convert all');
    await expect(status(page)).toContainText('Done: 1 image converted, ');
    const file = await result(page, 'holiday_compressed.jpg');
    expectNoMetadata(file, 'jpeg');
    // The orientation was applied before the stripping: the picture is 80 wide and 120 high, its quarters moved a corner on.
    const made = await pictureColors(page, file, SPOTS);
    expect([made.width, made.height]).toEqual([80, 120]);
    expectNear(made.colors, [BLUE, RED, WHITE, GREEN], 70);
    // No WebAssembly was loaded for a JPEG: the codecs are fetched on first use.
    expect(wasm).toEqual([]);
    await a11y.check(page, 'image-convert done');
  });

  test('takes every kind of metadata out of a PNG, keeps the pixels and loads the optimiser on first use', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const wasm = recordWasm(page);
    const plain = await makePicture(page, 'image/png', 120, 80, QUARTERS);
    const dirty = Buffer.from(pngWith(plain, { ...EVERYTHING, orientation: 1 }));
    expect(readMetadata(dirty).found).toEqual(
      expect.arrayContaining(['exif', 'gps', 'xmp', 'icc', 'text:Author', 'time']),
    );
    net.watch(dirty);
    await upload(page, imageSample('shot.png', 'image/png', dirty));
    const file = await result(page, 'shot_compressed.png');
    expectNoMetadata(file, 'png');
    expect(readMetadata(file).structure).toEqual(expect.arrayContaining(['IHDR', 'IDAT', 'IEND']));
    // The very same pixels as the file that went in.
    const before = decodePng(plain);
    const after = decodePng(file);
    expect([after.width, after.height]).toEqual([before.width, before.height]);
    expect(Array.from(after.data)).toEqual(Array.from(before.data));
    expect(wasm.filter((url) => /oxipng/i.test(url))).toHaveLength(1);
    expect(wasm.filter((url) => /avif/i.test(url))).toEqual([]);
    await a11y.check(page, 'image-convert png');
  });

  test('turns a PNG upright by its EXIF orientation and saves it without the optimiser, with the pixels the browser shows', async ({
    page,
    net,
  }) => {
    await open(page);
    const wasm = recordWasm(page);
    const plain = await makePicture(page, 'image/png', 60, 40, QUARTERS);
    const dirty = Buffer.from(pngWith(plain, EVERYTHING));
    net.watch(dirty);
    await page.getByLabel('Save as', { exact: true }).selectOption('png');
    await expect(page.getByLabel('Smaller PNG files')).toBeChecked();
    await page.getByLabel('Smaller PNG files').uncheck();
    await upload(page, imageSample('shot.png', 'image/png', dirty));
    const file = await result(page, 'shot_compressed.png');
    expectNoMetadata(file, 'png');
    const made = decodePng(file);
    expect([made.width, made.height]).toEqual([40, 60]);
    const spot = (x: number, y: number): number[] =>
      Array.from(made.data.subarray((y * made.width + x) * 4, (y * made.width + x) * 4 + 3));
    // Turned right: the quarters are blue, red / white, green.
    expect([spot(10, 15), spot(30, 15), spot(10, 45), spot(30, 45)]).toEqual([
      [...BLUE],
      [...RED],
      [...WHITE],
      [...GREEN],
    ]);
    expect(wasm).toEqual([]);
  });

  test('takes every kind of metadata out of a WebP and out of the other formats it is converted to', async ({
    page,
    net,
  }) => {
    await open(page);
    const plain = await makePicture(page, 'image/webp', 120, 80, QUARTERS);
    const dirty = Buffer.from(webpWith(plain, 120, 80, EVERYTHING));
    expect(readMetadata(dirty).found).toEqual(
      expect.arrayContaining(['exif', 'gps', 'xmp', 'icc']),
    );
    expect(readMetadata(dirty).orientation).toBe(6);
    net.watch(dirty);
    await upload(page, imageSample('photo.webp', 'image/webp', dirty));
    // The turn is in the metadata of a WebP: browsers apply it, and the result is upright.
    const same = await result(page, 'photo_compressed.webp');
    expectNoMetadata(same, 'webp');
    const asJpeg = async (): Promise<Buffer> => {
      await choose(page, 'Save as', 'jpeg');
      return result(page, 'photo_converted.jpg');
    };
    expectNoMetadata(await asJpeg(), 'jpeg');
    await choose(page, 'Save as', 'png');
    expectNoMetadata(await result(page, 'photo_converted.png'), 'png');
  });

  test('saves AVIF, which has no metadata, loads its encoder on first use and reads it back as input', async ({
    page,
    net,
    a11y,
  }) => {
    test.setTimeout(90_000);
    await open(page);
    const wasm = recordWasm(page);
    const plain = await makePicture(page, 'image/png', 120, 80, QUARTERS);
    net.watch(plain);
    await choose(page, 'Save as', 'avif');
    await expect(page.getByLabel('Quality', { exact: true })).toHaveValue('60');
    await expect(
      page.getByText(/AVIF files are the smallest, but saving one takes a while/),
    ).toBeVisible();
    await a11y.check(page, 'image-convert avif options');
    await upload(page, imageSample('quarters.png', 'image/png', plain));
    const avif = await result(page, 'quarters_converted.avif');
    expectNoMetadata(avif, 'avif');
    expect(wasm.filter((url) => /avif/i.test(url))).toHaveLength(1);
    const made = await pictureColors(page, avif, SPOTS);
    expect([made.width, made.height]).toEqual([120, 80]);
    expectNear(made.colors, [RED, GREEN, BLUE, WHITE], 45);
    await a11y.check(page, 'image-convert avif');

    // The file the tool made is a file the tool reads: AVIF in, PNG out.
    net.watch(avif);
    await press(page, 'Remove all');
    await choose(page, 'Save as', 'same');
    await upload(page, imageSample('quarters.avif', 'image/avif', avif));
    await expect(status(page)).toHaveText('1 image added.');
    const again = await result(page, 'quarters_compressed.avif');
    expectNoMetadata(again, 'avif');
    await choose(page, 'Save as', 'png');
    const png = await result(page, 'quarters_converted.png');
    expectNoMetadata(png, 'png');
    const decoded = decodePng(png);
    expect([decoded.width, decoded.height]).toEqual([120, 80]);
  });

  test('keeps author and copyright notice when asked, in every format, and nothing that stands next to them', async ({
    page,
    net,
    a11y,
  }) => {
    test.setTimeout(90_000);
    await open(page);
    const names = { author: 'Jane Example', copyright: '© 2026 Jane Example' };
    const plain = await makePicture(page, 'image/jpeg', 120, 80, QUARTERS);
    // Three blocks, and in each of them the names stand among a device, a serial number, a place and a time; then a GPS position and a profile.
    const dirty = Buffer.from(
      jpegWith(
        jpegBlocks(plain, { exif: exifWith(names), xmp: xmpWith(names), iptc: iptcWith(names) }),
        { gps: true, thumbnail: true, icc: true, text: true },
      ),
    );
    for (const text of Object.values(PRIVATE)) {
      expect(dirty.includes(text), text).toBe(true);
    }
    net.watch(dirty);
    await upload(page, imageSample('photo.jpg', 'image/jpeg', dirty));
    // Without a choice nothing is kept.
    expectNoMetadata(await result(page, 'photo_compressed.jpg'), 'jpeg');
    await expect(page.getByText(/^Kept:/)).toHaveCount(0);

    // The choice by keyboard: focus, then Space.
    const author = page.getByRole('checkbox', { name: 'Author' });
    const copyright = page.getByRole('checkbox', { name: 'Copyright notice' });
    await author.focus();
    await page.keyboard.press('Space');
    await expect(author).toBeChecked();
    await page.keyboard.press('Tab');
    await expect(copyright).toBeFocused();
    await page.keyboard.press('Space');
    await expect(copyright).toBeChecked();

    const kept = 'Kept: author “Jane Example” and copyright notice “© 2026 Jane Example”.';
    for (const [format, name, kind] of [
      ['same', 'photo_compressed.jpg', 'jpeg'],
      ['png', 'photo_converted.png', 'png'],
      ['webp', 'photo_converted.webp', 'webp'],
      ['avif', 'photo_converted.avif', 'avif'],
    ] as const) {
      await choose(page, 'Save as', format);
      await expect(status(page)).toContainText(kept, { timeout: 30_000 });
      const file = await result(page, name);
      await expect(page.locator('.files li')).toContainText(kept);
      const report = readMetadata(file);
      expect(report.kind).toBe(kind);
      // One EXIF block with the two entries, no byte in it that belongs to neither, and nothing else in the file.
      expect(report.found, report.structure.join(' ')).toEqual(['exif']);
      expect(report.exif).toEqual([
        {
          entries: [
            { tag: 0x013b, text: `${names.author}\0` },
            { tag: 0x8298, text: `${names.copyright}\0` },
          ],
          stray: 0,
        },
      ]);
      for (const text of Object.values(PRIVATE)) {
        expect(file.includes(text), `${kind}: ${text}`).toBe(false);
      }
      // The browser still reads the file, and it shows the same picture.
      const made = await pictureColors(page, file, SPOTS);
      expect([made.width, made.height]).toEqual([120, 80]);
      expectNear(made.colors, [RED, GREEN, BLUE, WHITE], 70);
      await a11y.check(page, `image-convert kept ${kind}`);
    }
  });

  test('reads the names of a PNG, says what an original does not have, and counts them in a batch', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const plain = await makePicture(page, 'image/png', 60, 40, QUARTERS);
    const named = Buffer.from(
      pngBlocks(plain, {
        text: [
          ['Author', 'Jane Example'],
          ['Location', PRIVATE.place],
        ],
      }),
    );
    net.watch(named);
    net.watch(plain);
    await page.getByRole('checkbox', { name: 'Author' }).check();
    await page.getByRole('checkbox', { name: 'Copyright notice' }).check();
    await upload(
      page,
      imageSample('named.png', 'image/png', named),
      imageSample('plain.png', 'image/png', plain),
    );
    await press(page, 'Convert all');
    await expect(status(page)).toContainText(
      '1 file carries the author or copyright notice you wanted to keep.',
      { timeout: 30_000 },
    );
    await expect(page.locator('.files li', { hasText: 'named.png' })).toContainText(
      'Kept: author “Jane Example”. The original has no copyright notice.',
    );
    await expect(page.locator('.files li', { hasText: 'plain.png' })).toContainText(
      'The original names no author and no copyright notice, so nothing was kept.',
    );
    const zip = await downloadOf(page, page.getByRole('link', { name: /^Download all as ZIP/ }));
    const report = readMetadata(zipEntry(zip, 0));
    expect(report.found).toEqual(['exif']);
    expect(report.exif[0]?.entries).toEqual([{ tag: 0x013b, text: 'Jane Example\0' }]);
    expect(zipEntry(zip, 0).includes(PRIVATE.place)).toBe(false);
    expectNoMetadata(zipEntry(zip, 1), 'png');
    await a11y.check(page, 'image-convert kept batch');
    await page.setViewportSize({ width: 320, height: 844 });
    await expectNoHorizontalScroll(page);
  });

  test('does not move the settings when the comparison arrives', async ({ page, net }) => {
    await open(page);
    const big = await makeNoisePicture(page, 'image/png', 1400, 900, 5);
    net.watch(big);
    const top = (): Promise<number> =>
      page
        .getByRole('checkbox', { name: 'Author' })
        .evaluate((box) => box.getBoundingClientRect().top + window.scrollY);
    await upload(page, imageSample('big.png', 'image/png', big));
    await expect(page.getByText('Converting for the preview…')).toBeVisible();
    await expect(page.getByText(/^1400 × 900 px|^Converting…$/).first()).toBeVisible();
    const before = await top();
    await expect(page.getByRole('img', { name: /^Result for/ })).toBeVisible({ timeout: 30_000 });
    expect(Math.abs((await top()) - before)).toBeLessThanOrEqual(1);
  });

  test('keeps a click on Cancel when the last result arrives while the button is pressed', async ({
    page,
    net,
  }) => {
    await open(page);
    const first = await makeNoisePicture(page, 'image/png', 700, 700, 8);
    const second = await makeNoisePicture(page, 'image/png', 700, 700, 9);
    net.watch(first);
    net.watch(second);
    await upload(
      page,
      imageSample('a.png', 'image/png', first),
      imageSample('b.png', 'image/png', second),
    );
    await press(page, 'Convert all');
    const cancel = page.getByRole('button', { name: 'Cancel', exact: true });
    await expect(cancel).toBeFocused();
    await cancel.hover();
    await page.mouse.down();
    // Both files are finished (three steps each), and the page waits for the button.
    const bar = page.getByRole('progressbar');
    await expect(bar).toHaveAttribute('aria-valuenow', '6', { timeout: 30_000 });
    await expect(page.getByRole('link', { name: /ZIP/ })).toHaveCount(0);
    await page.mouse.up();
    await expect(status(page)).toHaveText('Cancelled.');
  });

  test('sets the quality of a JPG, and a lower quality makes a smaller file', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const noise = await makeNoisePicture(page, 'image/png', 96, 96, 7);
    net.watch(noise);
    await upload(page, imageSample('noise.png', 'image/png', noise));
    await choose(page, 'Save as', 'jpeg');
    await expect(
      page.getByText('A JPG cannot be transparent: transparent parts become white.'),
    ).toBeVisible();
    const quality = page.getByLabel('Quality', { exact: true });
    await expect(quality).toHaveValue('80');
    await a11y.check(page, 'image-convert jpg');
    const link = page.getByRole('link', { name: 'Download noise_converted.jpg' });
    await quality.fill('95');
    await expect(link).toHaveCount(0);
    const high = await result(page, 'noise_converted.jpg');
    await quality.fill('10');
    await expect(link).toHaveCount(0);
    const low = await result(page, 'noise_converted.jpg');
    expect(low.length).toBeLessThan(high.length);
    expectNoMetadata(low, 'jpeg');
    await expect(status(page)).toContainText('smaller');
  });

  test('shows the original, the result and the difference, and each view has its text', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const noise = await makeNoisePicture(page, 'image/png', 64, 64, 11);
    net.watch(noise);
    await choose(page, 'Save as', 'jpeg');
    await upload(page, imageSample('noise.png', 'image/png', noise));
    await result(page, 'noise_converted.jpg');
    await expect(page.getByText(/^Similarity \(PSNR\): [\d.]+ dB/)).toBeVisible();
    // The views by keyboard: the arrow keys move through the group and select.
    const original = page.getByRole('radio', { name: 'Original' });
    const resultView = page.getByRole('radio', { name: 'Result' });
    const difference = page.getByRole('radio', { name: 'Difference' });
    await resultView.focus();
    await page.keyboard.press('ArrowLeft');
    await expect(original).toBeChecked();
    await expect(
      page.getByRole('img', { name: 'Original of noise.png, 64 × 64 px' }),
    ).toBeVisible();
    await a11y.check(page, 'image-convert original');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await expect(difference).toBeChecked();
    await expect(page.getByText(/every difference 8 times stronger than it is/)).toBeVisible();
    await expect(
      page.getByRole('img', {
        name: /Difference between the original and the result for noise\.png/,
      }),
    ).toBeVisible();
    await a11y.check(page, 'image-convert difference');
  });

  test('converts several pictures, says how each one went, keeps a broken file out and offers a ZIP without metadata', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const first = await makePicture(page, 'image/png', 60, 40, QUARTERS);
    const second = Buffer.from(
      jpegWith(await makePicture(page, 'image/jpeg', 40, 60, QUARTERS), EVERYTHING),
    );
    const third = await makePicture(page, 'image/webp', 50, 50, QUARTERS);
    const broken = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);
    for (const file of [first, second, third, broken]) {
      net.watch(file);
    }
    await upload(
      page,
      imageSample('a.png', 'image/png', Buffer.from(pngWith(first, EVERYTHING))),
      imageSample('b.jpg', 'image/jpeg', second),
      imageSample('broken.png', 'image/png', broken),
      imageSample('c.webp', 'image/webp', third),
    );
    await expect(status(page)).toHaveText('4 images added.');
    await expect(alert(page)).toContainText('broken.png is not an image this tool can read');
    await expect(
      page.getByText(/broken\.png is not an image this tool can read/, { exact: false }).first(),
    ).toBeVisible();
    await a11y.check(page, 'image-convert batch loaded');
    await press(page, 'Convert all');
    const archive = page.getByRole('link', { name: /^Download all as ZIP/ });
    await expect(archive).toBeVisible({ timeout: 30_000 });
    await expect(status(page)).toContainText('Done: 3 images converted, ');
    // The status of each picture: the size before and after, or why not.
    for (const name of ['a.png', 'b.jpg', 'c.webp']) {
      const row = page.locator('.files li', { hasText: name }).first();
      await expect(row).toContainText('→');
    }
    await expect(page.locator('.files li', { hasText: 'broken.png' }).first()).not.toContainText(
      '→',
    );
    const zip = await downloadOf(page, archive);
    expect(zipNames(zip)).toEqual(['a_compressed.png', 'b_compressed.jpg', 'c_compressed.webp']);
    expectNoMetadata(zipEntry(zip, 0), 'png');
    expectNoMetadata(zipEntry(zip, 1), 'jpeg');
    expectNoMetadata(zipEntry(zip, 2), 'webp');
    await a11y.check(page, 'image-convert batch done');
    await expect(archive).toHaveAttribute('download', 'images_converted.zip');
  });

  test('forgets a finished result when a setting changes and converts again', async ({
    page,
    net,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 30, 20, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('small.png', 'image/png', picture));
    const link = page.getByRole('link', { name: 'Download small_compressed.png' });
    await expect(link).toBeVisible({ timeout: 30_000 });
    await choose(page, 'Save as', 'webp');
    await expect(link).toHaveCount(0);
    await expect(status(page)).toHaveText(
      'The settings changed, so the converted images were discarded.',
    );
    await expect(page.getByRole('link', { name: 'Download small_converted.webp' })).toBeVisible({
      timeout: 30_000,
    });
  });

  test('says why a file cannot be used and keeps the page working; every removal works by keyboard', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const note = Buffer.from('plain text');
    net.watch(note);
    await upload(page, imageSample('note.txt', 'text/plain', note));
    await expect(alert(page)).toHaveText(
      '1 file was skipped because it is not a supported image (JPEG, PNG, WebP, AVIF, GIF or BMP).',
    );
    const damaged = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);
    net.watch(damaged);
    await upload(page, imageSample('damaged.png', 'image/png', damaged));
    await expect(alert(page)).toContainText('damaged.png');
    await expect(page.getByRole('button', { name: 'Convert all', exact: true })).toBeDisabled();
    await a11y.check(page, 'image-convert refused');
    const picture = await makePicture(page, 'image/png', 30, 20, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('ok.png', 'image/png', picture));
    await press(page, 'Remove damaged.png');
    await expect(status(page)).toHaveText('damaged.png removed.');
    await press(page, 'Remove all');
    await expect(status(page)).toHaveText('All images removed.');
    // The focus went back to the choose button.
    await expect(page.getByRole('button', { name: 'Choose images' })).toBeFocused();
  });

  test('cancels a conversion with the keyboard and goes on working', async ({
    page,
    net,
    a11y,
  }) => {
    test.setTimeout(90_000);
    await open(page);
    const big = await makeNoisePicture(page, 'image/png', 1400, 1400, 3);
    net.watch(big);
    await choose(page, 'Save as', 'avif');
    await upload(page, imageSample('big.png', 'image/png', big));
    await expect(page.getByRole('button', { name: 'Cancel', exact: true })).toBeDisabled();
    await press(page, 'Convert all');
    await expect(page.getByRole('progressbar')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
    await a11y.check(page, 'image-convert working');
    await page.keyboard.press('Enter');
    await expect(status(page)).toHaveText('Cancelled.');
    await expect(page.getByRole('link', { name: /^Download/ })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Convert all', exact: true })).toBeEnabled();
    await a11y.check(page, 'image-convert cancelled');
  });

  test('refuses a picture too large for AVIF and says so', async ({ page, net }) => {
    await open(page);
    // 5001 x 5000 pixels of one colour: a few kilobytes as a PNG, more pixels than AVIF takes.
    const huge = await page.evaluate(async () => {
      const canvas = document.createElement('canvas');
      canvas.width = 5001;
      canvas.height = 5000;
      const context = canvas.getContext('2d');
      if (context === null) {
        throw new Error('no 2D context');
      }
      context.fillStyle = 'rgb(10, 120, 200)';
      context.fillRect(0, 0, 5001, 5000);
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
    const file = Buffer.from(huge, 'base64');
    net.watch(file);
    await choose(page, 'Save as', 'avif');
    await upload(page, imageSample('huge.png', 'image/png', file));
    await expect(alert(page)).toHaveText(
      'huge.png has more than 25 megapixels, which is too many to save as AVIF. Choose another format.',
      { timeout: 30_000 },
    );
  });

  test('fits a phone (390 pixels) and a 320-pixel window without a horizontal scroll bar', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const picture = await makePicture(page, 'image/png', 300, 200, QUARTERS);
    net.watch(picture);
    await upload(
      page,
      imageSample('a-rather-long-name-for-a-picture-from-a-phone.png', 'image/png', picture),
    );
    await expect(page.getByRole('img', { name: /^Result for/ })).toBeVisible({ timeout: 30_000 });
    await choose(page, 'Save as', 'avif');
    await expect(page.getByRole('img', { name: /^Result for/ })).toBeVisible({ timeout: 30_000 });
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      await expectNoHorizontalScroll(page);
      await expect(page.getByRole('button', { name: 'Convert all', exact: true })).toBeVisible();
    }
    await a11y.check(page, 'image-convert 320 px');
  });

  test('works in German', async ({ page, net }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    await page.goto('/tools/image-convert');
    await expect(
      page.getByRole('heading', { level: 1, name: 'Bilder konvertieren und komprimieren' }),
    ).toBeVisible();
    const picture = await makePicture(page, 'image/png', 40, 30, QUARTERS);
    net.watch(picture);
    await upload(page, imageSample('foto.png', 'image/png', picture));
    await expect(page.getByText(/^40 × 30 px · /).first()).toBeVisible();
    await expect(page.getByRole('heading', { level: 2, name: 'Metadaten' })).toBeVisible();
    await expect(page.getByRole('link', { name: 'foto_compressed.png herunterladen' })).toBeVisible(
      {
        timeout: 30_000,
      },
    );
  });
});

test.describe('image-convert with prefers-reduced-motion: reduce', () => {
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
    await result(page, 'a_compressed.png');
    const running = await page.evaluate(() => document.getAnimations().length);
    expect(running).toBe(0);
    await a11y.check(page, 'image-convert reduced motion');
    await press(page, 'Convert all');
    await expect(status(page)).toContainText('Done: 1 image converted, ');
  });
});
