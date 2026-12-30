import type { Locator, Page } from '@playwright/test';
import { ALICE, type MockPerson } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The accounts of people in the admin area (#39, ADR 0033, ADR 0037) against the mocked API, which has the
// rule of the last admin and of the own account, and asks for a step-up before every change.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });
const row = (page: Page, login: string): Locator =>
  page.getByRole('row').filter({ has: page.getByRole('rowheader', { name: login, exact: true }) });

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

/** Types the password of the step-up with the keyboard. */
async function confirm(page: Page, label = 'Current password'): Promise<void> {
  await expect(page.getByLabel(label, { exact: true })).toBeFocused();
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');
}

const person = (login: string, more: Partial<MockPerson> = {}): MockPerson => ({
  login,
  email: `${login}@example.com`,
  role: 'user',
  state: 'active',
  sessions: 0,
  version: 1,
  ...more,
});

test.beforeEach(({ api }) => {
  api.signedIn = true;
  api.role = 'admin';
});

test('a new role, with the keyboard alone', async ({ page, a11y }, testInfo) => {
  await page.goto('/admin/users');
  await expect(row(page, 'bob')).toContainText('bob@example.com');
  await expect(row(page, ALICE.login)).toContainText('Your account. Another admin can change it.');
  await expect(row(page, ALICE.login).getByRole('button')).toHaveText(['Limits']);
  await a11y.check(page, 'people');
  await attachScreenshot(page, testInfo, 'admin-people');
  await expectKeyboardOnly(page, 'people');

  await hit(page, 'Change role of bob');
  await expect(step(page, 'Change role of bob')).toBeFocused();
  await hit(page, 'Continue');
  const role = page.getByRole('combobox', { name: 'New role' });
  await expect(role).toBeFocused();
  await expect(page.getByText('This is the role the account has.')).toBeVisible();
  await a11y.check(page, 'people, same role');
  await role.selectOption('Admin');
  await hit(page, 'Continue');
  await confirm(page);
  await expect(step(page, 'Give bob the role Admin?')).toBeFocused();
  await expect(page.getByText('This ends: 2 sessions.')).toBeVisible();
  await a11y.check(page, 'people, making an admin');
  await hit(page, 'Change role');
  await expect(status(page)).toHaveText('bob has the role Admin now. Ended: 2 sessions.');
  await expect(step(page, 'Accounts')).toBeFocused();
  await expect(row(page, 'bob')).toContainText('Admin');
  await a11y.check(page, 'people, changed');
});

test('a demotion says what stays and what only the operator can do', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.fresh = true;
  api.services.set('backup-bot', { role: 'admin', version: 1 });
  api.tokens = [
    { owner: 'backup-bot', name: 'nightly', scopes: ['sites:read'], expires: null, maker: 'bob' },
  ];
  api.people = [person(ALICE.login, { role: 'admin' }), person('bob', { role: 'admin' })];
  await page.goto('/admin/users');
  await hit(page, 'Change role of bob');
  await page.getByRole('combobox', { name: 'New role' }).selectOption('User');
  await hit(page, 'Continue');
  await expect(step(page, 'Give bob the role User?')).toBeFocused();
  await expect(page.getByText('stuffcloud-app reset-link bob')).toBeVisible();
  await expect(page.getByText('even if this person made them: backup-bot.')).toBeVisible();
  await expect(page.getByRole('table', { name: 'These API tokens are revoked' })).toContainText(
    'nightly',
  );
  await a11y.check(page, 'people, demotion');
  await attachScreenshot(page, testInfo, 'admin-people-demotion');
  await expectNoHorizontalScroll(page);
  await hit(page, 'Change role');
  await expect(row(page, 'bob')).toContainText('User, was an admin');
  await page.goto('/admin/service-accounts');
  await expect(page.getByRole('row', { name: /backup-bot/ })).toBeVisible();
  expect(api.unknown).toEqual([]);
});

test('disabling and enabling, with the keyboard alone', async ({ page, api, a11y }) => {
  await page.goto('/admin/users');
  await hit(page, 'Disable bob');
  await a11y.check(page, 'people, password');
  await confirm(page);
  await expect(step(page, 'Disable bob?')).toBeFocused();
  await a11y.check(page, 'people, disabling');
  await hit(page, 'Cancel');
  await expect(step(page, 'Accounts')).toBeFocused();
  expect(api.people[1]?.state).toBe('active');
  await hit(page, 'Disable bob');
  await hit(page, 'Disable');
  await expect(status(page)).toHaveText('bob is disabled. Ended: 2 sessions.');
  await expect(row(page, 'bob')).toContainText('Disabled');
  await hit(page, 'Enable bob');
  await expect(step(page, 'Enable bob?')).toBeFocused();
  await hit(page, 'Enable');
  await expect(status(page)).toHaveText('bob is enabled.');
  expect(api.people[1]?.state).toBe('active');
});

