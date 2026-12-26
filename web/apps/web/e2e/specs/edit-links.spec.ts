import type { Locator, Page } from '@playwright/test';
import { problem } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { EDIT_SECRET, NEXT_EDIT_SECRET, type MockText } from '../support/mock-texts.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';

// The edit links of texts (#51, ADR 0069) against the mocked API: their owner, and whoever has one. Where the secret goes is
// searched for in account-links.spec.ts.

const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');
const status = (page: Page): Locator => page.locator('main .k-status-message[role="status"]');
const button = (page: Page, name: string): Locator =>
  page.getByRole('button', { name, exact: true });
const step = (page: Page, name: string): Locator =>
  page.getByRole('heading', { level: 2, name, exact: true });
const row = (page: Page, name: string): Locator =>
  page.getByRole('row').filter({ has: page.getByRole('rowheader', { name, exact: true }) });

/** Presses a button with the keyboard. */
async function hit(page: Page, name: string): Promise<void> {
  await expect(button(page, name)).toBeEnabled();
  await button(page, name).focus();
  await page.keyboard.press('Enter');
}

const garden = (more: Partial<MockText> = {}): MockText => ({
  address: 'garden.example.org',
  title: 'Tomatoes',
  files: [{ name: 'notes.md', language: null, content: 'one' }],
  ...more,
});

test('an owner makes, replaces and withdraws a link with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  api.signedIn = true;
  api.role = 'user';
  api.ownSites = [
    {
      address: 'meadow.example.org',
      state: 'published',
      usage: { bytes: 1, files: 1, folders: 0 },
    },
  ];
  api.texts.list = [garden(), garden({ address: `${'x'.repeat(63)}.example.org`, title: '' })];
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/account');
  await page.getByRole('link', { name: 'Let others change your texts' }).focus();
  await page.keyboard.press('Enter');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Who can change your texts' }),
  ).toBeVisible();
  await expect(row(page, 'garden.example.org')).toContainText('None: only you');
  await expect(row(page, 'meadow.example.org')).toHaveCount(0);
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'own texts');
  await page.reload();
  await expect(row(page, 'garden.example.org')).toBeVisible();
  await expectKeyboardOnly(page, 'own texts');
  await page.reload();
  await expect(row(page, 'garden.example.org')).toBeVisible();

  await hit(page, 'Make a link for garden.example.org');
  await expect(step(page, 'The edit link of garden.example.org is ready')).toBeFocused();
  await expect(page.getByText(`/edit#text=${EDIT_SECRET}`)).toBeVisible();
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'own texts, the link');
  await attachScreenshot(page, testInfo, 'edit-link-320');
  await hit(page, 'Done');
  await expect(step(page, 'Your texts')).toBeFocused();
  await expect(row(page, 'garden.example.org')).toContainText('Since Dec 1, 2026');
  await expect(page.getByText(EDIT_SECRET)).toHaveCount(0);
  await a11y.check(page, 'own texts, with a link');

  // Whoever has the link goes on changing the text, and does not hold its owner up with that.
  api.texts.changed();
  await hit(page, 'New link for garden.example.org');
  await expect(step(page, 'Make a new edit link for garden.example.org?')).toBeFocused();
  await a11y.check(page, 'own texts, new link, question');
  await hit(page, 'New link');
  await expect(page.getByText(NEXT_EDIT_SECRET)).toBeVisible();
  await hit(page, 'Done');

  await hit(page, 'Withdraw the link of garden.example.org');
  await expect(step(page, 'Withdraw the edit link of garden.example.org?')).toBeFocused();
  await a11y.check(page, 'own texts, withdrawal, question');
  api.texts.changed();
  await hit(page, 'Withdraw the link');
  await expect(status(page)).toHaveText('The edit link of garden.example.org is withdrawn.');
  await expect(row(page, 'garden.example.org')).toContainText('None: only you');
  await a11y.check(page, 'own texts, withdrawn');
  expect(api.unknown).toEqual([]);
});

