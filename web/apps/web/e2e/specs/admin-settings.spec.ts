import type { Locator, Page } from '@playwright/test';
import {
  ALICE,
  CLIENT_SECRET,
  OIDC,
  problem,
  SMTP,
  SMTP_PASSWORD,
} from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The settings of the admin area (#39, SPEC 10.2) against the mocked API, which checks the version every
// write is based on and asks for a step-up where the server does (ADR 0026).

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator =>
  page.locator('main .k-status-message[role="status"]:not(form *)');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator => page.getByRole('heading', { level: 2, name });
const title = (page: Page, name: string): Locator => page.getByRole('heading', { level: 1, name });

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

test.beforeEach(({ api }) => {
  api.signedIn = true;
  api.role = 'admin';
});

test('the sign-up mode page can be used with the keyboard alone', async ({ page }) => {
  await page.goto('/admin/sign-up');
  await expect(button(page, 'Save')).toBeVisible();
  await expectKeyboardOnly(page, 'sign-up mode');
});

test('from the account to the sign-up mode, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  await page.goto('/account');
  await page.getByRole('link', { name: 'Admin area' }).focus();
  await page.keyboard.press('Enter');
  await expect(title(page, 'Admin area')).toBeFocused();
  await expect(page.getByRole('link', { name: 'Reserved names' })).toBeVisible();
  await a11y.check(page, 'admin area');
  await attachScreenshot(page, testInfo, 'admin-area');
  await page.goto('/admin');
  await expect(page.getByRole('link', { name: 'Registration' })).toBeVisible();
  await expectKeyboardOnly(page, 'admin area');

  await page.getByRole('link', { name: 'Registration' }).focus();
  await page.keyboard.press('Enter');
  await expect(title(page, 'Registration')).toBeFocused();
  await expect(page.getByText('Never changed: the default applies.')).toBeVisible();
  await a11y.check(page, 'sign-up mode');
  await page.goto('/admin/sign-up');
  await expect(button(page, 'Save')).toBeVisible();

  const invited = page.getByRole('radio', { name: /^Only people with an invitation/ });
  await expect(invited).toBeChecked();
  await invited.focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('radio', { name: /^Everybody/ })).toBeChecked();
  // A dry run needs the step-up as well.
  await hit(page, 'Preview');
  const password = page.getByLabel('Current password', { exact: true });
  await expect(password).toBeFocused();
  await a11y.check(page, 'sign-up mode, password');
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saving would change 1 setting. Nothing is saved yet.');
  await expect(page.getByRole('table', { name: 'What would change' })).toContainText('Everybody');
  await a11y.check(page, 'sign-up mode, preview');
  await attachScreenshot(page, testInfo, 'admin-preview');
  expect(api.signup).toBeUndefined();

  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  await expect(button(page, 'Save')).toBeFocused();
  expect(api.signup).toBe('open');
  await a11y.check(page, 'sign-up mode, saved');

  await hit(page, 'Reset to the default');
  await expect(step(page, 'Reset this setting?')).toBeFocused();
  await a11y.check(page, 'sign-up mode, asking for the reset');
  await hit(page, 'Cancel');
  await expect(step(page, 'Setting')).toBeFocused();
  await hit(page, 'Reset to the default');
  await hit(page, 'Reset');
  await expect(status(page)).toHaveText('The default applies again.');
  await expect(invited).toBeChecked();
  expect(api.signup).toBeUndefined();
  expect(api.unknown).toEqual([]);
});

test('the limits for sites', async ({ page, api, a11y }) => {
  await page.goto('/admin/quotas');
  const sites = page.getByRole('textbox', { name: 'Sites per account' });
  await expect(sites).toHaveValue('100');
  await a11y.check(page, 'quotas');
  await sites.fill('0');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter a whole number from 1 to 100,000.')).toBeVisible();
  await expect(sites).toBeFocused();
  await a11y.check(page, 'quotas, wrong number');
  await sites.fill('5');
  const storage = page.getByRole('textbox', { name: 'Storage per account in megabytes' });
  await storage.fill('100000001');
  await page.getByRole('textbox', { name: 'Files per site' }).fill('20');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter a whole number from 1 to 100,000,000.')).toBeVisible();
  await expect(storage).toBeFocused();
  await storage.fill('100000000');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved.');
  await a11y.check(page, 'quotas, saved');
  expect(api.setting('quotas')).toEqual({
    sites_per_account: 5,
    storage_megabytes: 100_000_000,
    site_megabytes: 200,
    site_files: 20,
    site_folders: 5000,
  });
  expect(api.unknown).toEqual([]);
  await page.reload();
  await expect(sites).toHaveValue('5');
  await expectKeyboardOnly(page, 'quotas');
});

