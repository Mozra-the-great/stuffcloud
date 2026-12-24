import type { Locator, Page } from '@playwright/test';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The public pages about the server (A-12, ADR 0044) and the admin page that fills them. That what the
// pages leave in the browser is on the privacy page is checked after every test (fixture `storage`).

const title = (page: Page, name: string): Locator => page.getByRole('heading', { level: 1, name });
const OPERATOR = {
  imprint: 'Example Operator\n1 Example Street\n<b>Example Town</b>',
  abuse_email: 'abuse@example.com',
  privacy_additions_en: '',
  privacy_additions_de: 'Der Webserver führt ein Protokoll.\nEs bleibt 7 Tage.',
};

test.describe('an operator who has filled everything in', () => {
  test.use({ legal: OPERATOR });

  test('from the footer to both pages, with the keyboard alone', async ({
    page,
    a11y,
  }, testInfo) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/tools/base64');
    const footer = page.getByRole('contentinfo');
    await footer.getByRole('link', { name: 'Imprint' }).focus();
    await page.keyboard.press('Enter');
    await expect(title(page, 'Imprint and contact')).toBeFocused();
    // What looks like markup is text, and the lines stay lines.
    const own = page.getByText('Example Operator');
    await expect(own).toContainText('<b>Example Town</b>');
    expect((await own.innerText()).split('\n')).toHaveLength(3);
    await expect(page.getByRole('link', { name: 'abuse@example.com' })).toHaveAttribute(
      'href',
      'mailto:abuse@example.com',
    );
    await a11y.check(page, 'imprint');
    await attachScreenshot(page, testInfo, 'imprint-1280');

    await footer.getByRole('link', { name: 'Privacy' }).focus();
    await page.keyboard.press('Enter');
    await expect(title(page, 'Privacy')).toBeFocused();
    await expect(page.getByText('An entry is kept for 180 days.')).toBeVisible();
    await expect(page.getByText('Der Webserver führt ein Protokoll.')).toHaveAttribute(
      'lang',
      'de',
    );
    await a11y.check(page, 'privacy');
    await attachScreenshot(page, testInfo, 'privacy-1280');
  });

  for (const path of ['/privacy', '/imprint']) {
    test(`${path}: Tab reaches everything`, async ({ page }) => {
      await page.goto(path);
      await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible();
      await expectKeyboardOnly(page, path);
    });
  }

  test('both pages in German on a phone', async ({ page, a11y }, testInfo) => {
    await page.setViewportSize({ width: 360, height: 740 });
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    await page.goto('/privacy');
    await expect(title(page, 'Datenschutz')).toBeVisible();
    await expect(page.getByText('Ein Eintrag bleibt für 180 Tage.')).toBeVisible();
    await expect(page.locator('main')).not.toContainText(/\b(?:privacy|legal|imprint)\.[a-z]+/);
    await a11y.check(page, 'privacy in German');
    await attachScreenshot(page, testInfo, 'privacy-360');
    await page.goto('/imprint');
    await expect(page.getByRole('heading', { name: 'Missbrauch melden' })).toBeVisible();
    await a11y.check(page, 'imprint in German');
    await attachScreenshot(page, testInfo, 'imprint-360');
    await page.setViewportSize({ width: 320, height: 640 });
    for (const path of ['/privacy', '/imprint']) {
      await page.goto(path);
      await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible();
      await expectNoHorizontalScroll(page);
    }
  });
});

test('an operator who has given nothing: no gap and no placeholder', async ({ page, a11y }) => {
  await page.goto('/imprint');
  await expect(
    page.getByText('The operator of this server has published nothing here.'),
  ).toBeVisible();
  await expect(page.getByRole('main').getByRole('heading')).toHaveCount(1);
  await a11y.check(page, 'imprint, nothing given');
  await page.goto('/privacy');
  await expect(page.getByText('An entry is kept for 180 days.')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'From the operator of this server' })).toHaveCount(
    0,
  );
});

test.describe('a server that does not answer', () => {
  test.use({ legal: 'no-answer' });

  test('the text is there, says what is missing, and can ask again', async ({ page, a11y }) => {
    await page.goto('/privacy');
    const alert = page.locator('main [role="alert"]');
    await expect(alert).toContainText('The periods below are the defaults of stuffcloud');
    await expect(page.getByText('An entry is kept for 365 days.')).toBeVisible();
    await a11y.check(page, 'privacy, no answer');
    await expectKeyboardOnly(page, 'privacy, no answer');
    await page.goto('/imprint');
    await expect(alert).toContainText('what the operator says cannot be shown');
    await a11y.check(page, 'imprint, no answer');

    await page.context().route('**/api/v1/settings/legal', (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(OPERATOR),
      }),
    );
    await page.getByRole('button', { name: 'Ask again' }).focus();
    await page.keyboard.press('Enter');
    await expect(title(page, 'Imprint and contact')).toBeFocused();
    await expect(page.getByText('Example Operator')).toBeVisible();
  });
});

test('an admin sees what is missing and fills it in, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.signedIn = true;
  api.role = 'admin';
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/admin/legal');
  const missing = page.getByRole('main').getByRole('listitem');
  await expect(missing).toHaveCount(4);
  await a11y.check(page, 'admin, nothing given');
  await expectKeyboardOnly(page, 'admin, legal');
  await attachScreenshot(page, testInfo, 'admin-legal-1280');

  await page.getByRole('textbox', { name: 'Who runs this server' }).fill(OPERATOR.imprint);
  const abuse = page.getByRole('textbox', { name: 'Address for reports of misuse' });
  await abuse.fill('nobody');
  await page.getByRole('button', { name: 'Save', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter one e-mail address, or leave the field empty.')).toBeVisible();
  await expect(abuse).toBeFocused();
  await a11y.check(page, 'admin, a wrong address');
  await abuse.fill(OPERATOR.abuse_email);
  await page.keyboard.press('Enter');
  await expect(page.locator('main .k-status-message[role="status"]')).toHaveText('Saved.');
  await expect(missing).toHaveCount(2);
  expect(api.setting('legal')).toEqual({ ...OPERATOR, privacy_additions_de: '' });
  await a11y.check(page, 'admin, saved');
  await page.setViewportSize({ width: 360, height: 740 });
  await expectNoHorizontalScroll(page);
  await attachScreenshot(page, testInfo, 'admin-legal-360');

  await page.getByRole('link', { name: 'Open the imprint' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Example Operator')).toBeVisible();
});
