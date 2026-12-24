import type { Locator, Page } from '@playwright/test';
import {
  ALICE,
  API_SECRET,
  INVITATION,
  NEXT_API_SECRET,
  problem,
  RESET_LINK,
} from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// Invitations, reset links, service accounts and API tokens in the admin area (#39, SPEC 6 and 10.4), against
// the mocked API. Where their secrets go is searched for in account-links.spec.ts.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator => page.getByRole('heading', { level: 2, name });
const box = (page: Page, name: string): Locator => page.getByRole('textbox', { name, exact: true });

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

test.beforeEach(({ api }) => {
  api.signedIn = true;
  api.role = 'admin';
});

test('a new invitation, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  api.invitations.set(4, 'bob@example.com');
  await page.goto('/admin/invitations');
  await expect(page.getByRole('row', { name: /bob@example\.com/ })).toBeVisible();
  await a11y.check(page, 'invitations');
  await attachScreenshot(page, testInfo, 'admin-invitations');
  await expectKeyboardOnly(page, 'invitations');

  await box(page, 'Only for this e-mail address').fill('nobody');
  await box(page, 'Valid for hours').fill('721');
  await hit(page, 'Create the invitation');
  await expect(page.getByText('Enter a whole number from 1 to 720.')).toBeVisible();
  await expect(box(page, 'Valid for hours')).toBeFocused();
  await box(page, 'Valid for hours').fill('24');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter an e-mail address, or leave')).toBeVisible();
  await expect(box(page, 'Only for this e-mail address')).toBeFocused();
  await a11y.check(page, 'invitations, wrong address');
  await box(page, 'Only for this e-mail address').fill('');
  await page.keyboard.press('Enter');
  await expect(step(page, 'The invitation is ready')).toBeFocused();
  await expect(page.getByText(`/register#invitation=${INVITATION}`)).toBeVisible();
  await a11y.check(page, 'invitations, the link');
  await attachScreenshot(page, testInfo, 'admin-invitation-link');
  await hit(page, 'Done');
  await expect(step(page, 'Pending invitations')).toBeFocused();
  await expect(page.getByText(INVITATION)).toHaveCount(0);
  await expect(page.getByRole('row', { name: /bob@example\.com/ })).toContainText('The operator');
  await expect(page.getByRole('row', { name: /Everybody who has the link/ })).toContainText(
    'alice, in the browser',
  );
  expect(api.unknown).toEqual([]);
});

test('withdrawing an invitation, with the keyboard alone', async ({ page, api, a11y }) => {
  api.invitations.set(4, 'bob@example.com');
  api.invitations.set(5, undefined);
  await page.goto('/admin/invitations');
  await hit(page, 'Withdraw invitation 5');
  await expect(step(page, 'Withdraw invitation 5?')).toBeFocused();
  await a11y.check(page, 'invitations, question');
  await hit(page, 'Cancel');
  expect([...api.invitations.keys()]).toEqual([4, 5]);
  await hit(page, 'Withdraw invitation 5');
  await hit(page, 'Withdraw');
  await expect(status(page)).toHaveText('The invitation is withdrawn.');
  await expect(step(page, 'Pending invitations')).toBeFocused();
  expect([...api.invitations.keys()]).toEqual([4]);

  // Withdrawn elsewhere, or an answer that does not arrive.
  api.invitations.clear();
  await hit(page, 'Withdraw invitation 4');
  await hit(page, 'Withdraw');
  await expect(alert(page)).toContainText('It is not there any more.');
  await expect(page.getByText('No invitation is pending.')).toBeVisible();
  await a11y.check(page, 'invitations, none');
  api.plan('POST /admin/invitations', 'lost');
  await hit(page, 'Create the invitation');
  await expect(alert(page)).toContainText('nothing has changed so far');
  expect(api.unknown).toEqual([]);
});

