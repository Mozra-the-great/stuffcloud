import type { Locator, Page } from '@playwright/test';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import type { MockCase } from '../support/mock-reports.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The reports about sites and the sites that a moderator took down (#55, ADR 0082 and 0084), against the mocked API.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

/** What a stranger may write to get something out of a moderator. */
const HOSTILE =
  '<img src="https://evil.example/x.png" onerror="alert(1)">\nSee https://evil.example/login';

const GARDEN: MockCase = {
  id: 12,
  address: 'garden.example.org',
  count: 23,
  reasons: [
    { reason: 'phishing', count: 3 },
    { reason: 'other', count: 20 },
  ],
  first_reported_at: '2026-12-20T08:00:00Z',
  last_reported_at: '2026-12-21T09:00:00Z',
  site: {
    id: 7,
    address: 'garden.example.org',
    owner: 'bob',
    visibility: 'public',
    has_password: false,
    state: 'published',
  },
  reports: [
    { reason: 'phishing', note: HOSTILE, reported_at: '2026-12-20T08:00:00Z' },
    { reason: 'other', note: '', reported_at: '2026-12-21T09:00:00Z' },
  ],
  not_kept: 21,
};

test.beforeEach(({ api }) => {
  api.signedIn = true;
  api.role = 'moderator';
  api.reports.cases = [GARDEN];
});

test('a moderator takes a site down and releases it, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  await page.goto('/admin');
  await expect(page.locator('main li a')).toHaveText(['Reports']);
  await a11y.check(page, 'admin area of a moderator');
  await page.getByRole('link', { name: 'Reports', exact: true }).focus();
  await page.keyboard.press('Enter');
  const row = page.getByRole('row').filter({
    has: page.getByRole('rowheader', { name: 'garden.example.org', exact: true }),
  });
  await expect(row).toContainText('Phishing or fraud (3), Something else (20)');
  await a11y.check(page, 'open reports');
  await attachScreenshot(page, testInfo, 'admin-reports');
  await expectNoHorizontalScroll(page);
  // From the start of the document, as somebody who opens the address.
  await page.reload();
  await expect(row).toBeVisible();
  await expectKeyboardOnly(page, 'open reports');

  await hit(page, 'View the reports about garden.example.org');
  await expect(step(page, 'Reports about garden.example.org')).toBeFocused();
  // The words of a stranger are text: no picture, no link, and the lines are kept.
  await expect(page.locator('main blockquote')).toHaveText(HOSTILE, { useInnerText: true });
  await expect(page.locator('main blockquote *')).toHaveCount(0);
  await expect(page.locator('main a[href*="example"]')).toHaveCount(0);
  await a11y.check(page, 'the reports about a site');
  await attachScreenshot(page, testInfo, 'admin-report');
  await expectNoHorizontalScroll(page);
  // On from the heading: the note, and what can be done.
  await page.keyboard.press('Tab');
  await expect(page.getByRole('textbox', { name: 'Note' })).toBeFocused();
  await page.keyboard.type('a copy of a bank');
  await page.keyboard.press('Tab');
  await expect(page.getByRole('textbox', { name: 'Message to the owner' })).toBeFocused();
  await page.keyboard.type('Please write to us.');
  await page.keyboard.press('Tab');
  await expect(page.getByRole('checkbox', { name: /^Nobody can publish/ })).toBeFocused();
  for (const name of [
    'Take the site down',
    'Delete the site',
    'Close without a measure',
    'Disable the account',
    'Back to the list',
  ]) {
    await page.keyboard.press('Tab');
    await expect(button(page, name)).toBeFocused();
  }
  await hit(page, 'Take the site down');
  await expect(step(page, 'Take garden.example.org down?')).toBeFocused();
  await a11y.check(page, 'question before a site is taken down');
  await hit(page, 'Take the site down');
  await expect(status(page)).toHaveText('garden.example.org is taken down.');
  await expect(step(page, 'Open reports')).toBeFocused();
  await expect(page.getByText('No report waits.')).toBeVisible();
  await a11y.check(page, 'no open reports');

  await hit(page, 'Handled reports');
  await expect(row).toContainText('Site taken down');
  await a11y.check(page, 'handled reports');
  await hit(page, 'View the reports about garden.example.org');
  await expect(page.getByText('Note: a copy of a bank')).toBeVisible();
  await a11y.check(page, 'a handled report');

  await hit(page, 'Blocked sites');
  await expect(row).toContainText('bob');
  await a11y.check(page, 'blocked sites');
  await hit(page, 'Details of the block of garden.example.org');
  await expect(step(page, 'Block of garden.example.org')).toBeFocused();
  await expect(page.getByRole('textbox', { name: 'Message to the owner' })).toHaveValue(
    'Please write to us.',
  );
  await a11y.check(page, 'what is said about a block');
  await attachScreenshot(page, testInfo, 'admin-block');
  await expectNoHorizontalScroll(page);
  await page.getByRole('textbox', { name: 'Note on an appeal' }).focus();
  await page.keyboard.type('asked by mail');
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('The block of garden.example.org is changed.');
  expect(api.reports.blocks.get(7)).toEqual({
    note: 'a copy of a bank',
    message: 'Please write to us.',
    appeal_note: 'asked by mail',
    block_content: true,
  });
  await hit(page, 'Release garden.example.org');
  await expect(step(page, 'Release garden.example.org?')).toBeFocused();
  await a11y.check(page, 'question before a site is released');
  await hit(page, 'Release');
  await expect(status(page)).toHaveText('garden.example.org is released.');
  await expect(page.getByText('No site is blocked.')).toBeVisible();
  expect(api.unknown).toEqual([]);
});