test('how long sites stay, with the keyboard alone', async ({ page, api, a11y }) => {
  await page.goto('/admin/lifetimes');
  const first = page.getByRole('combobox', { name: 'Suggested time' });
  await expect(first).toHaveValue('30d');
  await a11y.check(page, 'lifetimes');
  await first.focus();
  await page.keyboard.press('End');
  await expect(first).toHaveValue('permanent');
  const latest = page.getByRole('textbox', { name: 'Latest end in days' });
  await latest.fill('29');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter a whole number from 30 to 3,650.')).toBeVisible();
  await expect(latest).toBeFocused();
  await a11y.check(page, 'lifetimes, wrong number');
  await latest.fill('30');
  await page.getByRole('textbox', { name: /^Days until a site/ }).fill('90');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved.');
  await a11y.check(page, 'lifetimes, saved');
  expect(api.setting('lifetimes')).toEqual({
    default_lifetime: 'permanent',
    max_days: 30,
    grace_days: 90,
  });
  expect(api.unknown).toEqual([]);
  await page.reload();
  await expect(first).toHaveValue('permanent');
  await expectKeyboardOnly(page, 'lifetimes');
});

test('the settings of texts, with the keyboard alone', async ({ page, api, a11y }) => {
  await page.goto('/admin/texts');
  const files = page.getByRole('textbox', { name: 'Files per text' });
  await expect(files).toHaveValue('50');
  const pictures = page.getByRole('switch', { name: 'Pictures from other servers' });
  await expect(pictures).toBeChecked();
  await expect(page.getByText(/that server learns the network address of everybody/)).toBeVisible();
  await expect(page.getByText(/the server needs more memory/)).toBeVisible();
  await a11y.check(page, 'texts');
  await pictures.focus();
  await page.keyboard.press('Space');
  await expect(pictures).not.toBeChecked();
  await files.fill('201');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter a whole number from 1 to 200.')).toBeVisible();
  await expect(files).toBeFocused();
  await a11y.check(page, 'texts, wrong number');
  await files.fill('5');
  await page.getByRole('textbox', { name: 'Size of all files of a text in kilobytes' }).fill('20');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved.');
  await a11y.check(page, 'texts, saved');
  expect(api.setting('texts')).toEqual({
    max_files: 5,
    file_kilobytes: 1000,
    text_kilobytes: 20,
    pictures: false,
  });
  expect(api.unknown).toEqual([]);
  await page.reload();
  await expect(files).toHaveValue('5');
  await expect(pictures).not.toBeChecked();
  await expectKeyboardOnly(page, 'texts');
});

test('the settings of sites without an account, with the keyboard alone', async ({
  page,
  api,
  a11y,
}) => {
  await page.goto('/admin/anonymous-sites');
  const days = page.getByRole('textbox', { name: 'Longest time in days' });
  const all = page.getByRole('textbox', { name: 'Sites of all together' });
  await expect(days).toHaveValue('30');
  await expect(all).toHaveValue('100');
  await a11y.check(page, 'sites without an account');
  await days.focus();
  await days.fill('366');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter a whole number from 1 to 365.')).toBeVisible();
  await expect(days).toBeFocused();
  await a11y.check(page, 'sites without an account, wrong number');
  await days.fill('7');
  await all.fill('20');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved.');
  await a11y.check(page, 'sites without an account, saved');
  expect(api.setting('anonymous-sites')).toEqual({
    max_days: 7,
    site_megabytes: 10,
    site_files: 100,
    site_folders: 100,
    sites: 20,
    storage_megabytes: 1000,
  });
  expect(api.unknown).toEqual([]);
  await page.reload();
  await expect(days).toHaveValue('7');
  await expectKeyboardOnly(page, 'sites without an account');
});

