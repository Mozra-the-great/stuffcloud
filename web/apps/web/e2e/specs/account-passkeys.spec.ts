import type { Locator, Page } from '@playwright/test';
import { ALICE, problem, RECOVERY_CODES, wrongField } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import {
  knownPasskey,
  setStub,
  STUB_CREDENTIAL,
  stubPasskeys,
  stubState,
  virtualAuthenticator,
  type VirtualAuthenticator,
  withoutPasskeys,
} from '../support/passkeys.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// Passkeys (#34, ADR 0031) against the mocked API: what the pages do, not that a signature is right
// (`support/passkeys.ts` says what the mock checks). Where the recovery codes go is in `account-links.spec.ts`.

const PATH = '/account/passkeys';

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator => page.getByRole('heading', { level: 2, name });
const account = (page: Page): Locator =>
  page.getByRole('heading', { level: 1, name: 'Account', exact: true });
const loginField = (page: Page): Locator =>
  page.getByRole('textbox', { name: 'Login name or e-mail address' });
const current = (page: Page): Locator => page.getByLabel('Current password', { exact: true });
const nameField = (page: Page): Locator => page.getByRole('textbox', { name: 'Name', exact: true });
const recovery = (page: Page): Locator => page.getByRole('textbox', { name: 'Recovery code' });
const laptop = (): ReturnType<typeof knownPasskey> => knownPasskey(1, 'Laptop', STUB_CREDENTIAL);

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

/** The password step of the login page. */
async function password(page: Page): Promise<void> {
  await loginField(page).fill(ALICE.login);
  await page.getByLabel('Password', { exact: true }).fill(ALICE.password);
  await page.keyboard.press('Enter');
}