test('nobody closes a report that they have not seen', async ({ page, api, a11y }) => {
  await page.goto('/admin/reports');
  await hit(page, 'View the reports about garden.example.org');
  await page.getByRole('textbox', { name: 'Note' }).fill('nothing to see');
  api.reports.arrive({
    reason: 'malware',
    note: 'there is a program now',
    reported_at: '2026-12-26T09:00:00Z',
  });
  await hit(page, 'Close without a measure');
  await expect(alert(page)).toContainText('There are new reports about this site.');
  await expect(page.getByText('there is a program now')).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Note' })).toHaveValue('nothing to see');
  await a11y.check(page, 'a report that came meanwhile');
  await hit(page, 'Close without a measure');
  await expect(status(page)).toHaveText('The reports about garden.example.org are closed.');
  expect(api.unknown).toEqual([]);
});

test('an instance that gets no reports says so', async ({ page, api, a11y }) => {
  api.role = 'admin';
  api.reports.cases = [];
  api.reports.intake = 'off';
  await page.goto('/admin/reports');
  await expect(page.getByText(/^Nobody can report a site at the moment/)).toBeVisible();
  await a11y.check(page, 'no reports arrive');
});

test('the area is not for a user', async ({ page, api }) => {
  api.role = 'user';
  await page.goto('/admin/reports');
  await expect(page.getByText(/^Only an admin of this server can use this area/)).toBeVisible();
});

test('a moderator reads an appeal and blocks a site without a report', async ({
  page,
  api,
  a11y,
}) => {
  const down = { blocked_since: '2026-12-22T09:00:00Z', block_etag: '"b1"' };
  const { site } = GARDEN;
  if (!site) {
    throw new Error('the case has a site');
  }
  api.reports.cases = [];
  api.reports.blocked = [
    { ...site, ...down, appealed_at: '2026-12-23T09:00:00Z' },
    { ...site, ...down, id: 8, address: 'shed.example.org' },
  ];
  api.reports.appeals.set(7, { sent_at: '2026-12-23T09:00:00Z', text: HOSTILE });
  api.reports.sites = [{ ...site, id: 9, address: 'pond.example.org' }];
  await page.goto('/admin/reports');
  await hit(page, 'Blocked sites');
  const names = page.getByRole('rowheader');
  await expect(names).toHaveText(['garden.example.org', 'shed.example.org']);
  await page.getByRole('checkbox', { name: 'Only sites with an appeal' }).focus();
  await page.keyboard.press('Space');
  await expect(names).toHaveText(['garden.example.org']);
  await a11y.check(page, 'sites with an appeal');
  await hit(page, 'Details of the block of garden.example.org');
  await expect(page.getByRole('heading', { name: 'Appeal of the owner' })).toBeVisible();
  await expect(page.locator('main blockquote')).toHaveText(HOSTILE, { useInnerText: true });
  await expect(page.locator('main blockquote *')).toHaveCount(0);
  await a11y.check(page, 'an appeal');
  await hit(page, 'Back to the list');
  await hit(page, 'Block a site');
  await expect(step(page, 'Block a site')).toBeFocused();
  await a11y.check(page, 'a block by hand');
  await page.keyboard.press('Tab');
  const address = page.getByRole('textbox', { name: 'Address of the site' });
  await expect(address).toBeFocused();
  await page.keyboard.type('lake.example.org');
  await page.keyboard.press('Enter');
  await expect(page.getByText('There is no site with this address.')).toBeVisible();
  await expect(address).toBeFocused();
  await a11y.check(page, 'a block by hand, unknown address');
  await address.fill('pond.example.org');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('pond.example.org is blocked.');
  expect(api.unknown).toEqual([]);
});