test('whoever has the link changes the text without an account, with the keyboard alone', async ({
  page,
  api,
  a11y,
}, testInfo) => {
  const text = garden({ secret: EDIT_SECRET });
  api.texts.list = [text];
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto(`/edit#text=${EDIT_SECRET}`);
  await expect(page.getByRole('heading', { level: 1, name: 'Edit a text' })).toBeVisible();
  const title = page.getByLabel('Title (optional)', { exact: true });
  await expect(title).toHaveValue('Tomatoes');
  await expectNoHorizontalScroll(page);
  await a11y.check(page, 'edit a text');
  await attachScreenshot(page, testInfo, 'edit-text-320');

  await title.focus();
  await page.keyboard.press('End');
  await page.keyboard.type(' in May');
  await page.keyboard.press('Tab');
  await expect(page.getByLabel('File name', { exact: true })).toBeFocused();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Tab');
  await expect(page.getByLabel('Content', { exact: true })).toBeFocused();
  await page.keyboard.press('ControlOrMeta+A');
  await page.keyboard.type('two');
  await hit(page, 'Add a file');
  const second = page.getByRole('group', { name: 'File 2' });
  await expect(second.getByLabel('File name', { exact: true })).toBeFocused();
  await hit(page, 'Save');
  await expect(second.getByText('Enter a file name.')).toBeVisible();
  await expect(second.getByLabel('File name', { exact: true })).toBeFocused();
  await a11y.check(page, 'edit a text, no file name');
  await page.keyboard.type('main.rs');
  await page.keyboard.press('Enter');
  await expect(status(page)).toHaveText('Saved. The text at garden.example.org is up to date.');
  await a11y.check(page, 'edit a text, saved');
  expect(text).toMatchObject({
    title: 'Tomatoes in May',
    files: [
      { name: 'notes.md', language: null, content: 'two' },
      { name: 'main.rs', language: null, content: '' },
    ],
  });

  // Somebody else was faster: nothing is lost, and nobody is overwritten.
  api.texts.change(text, 'Cucumbers');
  await title.fill('Mine');
  await hit(page, 'Save');
  await expect(alert(page)).toHaveText(/^Not saved: somebody else has changed the text/);
  await expect(title).toHaveValue('Mine');
  await a11y.check(page, 'edit a text, changed by somebody else');
  await hit(page, 'Load the current version');
  await expect(title).toHaveValue('Cucumbers');
  await hit(page, 'Remove file 2');
  await expect(second).toHaveCount(0);
  await expect(button(page, 'Add a file')).toBeFocused();

  // The owner withdraws the link meanwhile.
  text.secret = undefined;
  await hit(page, 'Save');
  await expect(alert(page)).toHaveText(/^The text was not saved: the edit link does not work/);
  await expect(title).toHaveValue('Cucumbers');
  await a11y.check(page, 'edit a text, withdrawn link');
  expect(api.unknown).toEqual([]);
});

test('the walk through the page of a link with Tab alone', async ({ page, api }) => {
  api.texts.list = [garden({ secret: EDIT_SECRET })];
  await page.goto(`/edit#text=${EDIT_SECRET}`);
  await expect(page.getByLabel('Content', { exact: true })).toHaveValue('one');
  await expectKeyboardOnly(page, 'edit a text');
});

test('a link that opens nothing, and a page without one', async ({ page, api, a11y }) => {
  await page.goto('/edit');
  await expect(page.getByText(/^Open the edit link that you were given/)).toBeVisible();
  await a11y.check(page, 'edit a text, no link');
  await page.goto('/edit#text=cut');
  await expect(page.getByText(/^This edit link is incomplete/)).toBeVisible();
  await a11y.check(page, 'edit a text, cut link');
  await page.goto(`/edit#text=${EDIT_SECRET}`);
  await expect(page.getByText(/^This edit link opens no text/)).toBeVisible();
  await a11y.check(page, 'edit a text, dead link');
  api.plan('GET /edit-link/text', 'lost');
  await page.goto(`/edit#text=${NEXT_EDIT_SECRET}`);
  await expect(button(page, 'Try again')).toBeVisible();
  await a11y.check(page, 'edit a text, no answer');
  api.plan('GET /edit-link/text', problem(429, 'too-many-requests', '', { 'retry-after': '5' }));
  await hit(page, 'Try again');
  await expect(page.getByText(/5 seconds/)).toBeVisible();
});

/** What somebody wrote is text in the fields and on the pages, never markup. */
test('a hostile text runs nothing in the app', async ({ page, api }) => {
  const attack = `"><img src=x onerror="document.title='attacked'"></textarea><script>document.title='attacked'</script>`;
  const text = garden({
    secret: EDIT_SECRET,
    title: attack,
    files: [{ name: attack, language: attack, content: attack }],
  });
  api.signedIn = true;
  api.texts.list = [text];
  await page.goto(`/edit#text=${EDIT_SECRET}`);
  for (const name of ['Title (optional)', 'File name', 'Language (optional)', 'Content']) {
    await expect(page.getByLabel(name, { exact: true })).toHaveValue(attack);
  }
  await expect(page.locator('main img')).toHaveCount(0);
  await page.goto('/account/texts');
  await expect(row(page, 'garden.example.org')).toContainText(attack);
  await expect(page.locator('main table img')).toHaveCount(0);
  await expect(page).not.toHaveTitle('attacked');
});

test.describe('in German', () => {
  test.use({ locale: 'de-DE' });

  test('both pages have their German texts and pass the gate', async ({ page, api, a11y }) => {
    api.signedIn = true;
    api.texts.list = [
      garden(),
      garden({
        address: 'meadow.example.org',
        secret: EDIT_SECRET,
        files: [
          { name: 'a.md', content: '' },
          { name: 'b.md', content: '' },
        ],
      }),
    ];
    await page.goto('/account/texts');
    await expect(button(page, 'Link machen: garden.example.org')).toBeVisible();
    await expect(button(page, 'Link zurückziehen: meadow.example.org')).toBeVisible();
    await a11y.check(page, 'own texts, German');
    await page.goto(`/edit#text=${EDIT_SECRET}`);
    await expect(button(page, 'Datei 2 entfernen')).toBeVisible();
    await a11y.check(page, 'edit a text, German');
  });
});
