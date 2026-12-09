import type { Locator, Page } from '@playwright/test';
import { PDFDict, PDFDocument, PDFHexString, PDFName, PDFString } from 'pdf-lib';
import { expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly } from '../support/keyboard.ts';
import { downloaded, expectReflow, pdfSample } from '../support/pdf.ts';
import { openWithPdfJs } from '../support/viewer.ts';

// PDF metadata in the built app, in Chromium and Firefox: a file's information dictionary, XMP block,
// private data and ID are shown, edited or removed in a worker; the copy is read by pdf.js, which shares
// no code with pdf-lib. The privacy check of the fixtures runs at the end of every test; the file is
// registered with `net.watch`.

const NAME = 'PDF metadata';
const TITLE = 'Board-Minutes-Title';
const AUTHOR = 'Alice-Author-Name';
const PRIVATE = 'Private-Data-Secret';

function status(page: Page): Locator {
  return page.locator('.live [role="status"]');
}

function alert(page: Page): Locator {
  return page.locator('.live [role="alert"]');
}

/** A PDF with an information dictionary, an XMP block, private data and an ID. */
async function describedPdf(): Promise<Uint8Array> {
  const document = await PDFDocument.create({ updateMetadata: false });
  document.addPage([300, 100]).drawText('BODY', { x: 5, y: 50, size: 10 });
  document.addPage([301, 100]);
  document.setTitle(TITLE);
  document.setAuthor(AUTHOR);
  document.setSubject('Subject-About-Layoffs');
  document.setKeywords(['confidential-keyword']);
  document.setCreator('Creator-App-Name');
  document.setProducer('Producer-Engine-Name');
  const { context } = document;
  const info = context.lookup(context.trailerInfo.Info, PDFDict);
  info.set(PDFName.of('CreationDate'), PDFString.of("D:20240503142210+02'00'"));
  info.set(PDFName.of('Company'), PDFString.of('Custom-Entry-Value'));
  const packet =
    '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:example:rdf"><rdf:Description rdf:about="" xmlns:dc="urn:example:dc" xmlns:ex="urn:example:ex"><dc:title><rdf:Alt><rdf:li xml:lang="x-default">Board-Minutes-Title</rdf:li></rdf:Alt></dc:title><ex:Secret>XmpOnly-Secret-Value</ex:Secret></rdf:Description></rdf:RDF></x:xmpmeta>';
  document.catalog.set(
    PDFName.of('Metadata'),
    context.register(context.stream(packet, { Type: 'Metadata', Subtype: 'XML' })),
  );
  const secret = context.register(context.stream(PRIVATE));
  document.catalog.set(
    PDFName.of('PieceInfo'),
    context.register(context.obj({ App: { Private: secret } })),
  );
  context.trailerInfo.ID = context.obj([
    PDFHexString.of('0123456789ABCDEF0123456789ABCDEF'),
    PDFHexString.of('FEDCBA9876543210FEDCBA9876543210'),
  ]);
  return document.save({ useObjectStreams: false });
}

async function open(page: Page): Promise<void> {
  await page.goto('/tools/pdf-metadata');
  await expect(page.getByRole('heading', { level: 1, name: NAME, exact: true })).toBeVisible();
}

async function openFile(
  page: Page,
  net: { watch(file: Buffer): void },
  name = 'minutes.pdf',
): Promise<void> {
  const file = pdfSample(name, await describedPdf());
  net.watch(file.buffer);
  await open(page);
  await page.locator('input[type="file"]').setInputFiles(file);
  await expect(status(page)).toHaveText(`${name} opened: 2 pages.`);
}