test('a name without a reset link, with the keyboard alone', async ({ page, api, a11y }) => {
  await page.goto('/admin/reset-link');
  const account = box(page, 'Login name of the account');
  await expect(account).toBeVisible();
  await a11y.check(page, 'reset link');
  await expectKeyboardOnly(page, 'reset link');
  await account.focus();
  await page.keyboard.type('x');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter a login name:')).toBeVisible();
  await expect(account).toBeFocused();
  await account.fill('nobody');
  await page.keyboard.press('Enter');
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  await a11y.check(page, 'reset link, password');
  await confirm(page);
  await expect(page.getByText('No account has this login name.')).toBeVisible();
  await expect(account).toBeFocused();
  await a11y.check(page, 'reset link, unknown');
  await account.fill(ALICE.login);
  await page.keyboard.press('Enter');
  await expect(alert(page)).toContainText('stuffcloud-app reset-link');
  await a11y.check(page, 'reset link, an admin');
  expect(api.unknown).toEqual([]);
});

test('a reset link, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  await page.goto('/admin/reset-link');
  const account = box(page, 'Login name of the account');
  await account.fill('bob');
  await page.keyboard.press('Enter');
  await confirm(page);
  await expect(step(page, 'The link for bob is ready')).toBeFocused();
  await expect(page.getByText(`/password-reset#token=${RESET_LINK}`)).toBeVisible();
  await a11y.check(page, 'reset link, the link');
  await attachScreenshot(page, testInfo, 'admin-reset-link');
  await hit(page, 'Done');
  await expect(step(page, 'New reset link')).toBeFocused();
  await expect(page.getByText(RESET_LINK)).toHaveCount(0);
  await expect(account).toHaveValue('');
  expect(api.unknown).toEqual([]);
});

test('a new service account, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  await page.goto('/admin/service-accounts');
  await expect(page.getByText('There is no service account.')).toBeVisible();
  await a11y.check(page, 'service accounts, none');
  await expectKeyboardOnly(page, 'service accounts');
  const login = box(page, 'Login name');
  await login.fill('bob');
  await page.keyboard.press('Enter');
  await confirm(page);
  await expect(page.getByText('The account of a person has this name.')).toBeVisible();
  await expect(login).toBeFocused();
  await a11y.check(page, 'service accounts, taken');
  await login.fill('backup-bot');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('The account backup-bot is there. It still needs a token.');
  await a11y.check(page, 'service accounts, created');
  await attachScreenshot(page, testInfo, 'admin-service-accounts');
  expect(api.unknown).toEqual([]);
});

test('the first token of a service account, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.services.set('backup-bot', { role: 'user', version: 1 });
  await page.goto('/admin/service-accounts');
  await hit(page, 'Tokens of backup-bot');
  await expect(page.getByText('There is no token.')).toBeVisible();
  await a11y.check(page, 'tokens of an account, none');
  await hit(page, 'Create the token');
  await expect(page.getByText('Enter a name:')).toBeVisible();
  await expect(box(page, 'Name')).toBeFocused();
  await expect(page.getByText('Choose at least one right.')).toBeVisible();
  await a11y.check(page, 'tokens of an account, missing fields');
  await page.keyboard.type('nightly');
  await page.getByRole('combobox', { name: 'Admin: accounts' }).selectOption({ label: 'Read' });
  await hit(page, 'Create the token');
  await confirm(page);
  await expect(page.getByText('The role of the account does not allow this.')).toBeVisible();
  await expect(page.getByRole('combobox', { name: 'Admin: accounts' })).toBeFocused();
  await a11y.check(page, 'tokens of an account, beyond the role');
  await page
    .getByRole('combobox', { name: 'Admin: accounts' })
    .selectOption({ label: 'No access' });
  await page.getByRole('combobox', { name: 'Sites' }).selectOption({ label: 'Read and change' });
  await hit(page, 'Create the token');
  await expect(step(page, 'The token nightly is ready')).toBeFocused();
  await expect(page.getByText(API_SECRET, { exact: true })).toBeVisible();
  await a11y.check(page, 'tokens of an account, the secret');
  await attachScreenshot(page, testInfo, 'admin-token-secret');
  await hit(page, 'Done');
  await expect(page.getByRole('row', { name: /nightly/ })).toContainText('Sites (read and change)');
  await expect(page.getByText(API_SECRET, { exact: true })).toHaveCount(0);
  await a11y.check(page, 'tokens of an account');
  expect(api.unknown).toEqual([]);
});

