import type { Locator, Page } from '@playwright/test';
import { ALICE, SESSIONS } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The sessions of the own account (#512, ADR 0075) against the mocked API: one of this browser and two others.

const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const step = (page: Page, name: string | RegExp): Locator =>
  page.getByRole('heading', { level: 2, name });
const everywhere = (page: Page): Locator =>
  page.getByRole('button', { name: 'Sign out everywhere', exact: true });
/** The buttons that end one session name the time of its login, which depends on the zone of the browser. */
const ends = (page: Page): Locator => page.getByRole('button', { name: /^End the session from / });

/** Presses Tab until `target` has the focus, as somebody without a mouse does. */
async function tabTo(page: Page, target: Locator): Promise<void> {
  const enough = 60;
  for (let press = 0; press < enough; press += 1) {
    await page.keyboard.press('Tab');
    if (await target.evaluate((element) => element === document.activeElement)) {
      return;
    }
  }
  await expect(target).toBeFocused();
}

test.beforeEach(({ api }) => {
  api.signedIn = true;
});

test('ends one session with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  await page.goto('/account');
  await tabTo(page, page.getByRole('link', { name: 'See where you are signed in' }));
  await page.keyboard.press('Enter');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Where you are signed in' }),
  ).toBeVisible();
  await expect(page.getByRole('main').getByRole('listitem')).toHaveCount(SESSIONS.length);
  await expect(page.getByText('This session', { exact: true })).toHaveCount(1);
  await expect(ends(page)).toHaveCount(2);
  await a11y.check(page, 'own sessions');
  await attachScreenshot(page, testInfo, 'account-sessions');
  await expectNoHorizontalScroll(page);
  // From the top of the page, as after opening its address.
  await page.reload();
  await expect(ends(page)).toHaveCount(2);
  await expectKeyboardOnly(page, 'own sessions');

  await tabTo(page, ends(page).first());
  await page.keyboard.press('Enter');
  await expect(step(page, /^End the session from .*\?$/)).toBeFocused();
  await expect(everywhere(page)).toBeVisible();
  await a11y.check(page, 'own sessions, question');
  await tabTo(page, page.getByRole('button', { name: 'End', exact: true }));
  await page.keyboard.press('Enter');
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  // The way out that needs no confirmation stays next to it.
  await expect(everywhere(page)).toBeVisible();
  await a11y.check(page, 'own sessions, password');
  await attachScreenshot(page, testInfo, 'account-sessions-password');
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('The session has ended.');
  await expect(step(page, 'Your sessions')).toBeFocused();
  await expect(ends(page)).toHaveCount(1);
  await a11y.check(page, 'own sessions, one ended');
  expect(api.sessions).toHaveLength(2);
  expect(api.unknown).toEqual([]);
});

test('signs out everywhere without a password, in the middle of the confirmation', async ({
  page,
  api,
  a11y,
}) => {
  await page.goto('/account/sessions');
  await ends(page).last().focus();
  await page.keyboard.press('Enter');
  await expect(step(page, /^End the session from .*\?$/)).toBeFocused();
  await page.getByRole('button', { name: 'End', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  await tabTo(page, everywhere(page));
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
  await a11y.check(page, 'own sessions, signed out everywhere');
  expect(api.signedIn).toBe(false);
  expect(api.sessions).toHaveLength(SESSIONS.length);
  expect(api.unknown).toEqual([]);
});

test('says it in German', async ({ page, a11y }) => {
  await page.addInitScript(() => {
    window.localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.goto('/account/sessions');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Wo du angemeldet bist' }),
  ).toBeVisible();
  await expect(page.getByText('Diese Sitzung', { exact: true })).toBeVisible();
  await a11y.check(page, 'own sessions, German');
});
