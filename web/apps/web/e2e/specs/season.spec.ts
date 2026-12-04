import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The season layer (SPEC 12, #199): the admin's choice from the settings group `appearance` (the
// fixture answers it; `season` below), kern's decoration around the page and kern's season button in
// the header, which a visitor uses to switch the decoration off for this browser.

const HOME = 'Your stuff, in your cloud.';

test.describe('a fixed set', () => {
  test.use({ season: 'christmas' });

  test('shows the decoration and the season button, by keyboard too', async ({
    page,
    a11y,
  }, testInfo) => {
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(HOME);
    const header = page.getByRole('banner');
    const button = header.getByRole('button', { name: 'Christmas (season)' });
    await expect(button).toBeVisible();
    await expect(button).toHaveAttribute('aria-expanded', 'false');
    // Decoration only: hidden from assistive technology, never in the way of a click or the focus.
    const decor = page.locator('.k-season-decor');
    await expect(decor.first()).toBeAttached();
    for (const element of await decor.all()) {
      await expect(element).toHaveAttribute('aria-hidden', 'true');
    }
    await expect(page.locator('.k-season-decor :is(a, button, input, [tabindex])')).toHaveCount(0);
    // The backdrop is not hidden behind an opaque body: the page background is the root's.
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
      'rgba(0, 0, 0, 0)',
    );
    // Dark only: no light/dark switch or theme menu, only the season button.
    await expect(page.getByRole('button', { name: 'Dark mode' })).toHaveCount(0);
    await expect(header.getByRole('combobox')).toHaveCount(0);
    await expect(header.locator('.k-theme-toggle')).toHaveCount(0);
    // The page theme is not touched: `index.html` has `data-theme="code"` and kern leaves it as it is.
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'code');
    // The visible text is the set name; the accessible name says what the button is for (kern 0.17.0).
    await expect(button).toContainText('Christmas');
    await a11y.check(page, 'season christmas');
    await attachScreenshot(page, testInfo, 'season-christmas-desktop');

    // Keyboard: the button opens the card, the switch hides the decoration, Escape closes the card
    // and gives the focus back to the button.
    await button.focus();
    await page.keyboard.press('Enter');
    await expect(button).toHaveAttribute('aria-expanded', 'true');
    const card = page.locator('.season-card');
    await expect(card).toBeVisible();
    await expect(card.getByText('Christmas', { exact: true })).toBeVisible();
    const toggle = card.getByRole('switch');
    await expect(toggle).toBeChecked();
    // The card is not modal: the focus moves to its first control.
    await expect(toggle).toBeFocused();
    await a11y.check(page, 'season card open');
    await toggle.focus();
    await page.keyboard.press('Space');
    await expect(toggle).not.toBeChecked();
    await expect(page.locator('.k-season-decor')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(button).toHaveAttribute('aria-expanded', 'false');
    await expect(button).toBeFocused();
    await a11y.check(page, 'season decoration off');

    // The visitor's choice stays in this browser; the button stays to switch it on again.
    await page.reload();
    await expect(header.getByRole('button', { name: 'Christmas (season)' })).toBeVisible();
    await expect(page.locator('.k-season-decor')).toHaveCount(0);
  });

  test('fits a phone: no horizontal scroll, the button sits in the menu', async ({
    page,
    a11y,
  }, testInfo) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(HOME);
    await expect(page.locator('.k-season-decor').first()).toBeAttached();
    await expectNoHorizontalScroll(page);
    await attachScreenshot(page, testInfo, 'season-christmas-390');
    const header = page.getByRole('banner');
    await header.getByRole('button', { name: 'Menu' }).click();
    const button = header.getByRole('button', { name: 'Christmas (season)' });
    await expect(button).toBeVisible();
    await expectNoHorizontalScroll(page);
    await a11y.check(page, 'season phone menu');
    await button.click();
    await expect(page.locator('.season-card')).toBeVisible();
    await expectNoHorizontalScroll(page);
    await a11y.check(page, 'season card on a phone');
    await attachScreenshot(page, testInfo, 'season-christmas-390-card');
  });

  test('fits every width around the menu breakpoint', async ({ page }) => {
    for (const width of [320, 719, 720, 768, 820, 1024]) {
      await page.setViewportSize({ width, height: 800 });
      await page.goto('/');
      const header = page.getByRole('banner');
      await expect(page.getByRole('heading', { level: 1 })).toHaveText(HOME);
      await expect(page.locator('.k-season-decor').first()).toBeAttached();
      await expectNoHorizontalScroll(page);
      const menu = header.getByRole('button', { name: 'Menu' });
      if (await menu.isVisible()) {
        await menu.click();
      }
      await header.getByRole('button', { name: 'Christmas (season)' }).click();
      await expect(page.locator('.season-card')).toBeVisible();
      await expectNoHorizontalScroll(page);
    }
  });

  test('speaks the app’s language', async ({ page }) => {
    await page.goto('/');
    const header = page.getByRole('banner');
    await expect(header.getByRole('button', { name: 'Christmas (season)' })).toBeVisible();
    await header.getByRole('button', { name: 'Deutsch' }).click();
    await expect(header.getByRole('button', { name: 'Weihnachten (Saison)' })).toBeVisible();
  });
});

test.describe('off', () => {
  test.use({ season: 'off' });

  test('shows neither decoration nor button', async ({ page, a11y }, testInfo) => {
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(HOME);
    await expect(page.locator('.k-season-decor')).toHaveCount(0);
    await expect(page.locator('.k-theme-season')).toHaveCount(0);
    await a11y.check(page, 'season off');
    await attachScreenshot(page, testInfo, 'season-off-desktop');
    await page.setViewportSize({ width: 390, height: 844 });
    await expectNoHorizontalScroll(page);
    await attachScreenshot(page, testInfo, 'season-off-390');
  });
});

test.describe('never written', () => {
  test.use({ season: 'never-written' });

  test('applies the default auto: the set of the day', async ({ page, a11y }) => {
    await page.clock.setFixedTime(new Date('2026-10-31T12:00:00Z'));
    await page.goto('/');
    await expect(page.getByRole('banner').getByRole('button', { name: 'Halloween' })).toBeVisible();
    await a11y.check(page, 'season auto halloween');
  });

  test('and nothing on a day without a set', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-07-15T12:00:00Z'));
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(HOME);
    // The layer has started (the setting was read) and found no set for the day.
    await expect
      .poll(() => page.evaluate(() => document.querySelectorAll('.k-season-decor').length))
      .toBe(0);
    await expect(page.locator('.k-theme-season')).toHaveCount(0);
  });
});