test('a new secret for a token takes the tokens it made with it, with the keyboard alone', async ({
  page,
  api,
  a11y,
}) => {
  const token = { owner: 'backup-bot', scopes: ['sites:read'], expires: null };
  api.services.set('backup-bot', { role: 'user', version: 1 });
  api.tokens = [
    { ...token, name: 'nightly' },
    { ...token, name: 'child', madeBy: 'nightly' },
  ];
  await page.goto('/admin/service-accounts');
  await hit(page, 'Tokens of backup-bot');
  await hit(page, 'New secret for nightly');
  // The preview of what goes with it already needs the password.
  await confirm(page);
  await expect(step(page, 'Make a new secret for nightly of backup-bot?')).toBeFocused();
  await expect(page.getByRole('table', { name: /These tokens are revoked with it/ })).toContainText(
    'child',
  );
  await a11y.check(page, 'tokens of an account, question');
  await hit(page, 'New secret');
  await expect(page.getByText(NEXT_API_SECRET, { exact: true })).toBeVisible();
  await expect(page.getByRole('table', { name: 'These tokens were revoked' })).toContainText(
    'child',
  );
  await hit(page, 'Done');
  await expect(page.getByRole('row', { name: /nightly/ })).toContainText(
    NEXT_API_SECRET.slice(0, 12),
  );
  expect(api.tokens.map(({ name }) => name)).toEqual(['nightly']);

  await hit(page, 'Back to the service accounts');
  await expect(step(page, 'Service accounts')).toBeFocused();
  expect(api.unknown).toEqual([]);
});

test('changing a token and revoking all of an account, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  const token = { owner: 'backup-bot', scopes: ['sites:write'], expires: null };
  api.services.set('backup-bot', { role: 'user', version: 1 });
  api.tokens = [
    { ...token, name: 'nightly' },
    { ...token, name: 'child', madeBy: 'nightly' },
    { ...token, name: 'home', owner: 'bob', maker: 'backup-bot' },
  ];
  await page.goto('/admin/service-accounts');
  await hit(page, 'Tokens of backup-bot');
  await hit(page, 'Change nightly');
  await expect(step(page, 'Change nightly of backup-bot')).toBeFocused();
  await a11y.check(page, 'token, change');
  await attachScreenshot(page, testInfo, 'admin-token-change');
  await hit(page, 'Continue');
  await expect(page.getByText('This is what the token has already.')).toBeVisible();
  const sites = page.getByRole('combobox', { name: 'Sites' });
  await expect(sites).toBeFocused();
  await a11y.check(page, 'token, no change');
  await sites.selectOption({ label: 'Read' });
  await page.getByRole('radio', { name: 'As before' }).focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('radio', { name: 'Count again from today' })).toBeChecked();
  await box(page, 'Valid for days').fill('30');
  await page.keyboard.press('Enter');
  await confirm(page);
  await expect(step(page, 'Change nightly of backup-bot?')).toBeFocused();
  await expect(
    page.getByRole('table', { name: 'These tokens are revoked, because' }),
  ).toContainText('child');
  await a11y.check(page, 'token, change, question');
  await hit(page, 'Change');
  await expect(status(page).filter({ hasText: 'The token nightly is changed.' })).toBeVisible();
  await expect(page.getByRole('row', { name: /nightly/ })).toContainText('Sites (read)');
  await expect(page.getByRole('row', { name: /child/ })).toHaveCount(0);

  await hit(page, 'Revoke all tokens');
  await expect(step(page, 'Revoke all tokens of backup-bot?')).toBeFocused();
  await expect(page.getByRole('table')).toContainText('home');
  await a11y.check(page, 'all tokens of an account, question');
  await hit(page, 'Revoke all tokens');
  await expect(status(page).filter({ hasText: '2 tokens are revoked.' })).toBeVisible();
  await expect(page.getByText('There is no token.')).toBeVisible();
  expect(api.tokens).toEqual([]);
  expect(api.unknown).toEqual([]);
});

