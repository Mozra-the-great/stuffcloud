import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';
import * as pdfjsWorker from 'pdfjs-dist/legacy/build/pdf.worker.mjs';
import {
  PDFArray,
  PDFBool,
  PDFContext,
  PDFDict,
  PDFDocument,
  PDFHexString,
  PDFName,
  PDFNumber,
  PDFString,
} from 'pdf-lib';
import { describe, expect, it, vi } from 'vitest';
import { removeUnreachable } from '../../src/pdf/graph.ts';
import { MAX_TOTAL_INPUT_BYTES } from '../../src/pdf/limits.ts';
import {
  editMetadata,
  MAX_OTHER_ENTRIES,
  MAX_VALUE_CHARS,
  readMetadata,
  stripMetadata,
  textOf,
} from '../../src/tools/pdf-metadata/metadata.ts';
import { MAX_FIELD_CHARS, type Fields, type Report } from '../../src/tools/pdf-metadata/types.ts';
import { makeEncryptedPdf, makePdf } from '../pdf-fixtures.ts';
import { dig, makeDescribedPdf, mentions, SECRETS } from '../metadata-fixtures.ts';

vi.setConfig({ testTimeout: 30_000 });

/** The information dictionary of a document made with `updateMetadata: false`, which has none until something asks for it. */
function infoOf(document: PDFDocument): PDFDict {
  document.setTitle('x');
  return document.context.lookup(document.context.trailerInfo.Info, PDFDict);
}

const blob = (bytes: Uint8Array<ArrayBuffer>): Blob => new Blob([bytes]);

async function report(bytes: Uint8Array<ArrayBuffer>): Promise<Report> {
  const output = await readMetadata(blob(bytes));
  if (!output.ok) {
    throw new Error(`read failed: ${output.issue}`);
  }
  return output.report;
}

const FIELDS: Fields = {
  title: 'New title',
  author: 'New author',
  subject: 'New subject',
  keywords: 'new, keywords',
  creator: 'New creator',
  producer: 'New producer',
};

async function edited(
  bytes: Uint8Array<ArrayBuffer>,
  fields: Fields = FIELDS,
): Promise<Uint8Array<ArrayBuffer>> {
  const output = await editMetadata({ kind: 'edit', file: blob(bytes), fields });
  if (!output.ok) {
    throw new Error(`edit failed: ${output.issue}`);
  }
  return output.bytes;
}

async function stripped(bytes: Uint8Array<ArrayBuffer>): Promise<Uint8Array<ArrayBuffer>> {
  const output = await stripMetadata({ kind: 'strip', file: blob(bytes) });
  if (!output.ok) {
    throw new Error(`strip failed: ${output.issue}`);
  }
  return output.bytes;
}

/** What pdf.js, which shares no code with pdf-lib, reads as the metadata of a file. */
async function pdfJsMetadata(
  bytes: Uint8Array,
): Promise<{ info: Record<string, unknown>; xmp: Map<string, string> }> {
  (globalThis as { pdfjsWorker?: unknown }).pdfjsWorker = pdfjsWorker;
  const task = getDocument({
    data: Uint8Array.from(bytes),
    useWasm: false,
    verbosity: 0,
    disableFontFace: true,
  });
  try {
    const document = await task.promise;
    const { info, metadata } = await document.getMetadata();
    const xmp = new Map<string, string>();
    for (const name of [
      'dc:title',
      'dc:creator',
      'dc:description',
      'pdf:keywords',
      'pdf:producer',
      'xmp:creatortool',
      'xmp:createdate',
      'xmp:modifydate',
    ]) {
      // pdf.js answers `null` for a file without an XMP packet, which its types do not say.
      const value: unknown = (metadata as { get: (key: string) => unknown } | null)?.get(name);
      if (typeof value === 'string') {
        xmp.set(name, value);
      } else if (Array.isArray(value)) {
        xmp.set(name, value.join(', '));
      }
    }
    return { info: info as Record<string, unknown>, xmp };
  } finally {
    await task.destroy();
  }
}

