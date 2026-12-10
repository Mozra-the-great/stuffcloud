import {
  PDFArray,
  PDFDict,
  PDFDocument,
  PDFName,
  PDFNumber,
  PDFStream,
  type PDFRef,
} from 'pdf-lib';
import { describe, expect, it } from 'vitest';
import { keyOf } from '../../src/pdf/graph.ts';
import {
  countReferences,
  placedSizes,
  READ_LIMITS,
  type PlacedSize,
} from '../../src/tools/pdf-compress/placements.ts';

/** A document under construction: pictures, forms and pages are made with these, then the document is saved and read again (as the tool reads a file). */
class Builder {
  readonly document: Promise<PDFDocument>;
  constructor() {
    this.document = PDFDocument.create();
  }

  async picture(width = 100, height = 100): Promise<PDFRef> {
    const { context } = await this.document;
    return context.register(
      context.stream(new Uint8Array(8), {
        Type: 'XObject',
        Subtype: 'Image',
        Width: width,
        Height: height,
        ColorSpace: 'DeviceGray',
        BitsPerComponent: 8,
      }),
    );
  }

  async form(
    content: string,
    xobjects: Record<string, PDFRef>,
    extra: Record<string, unknown> = {},
    resources = true,
  ): Promise<PDFRef> {
    const { context } = await this.document;
    return context.register(
      context.stream(content, {
        Type: 'XObject',
        Subtype: 'Form',
        BBox: [0, 0, 1000, 1000],
        ...(resources ? { Resources: { XObject: xobjects } } : {}),
        ...extra,
      }),
    );
  }

  async page(
    content: string | readonly string[],
    xobjects: Record<string, PDFRef>,
    options: { readonly flate?: boolean } = {},
  ): Promise<void> {
    const document = await this.document;
    const { context } = document;
    const page = document.addPage([600, 800]);
    page.node.set(PDFName.of('Resources'), context.obj({ XObject: xobjects }));
    const make = (text: string): PDFRef =>
      context.register(options.flate === true ? context.flateStream(text) : context.stream(text));
    page.node.set(
      PDFName.of('Contents'),
      typeof content === 'string' ? make(content) : context.obj(content.map(make)),
    );
  }

  /** The document as a file read again: every stream is a raw stream, as in a real file. */
  async built(): Promise<PDFDocument> {
    const document = await this.document;
    return PDFDocument.load(await document.save({ useObjectStreams: false }));
  }
}

function sizeOf(sizes: Map<string, PlacedSize> | undefined, ref: PDFRef): PlacedSize | undefined {
  return sizes?.get(keyOf(ref));
}