test('the role of a service account and its end, with the keyboard alone', async ({
  page,
  api,
  a11y,
}) => {
  api.services.set('backup-bot', { role: 'user', version: 1 });
  await page.goto('/admin/service-accounts');
  await hit(page, 'Change role of backup-bot');
  const role = page.getByRole('combobox', { name: 'New role' });
  await hit(page, 'Continue');
  await expect(page.getByText('This is the role the account has.')).toBeVisible();
  await expect(role).toBeFocused();
  await a11y.check(page, 'service accounts, role');
  await role.selectOption({ label: 'Moderator' });
  await hit(page, 'Continue');
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  await a11y.check(page, 'service accounts, step-up');
  await confirm(page);
  await expect(step(page, 'Give backup-bot the role Moderator?')).toBeFocused();
  await hit(page, 'Change role');
  await expect(status(page)).toHaveText('The role of backup-bot is changed.');
  expect(api.services.get('backup-bot')?.role).toBe('moderator');

  // Somebody else is faster: nothing is overwritten and nothing deleted.
  await hit(page, 'Change role of backup-bot');
  api.services.set('backup-bot', { role: 'admin', version: 9 });
  await role.selectOption({ label: 'User' });
  await hit(page, 'Continue');
  await expect(alert(page)).toContainText('It was changed in the meantime');
  await expect(page.getByRole('row', { name: /backup-bot/ })).toContainText('Admin');
  expect(api.services.get('backup-bot')?.role).toBe('admin');
  await a11y.check(page, 'service accounts, conflict');

  // A lower role says which tokens go with it.
  api.tokens = [
    { owner: 'bob', name: 'laptop', scopes: ['sites:read'], expires: null, maker: 'backup-bot' },
  ];
  await hit(page, 'Change role of backup-bot');
  await role.selectOption({ label: 'User' });
  await hit(page, 'Continue');
  await expect(step(page, 'Give backup-bot the role User?')).toBeFocused();
  await expect(page.getByRole('table', { name: 'These API tokens are revoked' })).toContainText(
    'laptop',
  );
  await expect(page.getByText('Its own tokens stay, but can do no more')).toBeVisible();
  await a11y.check(page, 'service accounts, lower role');
  expect(api.tokens).toHaveLength(1);
  await hit(page, 'Change role');
  await expect(status(page)).toHaveText('The role of backup-bot is changed.');
  expect(api.tokens).toEqual([]);

  // A higher one says which of its own work again.
  api.tokens = [
    { owner: 'backup-bot', name: 'reports', scopes: ['admin:audit:read'], expires: null },
  ];
  await hit(page, 'Change role of backup-bot');
  await role.selectOption({ label: 'Admin' });
  await hit(page, 'Continue');
  await expect(page.getByRole('table', { name: 'These tokens work again' })).toContainText(
    'reports',
  );
  await a11y.check(page, 'service accounts, higher role');
  await hit(page, 'Cancel');

  // With sites it stays, and the page says which they are.
  api.sites = [
    { zone: 'example.org', name: 'garden', visibility: 'internal', owner: 'backup-bot' },
  ];
  await hit(page, 'Delete backup-bot');
  await expect(step(page, 'Sites are in the way')).toBeFocused();
  await expect(page.getByText('backup-bot still has 1 site')).toBeVisible();
  await expect(page.getByRole('row', { name: /garden\.example\.org/ })).toContainText(
    'Its account would be gone',
  );
  await a11y.check(page, 'service accounts, sites in the way');
  await hit(page, 'Back to the list');
  expect(api.services.size).toBe(1);
  api.sites = [];

  await hit(page, 'Delete backup-bot');
  await expect(step(page, 'Delete backup-bot?')).toBeFocused();
  await a11y.check(page, 'service accounts, question');
  await hit(page, 'Delete');
  await expect(status(page)).toHaveText('The account backup-bot is deleted.');
  expect(api.services.size).toBe(0);
  expect(api.unknown).toEqual([]);
});

