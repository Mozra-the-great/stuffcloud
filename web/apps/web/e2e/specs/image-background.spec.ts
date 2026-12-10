import type { Download, Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import { imageSample } from '../support/images.ts';
import { png } from '../support/png.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { downloaded } from '../support/pdf.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';
import { backgroundSet, scoreMatte } from '../../perf/background-set.ts';
import { readMetadata } from '../../tests/metadata-reader.ts';
import { decodePng } from '../../tests/png-decode.ts';

// The background remover in the built app, in Chromium and Firefox (T-16, #21). The model (U²-Netp)
// and its runtime (onnxruntime-web, one thread) are files of the build, fetched from the app's own
// address the first time a picture is cut (ADR 0024); the privacy check of the fixtures lets exactly
// those two `GET`s through and fails the test on anything else, and every upload is registered with
// `net.watch`. The picture is a generated one (an object of a known shape on a gradient), so the
// result can be compared with the truth.

const NAME = 'Remove image background';
/** The shortest overlap with the truth that counts as finding the subject (the spike measured 0.996 on this picture, ADR 0024). */
const FOUND = 0.9;

function status(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="alert"]');
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/image-background');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

const SUBJECT = ((): { png: Buffer; mask: Uint8Array } => {
  const found = backgroundSet().find((picture) => picture.name.startsWith('blob'));
  if (found === undefined) {
    throw new Error('the test set has no blob');
  }
  const { raster } = found;
  const picture = png(raster.width, raster.height, (x, y) => {
    const at = (y * raster.width + x) * 4;
    return [raster.data[at] ?? 0, raster.data[at + 1] ?? 0, raster.data[at + 2] ?? 0];
  });
  return { png: picture, mask: found.mask };
})();

async function upload(page: Page, name = 'subject.png', picture = SUBJECT.png): Promise<void> {
  await page.locator('input[type="file"]').setInputFiles([imageSample(name, 'image/png', picture)]);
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
  await expect(link).toBeVisible({ timeout: 60_000 });
  await expect(link).toHaveAttribute('download', name);
  const download: Promise<Download> = page.waitForEvent('download');
  await link.click();
  return downloaded(await download);
}

/** The addresses of the model and the runtime the page has asked for. */
function recordModel(page: Page): { model: string[]; runtime: string[] } {
  const seen = { model: [] as string[], runtime: [] as string[] };
  page.on('request', (request) => {
    const path = new URL(request.url()).pathname;
    if (path.endsWith('.onnx')) {
      seen.model.push(request.url());
    } else if (path.endsWith('.wasm')) {
      seen.runtime.push(request.url());
    }
  });
  return seen;
}

test.describe('image-background', () => {
  test('opens with one heading, says what the first cut downloads and passes the accessibility gate', async ({
    page,
    a11y,
  }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await expect(
      page.getByRole('button', { name: 'Remove background', exact: true }),
    ).toBeDisabled();
    await expect(page.getByText('Add an image to begin.')).toBeVisible();
    await a11y.check(page, 'image-background empty');
  });

  // One walk to a page: Firefox visits the last link twice on a second round of Tab through the same document (pdf-merge and image-convert do it too), so each state gets a fresh page.
  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expectKeyboardOnly(page, 'image-background empty');
  });

  test('can be used with the keyboard alone with a picture', async ({ page, net }) => {
    await open(page);
    net.watch(SUBJECT.png);
    await upload(page);
    await expect(page.getByRole('img', { name: 'The original picture subject.png' })).toBeVisible();
    await expectKeyboardOnly(page, 'image-background with a picture');
  });

  test('downloads the model once from its own address, cuts the subject out and saves a transparent PNG', async ({
    page,
    net,
    a11y,
  }) => {
    test.setTimeout(120_000);
    await open(page);
    const requested = recordModel(page);
    net.watch(SUBJECT.png);
    await upload(page);
    await expect(status(page)).toHaveText('subject.png added.');
    await expect(page.getByText(/^512 × 384 px · /)).toBeVisible();
    await expect(page.getByText(/The first cut downloads the model once, about /)).toBeVisible();
    await a11y.check(page, 'image-background loaded');
    // Nothing is fetched before the first cut: the model is lazy.
    expect(requested).toEqual({ model: [], runtime: [] });

    await press(page, 'Remove background');
    await expect(page.getByRole('progressbar')).toBeVisible();
    await a11y.check(page, 'image-background working');
    await expect(status(page)).toContainText('Done: subject_cutout.png is ready, 512 × 384 px, ', {
      timeout: 90_000,
    });
    await expect(
      page.getByText('The model is already in this browser. Nothing is downloaded.'),
    ).toBeVisible();
    expect(requested.model).toHaveLength(1);
    expect(requested.runtime).toHaveLength(1);
    await expect(
      page.getByRole('img', {
        name: 'The picture subject.png with the background removed, on a chequered backdrop',
      }),
    ).toBeVisible();
    await a11y.check(page, 'image-background done');

    const file = await savedPng(page, 'subject_cutout.png');
    const metadata = readMetadata(file);
    expect(metadata.kind).toBe('png');
    expect(metadata.found).toEqual([]);
    const made = decodePng(file);
    expect([made.width, made.height]).toEqual([512, 384]);
    const alpha = new Uint8Array(made.width * made.height);
    for (let at = 0; at < alpha.length; at += 1) {
      alpha[at] = made.data[at * 4 + 3] ?? 0;
    }
    const { iou } = scoreMatte(alpha, SUBJECT.mask);
    expect(iou, 'the overlap of the cut with the true subject').toBeGreaterThan(FOUND);
    // The middle of the subject stays, the corner goes.
    expect(alpha[192 * made.width + 256] ?? 0).toBeGreaterThan(200);
    expect(alpha[5 * made.width + 5] ?? 255).toBeLessThan(50);

    // A second cut needs no download: the session lives on in the worker.
    await press(page, 'Remove background');
    await expect(status(page)).toContainText('Done: subject_cutout.png is ready', {
      timeout: 60_000,
    });
    expect(requested.model).toHaveLength(1);
    expect(requested.runtime).toHaveLength(1);
  });

  test('cuts with sharp edges, which leave fewer half transparent pixels than soft ones', async ({
    page,
    net,
  }) => {
    test.setTimeout(120_000);
    await open(page);
    net.watch(SUBJECT.png);
    await upload(page);
    const half = async (): Promise<number> => {
      const made = decodePng(await savedPng(page, 'subject_cutout.png'));
      let count = 0;
      for (let at = 3; at < made.data.length; at += 4) {
        const alpha = made.data[at] ?? 0;
        if (alpha > 20 && alpha < 235) {
          count += 1;
        }
      }
      return count;
    };
    await press(page, 'Remove background');
    const soft = await half();
    await page.getByLabel('Edges', { exact: true }).selectOption('sharp');
    await expect(page.getByRole('link', { name: /^Download/ })).toHaveCount(0);
    await press(page, 'Remove background');
    const sharp = await half();
    expect(sharp).toBeLessThan(soft);
  });

  test('can be cancelled while it works, and cuts again afterwards', async ({ page, net }) => {
    test.setTimeout(120_000);
    await open(page);
    net.watch(SUBJECT.png);
    await upload(page);
    await press(page, 'Remove background');
    await expect(page.getByRole('progressbar')).toBeVisible();
    // The cancel button has the focus while the work runs.
    await expect(page.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(status(page)).toHaveText('Cancelled.');
    await expect(page.getByRole('progressbar')).toHaveCount(0);
    await expect(
      page.getByRole('button', { name: 'Remove background', exact: true }),
    ).toBeFocused();
    await press(page, 'Remove background');
    await expect(status(page)).toContainText('Done: subject_cutout.png is ready', {
      timeout: 90_000,
    });
  });

  test('names a file that is not a picture', async ({ page, net, a11y }) => {
    await open(page);
    const text = Buffer.from('this is not a picture');
    net.watch(text);
    await page
      .locator('input[type="file"]')
      .setInputFiles([{ name: 'notes.png', mimeType: 'image/png', buffer: text }]);
    await expect(alert(page)).toContainText('notes.png is not an image this tool can read');
    await expect(
      page.getByRole('button', { name: 'Remove background', exact: true }),
    ).toBeDisabled();
    await a11y.check(page, 'image-background unreadable');
  });

  test('fits a window of 320 pixels with a picture loaded', async ({ page, net, a11y }) => {
    test.setTimeout(120_000);
    await open(page);
    net.watch(SUBJECT.png);
    await upload(page);
    await press(page, 'Remove background');
    await expect(page.getByRole('link', { name: 'Download subject_cutout.png' })).toBeVisible({
      timeout: 90_000,
    });
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      await expectNoHorizontalScroll(page);
      await expect(
        page.getByRole('button', { name: 'Remove background', exact: true }),
      ).toBeVisible();
    }
    await a11y.check(page, 'image-background 320 px');
  });

  test('works in German', async ({ page, net }) => {
    test.setTimeout(120_000);
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    await page.goto('/tools/image-background');
    await expect(
      page.getByRole('heading', { level: 1, name: 'Bildhintergrund entfernen' }),
    ).toBeVisible();
    net.watch(SUBJECT.png);
    await upload(page, 'foto.png');
    await expect(page.getByText(/Der erste Schnitt lädt das Modell einmal herunter/)).toBeVisible();
    await press(page, 'Hintergrund entfernen');
    await expect(page.getByRole('link', { name: 'foto_cutout.png herunterladen' })).toBeVisible({
      timeout: 90_000,
    });
  });
});

