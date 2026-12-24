import type { Locator, Page } from '@playwright/test';
import { ZONE } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The zones in the admin area (#46, ADR 0047) against the mocked API, which refuses what the server refuses: a
// taken site base, an unknown login name, another version, and changes that sites are in the way of.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });
const row = (page: Page, domain: string): Locator =>
  page.getByRole('row').filter({ has: page.getByRole('rowheader', { name: domain, exact: true }) });
const field = (page: Page, name: string): Locator =>
  page.getByRole('textbox', { name, exact: true });

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

/** Turns a switch with the keyboard. */
async function flip(page: Page, name: string): Promise<void> {
  await page.getByRole('switch', { name, exact: true }).focus();
  await page.keyboard.press('Space');
}

test.beforeEach(({ api }) => {
  api.signedIn = true;
  api.role = 'admin';
});

test('a new zone, with the keyboard alone', async ({ page, api, a11y }, testInfo) => {
  await page.goto('/admin/zones');
  await expect(page.getByText('There is no zone yet')).toBeVisible();
  await a11y.check(page, 'zones, none');
  await hit(page, 'Add a zone');
  await expect(step(page, 'Add a zone')).toBeFocused();
  await a11y.check(page, 'zones, form');
  await attachScreenshot(page, testInfo, 'admin-zones-form');

  await hit(page, 'Continue');
  await expect(field(page, 'Domain')).toBeFocused();
  await expect(page.getByText('Enter a domain such as example.com:')).toBeVisible();
  await a11y.check(page, 'zones, no domain');
  await page.keyboard.type('example.org');
  await page.getByRole('radio', { name: 'Accounts with one of these roles' }).focus();
  await page.keyboard.press('ArrowDown');
  await field(page, 'Accounts that may host').focus();
  await page.keyboard.type('bob\nzoe');
  await flip(page, 'Public sites');
  await field(page, 'Reserved names').focus();
  await page.keyboard.type('vault');
  await hit(page, 'Continue');
  await expect(field(page, 'Accounts that may host')).toBeFocused();
  await expect(page.getByText('or it is on the list twice: zoe.')).toBeVisible();
  await a11y.check(page, 'zones, unknown account');
  await field(page, 'Accounts that may host').fill('bob');
  await hit(page, 'Continue');

  await expect(step(page, 'Add the zone example.org?')).toBeFocused();
  await expect(page.getByText('Sites will be at name.example.org.')).toBeVisible();
  await expect(page.getByText('anybody on the internet can open them')).toBeVisible();
  await expect(page.getByText('stuff: this server is at stuff.example.org')).toBeVisible();
  await a11y.check(page, 'zones, question');
  await attachScreenshot(page, testInfo, 'admin-zones-question');
  expect(api.zones.size).toBe(0);
  await hit(page, 'Add a zone');
  await expect(status(page)).toHaveText('The zone example.org was added.');
  await expect(step(page, 'Zones')).toBeFocused();
  await expect(row(page, 'example.org')).toContainText('bob');
  await a11y.check(page, 'zones, added');
  await page.reload();
  await expect(row(page, 'example.org')).toBeVisible();
  await expectKeyboardOnly(page, 'zones');
  expect(api.zones.get('example.org')?.settings).toEqual({
    ...ZONE,
    hosting_accounts: ['bob'],
    public_sites: true,
    reserved_names: ['vault'],
  });
  expect(api.unknown).toEqual([]);
});

test('sites in the way of a change and of a delete', async ({ page, api, a11y }, testInfo) => {
  api.zones.set('example.org', { settings: { ...ZONE, public_sites: true }, version: 1 });
  api.sites = [
    { zone: 'example.org', name: 'garden', visibility: 'internal' },
    { zone: 'example.org', name: 'blog', visibility: 'public' },
  ];
  await page.goto('/admin/zones');
  await hit(page, 'Change example.org');
  await expect(step(page, 'Change example.org')).toBeFocused();
  await flip(page, 'Public sites');
  await hit(page, 'Continue');
  await expect(step(page, 'Sites are in the way')).toBeFocused();
  await expect(row(page, 'blog.example.org')).toContainText('It is public');
  await expect(row(page, 'garden.example.org')).toHaveCount(0);
  await expect(page.getByText('Ask the owners to make their sites internal')).toBeVisible();
  await a11y.check(page, 'zones, sites in the way');
  await attachScreenshot(page, testInfo, 'admin-zones-blocked');
  await hit(page, 'Back to the form');
  await expect(page.getByRole('switch', { name: 'Public sites', exact: true })).not.toBeChecked();
  await hit(page, 'Cancel');

  await hit(page, 'Delete example.org');
  await expect(step(page, 'Sites are in the way')).toBeFocused();
  await expect(page.getByRole('rowheader')).toHaveCount(2);
  await hit(page, 'Disable the zone instead');
  await expect(step(page, 'Disable the zone example.org?')).toBeFocused();
  await a11y.check(page, 'zones, disabling');
  await hit(page, 'Disable');
  await expect(row(page, 'example.org')).toContainText('Disabled');
  expect(api.zones.get('example.org')?.settings.enabled).toBe(false);

  api.sites = [];
  await hit(page, 'Delete example.org');
  await expect(step(page, 'Delete the zone example.org?')).toBeFocused();
  await a11y.check(page, 'zones, deleting');
  await hit(page, 'Delete');
  await expect(status(page)).toHaveText('The zone example.org was deleted.');
  expect(api.zones.size).toBe(0);
});

test('a taken address, a change of somebody else and a lost answer', async ({
  page,
  api,
  a11y,
}) => {
  api.zones.set('example.org', { settings: ZONE, version: 1, managed: true });
  api.zones.set('web.example.org', { settings: ZONE, version: 1 });
  await page.goto('/admin/zones');
  await hit(page, 'Change example.org');
  await expect(page.getByText('This setting is managed as code.')).toBeVisible();
  await expect(
    page.getByText('web: another zone has its sites below web.example.org'),
  ).toBeVisible();
  await field(page, 'Sub-level').focus();
  await page.keyboard.type('web');
  await hit(page, 'Continue');
  await expect(field(page, 'Sub-level')).toBeFocused();
  await expect(page.getByText('at the same addresses: web.example.org.')).toBeVisible();
  await a11y.check(page, 'zones, taken addresses');

  await field(page, 'Sub-level').fill('lab');
  api.zones.set('example.org', { settings: { ...ZONE, enabled: false }, version: 2 });
  await hit(page, 'Continue');
  await expect(step(page, 'This setting was changed in the meantime')).toBeFocused();
  await expect(row(page, 'Sub-level')).toContainText('lab');
  await a11y.check(page, 'zones, conflict');
  await hit(page, 'Go on with mine');
  await expect(alert(page)).toContainText('Your version replaces the one of the server');
  await hit(page, 'Continue');
  await expect(step(page, 'Change the zone example.org?')).toBeFocused();
  await a11y.check(page, 'zones, what changes');

  api.plan('PUT /zones/example.org', 'lost');
  await hit(page, 'Save');
  await expect(alert(page)).toContainText('nothing has changed so far');
  await a11y.check(page, 'zones, no answer');
  await hit(page, 'Save');
  await expect(status(page)).toHaveText('The zone example.org was changed.');
  await expect(row(page, 'example.org')).toContainText('name.lab.example.org');
});

test('the kept names of deleted sites, and a zone that takes one', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.zones.set('example.org', {
    settings: { ...ZONE, enabled: false, public_sites: true },
    version: 1,
  });
  const until = '2027-03-20T12:00:00Z';
  api.heldNames.set('example.org', [
    { name: 'garden', address: 'garden.example.org', owner: 'alice', held_until: until },
    {
      name: 'old',
      address: 'old.example.org',
      held_until: until,
      former_app: ['old.example.org'],
    },
    { name: 'shed', address: 'shed.example.org', held_until: until },
  ]);
  await page.goto('/admin/zones');
  await hit(page, 'Kept names of example.org');
  await expect(step(page, 'Kept names of example.org')).toBeFocused();
  await expect(row(page, 'garden.example.org')).toContainText('alice');
  await a11y.check(page, 'zones, kept names');
  await attachScreenshot(page, testInfo, 'admin-zones-kept');
  await hit(page, 'Release shed.example.org');
  await expect(step(page, 'Release shed.example.org?')).toBeFocused();
  await a11y.check(page, 'zones, releasing a name');
  await hit(page, 'Release');
  await expect(status(page)).toHaveText('The name shed.example.org was released.');
  await expect(step(page, 'Kept names of example.org')).toBeFocused();
  await expect(row(page, 'shed.example.org')).toHaveCount(0);
  await a11y.check(page, 'zones, released');
  // A former address of the server has a question of its own.
  await expect(row(page, 'old.example.org')).toContainText('this server was at old.example.org');
  await hit(page, 'Release old.example.org');
  await expect(
    step(page, 'Release old.example.org, a former address of this server?'),
  ).toBeFocused();
  await a11y.check(page, 'zones, releasing a former address');
  await hit(page, 'Release the former address');
  await expect(status(page)).toHaveText('The name old.example.org was released.');
  await hit(page, 'Back to the list');

  await hit(page, 'Enable example.org');
  await expect(page.getByText('can then be reached from the internet again')).toBeVisible();
  await a11y.check(page, 'zones, enabling');
  await hit(page, 'Cancel');

  await hit(page, 'Add a zone');
  await field(page, 'Domain').fill('garden.example.org');
  await hit(page, 'Continue');
  await expect(page.getByText('There was a site at garden.example.org')).toBeVisible();
  await a11y.check(page, 'zones, a kept name');
  expect(api.unknown).toEqual([]);
});