test('the tokens of all accounts', async ({ page, api, a11y }, testInfo) => {
  api.tokens = [
    { owner: 'bob', name: 'laptop', scopes: ['sites:write'], expires: '2027-02-01T00:00:00Z' },
    { owner: 'bob', name: 'child', scopes: ['sites:read'], expires: null, madeBy: 'laptop' },
  ];
  await page.goto('/admin/tokens');
  await expect(page.getByRole('row', { name: /laptop/ })).toContainText('bob');
  await a11y.check(page, 'all tokens');
  await attachScreenshot(page, testInfo, 'admin-tokens');
  await expectKeyboardOnly(page, 'all tokens');
  // The server makes no token for a person here, so the page does not offer it.
  await expect(button(page, 'New secret for laptop')).toHaveCount(0);
  await hit(page, 'Revoke laptop of bob');
  await expect(step(page, 'Revoke laptop of bob?')).toBeFocused();
  await expect(page.getByRole('table')).toContainText('child');
  await a11y.check(page, 'all tokens, question');
  expect(api.tokens).toHaveLength(2);
  api.plan('DELETE /admin/users/bob/tokens/laptop', 'lost');
  await hit(page, 'Revoke');
  await expect(alert(page)).toContainText('nothing has changed so far');
  await a11y.check(page, 'all tokens, no answer');
  await hit(page, 'Revoke laptop of bob');
  await hit(page, 'Revoke');
  await expect(status(page)).toHaveText('The token laptop is revoked.');
  await expect(page.getByText('There is no token.')).toBeVisible();
  expect(api.tokens).toEqual([]);

  // All tokens of a person at once.
  api.tokens = [
    { owner: 'alice', name: 'desk', scopes: ['sites:read'], expires: null },
    { owner: 'bob', name: 'laptop', scopes: ['sites:write'], expires: null },
  ];
  await page.reload();
  await page.getByRole('combobox', { name: 'Account' }).selectOption('bob');
  await hit(page, 'Continue');
  await expect(step(page, 'Revoke all tokens of bob?')).toBeFocused();
  await a11y.check(page, 'all tokens, all of one account');
  await hit(page, 'Revoke all tokens');
  await expect(status(page)).toHaveText('1 token is revoked.');
  expect(api.tokens.map(({ owner }) => owner)).toEqual(['alice']);
  // The page reads the list again after that; the answer planned below is for the next page, not for this read.
  await expect(page.getByRole('row', { name: /laptop/ })).toHaveCount(0);
  await expect(page.getByRole('row', { name: /desk/ })).toBeVisible();
  api.tokens = [];

  api.plan('GET /admin/tokens', problem(500, 'internal'));
  await page.reload();
  await expect(step(page, 'The list is not there')).toBeVisible();
  await a11y.check(page, 'all tokens, no list');
  await hit(page, 'Load again');
  await expect(page.getByText('There is no token.')).toBeVisible();
  expect(api.unknown).toEqual([]);
});

