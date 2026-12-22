import { deflateSync } from 'node:zlib';
import { expect, test } from '../support/fixtures.ts';
import { imageSample, pictureColors } from '../support/images.ts';
import { downloaded } from '../support/pdf.ts';
import { pngChunk } from '../../tests/credit-builders.ts';
import { bytes } from '../../tests/image-fixtures.ts';
import { iccProfile, pngPicture, WIDE } from '../../tests/metadata-builders.ts';
import { decodePng } from '../../tests/png-decode.ts';

// Why the converter does not offer to keep a colour profile (#285, ADR 0028): the saved numbers are not the
// numbers the profile describes. Playwright's Firefox is built with colour management switched off
// (`gfx.color_management.mode` 0 in its playwright.cfg); a real Firefox has 2 (pictures with a profile are
// converted), so this file starts it with that. The setting belongs to the browser and not to a page, hence the file of its own.
test.use({ launchOptions: { firefoxUserPrefs: { 'gfx.color_management.mode': 2 } } });

test('saves the colours the browser shows, and with its old profile the file would show wrong ones', async ({
  page,
  net,
}) => {
  await page.goto('/tools/image-convert');
  // One colour, stored for a wide colour space (the primaries of Display P3).
  const stored = [200, 80, 60] as const;
  const profile = pngChunk('iCCP', bytes('Wide\0', [0], deflateSync(iccProfile(WIDE))));
  const tagged = (png: Uint8Array): Buffer =>
    Buffer.from(bytes(png.subarray(0, 33), profile, png.subarray(33)));
  const original = tagged(pngPicture(40, 30, [...stored, 255]));
  net.watch(original);
  await page
    .locator('input[type="file"]')
    .setInputFiles(imageSample('wide.png', 'image/png', original));
  const link = page.getByRole('link', { name: 'Download wide_compressed.png' });
  await expect(link).toBeVisible({ timeout: 30_000 });
  const download = page.waitForEvent('download');
  await link.click();
  const file = await downloaded(await download);

  const saved = Array.from(decodePng(file).data.subarray(0, 3));
  const shown = async (picture: Buffer): Promise<number[]> => [
    ...((await pictureColors(page, picture, [[0.5, 0.5]])).colors[0] ?? []),
  ];
  const distance = (a: readonly number[], b: readonly number[]): number =>
    Math.max(...a.map((value, at) => Math.abs(value - (b[at] ?? 0))));
  const before = await shown(original);
  const after = await shown(file);
  const wrong = await shown(tagged(file));
  const numbers = `stored ${stored.join(',')}; shown ${before.join(',')}; saved ${saved.join(',')}; saved with the old profile ${wrong.join(',')}`;
  test.info().annotations.push({ type: 'colours', description: numbers });
  // The saved numbers are not the stored ones, and they show the same colour as the original.
  expect(distance(saved, stored), numbers).toBeGreaterThan(8);
  expect(distance(before, after), numbers).toBeLessThanOrEqual(1);
  // The old profile on the new numbers is a visible error.
  expect(distance(before, wrong), numbers).toBeGreaterThan(8);
});
