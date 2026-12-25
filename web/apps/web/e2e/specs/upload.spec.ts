import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import type { Locator, Page, TestInfo } from '@playwright/test';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The upload of a folder or an archive to an own site (#52, ADR 0065), against the mocked API. The files are packed by the
// real worker; only the server is not there.

const SEND = 'POST /sites/example.org/garden/archive';
const PUBLISH = 'POST /sites/example.org/garden/versions/9f86d081884c7d659a2feaa0c55ad015/publish';
const EMPTY = { bytes: 0, files: 0, folders: 0 };
const GARDEN = { address: 'garden.example.org', state: 'draft', usage: EMPTY } as const;

const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });
const CHOOSE = 'New version for garden.example.org';
const WAITING = 'New version of garden.example.org, not published yet';

/** Presses Tab until `target` has the focus, as somebody without a mouse does. */
async function tabTo(page: Page, target: Locator): Promise<void> {
  const enough = 80;
  for (let press = 0; press < enough; press += 1) {
    await page.keyboard.press('Tab');
    if (await target.evaluate((element) => element === document.activeElement)) {
      return;
    }
  }
  await expect(target).toBeFocused();
}

/** A folder on the disk with these files. */
async function folderOf(
  testInfo: TestInfo,
  files: Readonly<Record<string, string>>,
): Promise<string> {
  const folder = testInfo.outputPath('garden');
  for (const [path, content] of Object.entries(files)) {
    await mkdir(join(folder, path, '..'), { recursive: true });
    await writeFile(join(folder, path), content);
  }
  return folder;
}

test('a folder is packed, sent and published, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.signedIn = true;
  api.ownSites = [GARDEN];
  api.leftOut = ['.DS_Store', 'css/.gitkeep'];
  const folder = await folderOf(testInfo, {
    'index.html': '<h1>Garden</h1>'.repeat(500),
    'css/garden.css': 'h1 { color: green }',
    'css/.gitkeep': '',
  });
  await page.goto('/account');
  await tabTo(page, page.getByRole('link', { name: 'Upload files to a site' }));
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Upload to a site' })).toBeVisible();
  await expect(button(page, 'Choose a folder')).toBeVisible();
  await a11y.check(page, 'upload, choice');
  await attachScreenshot(page, testInfo, 'account-upload');
  await expectNoHorizontalScroll(page);

  // Both dialogs open with the keyboard.
  await tabTo(page, button(page, 'Choose files or a ZIP archive'));
  const files = page.waitForEvent('filechooser');
  await page.keyboard.press('Enter');
  await files;
  await tabTo(page, button(page, 'Choose a folder'));
  const chooser = page.waitForEvent('filechooser');
  await page.keyboard.press('Enter');
  const request = page.waitForRequest((one) => one.url().endsWith('/archive'));
  await (await chooser).setFiles(folder);

  const headers = await (await request).allHeaders();
  expect(headers['content-type']).toBe('application/zip');
  expect(headers['if-match']).toBe('"site-1"');
  await expect(step(page, WAITING)).toBeFocused();
  await expect(page.getByText('24.5 kB, 3 files')).toBeVisible();
  await expect(page.getByText(/^Left out 2 files .*: \.DS_Store, css\/\.gitkeep$/)).toBeVisible();
  await expect(page.getByRole('status').filter({ hasText: 'Publish it' })).toBeVisible();
  await a11y.check(page, 'upload, version that waits');
  await attachScreenshot(page, testInfo, 'account-upload-waiting');

  await tabTo(page, button(page, 'Publish'));
  await page.keyboard.press('Enter');
  await expect(step(page, 'Published: garden.example.org')).toBeFocused();
  await expect(page.getByRole('link', { name: 'Open the site' })).toBeVisible();
  await a11y.check(page, 'upload, published');
  await tabTo(page, button(page, 'Upload another version'));
  await page.keyboard.press('Enter');
  await expect(step(page, CHOOSE)).toBeFocused();
  expect(
    api.calls.map(({ operation }) => operation).filter((name) => name.startsWith('POST')),
  ).toEqual([SEND, PUBLISH]);
  expect(api.unknown).toEqual([]);
});