test('in German on a narrow screen', async ({ page, api, a11y }, testInfo) => {
  const long = `${'a-long-name-'.repeat(4)}x.example.org`;
  api.zones.set(long, { settings: { ...ZONE, sub_level: 'web' }, version: 1 });
  api.sites = [{ zone: long, name: 'garden', visibility: 'internal' }];
  await page.addInitScript(() => {
    localStorage.setItem('stuffcloud.locale', 'de');
  });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/admin/zones');
  await expect(row(page, long)).toContainText('Eingeschaltet');
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'zones, German, 320 px');
  await attachScreenshot(page, testInfo, 'admin-zones-de-320');
  await hit(page, `Ändern: ${long}`);
  await expect(step(page, `Ändern: ${long}`)).toBeFocused();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'zones, German form, 320 px');
  await hit(page, 'Abbrechen');
  await hit(page, `Löschen: ${long}`);
  await expect(step(page, 'Seiten sind im Weg')).toBeFocused();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'zones, German, sites in the way, 320 px');
  api.heldNames.set(long, [
    { name: 'garden', address: `garden.web.${long}`, held_until: '2027-03-20T12:00:00Z' },
  ]);
  await hit(page, 'Zurück zur Liste');
  await hit(page, `Aufgehobene Namen: ${long}`);
  await expect(row(page, `garden.web.${long}`)).toContainText('Niemanden');
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'zones, German, kept names, 320 px');
});
