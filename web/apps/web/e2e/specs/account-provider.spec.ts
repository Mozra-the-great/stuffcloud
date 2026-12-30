import type { Locator, Page } from '@playwright/test';
import {
  ALICE,
  IDENTITY,
  NAME_TICKET,
  PROVIDER_CODE,
  PROVIDER_NAME,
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

/** As if this tab had begun a sign-in: the next load of the way back is its end. */
async function beginTrip(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const key = 'stuffcloud.provider-trip';
    if (window.sessionStorage.getItem(key) === null) {
      window.sessionStorage.setItem(key, 'sign-in /account');
    }
  });
}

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
    await beginTrip(page);
    await page.goto(RETURN);
    await expectAccount(page);
    await expectNoTrace(page);
    // The answer works once, and "back" does not bring it back.
    await page.goto('/login/oidc');
    await expectAccount(page);
  });

  test('an address that this tab did not ask for is sent only on demand, with the keyboard alone', async ({
    page,
    api,
    a11y,
  }, testInfo) => {
    api.provider = PROVIDER;
    api.providerOpen = true;
    await page.goto(RETURN);
    await expect(page.getByText('none was started in this tab')).toBeVisible();
    await expect(page).toHaveURL('/login/oidc');
    await expectNoTrace(page);
    await a11y.check(page, 'an answer nobody asked for');
    await expectKeyboardOnly(page, 'an answer nobody asked for');
    await attachScreenshot(page, testInfo, 'provider-ask');
    expect(api.operations()).toEqual([]);
    await button(page, 'Finish the sign-in').focus();
    await page.keyboard.press('Enter');
    await expectAccount(page);
    expect(api.operations()).toContain('POST /auth/oidc');
  });

  // #493: an address of a stranger is not the end of a trip that was given up.
  test('a way to the provider that was given up is over', async ({ page, api }) => {
    api.provider = PROVIDER;
    api.providerOpen = true;
    await open(page, '/login', 'Sign in');
    // As if the button had been pressed and the visitor had come back with "back".
    await page.evaluate(() => {
      window.sessionStorage.setItem('stuffcloud.provider-trip', 'sign-in /account');
    });
    await page.reload();
    await expect(button(page, PROVIDER)).toBeVisible();
    await page.goto(RETURN);
    await expect(page.getByText('none was started in this tab')).toBeVisible();
    expect(api.operations()).not.toContain('POST /auth/oidc');
  });

  test('an answer that is not accepted, and an address without one', async ({
    page,
    api,
    a11y,
  }) => {
    api.provider = PROVIDER;
    await beginTrip(page);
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
    await beginTrip(page);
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
    await beginTrip(page);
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
    await beginTrip(page);
    await page.goto(RETURN);
    await nameField(page).fill('alice-2');
    await button(page, 'Create account').click();
    await expect(alert(page)).toContainText('This sign-in has ended');
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
    await a11y.check(page, 'choice of a name over');
  });
});