test('deleting an account, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  await page.goto('/admin/users');
  await hit(page, 'Delete bob');
  await confirm(page);
  await expect(step(page, 'Delete the account bob for good?')).toBeFocused();
  await expect(page.getByText('disable it instead: that can be undone')).toBeVisible();
  await expect(page.getByRole('listitem').filter({ hasText: '2 sessions' })).toBeVisible();
  await a11y.check(page, 'people, deleting');
  await attachScreenshot(page, testInfo, 'admin-people-delete');
  await hit(page, 'Delete the account for good');
  await expect(page.getByLabel('To confirm, enter the login name bob')).toBeFocused();
  await a11y.check(page, 'people, deleting, no name');
  await page.keyboard.type('bob');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('The account bob is deleted.');
  await expect(step(page, 'Accounts')).toBeFocused();
  await expect(row(page, 'bob')).toHaveCount(0);
  await a11y.check(page, 'people, deleted');
  expect(api.unknown).toEqual([]);
});

test('an account with files stays while hosting is switched off', async ({ page, api, a11y }) => {
  api.fresh = true;
  api.filesOf = ['bob'];
  await page.goto('/admin/users');
  await hit(page, 'Delete bob');
  await expect(alert(page)).toContainText('bob was not deleted: files of its sites are still');
  await expect(step(page, 'Accounts')).toBeFocused();
  await expect(row(page, 'bob')).toHaveCount(1);
  await a11y.check(page, 'people, files in the way');
});

test('a refusal, a change of somebody else and a lost answer', async ({ page, api, a11y }) => {
  api.fresh = true;
  // Alice has no password: bob is the only admin who can sign in with one.
  api.people = [
    person(ALICE.login, { role: 'admin', state: 'disabled' }),
    person('bob', { role: 'admin' }),
  ];
  await page.goto('/admin/users');
  await hit(page, 'Disable bob');
  await expect(alert(page)).toContainText('Not possible: bob is the last admin');
  await expect(step(page, 'Accounts')).toBeFocused();
  await a11y.check(page, 'people, refused');

  api.people = [person('bob')];
  await page.reload();
  await expect(row(page, 'bob')).toBeVisible();
  api.people = [person('bob', { role: 'moderator', version: 2 })];
  await hit(page, 'Disable bob');
  await expect(alert(page)).toContainText('changed in the meantime');
  await expect(row(page, 'bob')).toContainText('Moderator');

  await hit(page, 'Disable bob');
  await expect(step(page, 'Disable bob?')).toBeFocused();
  api.plan('PUT /admin/users/bob', 'lost');
  await hit(page, 'Disable');
  await expect(alert(page)).toContainText('nothing has changed so far');
  await hit(page, 'Disable bob');
  await hit(page, 'Disable');
  await expect(status(page)).toHaveText('bob is disabled.');
  await expect(alert(page)).toHaveText('');
});

test('finding accounts and turning pages, with the keyboard alone', async ({ page, api, a11y }) => {
  api.peoplePerPage = 2;
  api.people = [
    ...api.people,
    person('carol', { role: 'moderator' }),
    person('dave', { state: 'disabled' }),
    person('erin'),
  ];
  await page.goto('/admin/users');
  await expect(button(page, 'Previous page')).toBeDisabled();
  await hit(page, 'Next page');
  await expect(step(page, 'Accounts, page 2')).toBeFocused();
  await expect(row(page, 'carol')).toBeVisible();
  await a11y.check(page, 'people, page 2');
  await hit(page, 'Next page');
  await expect(row(page, 'erin')).toBeVisible();
  await expect(button(page, 'Next page')).toBeDisabled();
  await hit(page, 'Previous page');
  await expect(row(page, 'dave')).toBeVisible();

  await hit(page, 'Find accounts');
  const search = page.getByRole('searchbox', { name: 'Login name or e-mail address contains' });
  await search.focus();
  await page.keyboard.type('example.com');
  await page.getByRole('combobox', { name: 'State' }).selectOption('Disabled');
  await search.press('Enter');
  await expect(status(page)).toHaveText('1 account on this page.');
  await expect(step(page, 'Accounts')).toBeVisible();
  await expect(row(page, 'dave')).toBeVisible();
  await button(page, 'Find accounts Filtered by Text: example.com, State: Disabled').press('Enter');
  await a11y.check(page, 'people, the filters');
  await search.fill('nobody');
  await search.press('Enter');
  await expect(page.getByText('No account matches.')).toBeVisible();
  await a11y.check(page, 'people, none');
});