test('a moderator disables the account of an owner after a new proof', async ({
  page,
  api,
  a11y,
}) => {
  await page.goto('/admin/reports');
  await hit(page, 'View the reports about garden.example.org');
  await hit(page, 'Disable the account');
  await expect(step(page, 'Disable the account of bob?')).toBeFocused();
  await a11y.check(page, 'question before an account is disabled');
  await page.keyboard.press('Tab');
  await page.keyboard.type('the third one');
  await hit(page, 'Disable the account');
  await expect(step(page, 'Enter your password again')).toBeVisible();
  await a11y.check(page, 'proof before an account is disabled');
  api.reports.fresh = true;
  await hit(page, 'Cancel');
  await expect(page.getByRole('textbox', { name: 'Reason' })).toHaveValue('the third one');
  await hit(page, 'Disable the account');
  await expect(status(page)).toHaveText('The account of bob is disabled.');
  await hit(page, 'View the reports about garden.example.org');
  await expect(page.getByText(/^The account of the owner was disabled on/)).toBeVisible();
  await a11y.check(page, 'reports with a disabled account');
  await page.getByRole('textbox', { name: 'Note' }).fill('nothing of it is wanted');
  await hit(page, 'Delete the site');
  await expect(step(page, 'Delete garden.example.org?')).toBeFocused();
  await a11y.check(page, 'question before a site is deleted');
  await hit(page, 'Delete the site');
  await expect(status(page)).toHaveText('garden.example.org is deleted.');
  expect(api.unknown).toEqual([]);
});

test('the list of blocked content, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.reports.entries.set(`sha256:${'ab'.repeat(32)}`, 'a kit');
  await page.goto('/admin/reports');
  await hit(page, 'Blocked content');
  await expect(
    page.getByText('1 of 10,000 files, 0 of 100 file names, 0 of 50 texts.'),
  ).toBeVisible();
  await a11y.check(page, 'blocked content');
  await attachScreenshot(page, testInfo, 'admin-blocklist');
  await expectNoHorizontalScroll(page);
  const value = page.getByRole('textbox', { name: 'What is blocked' });
  await value.focus();
  await page.keyboard.type('EVIL.example');
  await page.keyboard.press('Tab');
  await page.keyboard.type('a phishing kit');
  await hit(page, 'Block');
  await expect(page.getByText('The server cannot use this.')).toBeVisible();
  await expect(value).toBeFocused();
  await a11y.check(page, 'blocked content, wrong entry');
  await value.fill('evil.example');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('text:evil.example is on the list.');
  await a11y.check(page, 'blocked content, new entry');
  await page.getByRole('combobox', { name: 'Show' }).selectOption('text');
  await expect(page.getByRole('rowheader')).toHaveText(['evil.example']);
  await hit(page, 'Remove text:evil.example');
  await expect(step(page, 'Take text:evil.example off the list?')).toBeFocused();
  await a11y.check(page, 'question before an entry is removed');
  await hit(page, 'Remove');
  await expect(status(page)).toHaveText('text:evil.example is off the list.');
  expect([...api.reports.entries.keys()]).toHaveLength(1);
  expect(api.unknown).toEqual([]);
});
