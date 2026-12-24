import type { Locator, Page } from '@playwright/test';
import type { AccountApi, MockEntry } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly, focusableNames, walkWithTab } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The audit log in the admin area (#39, ADR 0035) against the mocked API, whose answers can be short or empty
// although there is more, as those of the server.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page, text: string): Locator =>
  page.locator('main .k-status-message[role="status"]').filter({ hasText: text });
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const entries = (page: Page): Locator => page.getByRole('heading', { level: 2, name: 'Entries' });

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

const row = (id: number, more: Partial<MockEntry> = {}): MockEntry => ({
  id,
  at: '2026-12-20T12:00:00Z',
  actor: 'user:1/session',
  action: 'updated',
  kind: 'settings',
  key: 'smtp',
  category: 'resource',
  ...more,
});

/** `count` failed logins, the newest with the number `from`. */
const failures = (from: number, count: number): MockEntry[] =>
  Array.from({ length: count }, (_, at) =>
    row(from - at, {
      actor: null,
      action: 'login.failed',
      kind: 'user',
      key: '2',
      category: 'security',
    }),
  );

function fill(api: AccountApi): void {
  api.audit = [
    row(9, { action: 'planet.moved', kind: 'planet', key: 'mars', actor: 'user:2/token:4' }),
    row(8, {
      action: 'user.role_changed',
      kind: 'user',
      key: '2',
      category: 'security',
      before: 'user',
      after: 'moderator',
    }),
    ...failures(7, 2),
    row(5, { at: '2026-12-01T12:00:00Z' }),
  ];
}

test.beforeEach(({ api }) => {
  api.signedIn = true;
  api.role = 'admin';
});

test('reading and finding, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  fill(api);
  await page.goto('/admin/audit');
  const table = page.getByRole('table');
  await expect(table.getByRole('rowheader')).toHaveCount(5);
  await expect(page.getByText('These are all the entries there are.')).toBeVisible();
  // An action that this page does not know is shown as the server names it.
  await expect(page.getByRole('row', { name: /planet\.moved/ })).toContainText('planet: mars');
  await expect(page.getByRole('row', { name: /Account 1, in the browser/ }).first()).toContainText(
    'from User to Moderator',
  );
  await a11y.check(page, 'audit');
  await attachScreenshot(page, testInfo, 'admin-audit');
  await expectKeyboardOnly(page, 'audit');

  await expect(page.getByRole('combobox', { name: 'Who' })).toBeHidden();
  await hit(page, 'Find entries');
  const who = page.getByRole('combobox', { name: 'Who' });
  await a11y.check(page, 'audit, the filters');
  // From the button on, Tab goes through every filter and on to the end of the page.
  const names = await focusableNames(page);
  const rest = names.slice(names.indexOf('Find entries') + 1);
  expect(rest).toContain('Show');
  const stops = await walkWithTab(page, rest.length);
  expect(stops.map(({ name }) => name)).toEqual(rest);
  expect(stops.filter(({ visibleFocus, obscured }) => !visibleFocus || obscured)).toEqual([]);
  await who.selectOption({ label: 'One account' });
  const account = page.getByRole('textbox', { name: 'Account' });
  await account.fill('nobody');
  await page.keyboard.press('Enter');
  await expect(page.getByText('No account has this login name.')).toBeVisible();
  await expect(account).toBeFocused();
  await a11y.check(page, 'audit, unknown account');
  await account.fill('bob');
  await page.keyboard.press('Enter');
  await expect(status(page, '1 entry found.')).toBeVisible();
  await expect(table.getByRole('rowheader')).toHaveText(['planet.moved']);
  // The entries come next: the filters are closed, and named.
  await expect(entries(page)).toBeFocused();
  await expect(who).toBeHidden();
  await a11y.check(page, 'audit, found');
  await page.keyboard.press('Tab');
  await expect(button(page, 'Find entries Filtered by Who: bob')).toBeFocused();
  await page.keyboard.press('Enter');

  await who.selectOption({ label: 'Everybody' });
  await page.getByRole('combobox', { name: 'Area' }).selectOption('resource');
  await page.getByLabel('Before', { exact: true }).fill('2026-12-10T00:00');
  await hit(page, 'Show');
  await expect(table.getByRole('rowheader')).toHaveText(['Changed']);
  await page.getByRole('button', { name: /^Find entries/ }).press('Enter');
  await page.getByLabel('From', { exact: true }).fill('2026-12-11T00:00');
  await hit(page, 'Show');
  await expect(page.getByText('This must be later than the start.')).toBeVisible();
  await expect(page.getByLabel('Before', { exact: true })).toBeFocused();
  await a11y.check(page, 'audit, wrong time');
  await page.getByLabel('Before', { exact: true }).fill('2026-12-12T00:00');
  await hit(page, 'Show');
  await expect(page.getByText('No entry matches.')).toBeVisible();
  await a11y.check(page, 'audit, none');
  expect(api.unknown).toEqual([]);
});