test('in German on a narrow screen', async ({ page, api, a11y }, testInfo) => {
  api.people = [
    ...api.people,
    person('a-very-long-login-name.of-32-chr', { former: true, role: 'moderator' }),
  ];
  await page.addInitScript(() => {
    localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/admin/users');
  await expect(row(page, 'a-very-long-login-name.of-32-chr')).toContainText('Moderator, war Admin');
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'people, German, 320 px');
  await attachScreenshot(page, testInfo, 'admin-people-de-320');
  await hit(page, 'Sperren: a-very-long-login-name.of-32-chr');
  await confirm(page, 'Aktuelles Passwort');
  await expect(step(page, 'a-very-long-login-name.of-32-chr sperren?')).toBeFocused();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'people, German question, 320 px');
});

test('the limits of one account, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.limitsUsed.set('bob', { sites: 7, storage_bytes: 1_250_000_000 });
  await page.goto('/admin/users');
  await hit(page, 'Limits of bob');
  await expect(step(page, 'Limits of bob')).toBeFocused();
  await expect(page.getByText('The account uses 7 of 100 sites.')).toBeVisible();
  await expect(page.getByText('Its sites take 1.3 GB of 5 GB.')).toBeVisible();
  await a11y.check(page, 'people, limits');
  await page.keyboard.press('Tab');
  const sites = page.getByLabel('Number of sites');
  await expect(sites).toBeFocused();
  await expect(sites).toHaveValue('');
  await page.keyboard.type('5');
  await page.keyboard.press('Tab');
  const storage = page.getByLabel('Storage in megabytes');
  await expect(storage).toBeFocused();
  await page.keyboard.type('100000001');
  await page.keyboard.press('Enter');
  await expect(storage).toBeFocused();
  await expect(
    page.getByText('Enter a whole number from 0 to 100,000,000, or nothing.'),
  ).toBeVisible();
  await a11y.check(page, 'people, wrong limit');
  await attachScreenshot(page, testInfo, 'admin-people-limits');
  await expectNoHorizontalScroll(page);
  await storage.fill('1000');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('The limits of bob are saved.');
  await expect(step(page, 'Accounts')).toBeFocused();
  expect(api.ownLimits.get('bob')).toEqual({
    sites: 5,
    storage_megabytes: 1000,
    site_megabytes: null,
    site_files: null,
    site_folders: null,
  });
  await hit(page, 'Limits of bob');
  await expect(page.getByText('The account uses 7 of 5 sites.')).toBeVisible();
  await expect(page.getByText('Its sites take 1.3 GB of 1 GB.')).toBeVisible();
  await sites.fill('');
  await storage.fill('');
  await hit(page, 'Save limits');
  await expect(status(page)).toHaveText('The limits of bob are saved.');
  expect(api.ownLimits.has('bob')).toBe(false);
  expect(api.unknown).toEqual([]);
});

test('the limits of a program', async ({ page, api, a11y }) => {
  api.services.set('backup-bot', { role: 'user', version: 1 });
  api.ownLimits.set('backup-bot', { sites: 0 });
  await page.goto('/admin/service-accounts');
  await hit(page, 'Limits of backup-bot');
  await expect(page.getByLabel('Number of sites')).toHaveValue('0');
  await a11y.check(page, 'service accounts, limits');
  await hit(page, 'Cancel');
  await expect(button(page, 'Limits of backup-bot')).toBeVisible();
});

test('signs a person out everywhere without disabling the account, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.tokens = [
    { owner: 'bob', name: 'nightly', scopes: ['sites:read'], expires: null, maker: 'bob' },
  ];
  await page.goto('/admin/users');
  await hit(page, 'Sign out bob everywhere');
  await expect(step(page, 'Sign out bob everywhere?')).toBeFocused();
  await expect(page.getByText(/^Every session of this account ends at once\./)).toBeVisible();
  await a11y.check(page, 'people, signing out');
  await attachScreenshot(page, testInfo, 'admin-people-sign-out');
  await expectNoHorizontalScroll(page);
  await page.getByRole('checkbox', { name: /^Also revoke all API tokens/ }).focus();
  await page.keyboard.press('Space');
  await page.getByRole('checkbox', { name: /^Also end the edit links/ }).focus();
  await page.keyboard.press('Space');
  await hit(page, 'Sign out');
  await confirm(page);
  await expect(status(page)).toHaveText(
    'bob is signed out: 2 sessions have ended. 1 API token is revoked. 1 edit link has ended.',
  );
  await expect(step(page, 'Accounts')).toBeFocused();
  await expect(row(page, 'bob')).toContainText('Active');
  await a11y.check(page, 'people, signed out');
  expect(api.tokens).toEqual([]);
  expect(api.unknown).toEqual([]);
});