test.describe('the account and the provider', () => {
  const PATH = '/account/provider';
  const list = (page: Page): Locator =>
    page.getByRole('heading', { level: 2, name: 'Linked accounts' });
  const UNLINK = `Unlink ${IDENTITY.issuer}`;

  test('linking: from the account page, with the password, to the provider and back', async ({
    page,
    api,
    a11y,
  }, testInfo) => {
    api.provider = PROVIDER;
    api.signedIn = true;
    await open(page, '/account', 'Account');
    await page.getByRole('link', { name: 'Manage the sign-in provider' }).click();
    await expect(page).toHaveURL(PATH);
    await expect(page.getByText('Your account is not linked.')).toBeVisible();
    await a11y.check(page, 'not linked');
    await button(page, `Link with ${PROVIDER}`).click();
    await expect(page.getByLabel('Current password')).toBeFocused();
    await a11y.check(page, 'confirm before linking');
    await page.keyboard.type(ALICE.password);
    await page.keyboard.press('Enter');
    await expect(page.getByText(/^Your account is linked with/)).toContainText(PROVIDER_NAME);
    await expect(page).toHaveURL(PATH);
    await expect(page.getByText('Signs you in.')).toBeVisible();
    await expectNoTrace(page);
    await a11y.check(page, 'linked');
    await attachScreenshot(page, testInfo, 'provider-linked');
    await page.setViewportSize({ width: 320, height: 640 });
    await expectNoHorizontalScroll(page);
  });

  test('the name of the linked account goes with the session (#493)', async ({
    page,
    api,
    a11y,
  }) => {
    api.provider = PROVIDER;
    api.signedIn = true;
    api.fresh = true;
    await open(page, PATH, 'Sign-in provider');
    await button(page, `Link with ${PROVIDER}`).click();
    const linked = page.getByText(/^Your account is linked with/);
    await expect(linked).toContainText(PROVIDER_NAME);
    await page.getByRole('link', { name: 'Back to the account' }).click();
    await expect(linked).toBeVisible();
    await button(page, 'Sign out').click();
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
    await expect(linked).toHaveCount(0);
    await a11y.check(page, 'signed out after a link');
  });

  test('loaded again while the account is being linked, it says what is not certain', async ({
    page,
    api,
    a11y,
  }) => {
    api.provider = PROVIDER;
    api.signedIn = true;
    // As if the page had been loaded again while its answer was on the way.
    await page.addInitScript(() => {
      window.sessionStorage.setItem('stuffcloud.provider-trip', 'over link /account/provider');
    });
    await page.goto('/login/oidc');
    await expect(alert(page)).toContainText('it is not certain that your account was linked');
    await expect(page.getByRole('heading', { level: 1, name: 'Sign-in provider' })).toBeVisible();
    await a11y.check(page, 'loaded again while linking');
    await expectKeyboardOnly(page, 'loaded again while linking');
    expect(api.operations()).toEqual([]);
    await page.getByRole('link', { name: 'Back', exact: true }).click();
    await expect(page).toHaveURL(PATH);
  });

  test('unlinking after a confirmation at the provider, with the keyboard alone', async ({
    page,
    api,
    a11y,
  }) => {
    api.provider = PROVIDER;
    api.signedIn = true;
    api.linked = true;
    await open(page, PATH, 'Sign-in provider');
    await expect(button(page, UNLINK)).toBeVisible();
    await expectKeyboardOnly(page, 'linked');
    await button(page, UNLINK).focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { level: 2, name: `${UNLINK}?` })).toBeFocused();
    await a11y.check(page, 'question before unlinking');
    await page.keyboard.press('Tab');
    await expect(button(page, 'Unlink')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(button(page, PROVIDER)).toBeVisible();
    await a11y.check(page, 'confirm at the provider');
    await button(page, PROVIDER).focus();
    await page.keyboard.press('Enter');
    await expect(page.getByText('Confirmed. Start the change again')).toBeVisible();
    await expect(page).toHaveURL(PATH);
    await button(page, UNLINK).click();
    await button(page, 'Unlink').click();
    await expect(page.getByText('Unlinked. Your other sessions have ended.')).toBeVisible();
    await expect(list(page)).toBeFocused();
    await a11y.check(page, 'unlinked');
    expect(api.linked).toBe(false);
  });

  test('the only way in stays, with the reason', async ({ page, api, a11y }) => {
    api.provider = PROVIDER;
    api.signedIn = true;
    api.linked = true;
    api.hasPassword = false;
    api.fresh = true;
    await open(page, PATH, 'Sign-in provider');
    await button(page, UNLINK).click();
    await button(page, 'Unlink').click();
    await expect(alert(page)).toContainText('This is the only way to sign in to your account');
    await expect(list(page)).toBeFocused();
    await a11y.check(page, 'the last way in');
    expect(api.linked).toBe(true);
  });

  test('a link that was not made says why', async ({ page, api, a11y }) => {
    api.provider = PROVIDER;
    api.signedIn = true;
    api.fresh = true;
    api.plan('POST /account/identities', problem(409, 'conflict'));
    await open(page, PATH, 'Sign-in provider');
    await button(page, `Link with ${PROVIDER}`).click();
    await expect(alert(page)).toContainText('Nothing was linked');
    await expect(page).toHaveURL('/login/oidc');
    await a11y.check(page, 'not linked, with the reason');
    await page.getByRole('link', { name: 'Back', exact: true }).click();
    await expect(page.getByText('Your account is not linked.')).toBeVisible();
  });

  test('an account that signs in through the provider only', async ({ page, api, a11y }) => {
    api.provider = PROVIDER;
    api.signedIn = true;
    api.fresh = true;
    api.linked = true;
    api.hasPassword = false;
    api.providerUntil = '2099-01-06T12:00:00Z';
    await open(page, '/account', 'Account');
    await expect(page.getByText('Through the sign-in provider only')).toBeVisible();
    await expect(page.getByText(/your sessions end on Jan 6, 2099/)).toBeVisible();
    for (const name of ['Change password', 'Manage passkeys', 'Manage the second factor']) {
      await expect(page.getByRole('link', { name })).toHaveCount(0);
    }
    await a11y.check(page, 'account, provider only');
    await expectKeyboardOnly(page, 'account, provider only');
    await open(page, PATH, 'Sign-in provider');
    await expect(page.getByText(/^An admin has restricted your account/)).toBeVisible();
    await button(page, UNLINK).click();
    await button(page, 'Unlink').click();
    await expect(alert(page)).toContainText('so its last link was not removed');
    await a11y.check(page, 'provider only, last link stays');
    expect(api.unknown).toEqual([]);
  });
});
