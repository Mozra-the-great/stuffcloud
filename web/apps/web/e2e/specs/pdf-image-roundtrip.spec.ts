import type { Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import { imageSample, makePicture, pictureColors, withOrientation } from '../support/images.ts';
import { downloaded, pdfSample } from '../support/pdf.ts';

// Image -> PDF -> image in the built app: the acceptance criterion of T-11 (#16) is that the size
// survives within the chosen resolution, and that a photo's EXIF turn is what the picture shows.

const RED = 'rgb(255,0,0)';
const GREEN = 'rgb(0,255,0)';
const BLUE = 'rgb(0,0,255)';
const WHITE = 'rgb(255,255,255)';

function status(page: Page): ReturnType<Page['locator']> {
  return page.locator('.live [role="status"]');
}

/** Makes a PDF of `picture` with the images tool (a fitted page, no margin, `dpi`). */
async function toPdf(
  page: Page,
  picture: ReturnType<typeof imageSample>,
  dpi: string,
): Promise<Buffer> {
  await page.goto('/tools/images-to-pdf');
  await expect(page.getByRole('heading', { level: 1, name: 'Images to PDF' })).toBeVisible();
  await page.locator('input[type="file"]').setInputFiles(picture);
  await page.getByLabel('Page size').selectOption('fit');
  await page.getByLabel('Margin (mm)').fill('0');
  await page.getByLabel('Resolution of a fitted page').selectOption(dpi);
  await page.getByRole('button', { name: 'Make PDF', exact: true }).click();
  const download = page.waitForEvent('download');
  await page.getByRole('link', { name: /^Download .*\.pdf$/ }).click();
  return downloaded(await download);
}

/** Turns `pdf` into pictures with the converter and returns the first picture's bytes. */
async function toPicture(
  page: Page,
  pdf: Buffer,
  dpi: string,
  format: 'png' | 'jpeg' = 'png',
): Promise<Buffer> {
  await page.goto('/tools/pdf-to-images');
  await expect(page.getByRole('heading', { level: 1, name: 'PDF to images' })).toBeVisible();
  await page.locator('input[type="file"]').setInputFiles(pdfSample('round.pdf', pdf));
  await expect(status(page)).toContainText('round.pdf opened: 1 page');
  await page.getByLabel('Image format').selectOption(format);
  await page.getByLabel('Resolution').selectOption(dpi);
  await page.getByRole('button', { name: 'Convert', exact: true }).click();
  await expect(status(page)).toContainText('Created 1 image, ');
  const download = page.waitForEvent('download');
  await page.getByRole('link', { name: /^Download round_page-1\./ }).click();
  return downloaded(await download);
}

test.describe('image to PDF to image', () => {
  for (const dpi of ['72', '96', '150', '300']) {
    test(`keeps the size of a PNG at ${dpi} dpi`, async ({ page, net }) => {
      await page.goto('/');
      const picture = await makePicture(page, 'image/png', 200, 100, [RED, GREEN, BLUE, WHITE]);
      net.watch(picture);
      const pdf = await toPdf(page, imageSample('round.png', 'image/png', picture), dpi);
      const back = await toPicture(page, pdf, dpi);
      const { width, height, colors } = await pictureColors(page, back, [
        [0.25, 0.25],
        [0.75, 0.25],
        [0.25, 0.75],
        [0.75, 0.75],
      ]);
      expect([width, height]).toEqual([200, 100]);
      // The four quarters keep their places.
      expect(colors[0]?.[0]).toBeGreaterThan(200);
      expect(colors[1]?.[1]).toBeGreaterThan(200);
      expect(colors[2]?.[2]).toBeGreaterThan(200);
      expect(colors[3]).toEqual([255, 255, 255]);
    });
  }

  test('keeps the size of a JPEG within a pixel at another resolution', async ({ page, net }) => {
    await page.goto('/');
    const picture = await makePicture(page, 'image/jpeg', 300, 200, [RED, GREEN, BLUE, WHITE]);
    net.watch(picture);
    const pdf = await toPdf(page, imageSample('round.jpg', 'image/jpeg', picture), '150');
    // The page is 144 x 96 points. At 300 dpi it comes back twice as large.
    const back = await toPicture(page, pdf, '300');
    const { width, height } = await pictureColors(page, back, [[0.5, 0.5]]);
    expect([width, height]).toEqual([600, 400]);
  });

  test('shows a photo with an EXIF turn upright', async ({ page, net }) => {
    await page.goto('/');
    // Stored 80 x 40: red on the left, blue on the right. Orientation 6 turns it a quarter clockwise,
    // so it is shown 40 x 80 with red on top.
    const flat = await makePicture(page, 'image/jpeg', 80, 40, [RED, BLUE, RED, BLUE]);
    const turned = withOrientation(flat, 6);
    net.watch(turned);
    const pdf = await toPdf(page, imageSample('tilted.jpg', 'image/jpeg', turned), '72');
    const back = await toPicture(page, pdf, '72');
    const { width, height, colors } = await pictureColors(page, back, [
      [0.5, 0.2],
      [0.5, 0.8],
    ]);
    expect([width, height]).toEqual([40, 80]);
    expect(colors[0]?.[0]).toBeGreaterThan(200);
    expect(colors[0]?.[2]).toBeLessThan(80);
    expect(colors[1]?.[2]).toBeGreaterThan(200);
    expect(colors[1]?.[0]).toBeLessThan(80);
  });

  // Stored 60 x 40 with a red top-left quarter, green top-right, blue bottom-left, white bottom-right.
  // Where the stored top-left (red) and top-right (green) corners are shown, per orientation: the
  // centre of the quarter of the shown picture, as fractions of its width and height.
  const EXPECTED: Record<number, { red: [number, number]; green: [number, number] }> = {
    1: { red: [0.25, 0.25], green: [0.75, 0.25] },
    2: { red: [0.75, 0.25], green: [0.25, 0.25] },
    3: { red: [0.75, 0.75], green: [0.25, 0.75] },
    4: { red: [0.25, 0.75], green: [0.75, 0.75] },
    5: { red: [0.25, 0.25], green: [0.25, 0.75] },
    6: { red: [0.75, 0.25], green: [0.75, 0.75] },
    7: { red: [0.75, 0.75], green: [0.75, 0.25] },
    8: { red: [0.25, 0.75], green: [0.25, 0.25] },
  };
  for (const [value, spots] of Object.entries(EXPECTED)) {
    test(`shows a photo with EXIF orientation ${value} the way the standard says`, async ({
      page,
      net,
    }) => {
      await page.goto('/');
      const flat = await makePicture(page, 'image/jpeg', 60, 40, [RED, GREEN, BLUE, WHITE]);
      const turned = withOrientation(flat, Number(value));
      net.watch(turned);
      const pdf = await toPdf(page, imageSample('o.jpg', 'image/jpeg', turned), '72');
      const back = await toPicture(page, pdf, '72');
      const { width, height, colors } = await pictureColors(page, back, [spots.red, spots.green]);
      expect([width, height]).toEqual(Number(value) >= 5 ? [40, 60] : [60, 40]);
      expect(colors[0]?.[0], 'red is where it should be').toBeGreaterThan(200);
      expect(colors[0]?.[1], 'red is red').toBeLessThan(90);
      expect(colors[1]?.[1], 'green is where it should be').toBeGreaterThan(200);
      expect(colors[1]?.[0], 'green is green').toBeLessThan(90);
    });
  }

  test('puts an A4 page back as an A4 picture', async ({ page, net }) => {
    await page.goto('/');
    const picture = await makePicture(page, 'image/png', 100, 150, [RED, GREEN, BLUE, WHITE]);
    net.watch(picture);
    await page.goto('/tools/images-to-pdf');
    await page
      .locator('input[type="file"]')
      .setInputFiles(imageSample('a4.png', 'image/png', picture));
    await page.getByRole('button', { name: 'Make PDF', exact: true }).click();
    const download = page.waitForEvent('download');
    await page.getByRole('link', { name: /^Download a4\.pdf$/ }).click();
    const pdf = await downloaded(await download);
    const back = await toPicture(page, pdf, '150');
    // 595.28 x 841.89 points at 150 dpi.
    expect(back.readUInt32BE(16)).toBe(1240);
    expect(back.readUInt32BE(20)).toBe(1754);
  });
});