test('more time for a second factor, with the keyboard alone', async ({ page, api, a11y }) => {
  api.people = [
    person(ALICE.login, { role: 'admin' }),
    person('bob', { factorUntil: '2026-12-20T12:00:00Z', factorOverdue: true }),
    person('carol', { factorUntil: '2099-01-21T12:00:00Z' }),
  ];
  await page.goto('/admin/users');
  await expect(row(page, 'bob')).toContainText('Missing, account locked');
  await expect(row(page, 'carol')).toContainText('Missing, time until');
  await a11y.check(page, 'people, locked for a second factor');
  await hit(page, 'Give more time to bob for the second factor');
  await expect(step(page, 'Give bob the whole time again?')).toBeFocused();
  await a11y.check(page, 'people, question of more time');
  await hit(page, 'Give more time');
  await confirm(page);
  await expect(status(page)).toHaveText('bob has the whole time again to set up a second factor.');
  await expect(row(page, 'bob')).toContainText('Missing, time until');
  await a11y.check(page, 'people, more time given');
  expect(api.unknown).toEqual([]);
});

test('an account that signs in through the provider only, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.people = [
    person(ALICE.login, { role: 'admin' }),
    person('bob', { sessions: 2 }),
    person('carol', { providerUntil: '2026-12-20T12:00:00Z' }),
  ];
  api.tokens = [
    { owner: 'bob', name: 'nightly', scopes: ['sites:read'], expires: null, maker: 'bob' },
  ];
  await page.goto('/admin/users');
  await expect(row(page, 'bob')).toContainText('Every way');
  await expect(row(page, 'carol')).toContainText('Provider only, new sign-in there needed');
  await hit(page, 'Let bob sign in through the provider only');
  await confirm(page);
  await expect(step(page, 'Let bob sign in through the provider only?')).toBeFocused();
  await expect(page.getByText('This is removed: the password and 2 passkeys.')).toBeVisible();
  await expect(page.getByText('This ends: 2 sessions.')).toBeVisible();
  await expect(page.getByText('no longer asks a second factor of this account')).toBeVisible();
  await a11y.check(page, 'people, question of the provider only');
  await attachScreenshot(page, testInfo, 'admin-people-provider-only');
  await hit(page, 'Provider only');
  await expect(status(page)).toHaveText('bob can sign in through the provider only.');
  await expect(row(page, 'bob')).toContainText('Provider only, access until');
  await a11y.check(page, 'people, provider only');

  await hit(page, 'Allow other ways to sign in for bob');
  await expect(step(page, 'Let bob sign in in other ways again?')).toBeFocused();
  await expect(page.getByRole('table', { name: 'These API tokens are revoked' })).toContainText(
    'nightly',
  );
  await a11y.check(page, 'people, question of other ways');
  await hit(page, 'Allow other ways');
  await expect(status(page)).toHaveText('bob can set up other ways to sign in again.');
  await expect(row(page, 'bob')).toContainText('Every way');
  expect(api.unknown).toEqual([]);
});

test('an account that cannot be left to the provider', async ({ page, api, a11y }) => {
  api.fresh = true;
  api.people = [person(ALICE.login, { role: 'admin' }), person('carol')];
  await page.goto('/admin/users');
  await hit(page, 'Let carol sign in through the provider only');
  await expect(alert(page)).toContainText('carol is not linked with the sign-in provider');
  await expect(step(page, 'Accounts')).toBeFocused();
  await a11y.check(page, 'people, not linked');
});

test('for how long an account of the provider can be used, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.fresh = true;
  await page.goto('/admin/provider-only');
  const days = page.getByRole('textbox', { name: 'Days after a sign-in at the provider' });
  await expect(days).toHaveValue('7');
  await a11y.check(page, 'provider only');
  await attachScreenshot(page, testInfo, 'admin-provider-only');
  await expectKeyboardOnly(page, 'provider only');
  await page.goto('/admin/provider-only');
  await days.fill('91');
  await hit(page, 'Save');
  await expect(page.getByText('Enter a whole number from 1 to 90.')).toBeVisible();
  await expect(days).toBeFocused();
  await a11y.check(page, 'provider only, wrong days');
  await days.fill('14');
  await page.getByRole('checkbox', { name: /^Restrict new accounts/ }).focus();
  await page.keyboard.press('Space');
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  expect(api.setting('provider-only')).toEqual({ access_days: 14, new_accounts: true });
  await a11y.check(page, 'provider only, saved');
  expect(api.unknown).toEqual([]);
});
