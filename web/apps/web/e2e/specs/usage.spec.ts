import type { Locator, Page } from '@playwright/test';
import { ALICE } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// What the sites use: the page of the owner and the one of the admin (#50, ADR 0062), against the mocked API.

const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });
const row = (page: Page, name: string): Locator =>
  page.getByRole('row').filter({ has: page.getByRole('rowheader', { name, exact: true }) });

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

test('the owner sees what the sites use, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.signedIn = true;
  api.role = 'user';
  api.limitsUsed.set(ALICE.login, { sites: 51, storage_bytes: 1_250_000_000 });
  api.ownSites = Array.from({ length: 51 }, (_none, index) => ({
    address: `garden-${String(index + 1)}.example.org`,
    state: index === 0 ? 'draft' : 'published',
    usage: { bytes: 2_000_000, files: 12, folders: 3 },
  }));
  await page.goto('/account');
  await tabTo(page, page.getByRole('link', { name: 'See what your sites use' }));
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Your storage' })).toBeVisible();
  await expect(page.getByText('1.3 GB of 5 GB')).toBeVisible();
  await expect(row(page, 'garden-2.example.org')).toContainText('2 MB, 12 files');
  await a11y.check(page, 'own usage');
  await attachScreenshot(page, testInfo, 'account-usage');
  await expectNoHorizontalScroll(page);
  await tabTo(page, button(page, 'Next page'));
  await page.keyboard.press('Enter');
  await expect(step(page, 'Your sites, page 2')).toBeFocused();
  await expect(row(page, 'garden-51.example.org')).toBeVisible();
  await a11y.check(page, 'own usage, second page');
  await tabTo(page, button(page, 'Previous page'));
  await page.keyboard.press('Enter');
  await expect(step(page, 'Your sites')).toBeFocused();
  expect(api.unknown).toEqual([]);
});

test('the owner of a blocked site sends an appeal, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.signedIn = true;
  api.role = 'user';
  api.ownSites = [
    {
      address: 'garden.example.org',
      state: 'published',
      usage: { bytes: 2_000_000, files: 12, folders: 3 },
      blocked_since: '2026-12-22T09:00:00Z',
      blocked_message: 'It asks for <b>passwords</b>.',
    },
  ];
  await page.goto('/account/usage');
  await expect(row(page, 'garden.example.org')).toContainText('Blocked');
  await a11y.check(page, 'own usage with a blocked site');
  await tabTo(page, button(page, 'Details of the block of garden.example.org'));
  await page.keyboard.press('Enter');
  await expect(step(page, 'garden.example.org is blocked')).toBeFocused();
  await expect(page.locator('main blockquote')).toHaveText('It asks for <b>passwords</b>.');
  await a11y.check(page, 'an own site that is blocked');
  await attachScreenshot(page, testInfo, 'account-blocked-site');
  await expectNoHorizontalScroll(page);
  await page.keyboard.press('Tab');
  const text = page.getByRole('textbox', { name: 'Why the block is wrong' });
  await expect(text).toBeFocused();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter why the block is wrong.')).toBeVisible();
  await expect(text).toBeFocused();
  await a11y.check(page, 'an appeal without a word');
  await page.keyboard.type('It is the login page of my own club.');
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  await expect(
    page.getByText('The moderators have your appeal about garden.example.org.'),
  ).toBeVisible();
  expect(api.appeals).toEqual(['It is the login page of my own club.']);
  await tabTo(page, button(page, 'Details of the block of garden.example.org'));
  await page.keyboard.press('Enter');
  await expect(page.getByText(/^You sent an appeal on/)).toBeVisible();
  await a11y.check(page, 'an own site with an appeal');
  expect(api.unknown).toEqual([]);
});

test('an account without sites', async ({ page, api, a11y }) => {
  api.signedIn = true;
  await page.goto('/account/usage');
  await expect(page.getByText('You have no sites.')).toBeVisible();
  await a11y.check(page, 'own usage, no sites');
});

test('an admin sees who uses how much, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.signedIn = true;
  api.role = 'admin';
  api.limitsUsed.set('bob', { sites: 2, storage_bytes: 6_000_000_000 });
  await page.goto('/admin/usage');
  await expect(row(page, 'bob')).toContainText('6 GB of 5 GB');
  await expect(row(page, 'bob')).toContainText('As every account, above a limit');
  await expect(page.getByRole('rowheader').first()).toHaveText('bob');
  await expect(page.getByText(/^80 GB are free on the disk/)).toBeVisible();
  await a11y.check(page, 'usage of the accounts');
  await attachScreenshot(page, testInfo, 'admin-usage');
  await expectNoHorizontalScroll(page);
  await tabTo(page, button(page, 'Limits of bob'));
  await page.keyboard.press('Enter');
  await expect(step(page, 'Limits of bob')).toBeFocused();
  await tabTo(page, page.getByLabel('Storage in megabytes'));
  await page.keyboard.type('7000');
  await page.keyboard.press('Enter');
  await expect(step(page, 'Accounts by storage')).toBeFocused();
  await expect(row(page, 'bob')).toContainText('6 GB of 7 GB');
  await expect(row(page, 'bob')).toContainText('Its own');
  await a11y.check(page, 'usage of the accounts, after a change');
  expect(api.unknown).toEqual([]);
});

test('an admin turns the pages and hears about a full disk', async ({ page, api, a11y }) => {
  api.signedIn = true;
  api.role = 'admin';
  api.usagePerPage = 1;
  api.disk = { free_bytes: 5_000_000, nearly_full: true };
  await page.goto('/admin/usage');
  await expect(page.getByText(/uploads are refused until the reserve of 1 GB/)).toBeVisible();
  await a11y.check(page, 'usage of the accounts, full disk');
  await tabTo(page, button(page, 'Next page'));
  await page.keyboard.press('Enter');
  await expect(step(page, 'Accounts by storage, page 2')).toBeFocused();
  expect(api.unknown).toEqual([]);
});