test('the limits of the blocklist, with the keyboard alone', async ({ page, api, a11y }) => {
  await page.goto('/admin/blocklist');
  const texts = page.getByRole('textbox', { name: 'Texts' });
  await expect(texts).toHaveValue('50');
  await a11y.check(page, 'limits of the blocklist');
  await texts.focus();
  await texts.fill('201');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter a whole number from 1 to 200.')).toBeVisible();
  await expect(texts).toBeFocused();
  await a11y.check(page, 'limits of the blocklist, wrong number');
  await texts.fill('200');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved.');
  expect(api.setting('blocklist')).toEqual({ hashes: 10_000, paths: 100, texts: 200 });
  expect(api.unknown).toEqual([]);
  await page.reload();
  await expect(texts).toHaveValue('200');
  await expectKeyboardOnly(page, 'limits of the blocklist');
});

test('the settings of archives, with the keyboard alone', async ({ page, api, a11y }) => {
  await page.goto('/admin/archives');
  const ratio = page.getByRole('textbox', { name: 'Largest content' });
  const all = page.getByRole('textbox', { name: 'Archives at once', exact: true });
  const own = page.getByRole('textbox', { name: 'Archives at once per account' });
  await expect(ratio).toHaveValue('100');
  await expect(all).toHaveValue('8');
  await a11y.check(page, 'archives');
  await ratio.focus();
  await ratio.fill('50');
  await page.keyboard.press('Tab');
  await expect(all).toBeFocused();
  await all.fill('2');
  await page.keyboard.press('Tab');
  await own.fill('3');
  await page.keyboard.press('Enter');
  await expect(page.getByText(/no more than for all accounts together\.$/)).toHaveCount(1);
  await expect(own).toBeFocused();
  await a11y.check(page, 'archives, more for one account than for all');
  await own.fill('2');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved.');
  await a11y.check(page, 'archives, saved');
  expect(api.setting('archives')).toEqual({ ratio: 50, at_once: 2, at_once_per_account: 2 });
  expect(api.unknown).toEqual([]);
  await page.reload();
  await expect(ratio).toHaveValue('50');
  await expectKeyboardOnly(page, 'archives');
});

test('a change of somebody else is never overwritten', async ({ page, api, a11y }, testInfo) => {
  api.write('tokens', { admin_max_days: 30 });
  await page.goto('/admin/token-limits');
  const days = page.getByRole('textbox', { name: 'Longest life in days' });
  await expect(days).toHaveValue('30');
  await days.fill('0');
  await page.keyboard.press('Enter');
  await expect(page.getByText('Enter a whole number from 1 to 365.')).toBeVisible();
  await expect(days).toBeFocused();
  await a11y.check(page, 'token limits, wrong number');

  await days.fill('50');
  api.write('tokens', { admin_max_days: 7 });
  await page.keyboard.press('Enter');
  await expect(step(page, 'This setting was changed in the meantime')).toBeFocused();
  const table = page.getByRole('table', { name: 'Both versions' });
  await expect(table).toContainText('7 days');
  await expect(table).toContainText('50 days');
  await a11y.check(page, 'token limits, conflict');
  await attachScreenshot(page, testInfo, 'admin-conflict');
  expect(api.setting('tokens')).toEqual({ admin_max_days: 7 });
  await hit(page, 'Go on with mine');
  await expect(alert(page)).toContainText('Nothing is saved yet.');
  await a11y.check(page, 'token limits, going on');
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  expect(api.setting('tokens')).toEqual({ admin_max_days: 50 });

  await days.fill('60');
  api.write('tokens', { admin_max_days: 8 });
  await hit(page, 'Save');
  await hit(page, 'Take the version of the server');
  await expect(days).toHaveValue('8');
  expect(api.setting('tokens')).toEqual({ admin_max_days: 8 });

  await days.fill('9');
  api.plan('PUT /settings/tokens', 'lost');
  await hit(page, 'Save');
  await expect(alert(page)).toContainText('not certain that the change was saved');
  await a11y.check(page, 'token limits, no answer');
  await hit(page, 'Check now');
  await expect(alert(page)).toContainText('The change did not reach the server.');
  expect(api.unknown).toEqual([]);
});

