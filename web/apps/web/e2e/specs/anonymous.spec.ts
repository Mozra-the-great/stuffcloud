import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import type { Locator, Page, TestInfo } from '@playwright/test';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { ANONYMOUS_ADDRESS, SITE_KEY } from '../support/mock-anonymous.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The page for sites without an account (#54, ADR 0083), against the mocked API.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });
const SITE = `Your site ${ANONYMOUS_ADDRESS}`;

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await expect(button(page, name)).toBeEnabled();
  await button(page, name).focus();
  await page.keyboard.press('Enter');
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

async function pickFolder(page: Page, folder: string): Promise<void> {
  const chooser = page.waitForEvent('filechooser');
  await hit(page, 'Choose a folder');
  await (await chooser).setFiles(folder);
}

/** Where the key would outlive the tab, or be seen by others. */
async function expectNoTrace(page: Page): Promise<void> {
  const traces = await page.evaluate(() =>
    JSON.stringify([
      Object.entries(localStorage),
      Object.entries(sessionStorage),
      window.location.href,
      window.history.state,
    ]),
  );
  expect(traces).not.toContain(SITE_KEY);
  expect(JSON.stringify(await page.context().cookies())).not.toContain(SITE_KEY);
}

test('a folder goes online, and its key is shown once, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.anonymous.available = true;
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/login');
  await page.getByRole('link', { name: 'Upload without an account' }).focus();
  await page.keyboard.press('Enter');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Upload without an account' }),
  ).toBeVisible();
  await expect(page.getByText('It can have 10 MB and 100 files.')).toBeVisible();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'without an account, start');
  await attachScreenshot(page, testInfo, 'anonymous-320');
  // Tab begins at the top of the page.
  await page.reload();
  await expect(button(page, 'Choose a folder')).toBeVisible();
  await expectKeyboardOnly(page, 'without an account, start');
  await page.reload();

  await expect(button(page, 'Choose a folder')).toBeVisible();
  await pickFolder(
    page,
    await folderOf(testInfo, { 'index.html': '<h1>Garden</h1>', 'css/a b.css': 'h1 {}' }),
  );
  await expect(step(page, SITE)).toBeFocused();
  await expect(status(page)).toHaveText('It is online.');
  await expect(page.getByText(SITE_KEY)).toBeVisible();
  await expect(page.getByText(/There is no replacement/)).toBeVisible();
  await expect(page.getByText(/^It is online until Jan 7, 2027/)).toBeVisible();
  expect(api.anonymous.site?.files).toEqual(['index.html', 'css/a b.css']);
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'without an account, the key');
  await attachScreenshot(page, testInfo, 'anonymous-key-320');
  await expectNoTrace(page);

  await hit(page, 'I have kept it');
  await expect(page.getByText(SITE_KEY)).toHaveCount(0);
  await expect(step(page, SITE)).toBeFocused();
  await a11y.check(page, 'without an account, the site');
  await hit(page, 'Close and forget the key');
  await expect(step(page, 'New site')).toBeVisible();
  await expectNoTrace(page);
  expect(api.unknown).toEqual([]);
});

test('whoever has the key manages the site, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  // Hosting was switched off meanwhile: the way to the site stays.
  api.anonymous.site = {
    state: 'published',
    ends: '2027-01-07T12:00:00Z',
    waiting: undefined,
    files: ['index.html'],
    text: undefined,
  };
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/upload');
  await expect(page.getByText(/^You cannot upload anything here/)).toBeVisible();
  await expect(step(page, 'New site')).toHaveCount(0);
  await a11y.check(page, 'without an account, not available');

  await page.getByLabel('Key', { exact: true }).focus();
  await page.keyboard.type('ab');
  await page.keyboard.press('Enter');
  await expect(page.getByText(/This is no key/)).toBeVisible();
  await a11y.check(page, 'without an account, no key');
  await page.getByLabel('Key', { exact: true }).fill(SITE_KEY);
  await page.keyboard.press('Enter');
  await expect(step(page, SITE)).toBeFocused();
  await attachScreenshot(page, testInfo, 'anonymous-site');

  await hit(page, 'Change the end');
  await expect(step(page, `Change the end of ${ANONYMOUS_ADDRESS}`)).toBeFocused();
  await a11y.check(page, 'without an account, the end');
  await page.getByLabel('How long it is there').selectOption('30d');
  await hit(page, 'Change the end');
  await expect(status(page)).toHaveText('The site has its new end.');
  await expect(page.getByText(/^It is online until Jan 30, 2027/)).toBeVisible();

  await hit(page, 'Take offline');
  await expect(status(page)).toHaveText('The site is offline.');
  await a11y.check(page, 'without an account, offline');
  await hit(page, 'Put online');
  await expect(status(page)).toHaveText('The site is online again.');

  await hit(page, 'Upload a new version');
  await expect(step(page, `Files for ${ANONYMOUS_ADDRESS}`)).toBeFocused();
  await a11y.check(page, 'without an account, a new version');
  await pickFolder(page, await folderOf(testInfo, { 'index.html': 'new', 'setup.exe': 'MZ' }));
  await expect(alert(page)).toHaveText(/^The server does not take setup\.exe/);
  await a11y.check(page, 'without an account, a refused file');
  // What is online is still that of before.
  expect(api.anonymous.site.files).toEqual(['index.html']);
  expect(api.anonymous.site.state).toBe('published');

  await hit(page, 'Delete the site');
  await expect(step(page, `Delete ${ANONYMOUS_ADDRESS}?`)).toBeFocused();
  await a11y.check(page, 'without an account, deletion');
  await hit(page, 'Delete the site');
  await expect(status(page)).toHaveText('The site is deleted.');
  await expect(page.getByRole('heading', { level: 1 })).toBeFocused();
  await expectNoTrace(page);
  expect(api.unknown).toEqual([]);
});

test('a text goes online and is changed with the key', async ({ page, api, a11y }) => {
  api.anonymous.available = true;
  await page.goto('/upload');
  await page.getByRole('radio', { name: 'Text' }).focus();
  await page.keyboard.press('Space');
  await page.getByLabel('Title (optional)', { exact: true }).fill('Tomatoes');
  await page.getByLabel('Content', { exact: true }).fill('Water them');
  await a11y.check(page, 'without an account, a text');
  await hit(page, 'Publish');
  await expect(step(page, SITE)).toBeFocused();
  await expect(status(page)).toHaveText('It is online.');
  await hit(page, 'I have kept it');
  await hit(page, 'Change the text');
  await expect(page.getByLabel('Content', { exact: true })).toHaveValue('Water them');
  await a11y.check(page, 'without an account, the text again');
  await page.getByLabel('Content', { exact: true }).fill('Water them well');
  await hit(page, 'Publish');
  await expect(status(page)).toHaveText('It is online.');
  expect(api.anonymous.site?.text?.files[0]?.content).toBe('Water them well');
  await button(page, 'Deutsch').click();
  await expect(step(page, `Deine Seite ${ANONYMOUS_ADDRESS}`)).toBeVisible();
  await expectNoTrace(page);
  expect(api.unknown).toEqual([]);
});
