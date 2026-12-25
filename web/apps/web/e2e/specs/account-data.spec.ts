import { readFile } from 'node:fs/promises';
import type { Locator, Page } from '@playwright/test';
import { accountCopy, ALICE, BOB, COPY_CANARY, problem } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// A copy of the own account and its deletion (#41, ADR 0045) against the mocked API.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });

const START = 'Delete the account';
const ASK = 'Delete the account alice for good?';
const NOW = 'Delete the account for good';
const FIELD = 'To confirm, enter the login name alice';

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

/** Goes to the question and types the login name. */
async function ask(page: Page): Promise<void> {
  await page.goto('/account/data');
  await hit(page, START);
  await expect(step(page, ASK)).toBeFocused();
  await page.getByLabel(FIELD).focus();
  await page.keyboard.type(ALICE.login);
}

test.beforeEach(({ api }) => {
  api.signedIn = true;
});

test('the copy is a file, and nothing of it stays, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/account');
  await page.getByRole('link', { name: 'Copy your data or delete the account' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Your data' })).toBeVisible();
  await expect(button(page, 'Download the copy')).toBeVisible();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'own data');
  await attachScreenshot(page, testInfo, 'account-data-320');
  // A fresh page: the walk starts at the skip link.
  await page.reload();
  await expect(button(page, 'Download the copy')).toBeVisible();
  await expectKeyboardOnly(page, 'own data');

  await hit(page, 'Download the copy');
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  await a11y.check(page, 'own data, password');
  const started = page.waitForEvent('download');
  await confirm(page);
  const file = await started;
  expect(file.suggestedFilename()).toMatch(/^stuffcloud-account-\d{4}-\d\d-\d\d\.zip$/);
  expect((await readFile(await file.path())).equals(accountCopy())).toBe(true);
  await expect(status(page)).toContainText('The copy is complete.');
  await a11y.check(page, 'own data, copied');
  expect(await page.content()).not.toContain(COPY_CANARY);
  expect(
    await page.evaluate(() =>
      JSON.stringify([Object.entries(localStorage), Object.entries(sessionStorage)]),
    ),
  ).not.toContain(COPY_CANARY);
  expect(api.unknown).toEqual([]);
});

test('a copy without the files of the sites says so', async ({ page, api, a11y }) => {
  api.fresh = true;
  // The longest texts the page has for it.
  const comment = 'left_out: lost, too_many, unreadable, busy\nSome files are NOT in it.';
  api.plan('POST /account/export', { status: 200, body: accountCopy(comment) });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/account/data');
  const started = page.waitForEvent('download');
  await hit(page, 'Download the copy');
  expect((await started).suggestedFilename()).toMatch(/\.zip$/);
  await expect(alert(page)).toContainText('Files of your sites are missing in the copy');
  await expect(alert(page)).toContainText('Ask the operator of this server');
  await expect(button(page, 'Download the copy')).toBeFocused();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'own data, copied without files');
});

test('why there is no copy', async ({ page, api, a11y }) => {
  api.fresh = true;
  api.plan(
    'POST /account/export',
    problem(429, 'too-many-requests', '', { 'retry-after': '120' }),
    { status: 200, body: 'half a copy' },
    'lost',
  );
  await page.goto('/account/data');
  for (const text of [
    'You have asked for several copies lately, or one is still being made.',
    'The copy broke off on the way',
    'The server does not answer.',
  ]) {
    await hit(page, 'Download the copy');
    await expect(alert(page)).toContainText(text);
    await expect(button(page, 'Download the copy')).toBeFocused();
  }
  await a11y.check(page, 'own data, no copy');
});

test('deleting the account, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  api.tokens = [
    { owner: ALICE.login, name: 'desk', scopes: ['sites:read'], expires: null },
    { owner: 'bob', name: 'child', scopes: ['sites:read'], expires: null, maker: ALICE.login },
  ];
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/account/data');
  await hit(page, START);
  await confirm(page);
  await expect(step(page, ASK)).toBeFocused();
  await expect(page.getByRole('listitem').filter({ hasText: ALICE.email })).toBeVisible();
  await expect(page.getByRole('listitem').filter({ hasText: 'Backups' })).toBeVisible();
  await expect(page.getByRole('table', { name: 'These API tokens stop working' })).toContainText(
    'bob',
  );
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'deleting the account');
  await attachScreenshot(page, testInfo, 'account-delete-320');
  expect(api.signedIn).toBe(true);

  await hit(page, NOW);
  await expect(page.getByLabel(FIELD)).toBeFocused();
  await expect(page.getByText('This is not the login name. Enter alice.')).toBeVisible();
  await a11y.check(page, 'deleting the account, wrong name');
  await page.keyboard.type(ALICE.login);
  await page.keyboard.press('Enter');
  await expect(step(page, 'Your account is deleted')).toBeFocused();
  await expect(page.getByText(`A last e-mail to ${ALICE.email}`)).toBeVisible();
  await a11y.check(page, 'the account is deleted');
  expect(api.signedIn).toBe(false);
  await page.goto('/account');
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
  expect(api.unknown).toEqual([]);
});

