import type { Page } from '@playwright/test';
import { iccProfile, WIDE } from '../../tests/metadata-builders.ts';
import {
  colourPdf,
  distance,
  greyProfile,
  jpegWithOwn,
  shownColours,
  type ColourPicture,
} from '../../tests/pdf-compress-colours.ts';
import { expect, test } from '../support/fixtures.ts';
import { downloaded, pdfSample } from '../support/pdf.ts';

// The colours of the pictures of a PDF stay what they were (#345, ADR 0022): what the numbers of a picture mean is
// said by the profile the PDF names, not by one inside the JPEG, which a browser would convert with while it
// decodes. Playwright's Firefox is built with colour management switched off; a real one has mode 2, so this file
// starts it with that (e2e/README.md). The setting belongs to the browser and not to a page, hence the file of its own.
test.use({ launchOptions: { firefoxUserPrefs: { 'gfx.color_management.mode': 2 } } });

const wide = iccProfile(WIDE);
const srgb = iccProfile();
/** Red and green change places: a picture converted with this one has quite other colours. */
const swapped = iccProfile([1, 0, 2].map((at) => WIDE[at] ?? [0, 0, 0]));

const TAKEN: readonly (ColourPicture & { readonly name: string })[] = [
  { name: 'JPEG in device colours', coding: 'jpeg' },
  { name: 'JPEG, sRGB in the PDF', coding: 'jpeg', profile: srgb },
  { name: 'JPEG, wide in the PDF', coding: 'jpeg', profile: wide },
  { name: 'JPEG, wide in the file only', coding: 'jpeg', own: wide },
  { name: 'JPEG, wide in both', coding: 'jpeg', profile: wide, own: wide },
  {
    name: 'JPEG, wide in the PDF, another in the file',
    coding: 'jpeg',
    profile: wide,
    own: swapped,
  },
  { name: 'samples, wide', coding: 'raw', profile: wide },
  { name: 'JPEG 2000, wide', coding: 'jpeg2000', profile: wide },
  { name: 'indexed, wide', coding: 'indexed', profile: wide },
  { name: 'grey samples', coding: 'raw', components: 1, profile: greyProfile() },
  { name: 'grey samples, CalGray', coding: 'raw', components: 1, gamma: 1.4 },
  { name: 'grey JPEG', coding: 'jpeg', components: 1, profile: greyProfile() },
  {
    name: 'grey JPEG, another profile in the file',
    coding: 'jpeg',
    components: 1,
    gamma: 1.4,
    own: greyProfile(),
  },
  { name: 'grey JPEG 2000', coding: 'jpeg2000', components: 1, profile: greyProfile() },
];
const LEFT_ALONE: readonly ColourPicture[] = [
  { coding: 'raw', components: 1, profile: wide },
  { coding: 'jpeg', profile: greyProfile() },
];

/** The colour in the middle of the first quarter of a JPEG, as this browser decodes it for a page. */
function decodedByBrowser(page: Page, jpeg: Uint8Array): Promise<number[]> {
  return page.evaluate(async (bytes) => {
    const bitmap = await createImageBitmap(
      new Blob([new Uint8Array(bytes)], { type: 'image/jpeg' }),
      { resizeWidth: 2, resizeHeight: 2, resizeQuality: 'high' },
    );
    const context = new OffscreenCanvas(2, 2).getContext('2d');
    context?.drawImage(bitmap, 0, 0);
    return Array.from(context?.getImageData(0, 0, 1, 1).data.subarray(0, 3) ?? []);
  }, Array.from(jpeg));
}

test('keeps the colours of pictures with a profile, wherever it is, and leaves alone what it cannot keep', async ({
  page,
  net,
  a11y,
}) => {
  const original = await colourPdf([...TAKEN, ...LEFT_ALONE]);
  const file = pdfSample('colours.pdf', original);
  net.watch(file.buffer);
  await page.goto('/tools/pdf-compress');
  await page.locator('input[type="file"]').setInputFiles(file);
  const status = page.locator('.live [role="status"]');
  await expect(status).toContainText('colours.pdf opened: 1 page.');
  await expect(
    page.getByText(`${String(TAKEN.length)} pictures can be made smaller.`),
  ).toBeVisible();
  await page.getByRole('radio', { name: 'Medium compression' }).check();
  await page.getByRole('button', { name: 'Compress', exact: true }).click();
  await expect(status).toContainText('Compressed: colours_compressed.pdf');
  await expect(
    page.getByText(`${String(TAKEN.length)} pictures were made smaller: `),
  ).toBeVisible();
  await expect(page.getByText(/2 pictures were left alone: .*colour profile/)).toBeVisible();
  await a11y.check(page, 'pdf-compress colours');
  const download = page.waitForEvent('download');
  await page.getByRole('link', { name: 'Download colours_compressed.pdf' }).click();
  const saved = await downloaded(await download);

  const before = await shownColours(original);
  const after = await shownColours(saved);
  expect(after).toHaveLength(TAKEN.length + LEFT_ALONE.length);
  const moved = before.map((colours, at) => distance(colours, after[at]));
  test.info().annotations.push({ type: 'moved', description: moved.join(', ') });
  for (const [index, { name }] of TAKEN.entries()) {
    expect(moved[index], name).toBeLessThanOrEqual(3);
  }
  expect(moved.slice(TAKEN.length)).toEqual(LEFT_ALONE.map(() => 0));
  // The test can tell: the same numbers without their profile are other colours.
  expect(distance(before[0], before[2])).toBeGreaterThan(8);
});

test('this browser does convert a JPEG with a profile of its own while it decodes', async ({
  page,
}) => {
  // Why the tool takes the profile out first: without this the test above would prove nothing about it.
  await page.goto('/tools/pdf-compress');
  const plain = await decodedByBrowser(page, jpegWithOwn(undefined));
  const converted = await decodedByBrowser(page, jpegWithOwn(wide));
  expect(
    Math.max(...plain.map((level, at) => Math.abs(level - (converted[at] ?? 0)))),
  ).toBeGreaterThan(8);
});
