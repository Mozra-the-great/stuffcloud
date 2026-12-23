import { readFile } from 'node:fs/promises';
import type { Locator, Page } from '@playwright/test';
import { ALICE, problem, RECOVERY_CODES, TOTP_SECRET } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// Managing the second factor (#347, ADR 0020) against the mocked API. Where its secret and the recovery codes
// go is in `account-links.spec.ts`.

const PATH = '/account/second-factor';

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator => page.getByRole('heading', { level: 2, name });
const code = (page: Page): Locator =>
  page.getByRole('textbox', { name: 'Code from your authenticator app' });
const password = (page: Page): Locator => page.getByLabel('Current password', { exact: true });

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

test.beforeEach(({ api }) => {
  api.signedIn = true;
});

test('set up from the account, with the keyboard alone', async ({
  page,
  context,
  browserName,
  api,
  a11y,
}, testInfo) => {
  if (browserName === 'chromium') {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  }
  const toasts = page.getByRole('region', { name: 'Notifications' });
  await page.goto('/account');
  await expect(page.getByText('Second factor', { exact: true })).toBeVisible();
  await a11y.check(page, 'account, second factor off');
  await page.getByRole('link', { name: 'Manage the second factor' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Second factor' })).toBeFocused();
  await expect(step(page, 'The second factor is off')).toBeVisible();
  await expect(page.getByText('API tokens stay valid.')).toBeVisible();
  await a11y.check(page, 'second factor, off');
  await page.goto(PATH);
  await expect(button(page, 'Set up')).toBeVisible();
  await expectKeyboardOnly(page, 'second factor, off');

  // The session is older than five minutes: the password first.
  await hit(page, 'Set up');
  await expect(password(page)).toBeFocused();
  await a11y.check(page, 'second factor, password');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter your current password.')).toBeVisible();
  await expect(password(page)).toBeFocused();
  await page.keyboard.type('not it');
  await page.keyboard.press('Enter');
  await expect(page.getByText('This is not your current password.')).toBeVisible();
  await expect(password(page)).toBeFocused();
  await a11y.check(page, 'second factor, password wrong');
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');

  await expect(step(page, 'Connect your authenticator app')).toBeFocused();
  await expect(page.getByRole('img', { name: /^QR code with the secret/ })).toBeVisible();
  await expect(page.getByText('STUF FBOX STUF FBOX STUF FBOX STUF FBOX')).toBeVisible();
  await a11y.check(page, 'second factor, set-up');
  await attachScreenshot(page, testInfo, 'factor-set-up');
  await hit(page, 'Copy the secret');
  await expect(toasts).toContainText('Copied the secret');
  if (browserName === 'chromium') {
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(TOTP_SECRET);
  }
  await code(page).focus();
  await page.keyboard.type('654321');
  await page.keyboard.press('Enter');
  await expect(page.getByText('This code does not work. Check the clock')).toBeVisible();
  await expect(code(page)).toBeFocused();
  await a11y.check(page, 'second factor, code wrong');
  await page.keyboard.type(ALICE.code);
  await page.keyboard.press('Enter');

  await expect(step(page, 'Save your recovery codes')).toBeFocused();
  await expect(page.locator('main li')).toHaveText([...RECOVERY_CODES]);
  await a11y.check(page, 'second factor, recovery codes');
  await attachScreenshot(page, testInfo, 'factor-codes');
  const arriving = page.waitForEvent('download');
  await hit(page, 'Download the recovery codes');
  const download = await arriving;
  expect(download.suggestedFilename()).toBe('stuffcloud-recovery-codes.txt');
  const file = await readFile(await download.path(), 'utf8');
  expect(file).toMatch(/^Recovery codes of alice at /);
  expect(file.trimEnd().split('\n').slice(2)).toEqual([...RECOVERY_CODES]);
  await hit(page, 'Copy the recovery codes');
  await expect(toasts).toContainText('Copied the recovery codes');
  await hit(page, 'I have saved them');
  await expect(step(page, 'The second factor is on')).toBeFocused();
  await expect(page.getByText('10 recovery codes are left.')).toBeVisible();
  await a11y.check(page, 'second factor, on');
  // The token of the renewed session is the one that works.
  await page.getByRole('link', { name: 'Back to the account' }).click();
  await button(page, 'Sign out').click();
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
  expect(api.unknown).toEqual([]);
});

test('new recovery codes and turning it off, with a code', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.secondFactor = true;
  api.codesLeft = 2;
  api.failedAttempts = 4;
  await page.goto(PATH);
  await expect(page.getByText('Make new ones soon')).toBeVisible();
  await expect(page.getByText('4 wrong codes since the last right one.')).toBeVisible();
  await a11y.check(page, 'second factor, few codes');
  await attachScreenshot(page, testInfo, 'factor-on');
  await expectKeyboardOnly(page, 'second factor, on');
  await hit(page, 'New recovery codes');
  await expect(step(page, 'Make new recovery codes?')).toBeFocused();
  await a11y.check(page, 'second factor, asking for new codes');
  await hit(page, 'Cancel');
  await expect(step(page, 'The second factor is on')).toBeFocused();
  expect(api.writes()).toEqual([]);

  await hit(page, 'New recovery codes');
  await hit(page, 'Make new codes');
  await expect(password(page)).toBeFocused();
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');
  await expect(code(page)).toBeFocused();
  await a11y.check(page, 'second factor, code for the step-up');
  await page.keyboard.type('654321');
  await page.keyboard.press('Enter');
  await expect(alert(page)).toHaveText('This code does not work. Try a new one.');
  await expect(code(page)).toBeFocused();
  await page.keyboard.type(ALICE.code);
  await page.keyboard.press('Enter');
  await expect(step(page, 'Save your recovery codes')).toBeFocused();
  await hit(page, 'I have saved them');
  await expect(page.getByText('10 recovery codes are left.')).toBeVisible();

  await hit(page, 'Turn off');
  await expect(step(page, 'Turn the second factor off?')).toBeFocused();
  await expect(page.getByText('on other devices end. API tokens stay valid.')).toBeVisible();
  await a11y.check(page, 'second factor, asking to turn it off');
  await hit(page, 'Turn off');
  await expect(step(page, 'The second factor is off')).toBeFocused();
  await expect(page.getByText('Your other sessions have ended.')).toBeVisible();
  await a11y.check(page, 'second factor, turned off');
});

test('answers that do not arrive, and another tab', async ({ page, api, a11y }) => {
  api.fresh = true;
  await page.goto(PATH);
  await button(page, 'Set up').click();
  await code(page).fill(ALICE.code);
  api.plan('POST /account/totp/confirm', 'lost');
  await page.keyboard.press('Enter');
  await expect(alert(page)).toContainText('not certain that the second factor is on');
  await a11y.check(page, 'second factor, no answer');
  await hit(page, 'Check now');
  await expect(alert(page)).toContainText('The code did not arrive.');
  // It did arrive this time, and the answer was lost.
  await code(page).fill(ALICE.code);
  api.plan('POST /account/totp/confirm', 'lost');
  await page.keyboard.press('Enter');
  await expect(button(page, 'Check now')).toBeVisible();
  api.secondFactor = true;
  api.enrolling = false;
  await hit(page, 'Check now');
  await expect(step(page, 'The second factor is on')).toBeFocused();
  await expect(alert(page)).toContainText('its recovery codes were not shown');
  await a11y.check(page, 'second factor, codes not seen');

  await button(page, 'New recovery codes').click();
  api.secondFactor = false;
  await button(page, 'Make new codes').click();
  await expect(step(page, 'The second factor is off')).toBeFocused();
  await expect(alert(page)).toContainText('This was changed in the meantime');

  api.enrolling = true;
  await page.goto(PATH);
  await expect(step(page, 'The set-up is not finished')).toBeVisible();
  await a11y.check(page, 'second factor, not finished');
  api.plan('POST /account/totp', problem(401, 'unauthenticated'));
  api.signedIn = false;
  await button(page, 'Start the set-up again').click();
  await expect(page).toHaveURL('/login?next=%2Faccount%2Fsecond-factor');
  await expect(page.getByText('Your session has ended. Sign in and look')).toBeVisible();
});

test('fits in 320 pixels and moves nothing with reduced motion', async ({ page, api, a11y }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  const still = async (state: string): Promise<void> => {
    await expectNoHorizontalScroll(page);
    expect(
      await page.evaluate(
        () => document.getAnimations().filter((one) => one.playState === 'running').length,
      ),
    ).toBe(0);
    await a11y.check(page, `second factor, ${state} at 320 px`);
  };
  await page.goto(PATH);
  await button(page, 'Set up').click();
  await expect(password(page)).toBeVisible();
  await still('password');
  await password(page).fill(ALICE.password);
  await page.keyboard.press('Enter');
  await expect(code(page)).toBeVisible();
  await still('set-up');
  await code(page).fill(ALICE.code);
  await page.keyboard.press('Enter');
  await expect(step(page, 'Save your recovery codes')).toBeVisible();
  await still('codes');
  await button(page, 'I have saved them').click();
  await button(page, 'Turn off').click();
  await still('question');
  expect(api.unknown).toEqual([]);
});

test('in German', async ({ page, api, a11y }) => {
  api.fresh = true;
  await page.goto(PATH);
  await expect(button(page, 'Set up')).toBeVisible();
  await button(page, 'Deutsch').click();
  await expect(step(page, 'Der zweite Faktor ist aus')).toBeVisible();
  await a11y.check(page, 'second factor, off (de)');
  await button(page, 'Einrichten').click();
  await expect(step(page, 'Verbinde deine Authenticator-App')).toBeFocused();
  await a11y.check(page, 'second factor, set-up (de)');
  await page.getByRole('textbox').fill(ALICE.code);
  await page.keyboard.press('Enter');
  await expect(step(page, 'Sichere deine Wiederherstellungscodes')).toBeFocused();
  await a11y.check(page, 'second factor, recovery codes (de)');
});