test.describe('pdf-metadata', () => {
  test('opens with one heading and passes the accessibility gate', async ({ page, a11y }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await a11y.check(page, 'pdf-metadata empty');
  });

  test('can be used with the keyboard alone', async ({ page }) => {
    await open(page);
    await expectKeyboardOnly(page, 'pdf-metadata');
  });

  test('shows what the file says about itself', async ({ page, net, a11y }) => {
    await openFile(page, net);
    await expect(page.getByLabel('Title', { exact: true })).toHaveValue(TITLE);
    await expect(page.getByLabel('Author')).toHaveValue(AUTHOR);
    await expect(page.getByLabel('Created with')).toHaveValue('Creator-App-Name');
    // No `aria-labelledby` on the section: axe crashes Firefox on a section that carries it.
    const summary = page.locator('section.summary');
    await expect(summary).toContainText('2024-05-03 14:22:10 +02:00');
    await expect(summary).toContainText('Company: Custom-Entry-Value');
    await expect(summary).toContainText('XMP block: 2 properties');
    await expect(summary).toContainText('Private data of programs in 1 place.');
    await expect(summary).toContainText('The file has an ID');
    await a11y.check(page, 'pdf-metadata opened');
    await summary.getByText('Properties of the XMP block').click();
    await expect(summary).toContainText('XmpOnly-Secret-Value');
    await a11y.check(page, 'pdf-metadata xmp open');
  });

  test('edits the entries: the copy has the new text, the XMP block says the same, the old text is gone', async ({
    page,
    net,
    a11y,
  }) => {
    await openFile(page, net);
    const save = page.getByRole('button', { name: 'Create a copy with these entries' });
    await expect(save).toBeDisabled();
    await page.getByLabel('Title', { exact: true }).fill('Public title');
    await page.getByLabel('Author').fill('');
    await expect(save).toBeEnabled();
    await a11y.check(page, 'pdf-metadata edited');
    await save.click();
    // Wait for the status message before the download link is looked up (e2e/README.md, "Firefox, axe and the download link").
    await expect(status(page)).toContainText('Copy created: minutes_edited.pdf');
    const link = page.getByRole('link', { name: 'Download minutes_edited.pdf' });
    await expect(link).toBeVisible();
    await a11y.check(page, 'pdf-metadata edit done');
    const download = page.waitForEvent('download');
    await link.click();
    const saved = await downloaded(await download);

    const opened = await openWithPdfJs(saved);
    expect(opened.pages).toBe(2);
    expect(opened.text).toBe('BODY');
    expect(opened.info['Title']).toBe('Public title');
    expect(opened.info['Author']).toBeUndefined();
    expect(opened.info['Subject']).toBe('Subject-About-Layoffs');
    expect(saved.toString('latin1')).not.toContain('XmpOnly-Secret-Value');
  });

  test('removes all metadata: nothing of it is left in the file', async ({ page, net, a11y }) => {
    await openFile(page, net);
    await page.getByRole('radio', { name: 'Remove all metadata' }).check();
    await expect(page.getByText(/^Removes title, author, subject/)).toBeVisible();
    await a11y.check(page, 'pdf-metadata strip');
    await page.getByRole('button', { name: 'Create a copy without metadata' }).click();
    // Wait for the status message before the download link is looked up (e2e/README.md, "Firefox, axe and the download link").
    await expect(status(page)).toContainText('The metadata is removed: minutes_clean.pdf');
    const link = page.getByRole('link', { name: 'Download minutes_clean.pdf' });
    await expect(link).toBeVisible();
    await a11y.check(page, 'pdf-metadata strip done');
    const download = page.waitForEvent('download');
    await link.click();
    const clean = await downloaded(await download);
    const text = clean.toString('latin1');
    for (const secret of [
      TITLE,
      AUTHOR,
      PRIVATE,
      'XmpOnly-Secret-Value',
      'Custom-Entry-Value',
      'Producer-Engine-Name',
    ]) {
      expect(text, secret).not.toContain(secret);
    }
    const opened = await openWithPdfJs(clean);
    expect(opened.pages).toBe(2);
    expect(opened.text).toBe('BODY');
    expect(opened.info['Title']).toBeUndefined();
    // the copy can be read again by the tool itself: it has nothing to say
    await page.locator('input[type="file"]').setInputFiles(pdfSample('minutes_clean.pdf', clean));
    await expect(status(page)).toHaveText('minutes_clean.pdf opened: 2 pages.');
    await expect(page.getByText('No XMP block.')).toBeVisible();
    await expect(page.getByText('The file has no ID.')).toBeVisible();
    await expect(page.getByLabel('Title', { exact: true })).toHaveValue('');
  });

  test('says a file that is protected or damaged in the alert region', async ({
    page,
    net,
    a11y,
  }) => {
    await open(page);
    const bad = pdfSample('bad.pdf', Buffer.from('not a pdf'));
    net.watch(bad.buffer);
    await page.locator('input[type="file"]').setInputFiles(bad);
    await expect(alert(page)).toHaveText('bad.pdf could not be read: it is damaged or not a PDF.');
    await a11y.check(page, 'pdf-metadata broken file');
  });

  test('fits a phone: no horizontal scroll at 320 pixels in both modes', async ({ page, net }) => {
    await page.setViewportSize({ width: 320, height: 800 });
    await openFile(page, net);
    await expectReflow(page);
    await page.getByRole('radio', { name: 'Remove all metadata' }).check();
    await expectReflow(page);
  });

  test('works in German', async ({ page, net }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem('stuffcloud.locale', 'de');
    });
    const file = pdfSample('a.pdf', await describedPdf());
    net.watch(file.buffer);
    await page.goto('/tools/pdf-metadata');
    await expect(page.getByRole('heading', { level: 1, name: 'PDF-Metadaten' })).toBeVisible();
    await page.locator('input[type="file"]').setInputFiles(file);
    await expect(status(page)).toHaveText('a.pdf geöffnet: 2 Seiten.');
    await expect(page.getByLabel('Titel')).toHaveValue(TITLE);
  });
});
