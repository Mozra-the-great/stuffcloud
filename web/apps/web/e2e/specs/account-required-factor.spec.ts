import type { Locator, Page } from '@playwright/test';
import { ALICE } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The server asks for a second factor (#514, ADR 0077): whoever has none is led to the set-up and on, a page that is
// open stays as it is, and the admin area says whom it asks.

const SETTING = '/admin/second-factor';
const NEEDED = /^This server asks for a second factor for your account\. Set one up to go on/;

const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator => page.getByRole('heading', { level: 2, name });
const title = (page: Page, name: string): Locator => page.getByRole('heading', { level: 1, name });
const password = (page: Page): Locator => page.getByLabel('Current password', { exact: true });
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');

/** Presses a button or a link with the keyboard. */
async function hit(page: Page, name: string, role: 'button' | 'link' = 'button'): Promise<void> {
  await page.getByRole(role, { name, exact: true }).focus();
  await page.keyboard.press('Enter');
}

test('from the login through the set-up to the page, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.write('second-factor', { required_for: 'everybody', deadline_days: 30 });
  await page.goto('/login?next=%2Faccount%2Ftokens');
  await page.getByRole('textbox', { name: 'Login name or e-mail address' }).focus();
  await page.keyboard.type(ALICE.login);
  await page.getByLabel('Password', { exact: true }).focus();
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');

  await expect(title(page, 'Second factor')).toBeVisible();
  await expect(page).toHaveURL('/account/second-factor?next=%2Faccount%2Ftokens');
  await expect(page.getByText(NEEDED)).toBeVisible();
  await expect(page.getByText(/^You have time until .*2099/)).toBeVisible();
  await a11y.check(page, 'second factor needed');
  await attachScreenshot(page, testInfo, 'factor-needed');
  // Another page of the account leads back here.
  await page.goto('/account/sessions');
  await expect(page).toHaveURL('/account/second-factor?next=%2Faccount%2Fsessions');
  await page.goto('/account/second-factor');
  await expect(button(page, 'Set up')).toBeVisible();
  await expectKeyboardOnly(page, 'second factor needed');
  await page.goto('/account/tokens');
  await expect(page).toHaveURL('/account/second-factor?next=%2Faccount%2Ftokens');
  await expect(button(page, 'Set up')).toBeVisible();

  await hit(page, 'Use a passkey instead', 'link');
  await expect(page).toHaveURL('/account/passkeys?next=%2Faccount%2Ftokens');
  await expect(page.getByText(NEEDED)).toBeVisible();
  await a11y.check(page, 'passkeys, second factor needed');
  await page.goBack();
  await hit(page, 'Delete the account', 'link');
  await expect(title(page, 'Your data')).toBeVisible();
  await expect(button(page, 'Delete the account')).toBeVisible();
  await expect(step(page, 'A copy of your data')).toBeHidden();
  await a11y.check(page, 'own data, second factor needed');
  await page.goBack();

  await hit(page, 'Set up');
  const code = page.getByRole('textbox', { name: 'Code from your authenticator app' });
  await expect(password(page).or(code)).toBeFocused();
  if (await password(page).isVisible()) {
    await page.keyboard.type(ALICE.password);
    await page.keyboard.press('Enter');
  }
  await expect(step(page, 'Connect your authenticator app')).toBeVisible();
  await code.focus();
  await page.keyboard.type(ALICE.code);
  await page.keyboard.press('Enter');
  await expect(step(page, 'Save your recovery codes')).toBeFocused();
  await hit(page, 'I have saved them');
  await expect(page).toHaveURL('/account/tokens');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  expect(api.held).toBe(false);
  expect(api.unknown).toEqual([]);
});

test('whoever does not want one signs out', async ({ page, api }) => {
  api.signedIn = true;
  api.write('second-factor', { required_for: 'everybody', deadline_days: 30 });
  await page.goto('/account');
  await expect(page.getByText(NEEDED)).toBeVisible();
  await hit(page, 'Sign out');
  await expect(title(page, 'Sign in')).toBeFocused();
  expect(api.signedIn).toBe(false);
});

