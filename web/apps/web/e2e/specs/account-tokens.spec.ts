import type { Locator, Page } from '@playwright/test';
import {
  ALICE,
  API_SECRET,
  NEXT_API_SECRET,
  problem,
  type MockToken,
} from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The page of the own API tokens (#418, SPEC 10.4) against the mocked API. Where its secrets go is searched
// for in account-links.spec.ts.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });
const row = (page: Page, name: string): Locator =>
  page.getByRole('row').filter({ has: page.getByRole('rowheader', { name, exact: true }) });

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

/** Types the password of the step-up with the keyboard. */
async function confirm(page: Page): Promise<void> {
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');
}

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

const mine = (name: string, more: Partial<MockToken> = {}): MockToken => ({
  owner: ALICE.login,
  name,
  scopes: ['sites:read'],
  expires: null,
  ...more,
});

test.beforeEach(({ api }) => {
  api.signedIn = true;
  api.role = 'user';
});

test('finding and revoking an unknown token, with the keyboard alone on a narrow screen', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.tokens = [
    mine('desk', { scopes: ['sites:write', 'account:read'], created: '2026-02-01T12:00:00Z' }),
    mine('strange', { scopes: ['tokens:write'] }),
    mine('child', { madeBy: 'strange' }),
    { ...mine('other'), owner: 'bob' },
  ];
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/account');
  const link = page.getByRole('link', { name: 'Manage API tokens' }).first();
  await expect(link).toBeVisible();
  await tabTo(page, link);
  await page.keyboard.press('Enter');

  await expect(page.getByRole('heading', { level: 1, name: 'Your API tokens' })).toBeVisible();
  await expect(row(page, 'desk')).toContainText('Sites (read and change), Own account (read)');
  await expect(row(page, 'desk')).toContainText('Feb 1, 2026');
  await expect(row(page, 'other')).toHaveCount(0);
  await expect(page.getByText('Is there one that you do not know?')).toBeVisible();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'own tokens');
  await attachScreenshot(page, testInfo, 'account-tokens-320');
  // A fresh page: the walk starts at the skip link.
  await page.reload();
  await expect(row(page, 'strange')).toBeVisible();
  await expectKeyboardOnly(page, 'own tokens');
  // The walk ended in the browser's own controls.
  await page.reload();
  await expect(row(page, 'strange')).toBeVisible();

  await tabTo(page, button(page, 'Revoke strange'));
  await page.keyboard.press('Enter');
  await expect(step(page, 'Revoke strange?')).toBeFocused();
  await expect(page.getByRole('table', { name: /These tokens are revoked with it/ })).toContainText(
    'child',
  );
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'own tokens, question');
  await tabTo(page, button(page, 'Revoke'));
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('The token strange is revoked.');
  await expect(step(page, 'Your tokens')).toBeFocused();
  await expect(page.getByRole('rowheader')).toHaveText(['desk']);
  await a11y.check(page, 'own tokens, revoked');
  // Taking a token away needs no password.
  expect(api.operations()).not.toContain('POST /auth/step-up');
  expect(api.unknown).toEqual([]);
});

test('a new token, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  await page.goto('/account/tokens');
  await expect(page.getByText('There is no token.')).toBeVisible();
  // What the role cannot give is not offered.
  await expect(page.getByRole('combobox')).toHaveCount(3);
  await a11y.check(page, 'own tokens, none');
  await hit(page, 'Create the token');
  await expect(page.getByText('Enter a name:')).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Name' })).toBeFocused();
  await a11y.check(page, 'own tokens, missing fields');
  await page.keyboard.type('publish');
  await page.getByRole('combobox', { name: 'Sites' }).selectOption({ label: 'Read and change' });
  await hit(page, 'Create the token');
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  await a11y.check(page, 'own tokens, password');
  await confirm(page);
  await expect(step(page, 'The token publish is ready')).toBeFocused();
  await expect(page.getByText(API_SECRET, { exact: true })).toBeVisible();
  await a11y.check(page, 'own tokens, the secret');
  await attachScreenshot(page, testInfo, 'account-token-secret');
  await hit(page, 'Done');
  await expect(row(page, 'publish')).toContainText('Sites (read and change)');
  await expect(page.getByText(API_SECRET)).toHaveCount(0);
  expect(api.unknown).toEqual([]);
});