describe('readMetadata', () => {
  it('reads the six fields, the dates, the other entries and what else the file carries', async () => {
    const found = await report(await makeDescribedPdf());
    expect(found.pageCount).toBe(2);
    expect(found.fields).toEqual({
      title: SECRETS.title,
      author: SECRETS.author,
      subject: SECRETS.subject,
      keywords: SECRETS.keywords,
      creator: SECRETS.creator,
      producer: SECRETS.producer,
    });
    expect(found.created).toEqual({
      raw: "D:20240503142210+02'00'",
      text: '2024-05-03 14:22:10 +02:00',
    });
    expect(found.modified).toEqual({ raw: 'D:20240504', text: '2024-05-04 00:00:00' });
    expect(found.other).toEqual([{ key: 'Company', value: SECRETS.custom }]);
    expect(found.privateData).toBe(2);
    expect(found.hasId).toBe(true);
    expect(found.signed).toBe(false);
    expect(found.xmp?.unreadable).toBe(false);
    const names = found.xmp?.properties.map((property) => property.name);
    expect(names).toEqual([
      'xmp:CreatorTool',
      'pdf:Producer',
      'dc:format',
      'dc:title',
      'dc:creator',
      'ex:Secret',
    ]);
    expect(found.xmp?.properties.find((property) => property.name === 'dc:creator')?.value).toBe(
      `${SECRETS.author}, Bob`,
    );
    expect(found.xmp?.properties.find((property) => property.name === 'dc:title')?.value).toBe(
      SECRETS.title,
    );
    expect(found.xmp?.properties.find((property) => property.name === 'ex:Secret')?.value).toBe(
      SECRETS.xmpOnly,
    );
  });

  it('reads a file with object streams the same way', async () => {
    const found = await report(await makeDescribedPdf({ objectStreams: true }));
    expect(found.fields.title).toBe(SECRETS.title);
    expect(found.xmp?.properties.length).toBeGreaterThan(0);
    expect(found.privateData).toBe(2);
  });

  it('reads a file with nothing: empty fields, no dates, no XMP, no private data, no ID', async () => {
    const found = await report(
      await makeDescribedPdf({ info: false, xmp: false, privateData: false, id: false }),
    );
    expect(found.fields).toEqual({
      title: '',
      author: '',
      subject: '',
      keywords: '',
      creator: '',
      producer: '',
    });
    expect(found.created).toBeUndefined();
    expect(found.modified).toBeUndefined();
    expect(found.other).toEqual([]);
    expect(found.xmp).toBeUndefined();
    expect(found.privateData).toBe(0);
    expect(found.hasId).toBe(false);
  });

  it('tells a file with a digital signature (a dictionary with a byte range)', async () => {
    expect((await report(await makeDescribedPdf({ signature: true }))).signed).toBe(true);
    expect((await report(await makeDescribedPdf())).signed).toBe(false);
  });

  it('reads text in any script (UTF-16 strings) and lists entries that are not text without their value', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const info = infoOf(document);
    document.setTitle('Größe 日本語 😀');
    info.set(PDFName.of('Trapped'), PDFName.of('False'));
    info.set(PDFName.of('Count'), document.context.obj(7));
    info.set(PDFName.of('Flag'), document.context.obj(true));
    info.set(PDFName.of('Odd'), document.context.obj([1, 2]));
    info.set(PDFName.of('Plain'), PDFString.of('abc'));
    const found = await report(new Uint8Array(await document.save()));
    expect(found.fields.title).toBe('Größe 日本語 😀');
    expect(found.other).toEqual([
      { key: 'Trapped', value: 'False' },
      { key: 'Count', value: '7' },
      { key: 'Flag', value: 'true' },
      { key: 'Odd', value: '' },
      { key: 'Plain', value: 'abc' },
    ]);
  });

  it('keeps the report small: at most 100 other entries, each value cut at 1000 characters', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const info = infoOf(document);
    for (let n = 0; n < MAX_OTHER_ENTRIES + 5; n += 1) {
      info.set(
        PDFName.of(`K${String(n).padStart(3, '0')}`),
        PDFString.of('v'.repeat(MAX_VALUE_CHARS + 50)),
      );
    }
    const found = await report(new Uint8Array(await document.save()));
    expect(found.other).toHaveLength(MAX_OTHER_ENTRIES);
    expect(found.other[0]?.value).toBe(`${'v'.repeat(MAX_VALUE_CHARS)}…`);
    expect(found.other[0]?.key).toBe('K000');
    const exact = await PDFDocument.create({ updateMetadata: false });
    exact.addPage();
    infoOf(exact).set(PDFName.of('X'), PDFString.of('v'.repeat(MAX_VALUE_CHARS)));
    expect((await report(new Uint8Array(await exact.save()))).other[0]?.value).toBe(
      'v'.repeat(MAX_VALUE_CHARS),
    );
  });

  it('cuts a field the file holds beyond what the worker accepts, so an edit of another field still goes through', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const info = infoOf(document);
    info.set(PDFName.of('Keywords'), PDFString.of('k'.repeat(MAX_FIELD_CHARS + 500)));
    info.set(PDFName.of('Title'), PDFString.of('t'.repeat(MAX_FIELD_CHARS)));
    info.set(PDFName.of('Author'), PDFHexString.fromText('😀'.repeat(MAX_FIELD_CHARS + 1)));
    const found = await report(new Uint8Array(await document.save()));
    expect(found.fields.keywords).toBe('k'.repeat(MAX_FIELD_CHARS));
    expect(found.fields.title).toBe('t'.repeat(MAX_FIELD_CHARS));
    expect(found.fields.author).toBe('😀'.repeat(MAX_FIELD_CHARS));
  });

  it('reads an XMP packet that is compressed, in UTF-16, or both an attribute and an element per property', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const packet =
      '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="urn:r"><rdf:Description rdf:about="" xmlns:p="urn:p" p:A="attribute"><p:B>element</p:B></rdf:Description></rdf:RDF></x:xmpmeta>';
    const flate = document.context.flateStream(packet, { Type: 'Metadata', Subtype: 'XML' });
    document.catalog.set(PDFName.of('Metadata'), document.context.register(flate));
    const found = await report(new Uint8Array(await document.save()));
    expect(found.xmp?.properties).toEqual([
      { name: 'p:A', value: 'attribute' },
      { name: 'p:B', value: 'element' },
    ]);
    const utf16 = document.context.stream(
      Uint8Array.from([
        0xfe,
        0xff,
        ...Array.from(packet).flatMap((char) => [0, char.charCodeAt(0)]),
      ]),
      { Type: 'Metadata' },
    );
    document.catalog.set(PDFName.of('Metadata'), document.context.register(utf16));
    expect((await report(new Uint8Array(await document.save()))).xmp?.properties).toHaveLength(2);
  });

  it('counts an XMP packet it cannot read, and one over 1 MiB, without listing anything', async () => {
    const broken = await report(await makeDescribedPdf({ xmp: '<x:xmpmeta><unclosed>' }));
    expect(broken.xmp).toMatchObject({ unreadable: true, properties: [], truncated: false });
    expect(broken.xmp?.bytes).toBe('<x:xmpmeta><unclosed>'.length);
    const large = await report(
      await makeDescribedPdf({ xmp: `<x:xmpmeta>${' '.repeat(1024 * 1024)}</x:xmpmeta>` }),
    );
    expect(large.xmp).toMatchObject({ unreadable: true, properties: [] });
  });

  it('survives an XMP stream whose filter does not decode', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const bad = document.context.stream(new Uint8Array([1, 2, 3]), {
      Type: 'Metadata',
      Filter: 'FlateDecode',
    });
    document.catalog.set(PDFName.of('Metadata'), document.context.register(bad));
    const found = await report(new Uint8Array(await document.save()));
    expect(found.xmp).toMatchObject({ bytes: 0, unreadable: true });
  });

  it('refuses a file that is encrypted, damaged, empty or over the memory guard', async () => {
    expect(await readMetadata(blob(await makeEncryptedPdf()))).toEqual({
      kind: 'read',
      ok: false,
      issue: 'encrypted',
    });
    expect(await readMetadata(new Blob(['junk']))).toEqual({
      kind: 'read',
      ok: false,
      issue: 'broken',
    });
    expect(await readMetadata(new Blob([]))).toEqual({ kind: 'read', ok: false, issue: 'broken' });
    const huge = new Blob([]);
    Object.defineProperty(huge, 'size', { value: MAX_TOTAL_INPUT_BYTES + 1 });
    expect(await readMetadata(huge)).toEqual({ kind: 'read', ok: false, issue: 'too-large' });
    const edge = new Blob([await makePdf(1)]);
    Object.defineProperty(edge, 'size', { value: MAX_TOTAL_INPUT_BYTES });
    expect((await readMetadata(edge)).ok).toBe(true);
  });

  it('does not stamp the file: opening it adds no producer and no date', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const found = await report(new Uint8Array(await document.save()));
    expect(found.fields.producer).toBe('');
    expect(found.created).toBeUndefined();
    expect(found.modified).toBeUndefined();
    expect(found.xmp).toBeUndefined();
  });
});