test.describe('with an authenticator', () => {
  test.use({
    // A passkey needs a domain name, and an address is none. The virtual authenticator insists on it.
    baseURL: async ({ baseURL, browserName }, use) => {
      await use(browserName === 'chromium' ? baseURL?.replace('127.0.0.1', 'localhost') : baseURL);
    },
  });

  /** Chromium: its own WebAuthn with a virtual authenticator. Firefox has none, so the stub answers there. */
  async function authenticator(
    page: Page,
    browserName: string,
  ): Promise<VirtualAuthenticator | undefined> {
    if (browserName === 'chromium') {
      return virtualAuthenticator(page);
    }
    await stubPasskeys(page);
    return undefined;
  }

  test('add the first one, with the keyboard alone', async ({
    page,
    api,
    a11y,
    browserName,
  }, testInfo) => {
    const device = await authenticator(page, browserName);
    api.signedIn = true;
    await page.goto('/account');
    await page.getByRole('link', { name: 'Manage passkeys' }).focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { level: 1, name: 'Passkeys' })).toBeFocused();
    await expect(step(page, 'You have no passkey yet')).toBeVisible();
    await a11y.check(page, 'passkeys, none');
    await page.goto(PATH);
    await expect(button(page, 'Add a passkey')).toBeVisible();
    await expectKeyboardOnly(page, 'passkeys, none');

    await hit(page, 'Add a passkey');
    await expect(current(page)).toBeFocused();
    await page.keyboard.type(ALICE.password);
    await page.keyboard.press('Enter');
    await expect(step(page, 'Add a passkey')).toBeFocused();
    await expect(page.getByText('It is your first second factor')).toBeVisible();
    await a11y.check(page, 'passkeys, name');
    await page.keyboard.press('Tab');
    await expect(nameField(page)).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByText('Enter a name.')).toBeVisible();
    await a11y.check(page, 'passkeys, name missing');
    await page.keyboard.type('Laptop');
    await page.keyboard.press('Enter');
    await expect(step(page, 'Save your recovery codes')).toBeFocused();
    await expect(page.locator('main li')).toHaveText([...RECOVERY_CODES]);
    await a11y.check(page, 'passkeys, recovery codes');
    await hit(page, 'I have saved them');
    await expect(step(page, 'Your passkeys')).toBeFocused();
    await expect(page.getByRole('heading', { level: 3, name: 'Laptop' })).toBeVisible();
    await a11y.check(page, 'passkeys, one');
    await attachScreenshot(page, testInfo, 'passkeys');
    if (device !== undefined) {
      expect(await device.count()).toBe(1);
      // The same device again: it has one already.
      await hit(page, 'Add a passkey');
      await nameField(page).fill('Again');
      await page.keyboard.press('Enter');
      await expect(alert(page)).toHaveText(
        'This device has a passkey for your account already. Use another device or browser.',
      );
      await hit(page, 'Cancel');
      await expect(step(page, 'Your passkeys')).toBeFocused();
    }
  });

  test('sign in with it, confirm with it and remove it, with the keyboard alone', async ({
    page,
    api,
    a11y,
    browserName,
  }) => {
    const device = await authenticator(page, browserName);
    api.signedIn = true;
    api.fresh = true;
    await page.goto(PATH);
    await button(page, 'Add a passkey').click();
    await nameField(page).fill('Laptop');
    await page.keyboard.press('Enter');
    await button(page, 'I have saved them').click();
    await expect(step(page, 'Your passkeys')).toBeFocused();

    // Alone, without a name and a password.
    await page.getByRole('link', { name: 'Back to the account' }).click();
    await expect(page.getByText('A passkey, 10 recovery codes left')).toBeVisible();
    await a11y.check(page, 'account with a passkey');
    await button(page, 'Sign out').click();
    await expect(button(page, 'Sign in with a passkey')).toBeVisible();
    await a11y.check(page, 'login with passkeys');
    await page.goto('/login');
    await expect(button(page, 'Sign in with a passkey')).toBeVisible();
    await expectKeyboardOnly(page, 'login with passkeys');
    if (device !== undefined) {
      // The fingerprint is not recognised.
      await device.verify(false);
      await hit(page, 'Sign in with a passkey');
      await expect(alert(page)).toContainText('No passkey was used');
      await expect(button(page, 'Sign in with a passkey')).toBeFocused();
      await a11y.check(page, 'login, passkey not used');
      await device.verify(true);
    }
    await hit(page, 'Sign in with a passkey');
    await expect(account(page)).toBeFocused();

    // After the password.
    await button(page, 'Sign out').click();
    await password(page);
    await expect(step(page, 'Confirm it is you')).toBeVisible();
    await expect(button(page, 'Use a passkey')).toBeFocused();
    await a11y.check(page, 'second step, passkey');
    await page.keyboard.press('Enter');
    await expect(account(page)).toBeFocused();

    // In the place of the password, to remove it.
    api.fresh = false;
    await page.goto(PATH);
    await button(page, 'Remove Laptop').focus();
    await page.keyboard.press('Enter');
    await expect(step(page, 'Remove the passkey Laptop?')).toBeFocused();
    await expect(page.getByText('It is your last second factor')).toBeVisible();
    await a11y.check(page, 'passkeys, asking to remove');
    await hit(page, 'Remove');
    await expect(current(page)).toBeFocused();
    await expect(button(page, 'Use a passkey')).toBeVisible();
    await a11y.check(page, 'passkeys, step-up with a passkey');
    await hit(page, 'Use a passkey');
    await expect(step(page, 'You have no passkey yet')).toBeFocused();
    await expect(page.getByText('Delete it on the device too.')).toBeVisible();
    await a11y.check(page, 'passkeys, removed');
    expect(api.writes().slice(-4)).toEqual([
      `DELETE /account/passkeys/${laptop().document.meta.id}`,
      'POST /auth/step-up/passkey/options',
      'POST /auth/step-up/passkey',
      `DELETE /account/passkeys/${laptop().document.meta.id}`,
    ]);
  });
});