test('reserved names and the season', async ({ page, api, a11y }) => {
  await page.goto('/admin/reserved-names');
  const names = page.getByRole('textbox', { name: 'Reserved names' });
  await names.fill('Shop\nx');
  await hit(page, 'Save');
  await expect(page.getByText('Not possible: name number 2.')).toBeVisible();
  await expect(names).toBeFocused();
  await a11y.check(page, 'reserved names, a wrong one');
  await names.fill('Shop\nblog');
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  await expect(names).toHaveValue('shop\nblog');
  expect(api.setting('reserved-names')).toEqual({ names: ['shop', 'blog'] });

  await page.goto('/admin/season');
  const season = page.getByRole('combobox', { name: 'Decoration' });
  await expect(season).toHaveValue('off');
  await a11y.check(page, 'season');
  await season.selectOption({ label: 'Pride' });
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  expect(api.setting('appearance')).toEqual({ season: 'pride' });
  expect(api.unknown).toEqual([]);
});

test('a setting that is managed as code: a hint, and no lock', async ({ page, api, a11y }) => {
  api.write('reserved-names', { names: ['shop'] });
  api.managed.add('reserved-names');
  await page.goto('/admin/reserved-names');
  await expect(page.getByText('This setting is managed as code.')).toBeVisible();
  await a11y.check(page, 'reserved names, managed');
  await page.getByRole('textbox', { name: 'Reserved names' }).fill('shop\nblog');
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  await expect(page.getByText('This setting is managed as code.')).toBeVisible();
  await hit(page, 'Reset to the default');
  await expect(page.getByText('It also loses the mark')).toBeVisible();
  await a11y.check(page, 'reserved names, managed, question');
  await hit(page, 'Reset');
  await expect(status(page)).toHaveText(
    'The default applies again. It is no longer managed as code.',
  );
  await expect(page.getByText('This setting is managed as code.')).toHaveCount(0);
  expect(api.unknown).toEqual([]);
});

test('the mail server with a password, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  await page.goto('/admin/mail');
  await expect(button(page, 'Save')).toBeVisible();
  await expect(page.getByRole('radio', { name: /^Enter a password/ })).toBeEnabled();
  await a11y.check(page, 'mail server, none yet');
  await expectKeyboardOnly(page, 'mail server');
  await hit(page, 'Save');
  await expect(page.getByRole('textbox', { name: 'Host' })).toBeFocused();
  await expect(page.getByText('Enter an e-mail address.')).toBeVisible();
  await a11y.check(page, 'mail server, missing fields');
  await page.keyboard.type(SMTP.host);
  await page.getByRole('radio', { name: /^No sign-in/ }).focus();
  await page.keyboard.press('ArrowDown');
  await page.getByRole('textbox', { name: 'User name' }).focus();
  await page.keyboard.type(SMTP.username);
  await page.keyboard.press('Tab');
  await expect(page.getByLabel('New password')).toBeFocused();
  await page.keyboard.type(SMTP_PASSWORD);
  await page.keyboard.press('Tab');
  await page.keyboard.type(SMTP.from);
  await a11y.check(page, 'mail server, filled in');
  await hit(page, 'Save');
  // Asked for once the server has answered; the field has the focus from its first frame.
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved.');
  await expect(page.getByRole('radio', { name: /^Keep the stored password/ })).toBeChecked();
  expect(api.setting('smtp')).toEqual(SMTP);
  await a11y.check(page, 'mail server, saved');
  await attachScreenshot(page, testInfo, 'admin-mail');

  // The password belongs to the server and the encryption it was entered for: each change asks for it again.
  const again = page.getByText('The stored password belongs to the host, port and encryption');
  const encryption = page.getByRole('combobox', { name: 'Encryption' });
  await encryption.selectOption('tls');
  await hit(page, 'Save');
  await expect(again).toBeVisible();
  await expect(page.getByRole('radio', { name: /^Keep the stored password/ })).toBeFocused();
  expect(api.setting('smtp')).toEqual(SMTP);
  await encryption.selectOption('starttls');
  await page.getByRole('textbox', { name: 'Host' }).fill('mail.example.org');
  await hit(page, 'Save');
  await expect(again).toBeVisible();
  await expect(page.getByRole('radio', { name: /^Keep the stored password/ })).toBeFocused();
  await a11y.check(page, 'mail server, password again');
  await page.getByRole('radio', { name: /^From a variable/ }).check();
  await page.getByRole('textbox', { name: 'Name of the variable' }).fill('STUFFCLOUD_SECRET_SMTP');
  await expect(page.getByText(/^It begins with .* This password is sent to /)).toBeVisible();
  await a11y.check(page, 'mail server, variable');
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  expect(api.setting('smtp')).toMatchObject({ password: { ref: 'STUFFCLOUD_SECRET_SMTP' } });
  expect(api.unknown).toEqual([]);
});