describe('textOf', () => {
  it('spells strings, names, numbers and booleans, and nothing else', () => {
    expect(textOf(PDFString.of('a'))).toBe('a');
    expect(textOf(PDFHexString.fromText('é'))).toBe('é');
    expect(textOf(PDFName.of('N'))).toBe('N');
    expect(textOf(undefined)).toBe('');
    expect(textOf(PDFArray.withContext(PDFContext.create()))).toBe('');
    expect(textOf(PDFNumber.of(3))).toBe('3');
    expect(textOf(PDFBool.True)).toBe('true');
    expect(textOf(PDFBool.False)).toBe('false');
  });
});

describe('editMetadata', () => {
  it('writes the six fields into the information dictionary and keeps the other entries, the dates and the pages', async () => {
    const original = await makeDescribedPdf();
    const result = await edited(original);
    const found = await report(result);
    expect(found.fields).toEqual(FIELDS);
    expect(found.other).toEqual([{ key: 'Company', value: SECRETS.custom }]);
    expect(found.created?.raw).toBe("D:20240503142210+02'00'");
    expect(found.modified?.raw).toBe('D:20240504');
    expect(found.pageCount).toBe(2);
    const reopened = await PDFDocument.load(result, { updateMetadata: false });
    expect(reopened.getPages().map((page) => Math.round(page.getWidth()))).toEqual([200, 201]);
    const viewer = await pdfJsMetadata(result);
    expect(viewer.info['Title']).toBe('New title');
    expect(viewer.info['Author']).toBe('New author');
    expect(viewer.info['Keywords']).toBe('new, keywords');
  });

  it('removes a field that is left empty, and the whole entry with it', async () => {
    const result = await edited(await makeDescribedPdf(), { ...FIELDS, subject: '', keywords: '' });
    const found = await report(result);
    expect(found.fields.subject).toBe('');
    expect(found.fields.keywords).toBe('');
    expect(mentions(await dig(result), SECRETS.subject)).toBe(false);
    const reopened = await PDFDocument.load(result, { updateMetadata: false });
    const info = reopened.context.lookup(reopened.context.trailerInfo.Info, PDFDict);
    expect(info.has(PDFName.of('Subject'))).toBe(false);
    expect(info.has(PDFName.of('Keywords'))).toBe(false);
    expect(info.has(PDFName.of('Title'))).toBe(true);
  });

  it('writes the old text nowhere: not in a leftover object, not in the XMP packet', async () => {
    const dump = await dig(await edited(await makeDescribedPdf()));
    for (const old of [
      SECRETS.title,
      SECRETS.author,
      SECRETS.subject,
      SECRETS.keywords,
      SECRETS.creator,
      SECRETS.producer,
      SECRETS.xmpOnly,
    ]) {
      expect(mentions(dump, old), old).toBe(false);
    }
    expect(mentions(dump, 'New title')).toBe(true);
    // what the tool has no field for stays
    expect(mentions(dump, SECRETS.custom)).toBe(true);
  });

  it('rewrites the XMP packet to say the same as the fields, and viewers that read it agree', async () => {
    const result = await edited(await makeDescribedPdf());
    const found = await report(result);
    expect(found.xmp?.unreadable).toBe(false);
    const byName = new Map(
      found.xmp?.properties.map((property) => [property.name, property.value]),
    );
    expect(byName.get('dc:title')).toBe('New title');
    expect(byName.get('dc:creator')).toBe('New author');
    expect(byName.get('dc:description')).toBe('New subject');
    expect(byName.get('pdf:Keywords')).toBe('new, keywords');
    expect(byName.get('pdf:Producer')).toBe('New producer');
    expect(byName.get('xmp:CreatorTool')).toBe('New creator');
    expect(byName.get('xmp:CreateDate')).toBe('2024-05-03T14:22:10+02:00');
    expect(byName.get('xmp:ModifyDate')).toBe('2024-05-04T00:00:00');
    expect(byName.has('ex:Secret')).toBe(false);
    const viewer = await pdfJsMetadata(result);
    expect(viewer.xmp.get('dc:title')).toBe('New title');
    expect(viewer.xmp.get('dc:creator')).toBe('New author');
    expect(viewer.xmp.get('pdf:keywords')).toBe('new, keywords');
  });

  it('does not make an XMP packet for a file that had none, and does not put one back after the fields are emptied', async () => {
    const without = await edited(await makeDescribedPdf({ xmp: false }));
    expect((await report(without)).xmp).toBeUndefined();
    const empty: Fields = {
      title: '',
      author: '',
      subject: '',
      keywords: '',
      creator: '',
      producer: '',
    };
    const blank = await report(await edited(await makeDescribedPdf(), empty));
    expect(blank.fields).toEqual(empty);
    const names = blank.xmp?.properties.map((property) => property.name);
    expect(names).toEqual(['dc:format', 'xmp:CreateDate', 'xmp:ModifyDate']);
  });

  it('stamps nothing on its own: no producer, no date, when the fields are empty', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const empty: Fields = {
      title: '',
      author: '',
      subject: '',
      keywords: '',
      creator: '',
      producer: '',
    };
    const found = await report(await edited(new Uint8Array(await document.save()), empty));
    expect(found.fields).toEqual(empty);
    expect(found.created).toBeUndefined();
    expect(found.modified).toBeUndefined();
    expect(found.other).toEqual([]);
  });

  it('makes an information dictionary for a file that has none', async () => {
    const result = await edited(await makeDescribedPdf({ info: false, xmp: false }));
    expect((await report(result)).fields).toEqual(FIELDS);
  });

  it('writes text the XMP packet cannot hold safely: markup, quotes, emoji; and drops forbidden characters', async () => {
    const odd = `<b>"A" & 'B'</b> 😀 ${String.fromCharCode(1)}x${String.fromCharCode(0xfffe)}`;
    const result = await edited(await makeDescribedPdf(), { ...FIELDS, title: odd, author: 'ü' });
    const found = await report(result);
    expect(found.fields.title).toBe(odd);
    expect(found.xmp?.unreadable).toBe(false);
    expect(found.xmp?.properties.find((property) => property.name === 'dc:title')?.value).toBe(
      `<b>"A" & 'B'</b> 😀 x`,
    );
    expect((await pdfJsMetadata(result)).xmp.get('dc:title')).toBe(`<b>"A" & 'B'</b> 😀 x`);
  });

  it('keeps pages, an outline and a form: an edit is not a rebuild', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage([111, 100]);
    document.addPage([222, 100]);
    document.getForm().createTextField('name').addToPage(document.getPage(0));
    const outlines = document.context.register(
      document.context.obj({ Type: 'Outlines', Count: 0 }),
    );
    document.catalog.set(PDFName.of('Outlines'), outlines);
    const result = await edited(new Uint8Array(await document.save()));
    const reopened = await PDFDocument.load(result, { updateMetadata: false });
    expect(reopened.getPageCount()).toBe(2);
    expect(
      reopened
        .getForm()
        .getFields()
        .map((field) => field.getName()),
    ).toEqual(['name']);
    expect(reopened.catalog.has(PDFName.of('Outlines'))).toBe(true);
  });

  it('works for a file with object streams too', async () => {
    const result = await edited(await makeDescribedPdf({ objectStreams: true }));
    expect((await report(result)).fields.title).toBe('New title');
    expect(mentions(await dig(result), SECRETS.title)).toBe(false);
  });

  it('refuses a file that is encrypted, damaged or over the memory guard', async () => {
    const run = (file: Blob): ReturnType<typeof editMetadata> =>
      editMetadata({ kind: 'edit', file, fields: FIELDS });
    expect(await run(blob(await makeEncryptedPdf()))).toEqual({
      kind: 'edit',
      ok: false,
      issue: 'encrypted',
    });
    expect(await run(new Blob(['junk']))).toEqual({ kind: 'edit', ok: false, issue: 'broken' });
    const huge = new Blob([]);
    Object.defineProperty(huge, 'size', { value: MAX_TOTAL_INPUT_BYTES + 1 });
    expect(await run(huge)).toEqual({ kind: 'edit', ok: false, issue: 'too-large' });
  });
});