test('a sign-in that does not work says what to do, and the password stays open', async ({
  page,
  api,
  a11y,
}) => {
  await stubPasskeys(page);
  api.passkeys.push(laptop());
  await page.goto('/login');
  await expect(button(page, 'Sign in with a passkey')).toBeVisible();
  await setStub(page, 'NotAllowedError');
  await hit(page, 'Sign in with a passkey');
  await expect(alert(page)).toContainText('Try again, or sign in with your password.');
  await expect(button(page, 'Sign in with a passkey')).toBeFocused();

  // Removed from the account meanwhile.
  await setStub(page, 'answer');
  const [removed] = api.passkeys.splice(0, 1);
  await hit(page, 'Sign in with a passkey');
  await expect(alert(page)).toContainText('The server did not accept the passkey.');
  await a11y.check(page, 'login, passkey refused');
  api.plan('POST /auth/passkey/options', 'lost', problem(409, 'passkeys-unavailable'));
  await hit(page, 'Sign in with a passkey');
  await expect(alert(page)).not.toContainText('passkey');
  await expect(alert(page)).not.toBeEmpty();
  await hit(page, 'Sign in with a passkey');
  await expect(alert(page)).toContainText('Passkeys do not work on this server');

  // The prompt stays open, and the visitor signs in with the password: the page closes it.
  if (removed !== undefined) {
    api.passkeys.push(removed);
  }
  await setStub(page, 'wait');
  await hit(page, 'Sign in with a passkey');
  await expect.poll(async () => (await stubState(page)).mode).toBe('wait');
  await expect(page.getByText('Waiting for your passkey')).toBeAttached();
  await a11y.check(page, 'login, waiting for the passkey');
  const { closed } = await stubState(page);
  await password(page);
  await expect(button(page, 'Use a passkey')).toBeFocused();
  expect((await stubState(page)).closed).toBe(closed + 1);

  // The second step: leave the open prompt for a recovery code.
  await page.keyboard.press('Enter');
  await expect(page.getByText('Waiting for your passkey')).toBeAttached();
  await a11y.check(page, 'second step, waiting for the passkey');
  await hit(page, 'Use a recovery code');
  await expect(recovery(page)).toBeFocused();
  await expect(alert(page)).toBeEmpty();
  await page.keyboard.type(ALICE.recoveryCode);
  await page.keyboard.press('Enter');
  await expect(account(page)).toBeFocused();
});

test('a prompt that waits too long is closed before the server forgets it', async ({
  page,
  api,
}) => {
  await stubPasskeys(page);
  await page.clock.install();
  await page.goto('/login');
  await expect(button(page, 'Sign in with a passkey')).toBeVisible();
  await setStub(page, 'wait');
  await button(page, 'Sign in with a passkey').click();
  await expect.poll(async () => (await stubState(page)).prompts).toBe(1);
  await page.clock.runFor(291_000);
  await expect(alert(page)).toContainText('The prompt waited too long and was closed.');
  expect((await stubState(page)).closed).toBe(1);
  expect(api.writes()).toEqual(['POST /auth/passkey/options']);
});

for (const [why, text] of [
  ['unsupported', 'This browser cannot use passkeys.'],
  ['insecure', 'Passkeys need a secure connection (https), and this one is not.'],
] as const) {
  test(`everything works without WebAuthn: ${why}`, async ({ page, api, a11y }) => {
    await withoutPasskeys(page, why);
    api.passkeys.push(laptop());
    await page.goto('/login');
    await expect(page.getByText(`${text} Sign in with your password.`)).toBeVisible();
    await expect(button(page, 'Sign in with a passkey')).toHaveCount(0);
    await a11y.check(page, `login, passkeys ${why}`);
    await password(page);
    await expect(recovery(page)).toBeFocused();
    await expect(page.getByText(`${text} Confirm another way`)).toBeVisible();
    await expect(button(page, 'Use a passkey')).toHaveCount(0);
    await a11y.check(page, `second step, passkeys ${why}`);
    await page.keyboard.type(ALICE.recoveryCode);
    await page.keyboard.press('Enter');
    await expect(account(page)).toBeFocused();

    await page.goto(PATH);
    await expect(page.getByText(`${text} Use another device or browser.`)).toBeVisible();
    await expect(button(page, 'Add a passkey')).toHaveCount(0);
    await a11y.check(page, `passkeys, ${why}`);
    await button(page, 'Remove Laptop').click();
    await button(page, 'Remove').click();
    await expect(page.getByText(`${text} Enter your password.`)).toBeVisible();
    await a11y.check(page, `step-up, passkeys ${why}`);
    await current(page).fill(ALICE.password);
    await page.keyboard.press('Enter');
    await expect(step(page, 'Confirm it is you')).toBeVisible();
    await recovery(page).fill(ALICE.recoveryCode);
    await page.keyboard.press('Enter');
    await expect(step(page, 'You have no passkey yet')).toBeFocused();
  });
}