test('the last admin is shown the way out', async ({ page, api, a11y }) => {
  api.role = 'admin';
  api.fresh = true;
  await page.goto('/account/data');
  await hit(page, START);
  await expect(step(page, 'Not possible yet: you are the last admin')).toBeFocused();
  await a11y.check(page, 'the last admin');
  await hit(page, 'Back');
  await expect(step(page, START)).toBeFocused();
  await hit(page, START);
  await page.getByRole('link', { name: 'To the people' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button', { name: 'Change role of bob' })).toBeVisible();
  expect(api.signedIn).toBe(true);
});

test('files of sites keep the account while hosting is switched off', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  const title = 'Not possible yet: hosting is switched off';
  api.fresh = true;
  // Switched off between the question and the answer.
  await ask(page);
  api.filesOf = [ALICE.login];
  await page.keyboard.press('Enter');
  await expect(step(page, title)).toBeFocused();
  await expect(page.getByText('Ask the operator of this server')).toBeVisible();
  await a11y.check(page, 'files in the way');
  await page.keyboard.press('Tab');
  await expect(button(page, 'Back')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(step(page, START)).toBeFocused();

  // And before the question, in German on a narrow screen.
  await page.evaluate(() => {
    localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.reload();
  await hit(page, 'Konto löschen');
  await expect(step(page, 'Das geht noch nicht: Das Hosten ist ausgeschaltet')).toBeFocused();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'files in the way, German');
  await attachScreenshot(page, testInfo, 'account-files-de-320');
  expect(api.deleted).toEqual([]);
  expect(api.signedIn).toBe(true);
  expect(api.unknown).toEqual([]);

  // Hosting is on again.
  api.filesOf = [];
  await hit(page, 'Zurück');
  await hit(page, 'Konto löschen');
  await expect(step(page, 'Das Konto alice endgültig löschen?')).toBeFocused();
});

test('a lost answer does not leave the person guessing', async ({ page, api, a11y }) => {
  api.fresh = true;
  await ask(page);
  api.plan('DELETE /account', 'lost');
  await page.keyboard.press('Enter');
  await expect(alert(page)).toContainText('the account is still there');
  await expect(step(page, ASK)).toBeFocused();

  // Now it is done, but neither its answer nor the one to the question after it arrives.
  api.plan('DELETE /account', 'lost');
  api.plan('GET /auth/session', 'lost');
  await hit(page, NOW);
  await expect(step(page, 'It is not certain whether your account is deleted')).toBeFocused();
  await a11y.check(page, 'not certain');
  api.signedIn = false;
  await hit(page, 'Look again');
  await expect(step(page, 'Your account is probably deleted')).toBeFocused();
  await a11y.check(page, 'probably deleted');
  await expect(page.getByRole('link', { name: 'To the sign-in' })).toBeVisible();
});

test('a deletion that was confirmed for alice does not hit bob, who signed in in another tab', async ({
  page,
  context,
  api,
  a11y,
}) => {
  api.fresh = true;
  await ask(page);

  const other = await context.newPage();
  await other.goto('/account');
  await button(other, 'Sign out').click();
  await other.getByLabel('Login name').fill(BOB.login);
  await other.getByLabel('Password', { exact: true }).fill(BOB.password);
  await button(other, 'Sign in').click();
  await expect(other.getByRole('definition').filter({ hasText: BOB.email })).toBeVisible();
  // As after every login, the session of bob is fresh.
  api.fresh = true;

  await page.keyboard.press('Enter');
  await expect(page.getByText('Nothing was changed: somebody signed in as bob')).toBeVisible();
  await expect(step(page, 'A copy of your data')).toBeVisible();
  expect(api.deleted).toEqual([]);
  expect(api.signedIn).toBe(true);
  await a11y.check(page, 'somebody else is signed in');

  // The page is one of bob now, and asks for his name.
  await hit(page, START);
  await expect(step(page, 'Delete the account bob for good?')).toBeFocused();
  await page.getByLabel('To confirm, enter the login name bob').fill(BOB.login);
  await hit(page, NOW);
  await expect(step(page, 'Your account is deleted')).toBeFocused();
  expect(api.deleted).toEqual([BOB.login]);
});

test('an account that changed after the question is asked about again', async ({
  page,
  api,
  a11y,
}) => {
  api.fresh = true;
  await ask(page);
  api.plan('DELETE /account', problem(412, 'precondition-failed'));
  await page.keyboard.press('Enter');
  await expect(alert(page)).toContainText('Nothing was deleted: the account has changed');
  await expect(step(page, ASK)).toBeFocused();
  await a11y.check(page, 'asked about again');
  expect(api.deleted).toEqual([]);
});

test('in German on a narrow screen', async ({ page, api, a11y }, testInfo) => {
  api.fresh = true;
  await page.addInitScript(() => {
    localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/account/data');
  await hit(page, 'Konto löschen');
  await expect(step(page, 'Das Konto alice endgültig löschen?')).toBeFocused();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'deleting the account, German');
  await attachScreenshot(page, testInfo, 'account-delete-de-320');
});