describe('what an older version of a file leaves behind', () => {
  it('is gone from an edited copy: an orphaned former info dictionary and XMP packet', async () => {
    const document = await PDFDocument.load(await makeDescribedPdf(), { updateMetadata: false });
    const { context } = document;
    context.register(context.obj({ Author: PDFString.of('Former-Author-Orphan') }));
    context.register(
      context.stream('<x:xmpmeta>Former-Packet-Orphan</x:xmpmeta>', { Type: 'Metadata' }),
    );
    const withOrphans = new Uint8Array(await document.save({ useObjectStreams: false }));
    const before = Buffer.from(withOrphans).toString('latin1');
    expect(before).toContain('Former-Packet-Orphan');
    const result = await edited(withOrphans);
    const dump = await dig(result);
    expect(dump).not.toContain('Former-Packet-Orphan');
    expect(mentions(dump, 'Former-Author-Orphan')).toBe(false);
    expect(Buffer.from(result).toString('latin1')).not.toContain('Former-Packet-Orphan');
  });
});

describe('stripMetadata', () => {
  it('takes the information dictionary, the XMP, the private data and the ID out of the file', async () => {
    for (const objectStreams of [false, true]) {
      const result = await stripped(await makeDescribedPdf({ objectStreams }));
      const found = await report(result);
      expect(found.fields).toEqual({
        title: '',
        author: '',
        subject: '',
        keywords: '',
        creator: '',
        producer: '',
      });
      expect(found.other).toEqual([]);
      expect(found.created).toBeUndefined();
      expect(found.modified).toBeUndefined();
      expect(found.xmp).toBeUndefined();
      expect(found.privateData).toBe(0);
      expect(found.hasId).toBe(false);
      expect(found.pageCount).toBe(2);
    }
  });

  it('leaves nothing of it in any object of the file, also not inside an object stream', async () => {
    const original = await makeDescribedPdf({ objectStreams: true });
    expect(mentions(await dig(original), SECRETS.title)).toBe(true);
    const dump = await dig(await stripped(original));
    for (const secret of Object.values(SECRETS)) {
      expect(mentions(dump, secret), secret).toBe(false);
    }
    expect(dump).not.toContain('PieceInfo');
    expect(dump).not.toContain('/Info');
    expect(dump).not.toContain('/Metadata');
  });

  it('is read by pdf.js as a file without metadata', async () => {
    const viewer = await pdfJsMetadata(await stripped(await makeDescribedPdf()));
    expect(viewer.info['Title']).toBeUndefined();
    expect(viewer.xmp.size).toBe(0);
  });

  it('removes the metadata of pages and pictures too (any dictionary), and the last-modified dates', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const xmp = document.context.register(
      document.context.stream('<x:xmpmeta xmlns:x="adobe:ns:meta/">Page-Meta-Secret</x:xmpmeta>', {
        Type: 'Metadata',
      }),
    );
    document.getPage(0).node.set(PDFName.of('Metadata'), xmp);
    document.getPage(0).node.set(PDFName.of('LastModified'), PDFString.of('D:20200101'));
    const image = document.context.register(
      document.context.stream(new Uint8Array(4), {
        Type: 'XObject',
        Subtype: 'Image',
        Metadata: xmp,
      }),
    );
    document.getPage(0).node.set(PDFName.of('Thumb'), image);
    const dump = await dig(
      await stripped(new Uint8Array(await document.save({ useObjectStreams: false }))),
    );
    expect(dump).not.toContain('Page-Meta-Secret');
    expect(dump).not.toContain('LastModified');
    expect(dump).not.toContain('/Metadata');
  });

  it('removes objects that nothing reaches any more, also the ones a stripped entry pointed at', async () => {
    const original = await makeDescribedPdf();
    const before = await PDFDocument.load(original, { updateMetadata: false });
    const after = await PDFDocument.load(await stripped(original), { updateMetadata: false });
    expect(after.context.enumerateIndirectObjects().length).toBeLessThan(
      before.context.enumerateIndirectObjects().length,
    );
  });

  it('removes the keys inside dictionaries written directly into an array, and counts them', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const { context } = document;
    const direct = context.obj({
      Subtype: 'Text',
      PieceInfo: { App: 'Direct-Private-Secret' },
      LastModified: PDFString.of('D:2020'),
    });
    document.getPage(0).node.set(PDFName.of('Annots'), context.obj([direct]));
    const original = new Uint8Array(await document.save({ useObjectStreams: false }));
    expect((await report(original)).privateData).toBe(1);
    const dump = await dig(await stripped(original));
    expect(dump).not.toContain('Direct-Private-Secret');
    expect(dump).not.toContain('LastModified');
  });

  it('works for a file that has nothing to strip', async () => {
    const result = await stripped(await makePdf(2));
    expect((await report(result)).pageCount).toBe(2);
  });

  it('refuses a file that is encrypted, damaged or over the memory guard', async () => {
    const run = (file: Blob): ReturnType<typeof stripMetadata> =>
      stripMetadata({ kind: 'strip', file });
    expect(await run(blob(await makeEncryptedPdf()))).toEqual({
      kind: 'strip',
      ok: false,
      issue: 'encrypted',
    });
    expect(await run(new Blob(['junk']))).toEqual({ kind: 'strip', ok: false, issue: 'broken' });
    const huge = new Blob([]);
    Object.defineProperty(huge, 'size', { value: MAX_TOTAL_INPUT_BYTES + 1 });
    expect(await run(huge)).toEqual({ kind: 'strip', ok: false, issue: 'too-large' });
  });
});