test('what is on its way can be cancelled, and nothing is published', async ({
  page,
  api,
  a11y,
}) => {
  api.signedIn = true;
  api.ownSites = [GARDEN];
  // The server never answers.
  await page.route('**/archive', () => undefined);
  await page.goto('/account/upload');
  await expect(button(page, 'Choose a folder')).toBeVisible();
  await page.setInputFiles('.k-filedrop input[type=file]', {
    name: 'site.zip',
    mimeType: 'application/zip',
    buffer: Buffer.from('an archive'),
  });
  await expect(step(page, 'Upload to garden.example.org')).toBeFocused();
  await expect(page.getByRole('progressbar')).toBeVisible();
  await a11y.check(page, 'upload, under way');
  await tabTo(page, button(page, 'Cancel'));
  await page.keyboard.press('Enter');
  await expect(step(page, CHOOSE)).toBeFocused();
  await expect(page.getByText('Cancelled. Nothing of it was kept.')).toBeVisible();
  await a11y.check(page, 'upload, cancelled');
  expect(api.unknown).toEqual([]);
});

test('a lost answer is never sent again before the site was read', async ({ page, api, a11y }) => {
  api.signedIn = true;
  api.ownSites = [GARDEN];
  api.plan(SEND, 'lost');
  await page.goto('/account/upload');
  await expect(button(page, 'Choose a folder')).toBeVisible();
  // Dropped files without entries, as a test can make them.
  const data = await page.evaluateHandle(() => {
    const transfer = new DataTransfer();
    transfer.items.add(new File(['<h1>Garden</h1>'], 'index.html'));
    return transfer;
  });
  await page.dispatchEvent('.k-filedrop .drop', 'drop', { dataTransfer: data });
  await expect(page.getByRole('alert').filter({ hasText: 'send it again' })).toBeVisible();
  await a11y.check(page, 'upload, lost');
  await tabTo(page, button(page, 'Send again'));
  await page.keyboard.press('Enter');
  await expect(step(page, WAITING)).toBeFocused();
  await tabTo(page, button(page, 'Discard this version'));
  await page.keyboard.press('Enter');
  await expect(step(page, CHOOSE)).toBeFocused();
  await expect(page.getByText(/^The version is discarded/)).toBeVisible();
  expect(api.calls.filter(({ operation }) => operation === SEND)).toHaveLength(2);
  expect(api.unknown).toEqual([]);
});

test('a refusal names the file, in German on a narrow screen', async ({ page, api, a11y }) => {
  api.signedIn = true;
  api.ownSites = [GARDEN, { ...GARDEN, address: `${'x'.repeat(63)}.example.org` }];
  api.plan(SEND, {
    status: 422,
    body: {
      type: 'problems.md#archive-refused',
      status: 422,
      reason: 'type',
      entry: 'a/setup.exe',
    },
  });
  await page.addInitScript(() => {
    localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/account/upload');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Auf eine Seite hochladen' }),
  ).toBeVisible();
  await expect(page.getByRole('combobox', { name: 'Seite' })).toBeVisible();
  await expect(button(page, 'Ordner wählen')).toBeVisible();
  await page.setInputFiles('.k-filedrop input[type=file]', {
    name: 'seite.zip',
    mimeType: 'application/zip',
    buffer: Buffer.from('an archive'),
  });
  await expect(page.getByText(/dieses Typs haben.*Es geht um: a\/setup\.exe$/)).toBeVisible();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'upload, refused, German, 320 px');
  expect(api.unknown).toEqual([]);
});

test('without a site there is nothing to upload to', async ({ page, api, a11y }) => {
  api.signedIn = true;
  await page.goto('/account/upload');
  await expect(page.getByText('You have no site to upload to.')).toBeVisible();
  await a11y.check(page, 'upload, no sites');
  api.signedIn = false;
  await page.reload();
  await expect(page).toHaveURL(/\/login\?next=%2Faccount%2Fupload$/);
});
