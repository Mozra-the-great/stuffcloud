import type * as Limits from '../src/pdf/limits.ts';
import { PDFArray, PDFDict, PDFDocument, PDFName, PDFString } from 'pdf-lib';
import { describe, expect, it, vi } from 'vitest';
import { buildPdfs, classify, inspectPdf, ownBuffer } from '../src/pdf/engine.ts';
import type { BuildOutput, BuiltFile } from '../src/pdf/types.ts';
import { dumpObjects, makePdf, rotationsOf, unreachableObjects } from './pdf-fixtures.ts';

// The edges of the PDF engine that the first measurement of mutation testing found open (#162):
// what `classify` takes for an error, the page limit, the annotation rules page by page, the
// messages of a bad request, and the buffer a result is moved in.

vi.mock('../src/pdf/limits.ts', async (importOriginal) => ({
  ...(await importOriginal<typeof Limits>()),
  // Three pages instead of 10 000: the edge is the same and a test does not write a huge file.
  MAX_TOTAL_PAGES: 3,
}));

const pick = (index: number, turn = 0): { index: number; turn: number } => ({ index, turn });

function blob(bytes: Uint8Array<ArrayBuffer>): Blob {
  return new Blob([bytes], { type: 'application/pdf' });
}

async function buildFrom(
  source: Blob,
  pages: readonly { index: number; turn: number }[],
): Promise<BuildOutput> {
  return buildPdfs(
    {
      kind: 'build',
      sources: [source],
      outputs: [{ name: 'x.pdf', parts: [{ source: 0, pages }] }],
      withChecksums: false,
    },
    () => undefined,
  );
}

async function firstFile(
  source: Blob,
  pages: readonly { index: number; turn: number }[],
): Promise<BuiltFile> {
  const output = await buildFrom(source, pages);
  const file = output.ok ? output.files[0] : undefined;
  if (file === undefined) {
    throw new Error('the build did not make a file');
  }
  return file;
}

describe('classify', () => {
  it.each([
    ['a text that says so', 'the document is encrypted', 'encrypted'],
    ['an object with a message that says so', { message: 'File is ENCRYPTED' }, 'encrypted'],
    ['a text', 'boom', 'broken'],
    ['an object with another message', { message: 'boom' }, 'broken'],
    ['an object without a message', {}, 'broken'],
    ['null', null, 'broken'],
    ['undefined', undefined, 'broken'],
    ['a number', 42, 'broken'],
    // Only a text or the message of an object is read: not a symbol, not the source of a function.
    ['a symbol', Symbol('encrypted'), 'broken'],
    [
      'a function named like it',
      function encrypted(): void {
        // Nothing: only its name is the point.
      },
      'broken',
    ],
    ['a memory error', new RangeError('Array buffer allocation failed'), 'out-of-memory'],
    ['another range error', new RangeError('nothing to see'), 'broken'],
  ] as const)('reads %s', (_name, error, issue) => {
    expect(classify(error)).toBe(issue);
  });
});

describe('inspectPdf: the page limit', () => {
  it('opens a file with exactly as many pages as allowed and refuses one more', async () => {
    expect(await inspectPdf(blob(await makePdf(3)))).toMatchObject({ ok: true, pageCount: 3 });
    expect(await inspectPdf(blob(await makePdf(4)))).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'too-large',
    });
  });
});

/** A two-page PDF whose first page has the given annotations (the second page is what a link may point at). */
async function withAnnotations(
  make: (document: PDFDocument) => Record<string, unknown>[],
): Promise<Blob> {
  const document = await PDFDocument.load(await makePdf(2));
  const { context } = document;
  const refs = make(document).map((entry) => context.register(context.obj(entry as never)));
  document.getPage(0).node.set(PDFName.of('Annots'), context.obj(refs));
  return blob(new Uint8Array(await document.save({ useObjectStreams: false })));
}

/** The annotations of the first page of a PDF, or `undefined` when the page has no `Annots` entry. */
async function annotationsOf(bytes: Uint8Array): Promise<PDFDict[] | undefined> {
  const { node } = (await PDFDocument.load(bytes)).getPage(0);
  if (!node.has(PDFName.of('Annots'))) {
    return undefined;
  }
  const annots = node.lookup(PDFName.of('Annots'), PDFArray);
  return Array.from({ length: annots.size() }, (_, at) => annots.lookup(at, PDFDict));
}

const RECT = [0, 0, 1, 1];

