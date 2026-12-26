import type { Locator, Page } from '@playwright/test';
import {
  ALICE,
  INVITATION,
  problem,
  RESET_LINK,
  wrongField,
  type AccountApi,
} from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly, open } from '../support/keyboard.ts';
import { EDIT_SECRET } from '../support/mock-texts.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// Registration, password reset and password change (#141, ADR 0030) against the mocked API. What becomes
// of the secret of a link is in `account-links.spec.ts`.

const NEXT = 'another long phrase';

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const field = (page: Page, label: string): Locator => page.getByLabel(label, { exact: true });
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });

async function expectHeading(page: Page, name: string): Promise<void> {
  await expect(page.getByRole('heading', { level: 1, name })).toBeFocused();
}

async function fillNew(page: Page, password = NEXT): Promise<void> {
  await field(page, 'New password').fill(password);
  await field(page, 'Repeat the new password').fill(password);
}

/** The keyboard walk of a page, from the top: the app moves the focus on its own navigations, a load does not. */
async function walk(page: Page, path: string, first: Locator, label: string): Promise<void> {
  await page.goto(path);
  await expect(first).toBeVisible();
  await expectKeyboardOnly(page, label);
}

async function signInWith(page: Page, api: AccountApi, password: string): Promise<void> {
  await page.getByRole('textbox', { name: 'Login name or e-mail address' }).fill(ALICE.login);
  await field(page, 'Password').fill(password);
  await button(page, 'Sign in').click();
  await expectHeading(page, 'Account');
  expect(api.signedIn).toBe(true);
}

test.describe('registration', () => {
  test('from the login page where everybody may, with the keyboard alone', async ({
    page,
    api,
    a11y,
  }, testInfo) => {
    api.signup = 'open';
    await open(page, '/login', 'Sign in');
    await page.getByRole('link', { name: 'Create an account' }).focus();
    await page.keyboard.press('Enter');
    await expectHeading(page, 'Create an account');
    await expect(field(page, 'Login name')).toBeVisible();
    await a11y.check(page, 'register');
    await attachScreenshot(page, testInfo, 'register');
    await walk(page, '/register', field(page, 'Login name'), 'register');

    await field(page, 'Login name').focus();
    await page.keyboard.press('Enter');
    await expect(page.getByText('Enter your e-mail address.')).toBeVisible();
    await expect(field(page, 'Login name')).toBeFocused();
    await a11y.check(page, 'register, fields missing');
    for (const text of [ALICE.login, ALICE.email, NEXT, NEXT]) {
      await page.keyboard.type(text);
      await page.keyboard.press('Tab');
    }
    await expect(button(page, 'Create account')).toBeFocused();
    await page.keyboard.press('Enter');
    await expectHeading(page, 'Account');
    await expect(page).toHaveURL('/account');
    // The token of the new session is the one that works.
    await button(page, 'Sign out').click();
    await expectHeading(page, 'Sign in');
    expect(api.writes()).toEqual(['POST /auth/register', 'DELETE /auth/session']);
  });

  test('only with an invitation, or not here at all', async ({ page, api, a11y }) => {
    await page.goto('/register');
    await expect(page.getByText('You need an invitation to register here.')).toBeVisible();
    await expect(page.getByRole('form')).toHaveCount(0);
    await a11y.check(page, 'register, invitation needed');
    api.signup = 'oidc-only';
    await page.goto('/register');
    await expect(page.getByText('This server does not take registrations here')).toBeVisible();
    await a11y.check(page, 'register, closed');
  });

  test('what the server does not take', async ({ page, api, a11y }) => {
    api.signup = 'open';
    await page.goto('/register');
    await field(page, 'Login name').fill('bob');
    await field(page, 'E-mail address').fill('bob@example.com');
    await fillNew(page);
    await button(page, 'Create account').click();
    await expect(page.getByText('This login name is not available.')).toBeVisible();
    await expect(field(page, 'Login name')).toBeFocused();
    await a11y.check(page, 'register, name taken');
    await field(page, 'Login name').fill(ALICE.login);
    await fillNew(page, 'short');
    await button(page, 'Create account').click();
    await expect(page.getByText('This password is not accepted.')).toBeVisible();
    await expect(field(page, 'New password')).toBeFocused();
    await a11y.check(page, 'register, password refused');
    await fillNew(page);
    api.plan('POST /auth/register', problem(403, 'signup-closed'), 'lost');
    await button(page, 'Create account').click();
    await expect(alert(page)).toContainText('does not take this registration');
    await a11y.check(page, 'register, closed meanwhile');
    await button(page, 'Create account').click();
    await expect(alert(page)).toContainText('not certain that the account was created');
  });
});

