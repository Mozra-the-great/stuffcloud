import type { Locator, Page } from '@playwright/test';
import {
  ALICE,
  NAME_TICKET,
  PROVIDER_CODE,
  PROVIDER_STATE,
  problem,
} from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly, open } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// Signing in through a provider (#36, ADR 0043). The provider is not there: the address the mocked API names is
// the way back, as if the provider had answered at once, and a page load of that address is the real way back.

const PROVIDER = 'Example login';
const RETURN = `/login/oidc?state=${PROVIDER_STATE}&code=${PROVIDER_CODE}&iss=https%3A%2F%2Fid.example.com%2F`;

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const nameField = (page: Page): Locator => page.getByRole('textbox', { name: 'Login name' });

async function expectAccount(page: Page): Promise<void> {
  await expect(page.getByRole('heading', { level: 1, name: 'Account' })).toBeVisible();
  await expect(page).toHaveURL('/account');
}

/** What came from the provider is in no address, history entry, storage or text of the page. */
async function expectNoTrace(page: Page): Promise<void> {
  const left = await page.evaluate(() =>
    [
      window.location.href,
      JSON.stringify(window.history.state),
      JSON.stringify([Object.entries(window.localStorage), Object.entries(window.sessionStorage)]),
      document.documentElement.outerHTML,
    ].join('\n'),
  );
  for (const secret of [PROVIDER_STATE, PROVIDER_CODE, NAME_TICKET]) {
    expect(left.includes(secret), 'a secret of the sign-in is left').toBe(false);
  }
}

test.describe('signing in through a provider', () => {
  test('is offered only when there is one', async ({ page, api }) => {
    await open(page, '/login', 'Sign in');
    await expect(page.getByRole('link', { name: 'Forgot your password?' })).toBeVisible();
    expect(api.operations()).toContain('GET /features');
    await expect(page.getByText('Or through the sign-in provider of this server:')).toHaveCount(0);
  });

  test('the way there and back, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
    api.provider = PROVIDER;
    await open(page, '/login', 'Sign in');
    await expect(button(page, PROVIDER)).toBeVisible();
    await expectKeyboardOnly(page, 'login');
    await a11y.check(page, 'login with a provider');
    await attachScreenshot(page, testInfo, 'login-provider');
    await button(page, PROVIDER).focus();
    await page.keyboard.press('Enter');
    await expectAccount(page);
    await expectNoTrace(page);
    expect(api.operations()).toContain('POST /auth/oidc');
  });

  test('a page load of the way back signs in and leaves nothing in the address', async ({
    page,
    api,
  }) => {
    api.provider = PROVIDER;
    api.providerOpen = true;
    await page.goto(RETURN);
    await expectAccount(page);
    await expectNoTrace(page);
    // The answer works once, and "back" does not bring it back.
    await page.goto('/login/oidc');
    await expectAccount(page);
  });

  test('an answer that is not accepted, and an address without one', async ({
    page,
    api,
    a11y,
  }) => {
    api.provider = PROVIDER;
    await page.goto(RETURN);
    await expect(alert(page)).toContainText('This sign-in was not accepted.');
    await expect(page).toHaveURL('/login/oidc');
    await expectNoTrace(page);
    await a11y.check(page, 'sign-in not accepted');
    await expectKeyboardOnly(page, 'sign-in not accepted');
    await page.reload();
    await expect(alert(page)).toContainText('There is no sign-in to finish here');
    await page.getByRole('link', { name: 'Back to the sign-in' }).click();
    await expect(page).toHaveURL('/login?next=%2Faccount');
    await expect(button(page, PROVIDER)).toBeVisible();
  });

  test('the provider says no', async ({ page, api, a11y }) => {
    api.provider = PROVIDER;
    await page.goto(`/login/oidc?error=access_denied&state=${PROVIDER_STATE}`);
    await expect(alert(page)).toContainText('did not let you in, or you cancelled there');
    await expect(page).toHaveURL('/login/oidc');
    await a11y.check(page, 'the provider says no');
    expect(api.operations()).not.toContain('POST /auth/oidc');
  });

  test('a lost answer can be sent again', async ({ page, api, a11y }) => {
    api.provider = PROVIDER;
    api.providerOpen = true;
    api.plan('POST /auth/oidc', problem(500, 'internal'));
    await page.goto(RETURN);
    await expect(alert(page)).toContainText('it is not certain that you are signed in');
    await a11y.check(page, 'lost answer');
    await button(page, 'Try again').click();
    await expectAccount(page);
  });

  test('a provider that does not answer keeps the login page', async ({ page, api, a11y }) => {
    api.provider = PROVIDER;
    api.plan('POST /auth/oidc/options', problem(503, 'provider-unavailable'));
    await open(page, '/login', 'Sign in');
    await button(page, PROVIDER).click();
    await expect(alert(page)).toContainText('The sign-in provider does not answer.');
    await expect(button(page, PROVIDER)).toBeFocused();
    await a11y.check(page, 'provider silent');
  });

  test('somebody new chooses a login name, with the keyboard alone', async ({
    page,
    api,
    a11y,
  }, testInfo) => {
    api.provider = PROVIDER;
    api.newcomer = true;
    api.providerOpen = true;
    await page.goto(RETURN);
    await expect(
      page.getByRole('heading', { level: 2, name: 'Choose a login name' }),
    ).toBeFocused();
    await expect(page.getByText(`the login name “${ALICE.login}” already`)).toBeVisible();
    await expectNoTrace(page);
    await a11y.check(page, 'choice of a name');
    await attachScreenshot(page, testInfo, 'provider-name');
    // The way on from the heading: the field, the button, the way back.
    for (const target of [
      nameField(page),
      button(page, 'Create account'),
      page.getByRole('link', { name: 'Back to the sign-in' }),
    ]) {
      await page.keyboard.press('Tab');
      await expect(target).toBeFocused();
    }
    await page.setViewportSize({ width: 320, height: 640 });
    await expectNoHorizontalScroll(page);

    await nameField(page).focus();
    await page.keyboard.type(ALICE.login);
    await page.keyboard.press('Enter');
    await expect(page.getByText('This login name is not available')).toBeVisible();
    await expect(nameField(page)).toBeFocused();
    await a11y.check(page, 'name taken');
    await page.keyboard.press('ControlOrMeta+A');
    await page.keyboard.type('alice-2');
    await page.keyboard.press('Enter');
    await expectAccount(page);
  });

  test('the choice of a name ends', async ({ page, api, a11y }) => {
    api.provider = PROVIDER;
    api.newcomer = true;
    api.providerOpen = true;
    api.plan('POST /auth/oidc/account', problem(401, 'invalid-credentials'));
    await page.goto(RETURN);
    await nameField(page).fill('alice-2');
    await button(page, 'Create account').click();
    await expect(alert(page)).toContainText('This sign-in has ended');
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
    await a11y.check(page, 'choice of a name over');
  });
});