test('single sign-on with a secret and roles, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  await page.goto('/admin/single-sign-on');
  await expect(button(page, 'Save')).toBeVisible();
  await expect(page.getByRole('radio', { name: /^Enter a secret/ })).toBeEnabled();
  await expect(page.getByText('/login/oidc')).toBeVisible();
  await a11y.check(page, 'single sign-on, none yet');
  await expectKeyboardOnly(page, 'single sign-on');
  await hit(page, 'Save');
  await expect(page.getByRole('textbox', { name: 'Text of the button' })).toBeFocused();
  await a11y.check(page, 'single sign-on, missing fields');
  await page.keyboard.type(OIDC.name);
  await page.keyboard.press('Tab');
  await page.keyboard.type(OIDC.issuer);
  await page.keyboard.press('Tab');
  await page.keyboard.type(OIDC.client_id);
  await page.getByLabel('New secret').focus();
  await page.keyboard.type(CLIENT_SECRET);
  await page.getByRole('radio', { name: /^Only accounts that are linked/ }).focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Tab');
  await expect(page.getByRole('textbox', { name: 'Claim with the groups' })).toBeFocused();
  await page.keyboard.type(OIDC.groups_claim);
  await page.keyboard.press('Tab');
  await expect(page.getByRole('textbox', { name: 'Groups of the admins' })).toBeFocused();
  await page.keyboard.type(OIDC.roles[0].group);
  await a11y.check(page, 'single sign-on, filled in');
  await hit(page, 'Save');
  await expect(page.getByLabel('Current password', { exact: true })).toBeFocused();
  await page.keyboard.type(ALICE.password);
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved.');
  await expect(page.getByRole('radio', { name: /^Keep the stored secret/ })).toBeChecked();
  expect(api.setting('oidc')).toEqual(OIDC);
  await a11y.check(page, 'single sign-on, saved');
  await attachScreenshot(page, testInfo, 'admin-single-sign-on');

  // The secret belongs to the issuer it was entered for.
  await page.getByRole('textbox', { name: 'Issuer' }).fill('https://id.example.org/');
  await hit(page, 'Save');
  await expect(page.getByText('The stored secret belongs to the issuer')).toBeVisible();
  await expect(page.getByRole('radio', { name: /^Keep the stored secret/ })).toBeFocused();
  await a11y.check(page, 'single sign-on, secret again');
  await page.setViewportSize({ width: 320, height: 640 });
  await expectNoHorizontalScroll(page);
  expect(api.unknown).toEqual([]);
});