describe('placedSizes: pictures on pages', () => {
  it('reads the size a picture is drawn at from the matrix in front of Do', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page('q 200 0 0 100 10 10 cm /Im1 Do Q', { Im1: picture });
    const sizes = placedSizes(await builder.built());
    expect(sizeOf(sizes, picture)).toEqual({ width: 200, height: 100 });
  });

  it('measures the sides of the unit square, so a turned picture has its width and height by length', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page('0 100 -50 0 0 0 cm /Im1 Do', { Im1: picture });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({
      width: 100,
      height: 50,
    });
    const skew = new Builder();
    const slanted = await skew.picture();
    await skew.page('30 40 0 10 0 0 cm /Im1 Do', { Im1: slanted });
    expect(sizeOf(placedSizes(await skew.built()), slanted)).toEqual({ width: 50, height: 10 });
  });

  it('combines the matrices of nested q and cm, and a Q takes the last one back', async () => {
    const builder = new Builder();
    const first = await builder.picture();
    const second = await builder.picture();
    await builder.page('q 2 0 0 2 0 0 cm q 50 0 0 25 0 0 cm /A Do Q /B Do Q /B Do', {
      A: first,
      B: second,
    });
    const sizes = placedSizes(await builder.built());
    expect(sizeOf(sizes, first)).toEqual({ width: 100, height: 50 });
    // Drawn with the matrix 2 0 0 2 (inside the outer q) and, after the last Q, with none: the largest counts.
    expect(sizeOf(sizes, second)).toEqual({ width: 2, height: 2 });
  });

  it('ignores a Q that has no q in front of it', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page('Q Q 3 0 0 3 0 0 cm /Im1 Do', { Im1: picture });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 3, height: 3 });
  });

  it('takes the largest size when a picture is drawn several times, on one page or on several', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page('q 10 0 0 90 0 0 cm /Im1 Do Q q 80 0 0 20 0 0 cm /Im1 Do Q', {
      Im1: picture,
    });
    await builder.page('q 30 0 0 30 0 0 cm /Im1 Do Q', { Im1: picture });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({
      width: 80,
      height: 90,
    });
  });

  it('reads an array of streams as one page description, and a compressed stream', async () => {
    const together = new Builder();
    const other = await together.picture();
    await together.page(['q 7 0 0 5 0 0 cm', '/Im1 Do', 'Q'], { Im1: other }, { flate: true });
    expect(sizeOf(placedSizes(await together.built()), other)).toEqual({ width: 7, height: 5 });
  });

  it('does not carry the numbers in front of an operator from one stream to the next', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page(['1 0 0', '1 5 5 cm /Im1 Do'], { Im1: picture });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 1, height: 1 });
  });

  it('has no size for a picture that is in the resources but never drawn, or drawn by a name it does not have', async () => {
    const builder = new Builder();
    const unused = await builder.picture();
    const drawn = await builder.picture();
    await builder.page('q 5 0 0 5 0 0 cm /Missing Do /Drawn Do Q', {
      Unused: unused,
      Drawn: drawn,
    });
    const sizes = placedSizes(await builder.built());
    expect(sizeOf(sizes, unused)).toBeUndefined();
    expect(sizeOf(sizes, drawn)).toEqual({ width: 5, height: 5 });
  });

  it('reads a page without resources or without content as drawing nothing', async () => {
    const document = await PDFDocument.create();
    document.addPage([100, 100]);
    const second = document.addPage([100, 100]);
    second.node.set(PDFName.of('Contents'), document.context.stream('q Q'));
    const sizes = placedSizes(await PDFDocument.load(await document.save()));
    expect(sizes?.size).toBe(0);
  });

  it('uses the resources a page inherits from its page tree', async () => {
    const document = await PDFDocument.create();
    const { context } = document;
    const picture = context.register(
      context.stream(new Uint8Array(4), { Type: 'XObject', Subtype: 'Image', Width: 4, Height: 4 }),
    );
    const page = document.addPage([100, 100]);
    page.node.set(
      PDFName.of('Contents'),
      context.register(context.stream('9 0 0 9 0 0 cm /Im1 Do')),
    );
    page.node.delete(PDFName.of('Resources'));
    document.catalog
      .lookup(PDFName.of('Pages'), PDFDict)
      .set(PDFName.of('Resources'), context.obj({ XObject: { Im1: picture } }));
    const reloaded = await PDFDocument.load(await document.save());
    expect(sizeOf(placedSizes(reloaded), picture)).toEqual({ width: 9, height: 9 });
  });
});