test('another secret, other rights and the end of all, with the keyboard alone', async ({
  page,
  api,
  a11y,
}) => {
  api.fresh = true;
  api.tokens = [
    mine('desk', { scopes: ['sites:write'] }),
    mine('child', { scopes: ['sites:write'], madeBy: 'desk' }),
  ];
  await page.goto('/account/tokens');
  await hit(page, 'Change desk');
  await expect(step(page, 'Change desk')).toBeFocused();
  await a11y.check(page, 'own token, change');
  await page.getByRole('combobox', { name: 'Sites' }).selectOption({ label: 'Read' });
  await hit(page, 'Continue');
  await expect(step(page, 'Change desk?')).toBeFocused();
  await expect(
    page.getByRole('table', { name: 'These tokens are revoked, because' }),
  ).toContainText('child');
  await a11y.check(page, 'own token, change, question');
  await hit(page, 'Change');
  await expect(status(page)).toHaveText('The token desk is changed.');
  await expect(row(page, 'desk')).toContainText('Sites (read)');

  await hit(page, 'New secret for desk');
  await expect(step(page, 'Make a new secret for desk?')).toBeFocused();
  await a11y.check(page, 'own token, new secret, question');
  await hit(page, 'New secret');
  await expect(page.getByText(NEXT_API_SECRET, { exact: true })).toBeVisible();
  await hit(page, 'Done');

  await hit(page, 'Revoke all tokens');
  await expect(step(page, 'Revoke all your tokens?')).toBeFocused();
  await a11y.check(page, 'own tokens, all, question');
  await hit(page, 'Revoke all tokens');
  await expect(status(page)).toHaveText('1 token is revoked.');
  await expect(page.getByText('There is no token.')).toBeVisible();
  expect(api.tokens).toEqual([]);
  expect(api.unknown).toEqual([]);
});

test('what the server says in between', async ({ page, api, a11y }) => {
  api.fresh = true;
  api.tokens = [mine('desk')];
  await page.goto('/account/tokens');
  await expect(row(page, 'desk')).toBeVisible();
  // Another tab has changed it.
  api.tokens = [mine('desk', { version: 2, scopes: ['sites:write'] })];
  await hit(page, 'Revoke desk');
  await expect(alert(page)).toContainText('It was changed in the meantime');
  await expect(row(page, 'desk')).toContainText('read and change');
  await a11y.check(page, 'own tokens, changed');

  await page.getByRole('textbox', { name: 'Name' }).fill('one-more');
  await page.getByRole('combobox', { name: 'Sites' }).selectOption({ label: 'Read' });
  api.plan('PUT /tokens/one-more', problem(409, 'limit-reached'), 'lost');
  await hit(page, 'Create the token');
  await expect(alert(page)).toContainText('as many tokens as it can have');
  await a11y.check(page, 'own tokens, too many');
  await hit(page, 'Create the token');
  await expect(alert(page)).toContainText('nothing has changed so far');

  api.signedIn = false;
  await hit(page, 'Revoke desk');
  await expect(page).toHaveURL(/\/login\?next=%2Faccount%2Ftokens$/);
});

test('in German on a narrow screen', async ({ page, api, a11y }) => {
  api.role = 'admin';
  api.tokens = [mine('x'.repeat(64), { scopes: ['admin:users:write', 'tokens:read'] })];
  await page.addInitScript(() => {
    localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/account/tokens');
  await expect(page.getByRole('heading', { level: 1, name: 'Deine API-Tokens' })).toBeVisible();
  await expect(
    page.getByRole('cell', { name: /Admin: Konten \(lesen und ändern\)/ }),
  ).toBeVisible();
  await expect(page.getByRole('combobox')).toHaveCount(10);
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'own tokens, German, 320 px');
});