test('a passkey whose kind of key the server cannot check', async ({
  page,
  api,
  a11y,
  baseURL,
}) => {
  await stubPasskeys(page);
  api.signedIn = true;
  api.passkeys.push(
    laptop(),
    knownPasskey(2, 'Old key', 'b2xk', {
      usable: false,
      rp_id: new URL(baseURL ?? '').hostname,
    }),
  );
  await page.goto(PATH);
  await expect(page.getByText('this server cannot check its kind of key')).toBeVisible();
  await expect(page.getByText('Made for')).toHaveCount(0);
  await a11y.check(page, 'passkeys, a key that cannot be checked');
  await expectKeyboardOnly(page, 'passkeys, a key that cannot be checked');
});

test('rename, the last way in, the limit and an address that has changed', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  await stubPasskeys(page);
  api.signedIn = true;
  api.fresh = true;
  api.hasPassword = false;
  api.passkeys.push(
    laptop(),
    knownPasskey(2, 'Old key', 'b2xk', {
      usable: false,
      rp_id: 'old.example',
      last_used_at: '2026-12-02T12:00:00Z',
    }),
  );
  await page.goto(PATH);
  await expect(page.getByText('Made for old.example')).toBeVisible();
  await a11y.check(page, 'passkeys, two');
  await attachScreenshot(page, testInfo, 'passkeys-two');
  await expectKeyboardOnly(page, 'passkeys, two');

  await hit(page, 'Rename Laptop');
  await expect(step(page, 'Rename the passkey')).toBeFocused();
  await a11y.check(page, 'passkeys, rename');
  await nameField(page).fill('x'.repeat(65));
  api.plan(`PUT /account/passkeys/${laptop().document.meta.id}`, wrongField('name'));
  await page.keyboard.press('Enter');
  await expect(page.getByText('This name is not accepted.')).toBeVisible();
  await expect(nameField(page)).toBeFocused();
  await a11y.check(page, 'passkeys, name refused');
  // An older session confirms itself first; the name stays.
  api.fresh = false;
  await nameField(page).fill('Work');
  await page.keyboard.press('Enter');
  await expect(step(page, 'Enter your password again')).toBeVisible();
  await a11y.check(page, 'passkeys, rename, confirm the session');
  await hit(page, 'Use a passkey');
  await expect(step(page, 'Your passkeys')).toBeFocused();
  await expect(button(page, 'Rename Work')).toBeVisible();

  // The old key keeps the second step on, and only the other one could pass it.
  api.hasPassword = true;
  api.codesLeft = 0;
  await hit(page, 'Remove Work');
  await hit(page, 'Remove');
  await expect(step(page, 'Your passkeys')).toBeFocused();
  await expect(alert(page)).toContainText('the last second factor that works at this address');
  await a11y.check(page, 'passkeys, last factor');
  api.hasPassword = false;
  await hit(page, 'Remove Old key');
  await hit(page, 'Remove');
  await expect(button(page, 'Remove Old key')).toHaveCount(0);
  await hit(page, 'Remove Work');
  await hit(page, 'Remove');
  await expect(step(page, 'Your passkeys')).toBeFocused();
  await expect(alert(page)).toContainText('the only way to sign in to your account');
  await a11y.check(page, 'passkeys, last way in');

  api.plan('POST /account/passkeys/options', problem(409, 'limit-reached'));
  await hit(page, 'Add a passkey');
  await expect(alert(page)).toContainText('as many passkeys as it can have');
});