describe('placedSizes: forms', () => {
  it('multiplies the matrix of the form and the matrix it is drawn with into the picture inside', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const form = await builder.form(
      '100 0 0 100 0 0 cm /Im1 Do',
      { Im1: picture },
      {
        Matrix: [0.5, 0, 0, 0.5, 0, 0],
      },
    );
    await builder.page('q 2 0 0 2 0 0 cm /Fm1 Do Q', { Fm1: form });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({
      width: 100,
      height: 100,
    });
  });

  it('takes the identity for a form matrix that is not six numbers', async () => {
    for (const matrix of [[1, 2, 3], [1, 0, 0, 1, 0, 'x'], 'no']) {
      const builder = new Builder();
      const picture = await builder.picture();
      const form = await builder.form(
        '10 0 0 10 0 0 cm /Im1 Do',
        { Im1: picture },
        {
          Matrix: matrix,
        },
      );
      await builder.page('/Fm1 Do', { Fm1: form });
      expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({
        width: 10,
        height: 10,
      });
    }
  });

  it('reads every drawing of a form with the matrix of that drawing', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const form = await builder.form('/Im1 Do', { Im1: picture });
    await builder.page('q 10 0 0 10 0 0 cm /Fm1 Do Q q 40 0 0 20 0 0 cm /Fm1 Do Q', { Fm1: form });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 40, height: 20 });
  });

  it('lets a form without resources use those of the page that draws it', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const form = await builder.form('6 0 0 6 0 0 cm /Im1 Do', {}, {}, false);
    await builder.page('/Fm1 Do', { Fm1: form, Im1: picture });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 6, height: 6 });
  });

  it('reads forms inside forms, and a form that draws itself or another that draws it back adds nothing twice', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const { context } = await builder.document;
    const outer = context.nextRef();
    const inner = context.nextRef();
    const resources = (target: PDFRef, name: string): { XObject: Record<string, PDFRef> } => ({
      XObject: { [name]: target, Im1: picture },
    });
    context.assign(
      outer,
      context.stream('2 0 0 2 0 0 cm /Inner Do /Im1 Do', {
        Type: 'XObject',
        Subtype: 'Form',
        BBox: [0, 0, 10, 10],
        Resources: resources(inner, 'Inner'),
      }),
    );
    context.assign(
      inner,
      context.stream('3 0 0 3 0 0 cm /Outer Do /Im1 Do', {
        Type: 'XObject',
        Subtype: 'Form',
        BBox: [0, 0, 10, 10],
        Resources: resources(outer, 'Outer'),
      }),
    );
    await builder.page('/Outer Do', { Outer: outer });
    // The picture is drawn by the outer form (2 x), by the inner form inside it (6 x), and by the inner form again (the outer one is being read: 0).
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 6, height: 6 });
  });

  it('does not read a form deeper than the limit and says the reading is incomplete', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    let inner = await builder.form('/Im1 Do', { Im1: picture });
    for (let level = 0; level < 3; level += 1) {
      inner = await builder.form('/Next Do', { Next: inner });
    }
    await builder.page('/Top Do', { Top: inner });
    const document = await builder.built();
    // Four forms deep from the page: the page is depth 0, its form depth 1, and the picture sits in the fourth.
    expect(placedSizes(document, { ...READ_LIMITS, depth: 4 })).toBeDefined();
    expect(placedSizes(document, { ...READ_LIMITS, depth: 3 })).toBeUndefined();
  });

  it('draws a form that is not an image or a form as nothing', async () => {
    const builder = new Builder();
    const { context } = await builder.document;
    const other = context.register(context.stream('q Q', { Type: 'XObject', Subtype: 'PS' }));
    const bare = context.register(context.stream('q Q'));
    const picture = await builder.picture();
    await builder.page('/Ps Do /Bare Do /Im1 Do', { Ps: other, Bare: bare, Im1: picture });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 1, height: 1 });
  });

  it('ignores a resource entry that is not a reference, and an object that is not a stream', async () => {
    const builder = new Builder();
    const { context } = await builder.document;
    const picture = await builder.picture();
    const notStream = context.register(context.obj([1, 2, 3]));
    const document = await builder.document;
    const page = document.addPage([100, 100]);
    page.node.set(
      PDFName.of('Resources'),
      context.obj({ XObject: { Im1: picture, Odd: notStream, Direct: 5 } }),
    );
    page.node.set(
      PDFName.of('Contents'),
      context.register(context.stream('/Odd Do /Direct Do /Im1 Do')),
    );
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 1, height: 1 });
  });
});