test('a long search says so and can be stopped, with the keyboard alone', async ({
  page,
  api,
  a11y,
}) => {
  api.auditScan = 100;
  api.audit = [
    ...failures(1000, 250),
    row(750),
    ...failures(700, 250),
    row(300, { key: 'signup' }),
  ];
  // The third answer waits until the test lets it go.
  let go = (): void => undefined;
  const held = new Promise<void>((resolve) => {
    go = resolve;
  });
  await page.route('**/api/v1/admin/audit?*after=801', async (route) => {
    await held;
    await route.fallback();
  });
  await page.goto('/admin/audit');
  await expect(entries(page)).toBeVisible();
  await expect(page.getByRole('rowheader')).toHaveCount(100);
  await hit(page, 'Find entries');
  await page.getByRole('combobox', { name: 'Area' }).selectOption('resource');
  await hit(page, 'Show');
  await expect(status(page, 'Searching older entries.')).toBeVisible();
  await a11y.check(page, 'audit, searching');
  await hit(page, 'Stop searching');
  go();
  await expect(button(page, 'Go on searching')).toBeFocused();
  await expect(page.getByText('The search has stopped.')).toBeVisible();
  await expect(page.getByRole('rowheader')).toHaveCount(1);
  await a11y.check(page, 'audit, stopped');
  await hit(page, 'Go on searching');
  await expect(status(page, '1 more entry.')).toBeVisible();
  await expect(page.getByText('These are all the entries there are.')).toBeVisible();
  await expect(page.getByRole('rowheader')).toHaveCount(2);
  await expect(entries(page)).toBeFocused();
  await a11y.check(page, 'audit, the end');
  expect(api.unknown).toEqual([]);
});

test('older entries, and an answer that does not arrive', async ({ page, api, a11y }) => {
  api.auditScan = 60;
  api.audit = failures(150, 130);
  await page.goto('/admin/audit');
  await expect(page.getByRole('rowheader')).toHaveCount(60);
  api.plan('GET /admin/audit', 'lost');
  await hit(page, 'Show older entries');
  await expect(alert(page)).not.toHaveText('');
  await expect(page.getByRole('rowheader')).toHaveCount(60);
  await a11y.check(page, 'audit, no answer');
  await hit(page, 'Show older entries');
  await expect(status(page, '60 more entries.')).toBeVisible();
  await expect(page.getByRole('rowheader')).toHaveCount(120);
  await expect(button(page, 'Show older entries')).toBeFocused();
});

test('in German on a narrow screen', async ({ page, api, a11y }, testInfo) => {
  fill(api);
  api.audit = [row(20, { kind: 'invitation', key: 'x'.repeat(120) }), ...api.audit];
  await page.addInitScript(() => {
    localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/admin/audit');
  await expect(page.getByRole('heading', { level: 2, name: 'Einträge' })).toBeVisible();
  await expect(page.getByRole('rowheader', { name: 'Anmeldung fehlgeschlagen' })).toHaveCount(2);
  // The first entry is there without scrolling.
  await expect(page.getByRole('rowheader').first()).toBeInViewport();
  await hit(page, 'Einträge finden');
  await page.getByRole('combobox', { name: 'Wer' }).selectOption('one');
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'audit, German, 320 px');
  await attachScreenshot(page, testInfo, 'admin-audit-de-320');
});