describe('removeUnreachable', () => {
  it('keeps what the catalog, the page tree and the other roots reach and drops the rest', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const { context } = document;
    const orphan = context.register(context.obj({ Orphan: true }));
    const chained = context.register(context.obj({ Next: orphan }));
    const kept = context.register(
      context.obj({ Kept: [context.register(context.obj({ Deep: true }))] }),
    );
    document.catalog.set(PDFName.of('Kept'), kept);
    const beforeCount = context.enumerateIndirectObjects().length;
    expect(removeUnreachable(context)).toBe(2);
    expect(context.enumerateIndirectObjects()).toHaveLength(beforeCount - 2);
    expect(context.lookup(orphan)).toBeUndefined();
    expect(context.lookup(chained)).toBeUndefined();
    expect(context.lookup(kept)).toBeDefined();
    expect(removeUnreachable(context)).toBe(0);
  });

  it('survives an array of more entries than an argument list can hold', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const { context } = document;
    const items = Array.from({ length: 200_000 }, () => context.obj(1));
    document.catalog.set(PDFName.of('Big'), context.obj(items));
    expect(removeUnreachable(context)).toBe(0);
  });

  it('follows references through streams and arrays and survives a reference to an object that is gone', async () => {
    const document = await PDFDocument.create({ updateMetadata: false });
    document.addPage();
    const { context } = document;
    const leaf = context.register(context.obj({ Leaf: true }));
    const stream = context.register(context.stream('x', { Via: leaf }));
    document.catalog.set(PDFName.of('S'), context.obj([stream]));
    document.catalog.set(PDFName.of('Dangling'), context.obj({ Gone: { objectNumber: 999 } }));
    expect(removeUnreachable(context)).toBe(0);
    expect(context.lookup(leaf)).toBeDefined();
  });
});