test.describe('a forgotten password', () => {
  test('the same answer for every name', async ({ page, api, a11y }, testInfo) => {
    const answers: string[] = [];
    for (const who of [ALICE.login, 'nobody@example.com']) {
      await open(page, '/login', 'Sign in');
      await page.getByRole('link', { name: 'Forgot your password?' }).click();
      await expectHeading(page, 'Reset your password');
      const name = page.getByRole('textbox', { name: 'Login name or e-mail address' });
      await expect(name).toBeVisible();
      await a11y.check(page, 'reset, asking for a link');
      await walk(page, '/password-reset', name, 'reset');
      await name.focus();
      await page.keyboard.press('Enter');
      await expect(page.getByText('Enter your login name or e-mail address.')).toBeVisible();
      await a11y.check(page, 'reset, name missing');
      await expect(field(page, 'Login name or e-mail address')).toBeFocused();
      await page.keyboard.type(who);
      await page.keyboard.press('Enter');
      await expect(page.getByRole('heading', { level: 2 })).toBeFocused();
      await a11y.check(page, 'reset, link requested');
      answers.push(await page.locator('main').innerText());
    }
    await attachScreenshot(page, testInfo, 'reset-requested');
    expect(answers[0]).toContain('If there is an account with this name or address');
    expect(answers[1]).toBe(answers[0]);
    expect(api.writes()).toHaveLength(2);
  });

  test('no mail, too many requests and no server', async ({ page, api, a11y }) => {
    api.mail = false;
    await page.goto('/password-reset');
    await expect(page.getByText('This server sends no e-mail.')).toBeVisible();
    await a11y.check(page, 'reset, no mail');
    api.mail = true;
    api.plan('GET /features', 'lost');
    await page.goto('/password-reset');
    await expectHeading(page, 'Something went wrong');
    await a11y.check(page, 'reset without a server');
    await button(page, 'Try again').click();
    api.plan(
      'POST /auth/password-reset/request',
      problem(429, 'too-many-requests', '', { 'retry-after': '30' }),
    );
    await page.getByRole('textbox', { name: 'Login name or e-mail address' }).fill('alice');
    await button(page, 'Send the link').click();
    await expect(alert(page)).toHaveText('Too many attempts. Wait 30 seconds, then try again.');
    await a11y.check(page, 'reset, too many requests');
  });

  test('the link sets a new password and ends everything else', async ({ page, api, a11y }) => {
    api.signedIn = true;
    await page.goto(`/password-reset#token=${RESET_LINK}`);
    await expect(
      page.getByText(
        'API token of the account ends. Passkeys, the second factor and linked accounts of a sign-in provider stay',
      ),
    ).toBeVisible();
    await expect(field(page, 'New password')).toBeVisible();
    await a11y.check(page, 'reset, new password');
    await expectKeyboardOnly(page, 'reset with a link');
    await field(page, 'New password').focus();
    await page.keyboard.type(NEXT);
    await page.keyboard.press('Tab');
    await page.keyboard.type('something else');
    await page.keyboard.press('Enter');
    await expect(page.getByText('The two passwords are not the same.')).toBeVisible();
    await expect(field(page, 'Repeat the new password')).toBeFocused();
    await a11y.check(page, 'reset, not the same');
    await field(page, 'Repeat the new password').fill(NEXT);
    await page.keyboard.press('Enter');
    await expectHeading(page, 'Sign in');
    await expect(page).toHaveURL('/login');
    await expect(page.getByText('The new password is set.')).toContainText(
      'sign in, remove every passkey you do not know and unlink every account that is not yours on the page “Sign-in provider”, also while this server uses no provider',
    );
    await a11y.check(page, 'login after the reset');
    await signInWith(page, api, NEXT);
  });

  test('the link ends the edit links too when that is chosen', async ({ page, api, a11y }) => {
    api.texts.list = [{ address: 'garden.example.org', title: '', files: [], secret: EDIT_SECRET }];
    await page.goto(`/password-reset#token=${RESET_LINK}`);
    const links = page.getByRole('checkbox', { name: 'Also end the edit links of my texts' });
    await expect(links).not.toBeChecked();
    await field(page, 'New password').fill(NEXT);
    await field(page, 'Repeat the new password').fill(NEXT);
    await links.focus();
    await page.keyboard.press('Space');
    await a11y.check(page, 'reset, edit links chosen');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await expectHeading(page, 'Sign in');
    await expect(page.getByText('The new password is set.')).toContainText(
      'The edit links of your texts have ended.',
    );
    expect(api.texts.list.every(({ secret }) => secret === undefined)).toBe(true);
  });
});