test('fits in 320 pixels and moves nothing with reduced motion', async ({ page, api, a11y }) => {
  api.fresh = true;
  api.services.set('backup-bot-with-a-long-name-0001', { role: 'user', version: 1 });
  api.invitations.set(1, 'somebody.with.a.long.address@mail.example.com');
  api.tokens = [
    {
      owner: 'backup-bot-with-a-long-name-0001',
      name: 'a'.repeat(64),
      scopes: ['sites:write', 'account:read', 'tokens:write'],
      expires: null,
    },
  ];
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
  await page.goto('/admin/tokens');
  await expect(page.getByRole('table')).toBeVisible();
  await still('all tokens');
  await page.goto('/admin/invitations');
  await expect(page.getByRole('table')).toBeVisible();
  await still('invitations');
  await button(page, 'Create the invitation').click();
  await expect(page.getByText(INVITATION)).toBeVisible();
  await still('invitations, the link');
  await page.goto('/admin/reset-link');
  await box(page, 'Login name of the account').fill('bob');
  await button(page, 'Create the link').click();
  await expect(page.getByText(RESET_LINK)).toBeVisible();
  await still('reset link');
  await page.goto('/admin/service-accounts');
  await expect(page.getByRole('table')).toBeVisible();
  await still('service accounts');
  await button(page, 'Tokens of backup-bot-with-a-long-name-0001').click();
  await expect(button(page, 'Create the token')).toBeVisible();
  await still('tokens of an account');
  await button(page, `Change ${'a'.repeat(64)}`).click();
  await page.getByRole('combobox', { name: 'Sites' }).selectOption({ label: 'Read' });
  await still('token, change');
  await button(page, 'Continue').click();
  await expect(button(page, 'Change')).toBeVisible();
  await still('token, change, question');
  await button(page, 'Cancel').click();
  await box(page, 'Name').fill('nightly');
  await page.getByRole('combobox', { name: 'Sites' }).selectOption({ label: 'Read' });
  await button(page, 'Create the token').click();
  await expect(page.getByText(API_SECRET, { exact: true })).toBeVisible();
  await still('tokens of an account, the secret');
});

test('in German', async ({ page, api, a11y }) => {
  api.fresh = true;
  api.services.set('backup-bot', { role: 'user', version: 1 });
  api.tokens = [{ owner: 'backup-bot', name: 'nightly', scopes: ['sites:read'], expires: null }];
  await page.goto('/admin/invitations');
  await expect(step(page, 'Pending invitations')).toBeVisible();
  await button(page, 'Deutsch').click();
  await expect(step(page, 'Offene Einladungen')).toBeVisible();
  await a11y.check(page, 'invitations (de)');
  await button(page, 'Einladung erstellen').click();
  await expect(step(page, 'Die Einladung ist fertig')).toBeVisible();
  await a11y.check(page, 'invitations, the link (de)');
  await page.goto('/admin/reset-link');
  await expect(box(page, 'Anmeldename des Kontos')).toBeVisible();
  await a11y.check(page, 'reset link (de)');
  await page.goto('/admin/tokens');
  await expect(page.getByRole('row', { name: /nightly/ })).toBeVisible();
  await a11y.check(page, 'all tokens (de)');
  await page.goto('/admin/service-accounts');
  await expect(page.getByRole('row', { name: /backup-bot/ })).toBeVisible();
  await a11y.check(page, 'service accounts (de)');
  await button(page, 'Tokens von backup-bot').click();
  await expect(button(page, 'Token erstellen')).toBeVisible();
  await a11y.check(page, 'tokens of an account (de)');
  await button(page, 'Alle Tokens widerrufen').click();
  await expect(step(page, 'Alle Tokens von backup-bot widerrufen?')).toBeVisible();
  await a11y.check(page, 'all tokens of an account, question (de)');
  await button(page, 'Abbrechen').click();
  await button(page, 'Ändern: nightly').click();
  await expect(step(page, 'nightly von backup-bot ändern')).toBeVisible();
  await a11y.check(page, 'token, change (de)');
});
