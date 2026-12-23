import type { Locator, Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { downloaded, expectReflow, makePdf, pageWidths, pdfSample } from '../support/pdf.ts';
import {
  hasPoppler,
  NEED_PASSWORD,
  openWithPdfJs,
  passwordCode,
  popplerText,
  WRONG_PASSWORD,
} from '../support/viewer.ts';

// Protect PDF in the built app, in Chromium and Firefox: qpdf runs as WebAssembly in a worker, the
// file never leaves the page. The files it writes are read by pdf.js (and by Poppler where it is
// installed), programs that share no code with qpdf. The privacy check of the fixtures runs at the end
// of every test; the file and every password are registered with `net.watch`, so a piece of any of them
// in a request fails the test.

const NAME = 'Protect PDF';
const OPEN = 'Password to open the file';
const OPEN_AGAIN = 'Repeat the password to open the file';
const OWNER = 'Owner password (optional)';
const OWNER_AGAIN = 'Repeat the owner password';
const SECRET = 'correct-horse-battery-staple';
const BOSS = 'owner-secret-passphrase';

function status(page: Page): Locator {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): Locator {
  return page.locator('.live [role="alert"]');
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/pdf-protect');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

/** Opens the tool, waits for the engine and chooses a file. */
async function openFile(
  page: Page,
  net: { watch(file: Buffer): void },
  bytes: Uint8Array,
  name: string,
  expected: RegExp,
): Promise<void> {
  const file = pdfSample(name, bytes);
  net.watch(file.buffer);
  await open(page);
  await expect(status(page)).toHaveText('The PDF engine is ready.');
  await page.locator('input[type="file"]').setInputFiles(file);
  await expect(status(page)).toHaveText(expected);
}

async function protect(page: Page, name: string): Promise<Buffer> {
  await page.getByRole('button', { name: 'Protect PDF', exact: true }).click();
  // Wait for the status message before the download link is looked up (e2e/README.md, "Firefox, axe and the download link").
  await expect(status(page)).toContainText(`Protected: ${name}`);
  const link = page.getByRole('link', { name: `Download ${name}` });
  await expect(link).toBeVisible();
  const download = page.waitForEvent('download');
  await link.click();
  return downloaded(await download);
}

test.describe('pdf-protect', () => {
  test('opens with one heading and passes the accessibility gate', async ({ page, a11y }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await expect(status(page)).toHaveText('The PDF engine is ready.');
    await a11y.check(page, 'pdf-protect empty');
  });

  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expect(status(page)).toHaveText('The PDF engine is ready.');
    await expectKeyboardOnly(page, 'pdf-protect');
  });

  test('loads the engine from the build when the tool opens, and not before', async ({ page }) => {
    const wasm: string[] = [];
    page.on('request', (request) => {
      if (new URL(request.url()).pathname.endsWith('.wasm')) {
        wasm.push(request.url());
      }
    });
    await page.goto('/');
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    expect(wasm).toEqual([]);
    await page.goto('/tools/pdf-protect');
    await expect(status(page)).toHaveText('The PDF engine is ready.');
    expect(wasm).toHaveLength(1);
    expect(new URL(wasm[0] ?? '').pathname).toMatch(/^\/assets\/qpdf-[\w-]+\.wasm$/);
  });

  test('adds a password: the file asks for it in pdf.js and opens with it', async ({
    page,
    net,
    a11y,
  }) => {
    net.watch(Buffer.from(SECRET));
    const original = await makePdf(3, { text: 'PRIVATE' });
    await openFile(page, net, original, 'report.pdf', /^report\.pdf has no password\./);
    await expect(page.getByRole('radio', { name: 'Add a password' })).toBeChecked();
    await expect(page.getByRole('button', { name: 'Protect PDF', exact: true })).toBeDisabled();
    await a11y.check(page, 'pdf-protect add form');

    await page.getByLabel(OPEN, { exact: true }).fill(SECRET);
    // The beginning of the password is not wrong yet; a letter that cannot belong to it is.
    await page.getByLabel(OPEN_AGAIN).fill('correct-horse');
    await expect(page.getByText('The two entries do not match.')).toHaveCount(0);
    await page.getByLabel(OPEN_AGAIN).fill('wrong-horse');
    await expect(page.getByText('The two entries do not match.')).toBeVisible();
    await a11y.check(page, 'pdf-protect repeat does not match');
    await page.getByLabel(OPEN_AGAIN).fill(SECRET);
    await expect(page.getByText('The two entries do not match.')).toHaveCount(0);
    await a11y.check(page, 'pdf-protect add filled');

    const protectedBytes = await protect(page, 'report_protected.pdf');
    await expect(status(page)).toContainText('Protected: report_protected.pdf');
    await a11y.check(page, 'pdf-protect add done');
    expect(protectedBytes.toString('latin1')).not.toContain('PRIVATE');
    expect(await passwordCode(protectedBytes)).toBe(NEED_PASSWORD);
    expect(await passwordCode(protectedBytes, 'wrong')).toBe(WRONG_PASSWORD);
    const opened = await openWithPdfJs(protectedBytes, SECRET);
    expect(opened.pages).toBe(3);
    expect(opened.text).toBe('PRIVATE');
    if (hasPoppler()) {
      expect(popplerText(protectedBytes)).toBeUndefined();
      expect(popplerText(protectedBytes, 'wrong')).toBeUndefined();
      expect(popplerText(protectedBytes, SECRET)).toBe('PRIVATE');
    }
  });

  test('takes the password off the file it just wrote', async ({ page, net, a11y }) => {
    net.watch(Buffer.from(SECRET));
    const original = await makePdf(3, { text: 'PRIVATE' });
    await openFile(page, net, original, 'report.pdf', /^report\.pdf has no password\./);
    await page.getByLabel(OPEN, { exact: true }).fill(SECRET);
    await page.getByLabel(OPEN_AGAIN).fill(SECRET);
    const protectedBytes = await protect(page, 'report_protected.pdf');

    const again = pdfSample('report_protected.pdf', protectedBytes);
    await page.locator('input[type="file"]').setInputFiles(again);
    await expect(status(page)).toHaveText(
      'report_protected.pdf is protected by a password. Enter it to remove it.',
    );
    await expect(page.getByRole('radio', { name: 'Remove a password' })).toBeChecked();
    await a11y.check(page, 'pdf-protect remove form');
    await page.getByLabel('Password', { exact: true }).fill('not-the-password');
    await page.getByRole('button', { name: 'Remove password' }).click();
    await expect(alert(page)).toHaveText('That password does not open report_protected.pdf.');
    await a11y.check(page, 'pdf-protect wrong password');
    await page.getByLabel('Password', { exact: true }).fill(SECRET);
    await page.getByRole('button', { name: 'Remove password' }).click();
    await expect(status(page)).toContainText(
      'The password and the restrictions are removed: report_protected_unlocked.pdf',
    );
    const link = page.getByRole('link', { name: 'Download report_protected_unlocked.pdf' });
    await expect(link).toBeVisible();
    await expect(alert(page)).toHaveText('');
    await a11y.check(page, 'pdf-protect remove done');
    const download = page.waitForEvent('download');
    await link.click();
    const unlocked = await downloaded(await download);
    expect(await passwordCode(unlocked)).toBeUndefined();
    expect((await openWithPdfJs(unlocked)).text).toBe('PRIVATE');
    expect(await pageWidths(unlocked)).toEqual([100, 101, 102]);
  });

  test('restricts what a viewer allows with an owner password, and removing the protection lifts the restrictions', async ({
    page,
    net,
    a11y,
  }) => {
    net.watch(Buffer.from(BOSS));
    await openFile(
      page,
      net,
      await makePdf(2, { text: 'LIMITED' }),
      'rules.pdf',
      /has no password/,
    );
    const copy = page.getByLabel('Copy text and pictures');
    await expect(copy).toBeDisabled();
    await page.getByLabel(OWNER, { exact: true }).fill(BOSS);
    await page.getByLabel(OWNER_AGAIN).fill(BOSS);
    await expect(copy).toBeEnabled();
    await page.getByLabel('Printing').selectOption('none');
    await copy.uncheck();
    await a11y.check(page, 'pdf-protect rights');

    const restricted = await protect(page, 'rules_protected.pdf');
    // No open password: a viewer opens it, with the rights withheld.
    expect(await passwordCode(restricted)).toBeUndefined();
    const opened = await openWithPdfJs(restricted);
    expect(opened.text).toBe('LIMITED');
    expect(opened.permissions).not.toContain(4);
    expect(opened.permissions).not.toContain(16);
    expect(opened.permissions).toContain(8);
    if (hasPoppler()) {
      expect(popplerText(restricted)).toBe('LIMITED');
    }

    await page
      .locator('input[type="file"]')
      .setInputFiles(pdfSample('rules_protected.pdf', restricted));
    await expect(status(page)).toHaveText(
      'rules_protected.pdf opens without a password but has restrictions. You can remove them without typing anything.',
    );
    // The file opens freely, so the form asks for nothing: no password field, the button is ready.
    await expect(page.getByLabel('Password', { exact: true })).toHaveCount(0);
    await expect(
      page.getByText(/^This file opens without a password, so none is needed\./),
    ).toBeVisible();
    await a11y.check(page, 'pdf-protect remove restrictions only');
    await page.getByRole('button', { name: 'Remove password' }).click();
    await expect(status(page)).toContainText('The password and the restrictions are removed');
    const link = page.getByRole('link', { name: 'Download rules_protected_unlocked.pdf' });
    await expect(link).toBeVisible();
    const download = page.waitForEvent('download');
    await link.click();
    const unlocked = await downloaded(await download);
    expect(await passwordCode(unlocked)).toBeUndefined();
    const reopened = await openWithPdfJs(unlocked);
    expect(reopened.text).toBe('LIMITED');
    // no restriction is left: pdf.js reports no permission list for a file that is not encrypted
    expect(reopened.permissions).toBeNull();
    if (hasPoppler()) {
      expect(popplerText(unlocked)).toBe('LIMITED');
    }
  });

  test('takes the restrictions off together with the open password, and also with the owner password', async ({
    page,
    net,
  }) => {
    net.watch(Buffer.from(BOSS));
    net.watch(Buffer.from(SECRET));
    const original = await makePdf(1, { text: 'BOTH' });
    await openFile(page, net, original, 'both.pdf', /has no password/);
    await page.getByLabel(OPEN, { exact: true }).fill(SECRET);
    await page.getByLabel(OPEN_AGAIN).fill(SECRET);
    await page.getByLabel(OWNER, { exact: true }).fill(BOSS);
    await page.getByLabel(OWNER_AGAIN).fill(BOSS);
    await page.getByLabel('Copy text and pictures').uncheck();
    const both = pdfSample('both_protected.pdf', await protect(page, 'both_protected.pdf'));
    for (const password of [SECRET, BOSS]) {
      await page.locator('input[type="file"]').setInputFiles(both);
      await expect(status(page)).toHaveText(
        'both_protected.pdf is protected by a password. Enter it to remove it.',
      );
      await page.getByLabel('Password', { exact: true }).fill(password);
      await page.getByRole('button', { name: 'Remove password' }).click();
      await expect(status(page)).toContainText(
        'The password and the restrictions are removed: both_protected_unlocked.pdf',
      );
      const link = page.getByRole('link', { name: 'Download both_protected_unlocked.pdf' });
      await expect(link).toBeVisible();
      const download = page.waitForEvent('download');
      await link.click();
      const unlocked = await downloaded(await download);
      expect(await passwordCode(unlocked), password).toBeUndefined();
      const opened = await openWithPdfJs(unlocked);
      expect(opened.text, password).toBe('BOTH');
      expect(opened.permissions, password).toBeNull();
    }
  });

  test('shows the passwords only on request, and keeps them off the page address', async ({
    page,
    net,
  }) => {
    await openFile(page, net, await makePdf(1), 'a.pdf', /has no password/);
    const field = page.getByLabel(OPEN, { exact: true });
    await expect(field).toHaveAttribute('type', 'password');
    await page.getByLabel('Show passwords').check();
    await expect(field).toHaveAttribute('type', 'text');
    await field.fill(SECRET);
    expect(page.url()).not.toContain(SECRET);
  });

  test('says a file that already has a password cannot be protected again, and a broken file', async ({
    page,
    net,
    a11y,
  }) => {
    await openFile(page, net, await makePdf(1, { text: 'ONCE' }), 'a.pdf', /has no password/);
    await page.getByLabel(OPEN, { exact: true }).fill('first-password');
    await page.getByLabel(OPEN_AGAIN).fill('first-password');
    const locked = await protect(page, 'a_protected.pdf');
    await page.locator('input[type="file"]').setInputFiles(pdfSample('a_protected.pdf', locked));
    await expect(status(page)).toContainText('is protected by a password');
    await page.getByRole('radio', { name: 'Add a password' }).check();
    await expect(
      page.getByText('a_protected.pdf already has a password or restrictions.', { exact: false }),
    ).toBeVisible();
    await a11y.check(page, 'pdf-protect already protected');
    await page
      .locator('input[type="file"]')
      .setInputFiles(pdfSample('bad.pdf', Buffer.from('not a pdf')));
    await expect(alert(page)).toHaveText('bad.pdf could not be read: it is damaged or not a PDF.');
    await a11y.check(page, 'pdf-protect broken file');
  });

  test('fits a phone: no horizontal scroll at 320 pixels in both modes', async ({ page, net }) => {
    await page.setViewportSize({ width: 320, height: 800 });
    await openFile(page, net, await makePdf(1), 'a.pdf', /has no password/);
    await page.getByLabel(OWNER, { exact: true }).fill(BOSS);
    await expectReflow(page);
    await page.getByRole('radio', { name: 'Remove a password' }).check();
    await expectReflow(page);
  });

  test('works in German', async ({ page, net }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    const file = pdfSample('a.pdf', await makePdf(1));
    net.watch(file.buffer);
    await page.goto('/tools/pdf-protect');
    await expect(page.getByRole('heading', { level: 1, name: 'PDF schützen' })).toBeVisible();
    await expect(status(page)).toHaveText('Die PDF-Engine ist bereit.');
    await page.locator('input[type="file"]').setInputFiles(file);
    await expect(status(page)).toHaveText('a.pdf hat kein Passwort. Du kannst es schützen.');
  });
});