test('an account that is out of time is told so, and signs out', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.write('second-factor', { required_for: 'everybody', deadline_days: 30 });
  api.outOfTime = true;
  await page.goto('/login');
  await page.getByRole('textbox', { name: 'Login name or e-mail address' }).focus();
  await page.keyboard.type(ALICE.login);
  await page.getByLabel('Password', { exact: true }).focus();
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');
  await expect(page.locator('main .k-status-message[role="alert"]')).toContainText(
    'The account is locked until an admin of this server releases it.',
  );
  expect(api.signedIn).toBe(false);
  await a11y.check(page, 'login, out of time for a second factor');

  // A session from before.
  api.signedIn = true;
  await page.goto('/account/data');
  await expect(step(page, 'This account is locked')).toBeVisible();
  await a11y.check(page, 'account locked');
  await attachScreenshot(page, testInfo, 'factor-locked');
  // Loaded at its own address, where the walk begins at the top.
  await page.goto('/account/second-factor');
  await expect(step(page, 'This account is locked')).toBeVisible();
  await expectKeyboardOnly(page, 'account locked');
  await hit(page, 'Sign out');
  await expect(title(page, 'Sign in')).toBeFocused();
  expect(api.signedIn).toBe(false);
  expect(api.unknown).toEqual([]);
});

test('a demand that begins while a page is open leaves the page as it is', async ({
  page,
  api,
  a11y,
}) => {
  api.signedIn = true;
  api.role = 'admin';
  await page.goto('/admin/quotas');
  const sites = page.getByRole('textbox', { name: 'Sites per account' });
  await sites.fill('7');
  api.write('second-factor', { required_for: 'administrators', deadline_days: 30 });
  await page.keyboard.press('Enter');
  const toasts = page.getByRole('region', { name: 'Notifications' });
  await expect(toasts).toContainText('Nothing was changed: this server now asks');
  await expect(sites).toHaveValue('7');
  expect(api.setting('quotas')).toBeUndefined();
  await a11y.check(page, 'second factor needed now');

  const opening = page.waitForEvent('popup');
  await hit(page, 'Manage the second factor');
  const tab = await opening;
  await expect(tab).toHaveURL('/account/second-factor');
  await expect(tab.getByText(NEEDED)).toBeVisible();
  await tab.close();
  // It is set up in the other tab: the same button works now.
  api.secondFactor = true;
  await expect(sites).toHaveValue('7');
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  expect(api.setting('quotas')).toMatchObject({ sites_per_account: 7 });
});

test('an admin asks for it, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  api.signedIn = true;
  api.role = 'admin';
  api.fresh = true;
  await page.goto(SETTING);
  const nobody = page.getByRole('radio', { name: /^Nobody/ });
  await expect(nobody).toBeChecked();
  await a11y.check(page, 'who needs a second factor');
  await expectKeyboardOnly(page, 'who needs a second factor');
  await page.goto(SETTING);

  await nobody.focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('radio', { name: /^Admins/ })).toBeChecked();
  await hit(page, 'Save');
  await expect(page.locator('main .k-status-message[role="alert"]')).toContainText(
    'Nothing was saved: your own account has no second factor',
  );
  await a11y.check(page, 'who needs a second factor, own one missing');
  expect(api.setting('second-factor')).toBeUndefined();

  api.secondFactor = true;
  await hit(page, 'Save');
  await expect(step(page, 'Ask for a second factor?')).toBeFocused();
  const told = '2 accounts have to set one up first. 1 account without a password is left';
  await expect(page.getByText(told)).toBeVisible();
  await a11y.check(page, 'who needs a second factor, question');
  await attachScreenshot(page, testInfo, 'admin-factor-question');
  await hit(page, 'Save');
  await expect(status(page)).toContainText(`Saved. ${told}`);
  expect(api.setting('second-factor')).toEqual({
    required_for: 'administrators',
    deadline_days: 30,
  });
  await a11y.check(page, 'who needs a second factor, saved');
  expect(api.unknown).toEqual([]);
});

test('fits in 320 pixels, in German', async ({ page, api, a11y }) => {
  api.signedIn = true;
  await page.goto('/account');
  await button(page, 'Deutsch').click();
  await page.setViewportSize({ width: 320, height: 640 });
  api.write('second-factor', { required_for: 'everybody', deadline_days: 30 });
  await page.goto('/account/second-factor');
  await expect(page.getByText(/^Dieser Server verlangt einen zweiten Faktor/)).toBeVisible();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'second factor needed at 320 px (de)');
  api.secondFactor = true;
  api.role = 'admin';
  await page.goto(SETTING);
  await expect(page.getByRole('radio', { name: /^Alle/ })).toBeVisible();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'who needs a second factor at 320 px (de)');
});
