import type { Locator, Page } from '@playwright/test';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { TOOLS_SETTING } from '../support/network.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The tools an admin has switched off (ADR 0038): what a visitor sees, and the page that switches them.

const title = (page: Page, name: string): Locator => page.getByRole('heading', { level: 1, name });
const JWT = 'JWT decoder';

test.describe('a visitor of a server without the JWT tool', () => {
  test.use({ switchedOff: ['jwt', 'a-tool-of-another-version'] });

  test('finds it neither in the list nor in the search nor at its address', async ({
    page,
    net,
    a11y,
  }) => {
    await page.goto('/tools?category=extra');
    const list = page.getByRole('main');
    await expect(list.getByRole('link', { name: /Regex/ })).toBeVisible();
    await expect(list.getByRole('link', { name: JWT })).toHaveCount(0);
    await a11y.check(page, 'tool list without a tool');

    await page.keyboard.press('Control+k');
    await page.getByRole('searchbox').fill('jwt');
    await expect(page.getByRole('dialog').getByRole('link', { name: JWT })).toHaveCount(0);
    await page.keyboard.press('Escape');

    // The answer is remembered: the address is unknown from the first drawing on, also offline.
    await page.context().route(`**${TOOLS_SETTING}`, (route) => route.abort());
    await page.goto('/tools/jwt');
    await expect(title(page, 'Nothing here')).toBeVisible();
    await page.goto('/tools/regex');
    await expect(title(page, 'Regex tester')).toBeVisible();

    // One read for each load of the app, without a query.
    const reads = net.requests.filter(({ url }) => new URL(url).pathname === TOOLS_SETTING);
    expect(reads.map(({ url }) => new URL(url).search)).toEqual(['', '', '']);
  });

  test('keeps a tool that is open when the answer arrives', async ({ page }) => {
    let answer: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      answer = resolve;
    });
    await page.context().route(`**${TOOLS_SETTING}`, async (route) => {
      await held;
      await route.fallback();
    });
    await page.goto('/tools/jwt');
    await expect(title(page, JWT)).toBeVisible();
    const arrived = page.waitForResponse(`**${TOOLS_SETTING}`);
    answer();
    await arrived;
    await expect
      .poll(() => page.evaluate(() => localStorage.getItem('stuffcloud.tools-off')))
      .toContain('jwt');
    await expect(title(page, JWT)).toBeVisible();

    await page.getByRole('link', { name: 'Tools', exact: true }).first().click();
    await expect(title(page, 'Tools')).toBeFocused();
    await page.goBack();
    await expect(title(page, 'Nothing here')).toBeFocused();
  });
});

test('an admin switches a tool off and on, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.signedIn = true;
  api.role = 'admin';
  await page.goto('/admin/tools');
  const jwt = page.getByRole('switch', { name: JWT });
  await expect(jwt).toBeChecked();
  await a11y.check(page, 'tool switches');
  await expectKeyboardOnly(page, 'tool switches');
  await jwt.focus();
  await page.keyboard.press('Space');
  await expect(jwt).not.toBeChecked();
  await page.getByRole('button', { name: 'Preview' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('row', { name: /Switched off Nothing JWT decoder/ })).toBeVisible();
  await a11y.check(page, 'tool switches, preview');
  await attachScreenshot(page, testInfo, 'admin-tools');
  await page.getByRole('button', { name: 'Save' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Saved.', { exact: true })).toBeVisible();
  expect(api.setting('tools')).toEqual({ disabled: ['jwt'] });

  // The app follows at once. An id the server does not know any more does not go back to it.
  await page.getByRole('link', { name: 'Tools', exact: true }).first().click();
  await expect(title(page, 'Tools')).toBeFocused();
  await expect(page.getByRole('main').getByRole('link', { name: JWT })).toHaveCount(0);
  api.write('tools', { disabled: ['jwt', 'a-dropped-tool'] });
  await page.goto('/admin/tools');
  await page.getByRole('switch', { name: /^Regex/ }).focus();
  await page.keyboard.press('Space');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Saved.', { exact: true })).toBeVisible();
  expect(api.setting('tools')).toEqual({ disabled: ['jwt', 'regex'] });
});

test('the switches in German on a narrow screen', async ({ page, api, a11y }) => {
  api.signedIn = true;
  api.role = 'admin';
  await page.addInitScript(() => {
    localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/admin/tools');
  await expect(page.getByRole('group', { name: 'Netzwerk' })).toBeVisible();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'tool switches, German, 320 px');
});