test.describe('changing the password', () => {
  test.beforeEach(({ api }) => {
    api.signedIn = true;
  });

  test('from the account, with the second factor, by keyboard', async ({
    page,
    api,
    a11y,
  }, testInfo) => {
    api.secondFactor = true;
    await page.goto('/account');
    await page.getByRole('link', { name: 'Change password' }).focus();
    await page.keyboard.press('Enter');
    await expectHeading(page, 'Change your password');
    await expect(page.getByText('API tokens stay valid.')).toBeVisible();
    await a11y.check(page, 'password');
    await attachScreenshot(page, testInfo, 'password');
    await walk(page, '/account/password', field(page, 'Current password'), 'password');
    await field(page, 'Current password').focus();
    await page.keyboard.press('Enter');
    await expect(page.getByText('Enter your current password.')).toBeVisible();
    await a11y.check(page, 'password, fields missing');
    await expect(field(page, 'Current password')).toBeFocused();
    for (const text of ['not it', NEXT, NEXT]) {
      await page.keyboard.type(text);
      await page.keyboard.press('Tab');
    }
    await page.keyboard.press('Enter');
    await expect(page.getByText('This is not your current password.')).toBeVisible();
    await expect(field(page, 'Current password')).toBeFocused();
    await a11y.check(page, 'password, current one wrong');
    await page.keyboard.type(ALICE.password);
    await page.keyboard.press('Enter');

    const code = page.getByRole('textbox', { name: 'Code from your authenticator app' });
    await expect(code).toBeFocused();
    await a11y.check(page, 'password, second factor');
    await page.keyboard.type('654321');
    await page.keyboard.press('Enter');
    await expect(alert(page)).toHaveText('This code does not work. Try a new one.');
    await expect(code).toBeFocused();
    await a11y.check(page, 'password, wrong code');
    await page.keyboard.type(ALICE.code);
    await page.keyboard.press('Enter');
    await expectHeading(page, 'Account');
    await expect(page.getByText('Your password is changed.')).toBeVisible();
    await a11y.check(page, 'account after the change');
    await button(page, 'Sign out').click();
    await expectHeading(page, 'Sign in');
    api.secondFactor = false;
    await signInWith(page, api, NEXT);
  });

  test('a refused password, an ended session and no answer', async ({ page, api, a11y }) => {
    api.fresh = true;
    await page.goto('/account/password');
    await field(page, 'Current password').fill(ALICE.password);
    await fillNew(page, 'short');
    await button(page, 'Set the new password').click();
    await expect(page.getByText('This password is not accepted.')).toBeVisible();
    await expect(field(page, 'New password')).toBeFocused();
    await a11y.check(page, 'password, refused');
    await fillNew(page);
    api.plan('POST /account/password', 'lost', problem(401, 'unauthenticated'));
    await button(page, 'Set the new password').click();
    await expect(alert(page)).toContainText('not certain that the password was changed');
    await a11y.check(page, 'password, no answer');
    api.signedIn = false;
    await button(page, 'Set the new password').click();
    await expectHeading(page, 'Sign in');
    await expect(page).toHaveURL('/login?next=%2Faccount%2Fpassword');
    await expect(page.getByText('so the password was not changed')).toBeVisible();
  });
});

test.describe('layout and language', () => {
  test('fits in 320 pixels and moves nothing with reduced motion', async ({ page, api, a11y }) => {
    api.signup = 'open';
    api.signedIn = true;
    await page.setViewportSize({ width: 320, height: 640 });
    const still = async (state: string): Promise<void> => {
      await expectNoHorizontalScroll(page);
      expect(
        await page.evaluate(
          () => document.getAnimations().filter((one) => one.playState === 'running').length,
        ),
      ).toBe(0);
      await a11y.check(page, `${state} at 320 px`);
    };
    for (const [path, submit] of [
      ['/register', 'Create account'],
      ['/password-reset', 'Send the link'],
      ['/account/password', 'Set the new password'],
    ] as const) {
      await page.goto(path);
      await button(page, submit).click();
      await still(path);
    }
    // The longest text of an error.
    api.plan('POST /auth/register', wrongField('password'));
    await page.goto('/register');
    await field(page, 'Login name').fill('a'.repeat(32));
    await field(page, 'E-mail address').fill(`${'a'.repeat(60)}@example.com`);
    await fillNew(page);
    await button(page, 'Create account').click();
    await expect(page.getByText('This password is not accepted.')).toBeVisible();
    await still('register, refused');
  });

  test('in German', async ({ page, api, a11y }) => {
    api.signup = 'open';
    api.signedIn = true;
    await page.goto('/register');
    await expect(field(page, 'Login name')).toBeVisible();
    await button(page, 'Deutsch').click();
    await expect(page.getByRole('heading', { level: 1, name: 'Konto anlegen' })).toBeVisible();
    await a11y.check(page, 'register (de)');
    await page.goto('/password-reset');
    await expect(button(page, 'Link senden')).toBeVisible();
    await a11y.check(page, 'reset (de)');
    await page.goto('/account/password');
    await expect(field(page, 'Aktuelles Passwort')).toBeVisible();
    await a11y.check(page, 'password (de)');
    await page.goto('/account');
    await expect(page.getByRole('link', { name: 'Passwort ändern' })).toBeVisible();
    await a11y.check(page, 'account (de)');
  });
});

test('an invitation link with the keyboard', async ({ page, api, a11y }) => {
  await page.goto(`/register#invitation=${INVITATION}`);
  await expect(field(page, 'Login name')).toBeVisible();
  await a11y.check(page, 'register with an invitation');
  api.plan('POST /auth/register', wrongField('invitation'));
  await field(page, 'Login name').focus();
  for (const text of [ALICE.login, ALICE.email, NEXT, NEXT]) {
    await page.keyboard.type(text);
    await page.keyboard.press('Tab');
  }
  await page.keyboard.press('Enter');
  await expect(alert(page)).toContainText('This invitation does not work');
  await expect(page.getByRole('form')).toHaveCount(0);
  await a11y.check(page, 'register, invitation spent');
});