describe('placedSizes: when a size cannot be trusted', () => {
  it('leaves out a picture that something else in the file refers to too', async () => {
    const builder = new Builder();
    const alone = await builder.picture();
    const shared = await builder.picture();
    const document = await builder.document;
    const { context } = document;
    await builder.page('5 0 0 5 0 0 cm /A Do /B Do', { A: alone, B: shared });
    const page = document.getPage(0);
    // A second use the reader does not follow: an annotation's appearance, drawn at an unknown size.
    page.node.set(
      PDFName.of('Annots'),
      context.obj([
        context.obj({ Type: 'Annot', Subtype: 'Stamp', Rect: [0, 0, 1, 1], AP: { N: shared } }),
      ]),
    );
    const sizes = placedSizes(await builder.built());
    expect(sizeOf(sizes, alone)).toEqual({ width: 5, height: 5 });
    expect(sizeOf(sizes, shared)).toBeUndefined();
  });

  it('keeps a picture that two pages list in separate resource dictionaries, and one that a shared dictionary lists once', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page('4 0 0 4 0 0 cm /Im1 Do', { Im1: picture });
    await builder.page('8 0 0 8 0 0 cm /Im1 Do', { Im1: picture });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 8, height: 8 });

    const shared = new Builder();
    const one = await shared.picture();
    const document = await shared.document;
    const { context } = document;
    const xobjects = context.register(context.obj({ Im1: one }));
    for (const size of [3, 6]) {
      const page = document.addPage([100, 100]);
      page.node.set(PDFName.of('Resources'), context.obj({ XObject: xobjects }));
      page.node.set(
        PDFName.of('Contents'),
        context.register(context.stream(`${String(size)} 0 0 ${String(size)} 0 0 cm /Im1 Do`)),
      );
    }
    expect(sizeOf(placedSizes(await shared.built()), one)).toEqual({ width: 6, height: 6 });
  });

  it('gives up on a page description that cannot be decoded', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const document = await builder.document;
    await builder.page('q Q', { Im1: picture });
    document
      .getPage(0)
      .node.set(
        PDFName.of('Contents'),
        document.context.register(document.context.stream('abc', { Filter: 'Unknown' })),
      );
    expect(placedSizes(await builder.built())).toBeUndefined();
  });

  it('gives up on a document whose streams are not the raw streams of a file read from disk', async () => {
    const document = await PDFDocument.create();
    const page = document.addPage([100, 100]);
    page.drawRectangle({ x: 0, y: 0, width: 10, height: 10 });
    expect(placedSizes(document)).toBeUndefined();
  });

  it('gives up when the page descriptions are longer than the limit, and not at the limit itself', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const text = 'q 5 0 0 5 0 0 cm /Im1 Do Q';
    await builder.page(text, { Im1: picture });
    const document = await builder.built();
    expect(placedSizes(document, { ...READ_LIMITS, bytes: text.length })).toBeDefined();
    expect(placedSizes(document, { ...READ_LIMITS, bytes: text.length - 1 })).toBeUndefined();
  });

  it('counts the bytes of every stream of a document, not one', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page(['q', 'Q', '/Im1 Do'], { Im1: picture });
    await builder.page(['q', 'Q'], { Im1: picture });
    const document = await builder.built();
    // 1 + 1 + 7 + 1 + 1 bytes.
    expect(placedSizes(document, { ...READ_LIMITS, bytes: 11 })).toBeDefined();
    expect(placedSizes(document, { ...READ_LIMITS, bytes: 10 })).toBeUndefined();
  });

  it('gives up when pictures are drawn in more places than the limit, and not at the limit itself', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const form = await builder.form('/Im1 Do /Im1 Do', { Im1: picture });
    await builder.page('/Im1 Do /Fm1 Do', { Im1: picture, Fm1: form });
    const document = await builder.built();
    // One drawing on the page and two inside the form (each counted when the form is read and again when it is drawn).
    const needed = (() => {
      for (let limit = 0; limit < 20; limit += 1) {
        if (placedSizes(document, { ...READ_LIMITS, placements: limit }) !== undefined) {
          return limit;
        }
      }
      return -1;
    })();
    expect(needed).toBe(5);
    expect(placedSizes(document, { ...READ_LIMITS, placements: needed - 1 })).toBeUndefined();
    expect(placedSizes(document, { ...READ_LIMITS, placements: needed })).toBeDefined();
  });

  it('does not hide an error that is not about the file: it is thrown on', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page('/Im1 Do', { Im1: picture });
    const document = await builder.built();
    Object.defineProperty(document, 'getPages', {
      value: () => {
        throw new TypeError('not about the pages');
      },
    });
    expect(() => placedSizes(document)).toThrow('not about the pages');
  });
});