test.describe('image-background without a service worker', () => {
  // Playwright can only answer the requests of a worker for itself when no service worker serves them first.
  test.use({ serviceWorkers: 'block' });

  test('says so when the model cannot be loaded, and works again once it can', async ({
    page,
    net,
    a11y,
  }) => {
    test.setTimeout(120_000);
    await open(page);
    net.watch(SUBJECT.png);
    let blocked = true;
    await page.route(/\.onnx$/, async (route) => {
      if (blocked) {
        await route.fulfill({ status: 503, body: 'unavailable' });
      } else {
        await route.continue();
      }
    });
    await upload(page);
    await press(page, 'Remove background');
    await expect(alert(page)).toHaveText(
      'The model could not be loaded. Check your connection and try again. Your picture was not uploaded.',
      { timeout: 60_000 },
    );
    await a11y.check(page, 'image-background model failed');
    blocked = false;
    await press(page, 'Remove background');
    await expect(status(page)).toContainText('Done: subject_cutout.png is ready', {
      timeout: 90_000,
    });
  });
});

test.describe('image-background with prefers-reduced-motion: reduce', () => {
  test.use({ reducedMotion: 'reduce' });

  test('shows the whole flow without motion and passes the accessibility gate', async ({
    page,
    net,
    a11y,
  }) => {
    test.setTimeout(120_000);
    await open(page);
    expect(await page.evaluate(() => matchMedia('(prefers-reduced-motion: reduce)').matches)).toBe(
      true,
    );
    net.watch(SUBJECT.png);
    await upload(page);
    await press(page, 'Remove background');
    await expect(page.getByRole('progressbar')).toBeVisible();
    expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
    await expect(page.getByRole('link', { name: 'Download subject_cutout.png' })).toBeVisible({
      timeout: 90_000,
    });
    await a11y.check(page, 'image-background reduced motion');
  });
});