describe('buildPdfs: annotations', () => {
  it.each([
    'Text',
    'FreeText',
    'Line',
    'Square',
    'Circle',
    'Polygon',
    'PolyLine',
    'Highlight',
    'Underline',
    'Squiggly',
    'StrikeOut',
    'Stamp',
    'Caret',
    'Ink',
  ])('keeps a %s annotation', async (subtype) => {
    const source = await withAnnotations(() => [{ Type: 'Annot', Subtype: subtype, Rect: RECT }]);
    const { bytes } = await firstFile(source, [pick(0)]);
    const kept = await annotationsOf(bytes);
    expect(kept).toHaveLength(1);
    expect(kept?.[0]?.lookup(PDFName.of('Subtype'), PDFName).decodeText()).toBe(subtype);
  });

  it('cuts every tie of a web link to other pages and to scripts', async () => {
    const source = await withAnnotations((document) => [
      {
        Type: 'Annot',
        Subtype: 'Link',
        Rect: RECT,
        A: { S: 'URI', URI: PDFString.of('https://example.org/') },
        Parent: document.getPage(1).ref,
        P: document.getPage(1).ref,
        AA: { E: { S: 'JavaScript', JS: PDFString.of('app.alert(1)') } },
      },
    ]);
    const { bytes } = await firstFile(source, [pick(0)]);
    const [link] = (await annotationsOf(bytes)) ?? [];
    expect(link).toBeDefined();
    for (const key of ['Parent', 'P', 'AA']) {
      expect(link?.has(PDFName.of(key)), key).toBe(false);
    }
    expect(link?.has(PDFName.of('A'))).toBe(true);
    expect(await unreachableObjects(bytes)).toBe(0);
    expect(await dumpObjects(bytes)).not.toContain('JavaScript');
  });

  it('drops a link whose action has no type or one that is not a name', async () => {
    const source = await withAnnotations(() => [
      { Type: 'Annot', Subtype: 'Link', Rect: RECT, A: {} },
      { Type: 'Annot', Subtype: 'Link', Rect: RECT, A: { S: PDFString.of('URI') } },
    ]);
    const { bytes } = await firstFile(source, [pick(0)]);
    // Both are gone, and so is the entry that listed them.
    expect(await annotationsOf(bytes)).toBeUndefined();
  });

  it('leaves no Annots entry when every annotation of the page is dropped, and keeps one when one stays', async () => {
    const dropped = await withAnnotations(() => [
      { Type: 'Annot', Subtype: 'FileAttachment', Rect: RECT },
      { Type: 'Annot', Rect: RECT },
    ]);
    expect(await annotationsOf((await firstFile(dropped, [pick(0)])).bytes)).toBeUndefined();
    const mixed = await withAnnotations(() => [
      { Type: 'Annot', Subtype: 'FileAttachment', Rect: RECT },
      { Type: 'Annot', Subtype: 'Square', Rect: RECT },
    ]);
    expect(await annotationsOf((await firstFile(mixed, [pick(0)])).bytes)).toHaveLength(1);
  });
});

describe('buildPdfs: rotation', () => {
  it('leaves a page without a turn as it is, odd values of the file included', async () => {
    const source = blob(
      await makePdf([
        { width: 100, rotation: -90 },
        { width: 101, rotation: 90 },
        { width: 102, rotation: 450 },
      ]),
    );
    const { bytes } = await firstFile(source, [pick(0), pick(1), pick(2)]);
    expect(await rotationsOf(bytes)).toEqual([-90, 90, 450]);
  });

  it('adds a turn to the rotation the file has, normalised', async () => {
    const source = blob(
      await makePdf([
        { width: 100, rotation: -90 },
        { width: 101, rotation: 90 },
      ]),
    );
    const { bytes } = await firstFile(source, [pick(0, 90), pick(1, 270)]);
    expect(await rotationsOf(bytes)).toEqual([0, 0]);
  });
});

describe('buildPdfs: a bad request', () => {
  const request = async (
    sources: readonly Blob[],
    pages: readonly { index: number; turn: number }[],
    source = 0,
  ): Promise<BuildOutput> =>
    buildPdfs(
      {
        kind: 'build',
        sources,
        outputs: [{ name: 'x.pdf', parts: [{ source, pages }] }],
        withChecksums: false,
      },
      () => undefined,
    );

  it('says which page number is not one', async () => {
    const source = blob(await makePdf(2));
    await expect(request([source], [pick(-1)])).rejects.toThrow(
      new TypeError('x.pdf: -1 is not a page number'),
    );
    await expect(request([source], [pick(0.5)])).rejects.toThrow(
      new TypeError('x.pdf: 0.5 is not a page number'),
    );
  });

  it('says which turn is not allowed', async () => {
    const source = blob(await makePdf(2));
    await expect(request([source], [pick(0, 45)])).rejects.toThrow(
      new TypeError('x.pdf: a turn of 45 degrees is not allowed'),
    );
    await expect(request([source], [pick(0, 360)])).rejects.toThrow(
      new TypeError('x.pdf: a turn of 360 degrees is not allowed'),
    );
  });

  it('says which page the source does not have: the one after the last is the first to fail', async () => {
    const source = blob(await makePdf(2));
    expect((await request([source], [pick(1)])).ok).toBe(true);
    await expect(request([source], [pick(2)])).rejects.toThrow(
      new TypeError('x.pdf: page 3 does not exist in source 0'),
    );
  });

  it('says which source is not there', async () => {
    const source = blob(await makePdf(1));
    await expect(request([source], [pick(0)], 3)).rejects.toThrow(
      new TypeError('there is no source 3'),
    );
    await expect(request([], [pick(0)])).rejects.toThrow(new TypeError('there is no source 0'));
  });
});

describe('ownBuffer', () => {
  it('moves a view that is a whole buffer without a copy', () => {
    const bytes = new Uint8Array([1, 2, 3]);
    const own = ownBuffer(bytes);
    expect(own.buffer).toBe(bytes.buffer);
    expect([...own]).toEqual([1, 2, 3]);
  });

  it('copies a part of a buffer, from the start or from the middle', () => {
    const buffer = new ArrayBuffer(6);
    new Uint8Array(buffer).set([1, 2, 3, 4, 5, 6]);
    const head = ownBuffer(new Uint8Array(buffer, 0, 3));
    expect([...head]).toEqual([1, 2, 3]);
    expect(head.buffer).not.toBe(buffer);
    expect(head.buffer.byteLength).toBe(3);
    const middle = ownBuffer(new Uint8Array(buffer, 2, 3));
    expect([...middle]).toEqual([3, 4, 5]);
    expect(middle.buffer).not.toBe(buffer);
    expect(middle.buffer.byteLength).toBe(3);
  });

  it('copies bytes in a shared buffer, which cannot be moved', () => {
    const shared = new SharedArrayBuffer(3);
    new Uint8Array(shared).set([7, 8, 9]);
    const own = ownBuffer(new Uint8Array(shared));
    expect([...own]).toEqual([7, 8, 9]);
    expect(own.buffer).toBeInstanceOf(ArrayBuffer);
  });
});