describe('placedSizes: reading the pages', () => {
  it('has the limits of ADR 0022 by default', () => {
    expect(READ_LIMITS).toEqual({ depth: 16, bytes: 256 * 1024 * 1024, placements: 500_000 });
  });

  it('reads the streams of a Contents array and skips an entry that is no stream', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page(['q 7 0 0 5 0 0 cm', '/Im1 Do Q'], { Im1: picture });
    const document = await builder.document;
    const { context } = document;
    const node = document.getPage(0).node;
    const contents = context.lookup(node.get(PDFName.of('Contents')), PDFArray);
    contents.insert(1, context.register(context.obj([1, 2])));
    contents.insert(1, PDFNumber.of(3));
    expect(sizeOf(placedSizes(await builder.built()), picture)).toEqual({ width: 7, height: 5 });
  });

  it('draws nothing on a page that has no resources, and when the resources have no XObject entry', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    await builder.page('/Im1 Do', { Im1: picture });
    const document = await builder.document;
    document.getPage(0).node.delete(PDFName.of('Resources'));
    expect(sizeOf(placedSizes(await builder.built()), picture)).toBeUndefined();
    const bare = new Builder();
    const other = await bare.picture();
    await bare.page('/Im1 Do', {});
    const second = await bare.document;
    second.getPage(0).node.set(PDFName.of('Resources'), second.context.obj({ Font: {} }));
    expect(placedSizes(await bare.built())?.size).toBe(0);
    expect(other).toBeDefined();
  });

  it('does not read what a stream that is no image and no form draws', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const { context } = await builder.document;
    const resources = { XObject: { Im1: picture } };
    const other = context.register(
      context.stream('/Im1 Do', { Type: 'XObject', Subtype: 'PS', Resources: resources }),
    );
    const untyped = context.register(context.stream('/Im1 Do', { Resources: resources }));
    await builder.page('/Ps Do /Bare Do', { Ps: other, Bare: untyped });
    expect(sizeOf(placedSizes(await builder.built()), picture)).toBeUndefined();
  });

  it('counts the bytes of a form once, however often it is drawn', async () => {
    const builder = new Builder();
    const picture = await builder.picture();
    const form = await builder.form('/Im1 Do', { Im1: picture });
    const page = '/Fm1 Do /Fm1 Do';
    await builder.page(page, { Fm1: form });
    const document = await builder.built();
    const total = page.length + '/Im1 Do'.length;
    expect(placedSizes(document, { ...READ_LIMITS, bytes: total })).toBeDefined();
    expect(placedSizes(document, { ...READ_LIMITS, bytes: total - 1 })).toBeUndefined();
  });

  it('takes a matrix of six finite numbers only, at every place', async () => {
    const wrong: unknown[] = [
      [1, 0, 0, 1, 0],
      [1, 0, 0, 1, 0, 0, 0],
      [1, 0, 0, 1, 0, 'x'],
      ['x', 0, 0, 1, 0, 0],
      [1, 'x', 0, 1, 0, 0],
      [1, 0, 'x', 1, 0, 0],
      [1, 0, 0, 'x', 0, 0],
      [1, 0, 0, 1, 'x', 0],
    ];
    for (const matrix of wrong) {
      const builder = new Builder();
      const picture = await builder.picture();
      const form = await builder.form(
        '10 0 0 10 0 0 cm /Im1 Do',
        { Im1: picture },
        { Matrix: matrix },
      );
      await builder.page('/Fm1 Do', { Fm1: form });
      expect(sizeOf(placedSizes(await builder.built()), picture), JSON.stringify(matrix)).toEqual({
        width: 10,
        height: 10,
      });
    }
    const odd = new Builder();
    const picture = await odd.picture();
    const form = await odd.form('10 0 0 10 0 0 cm /Im1 Do', { Im1: picture }, {});
    await odd.page('/Fm1 Do', { Fm1: form });
    const built = await odd.built();
    for (const value of [Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, Number.NaN]) {
      for (let place = 0; place < 6; place += 1) {
        const numbers = [2, 0, 0, 2, 0, 0];
        numbers[place] = value;
        const stream = built.context.lookup(form, PDFStream);
        stream.dict.set(PDFName.of('Matrix'), built.context.obj(numbers));
        expect(sizeOf(placedSizes(built), picture), `${String(value)} at ${String(place)}`).toEqual(
          {
            width: 10,
            height: 10,
          },
        );
      }
    }
  });
});

describe('countReferences', () => {
  it('counts the references to every object, in dictionaries, arrays and stream dictionaries, however deep', async () => {
    const document = await PDFDocument.create();
    const { context } = document;
    const target = context.register(context.obj({ A: 1 }));
    const other = context.register(context.obj({ B: 2 }));
    context.register(
      context.obj({
        One: target,
        Many: [target, [target, other]],
        Deep: { Deeper: { Ref: target } },
      }),
    );
    context.register(context.stream('x', { Ref: target }));
    const counts = countReferences(context);
    expect(counts.get(keyOf(target))).toBe(5);
    expect(counts.get(keyOf(other))).toBe(1);
    expect(counts.get('999 0')).toBeUndefined();
  });

  it('counts a reference that stands in a trailer-less, unreachable object too', async () => {
    const document = await PDFDocument.create();
    const { context } = document;
    const target = context.register(context.obj({}));
    context.register(context.obj({ Orphan: target }));
    expect(countReferences(context).get(keyOf(target))).toBe(1);
  });
});