test('answers that do not arrive, another tab, and an ended session', async ({
  page,
  api,
  a11y,
}) => {
  await stubPasskeys(page);
  api.signedIn = true;
  api.fresh = true;
  api.passkeys.push(laptop());
  await page.goto(PATH);

  await button(page, 'Add a passkey').click();
  await nameField(page).fill('Phone');
  await setStub(page, 'InvalidStateError');
  await page.keyboard.press('Enter');
  await expect(alert(page)).toContainText('has a passkey for your account already');
  await expect(nameField(page)).toHaveValue('Phone');
  await setStub(page, 'answer');
  api.plan('POST /account/passkeys', wrongField('credential'), 'lost');
  await hit(page, 'Create the passkey');
  await expect(alert(page)).toContainText('delete it there.');
  await a11y.check(page, 'passkeys, refused');
  await hit(page, 'Create the passkey');
  await expect(step(page, 'Your passkeys')).toBeFocused();
  await expect(alert(page)).toContainText('Look here whether the passkey was added.');
  await a11y.check(page, 'passkeys, no answer');

  // Renamed in another tab, then removed there.
  await button(page, 'Rename Laptop').click();
  api.passkeys[0] = knownPasskey(1, 'Desk', STUB_CREDENTIAL, { etag: '"other"' });
  await hit(page, 'Save the name');
  await expect(alert(page)).toContainText('This was changed in the meantime');
  await button(page, 'Remove Desk').click();
  api.passkeys.length = 0;
  await hit(page, 'Remove');
  await expect(step(page, 'You have no passkey yet')).toBeFocused();
  await expect(alert(page)).toContainText('This was changed in the meantime');

  api.signedIn = false;
  await button(page, 'Add a passkey').click();
  await expect(page).toHaveURL('/login?next=%2Faccount%2Fpasskeys');
  await expect(page.getByText('Your session has ended. Sign in and look')).toBeVisible();
});

test('fits in 320 pixels and moves nothing with reduced motion', async ({ page, api, a11y }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await stubPasskeys(page);
  api.signedIn = true;
  api.passkeys.push(knownPasskey(1, 'W'.repeat(64), STUB_CREDENTIAL));
  const still = async (state: string): Promise<void> => {
    await expectNoHorizontalScroll(page);
    expect(
      await page.evaluate(
        () => document.getAnimations().filter((one) => one.playState === 'running').length,
      ),
    ).toBe(0);
    await a11y.check(page, `${state} at 320 px`);
  };
  await page.goto(PATH);
  await expect(step(page, 'Your passkeys')).toBeVisible();
  await still('passkeys, long name');
  await button(page, 'Add a passkey').click();
  await expect(button(page, 'Use a passkey')).toBeVisible();
  await still('passkeys, step-up');
  await button(page, 'Use a passkey').click();
  await expect(nameField(page)).toBeVisible();
  await still('passkeys, name');
  await button(page, 'Cancel').click();
  await page.getByRole('button', { name: /^Remove / }).click();
  await still('passkeys, question');
  api.signedIn = false;
  await page.goto('/login');
  await expect(button(page, 'Sign in with a passkey')).toBeVisible();
  await still('login with passkeys');
  await password(page);
  await expect(button(page, 'Use a passkey')).toBeVisible();
  await still('second step, passkey');
});

test('in German', async ({ page, api, a11y }) => {
  await stubPasskeys(page);
  api.signedIn = true;
  api.fresh = true;
  await page.goto(PATH);
  await expect(button(page, 'Add a passkey')).toBeVisible();
  await button(page, 'Deutsch').click();
  await expect(step(page, 'Du hast noch keinen Passkey')).toBeVisible();
  await a11y.check(page, 'passkeys, none (de)');
  await button(page, 'Passkey hinzufügen').click();
  await expect(step(page, 'Passkey hinzufügen')).toBeFocused();
  await page.getByRole('textbox').fill('Handy');
  await page.keyboard.press('Enter');
  await expect(step(page, 'Sichere deine Wiederherstellungscodes')).toBeFocused();
  await button(page, 'Ich habe sie gesichert').click();
  await expect(step(page, 'Deine Passkeys')).toBeFocused();
  await a11y.check(page, 'passkeys, one (de)');
  api.signedIn = false;
  await page.goto('/login');
  await expect(button(page, 'Mit einem Passkey anmelden')).toBeVisible();
  await a11y.check(page, 'login with passkeys (de)');
});