test('single sign-on: who loses the way in, and roles without an admin', async ({
  page,
  api,
  a11y,
}) => {
  api.write('oidc', { ...OIDC, client_secret: null });
  api.fresh = true;
  api.lostLogins = { accounts: 12, without_other_login: 3 };
  await page.goto('/admin/single-sign-on');
  await page.getByRole('textbox', { name: 'Groups of the admins' }).fill('');
  await page.getByRole('textbox', { name: 'Groups of the users' }).fill('everybody');
  await expect(page.getByText('No group gives the role of an admin.')).toBeVisible();
  await page.getByRole('textbox', { name: 'Issuer' }).fill('https://id.example.org/');
  await hit(page, 'Preview');
  await expect(status(page)).toContainText('12 accounts are linked with the issuer until now');
  await expect(status(page)).toContainText('3 of them have neither a password nor a passkey');
  await a11y.check(page, 'single sign-on, lost logins in the preview');
  // Asked before it is saved, with the keyboard alone (#493).
  await hit(page, 'Save');
  await expect(page.getByRole('heading', { name: 'Save another issuer?' })).toBeFocused();
  await expect(page.getByText('12 accounts are linked with')).toBeVisible();
  await a11y.check(page, 'single sign-on, question before another issuer');
  await page.keyboard.press('Tab');
  await expect(button(page, 'Save')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(button(page, 'Cancel')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Setting', exact: true })).toBeFocused();
  await expect(page.getByRole('textbox', { name: 'Issuer' })).toHaveValue(
    'https://id.example.org/',
  );
  expect(api.setting('oidc')).toMatchObject({ issuer: OIDC.issuer });
  await hit(page, 'Reset to the default');
  await expect(page.getByRole('heading', { name: 'Reset this setting?' })).toBeFocused();
  await expect(page.getByText('12 accounts are linked with')).toBeVisible();
  await a11y.check(page, 'single sign-on, question before the reset');
  await page.keyboard.press('Tab');
  await expect(button(page, 'Reset')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(status(page)).toContainText('The default applies again. 12 accounts');
  expect(api.setting('oidc')).toBeUndefined();
  expect(api.unknown).toEqual([]);
});

test('stored secrets: a new key, an old one that is gone, none at all', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.write('smtp', SMTP);
  api.keys = ['2027-01', '2026-12'];
  await page.goto('/admin/secrets');
  await expect(page.getByText('1 secret is still encrypted with an older key.')).toBeVisible();
  await a11y.check(page, 'stored secrets, an older key');
  await attachScreenshot(page, testInfo, 'admin-secrets');
  await expectKeyboardOnly(page, 'stored secrets');
  await hit(page, 'Encrypt with the active key');
  await expect(step(page, 'Encrypt 1 secret again?')).toBeFocused();
  await a11y.check(page, 'stored secrets, question');
  expect(api.smtpKey).toBe('2026-12');
  await hit(page, 'Encrypt with the active key');
  await expect(status(page)).toHaveText('1 secret is encrypted with the active key now.');
  await expect(step(page, 'Secrets can be stored')).toBeFocused();
  expect(api.smtpKey).toBe('2027-01');
  await a11y.check(page, 'stored secrets, encrypted again');

  api.keys = [];
  await page.reload();
  await expect(step(page, 'Secrets cannot be stored')).toBeVisible();
  await expect(page.getByText('Password of the mail server: ')).toBeVisible();
  await a11y.check(page, 'stored secrets, no key');
  await page.goto('/admin/mail');
  await expect(page.getByRole('radio', { name: /^Enter a password/ })).toBeDisabled();
  await expect(page.getByText('so no mail is sent.')).toBeVisible();
  await a11y.check(page, 'mail server, no key');
  expect(api.unknown).toEqual([]);
});

test('a mail server that somebody changed: check it before the password', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.fresh = true;
  api.write('smtp', { ...SMTP, host: 'mail.attacker.test' });
  api.smtpMoved = true;
  await page.goto('/admin/secrets');
  const check = page.getByText('First check where it would be sent: host, port and encryption');
  await expect(check).toBeVisible();
  await a11y.check(page, 'stored secrets, a changed server');
  await page.goto('/admin/mail');
  await expect(check).toBeVisible();
  await page.getByRole('radio', { name: /^Enter a password/ }).check();
  const typed = page.getByLabel('New password');
  await expect(typed).toHaveAccessibleDescription(
    /^This password is sent to mail\.attacker\.test, port 587, encryption: STARTTLS\./,
  );
  await a11y.check(page, 'mail server, a changed server');
  await attachScreenshot(page, testInfo, 'admin-mail-changed');
  // The right server first, then the password: it names the one that gets it.
  await page.getByRole('textbox', { name: 'Host' }).fill(SMTP.host);
  await expect(typed).toHaveAccessibleDescription(/^This password is sent to smtp\.example\.com,/);
  await typed.fill(SMTP_PASSWORD);
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('Saved.');
  await expect(check).toHaveCount(0);
  expect(api.setting('smtp')).toEqual(SMTP);
  expect(api.unknown).toEqual([]);
});

test('who is no admin gets an explanation', async ({ page, api, a11y }) => {
  api.role = 'user';
  await page.goto('/account');
  await expect(page.getByRole('link', { name: 'Change password' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Admin area' })).toHaveCount(0);
  await page.goto('/admin/sign-up');
  await expect(page.getByText('Only an admin of this server can use this area.')).toBeVisible();
  await expect(button(page, 'Save')).toHaveCount(0);
  await a11y.check(page, 'admin area, another role');
  // The role was taken away while the page was open: the server says so.
  api.role = 'admin';
  await page.goto('/admin/token-limits');
  await expect(button(page, 'Save')).toBeVisible();
  api.role = 'user';
  await hit(page, 'Save');
  await expect(page.getByText('Only an admin of this server can use this area.')).toBeVisible();

  api.role = 'admin';
  await page.goto('/admin/nothing');
  await expect(title(page, 'There is no such admin page')).toBeVisible();
  await a11y.check(page, 'admin area, unknown page');

  await page.goto('/admin/token-limits');
  await expect(button(page, 'Save')).toBeVisible();
  api.plan('PUT /settings/tokens', problem(401, 'unauthenticated'));
  api.signedIn = false;
  await hit(page, 'Save');
  await expect(page).toHaveURL('/login?next=%2Fadmin%2Ftoken-limits');
});

test('fits in 320 pixels and moves nothing with reduced motion', async ({ page, api, a11y }) => {
  api.fresh = true;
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
  await page.goto('/admin');
  await expect(page.getByRole('link', { name: 'Registration' })).toBeVisible();
  await still('admin area');
  api.write('smtp', SMTP);
  api.keys = ['2027-01', '2026-12'];
  await page.goto('/admin/mail');
  await expect(button(page, 'Save')).toBeVisible();
  await still('mail server');
  await page.goto('/admin/secrets');
  await expect(page.getByRole('table')).toBeVisible();
  await still('stored secrets');
  await page.goto('/admin/sign-up');
  await page.getByRole('radio', { name: /^Everybody/ }).check();
  await button(page, 'Preview').click();
  await expect(page.getByRole('table')).toBeVisible();
  await still('sign-up mode, preview');
  api.signup = 'oidc-only';
  await button(page, 'Save').click();
  await expect(step(page, 'This setting was changed in the meantime')).toBeVisible();
  await still('sign-up mode, conflict');
});

test('in German', async ({ page, api, a11y }) => {
  api.fresh = true;
  await page.goto('/admin/season');
  await expect(button(page, 'Save')).toBeVisible();
  await button(page, 'Deutsch').click();
  await expect(title(page, 'Saison-Dekoration')).toBeVisible();
  await page.getByRole('combobox', { name: 'Dekoration' }).selectOption({ label: 'Herbst' });
  await button(page, 'Vorschau').click();
  await expect(page.getByRole('table', { name: 'Was sich ändern würde' })).toContainText('Herbst');
  await a11y.check(page, 'season, preview (de)');
  await page.goto('/admin/sign-up');
  await expect(page.getByRole('radio', { name: /^Alle/ })).toBeVisible();
  await a11y.check(page, 'sign-up mode (de)');
  await page.goto('/admin/mail');
  await expect(page.getByRole('radio', { name: /^Keine Anmeldung/ })).toBeVisible();
  await a11y.check(page, 'mail server (de)');
  await page.goto('/admin/secrets');
  await expect(step(page, 'Geheimnisse können gespeichert werden')).toBeVisible();
  await a11y.check(page, 'stored secrets (de)');
});
