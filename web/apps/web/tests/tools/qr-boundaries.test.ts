import { encode } from 'uqr';
import { describe, expect, it } from 'vitest';
import { buildQr } from '../../src/tools/qr/check.ts';
import { MAX_TEXT_LENGTH, encodeMatrix, type QrMatrix } from '../../src/tools/qr/matrix.ts';
import {
  PAYLOAD_KINDS,
  WIFI_SECURITIES,
  contactPayload,
  type ContactFields,
} from '../../src/tools/qr/payload.ts';
import { encodePng } from '../../src/tools/qr/png.ts';
import { parseHexColor, rasterise, toRgba, toSvg, type Raster } from '../../src/tools/qr/render.ts';
import {
  BACKGROUND,
  MAGENTA_FINDER,
  QR_STYLES,
  QUIET_ZONE,
  RAW_MODULE,
  VIOLET_MODULE,
  buildScene,
  type Rect,
  type Scene,
} from '../../src/tools/qr/scene.ts';
import { SVG_NAMESPACE } from '../../src/app/svg-namespace.ts';

// What the other QR tests leave open (issue #162, StrykerJS survivors): the exact text of the SVG
// (several rectangles, several layers, fractions), the shape of a colour, the smallest scale, a
// picture with an index the palette lacks, the limit on the text and the error correction level that
// is asked for, the lists of kinds, securities and styles, the white space of every contact field, the
// cells of every layer of the stuffcloud style and the size of a palette.

const MODULE_SCENE: Scene = {
  side: 6,
  layers: [
    { color: '#ffffff', rects: [{ x: 0, y: 0, width: 6, height: 6 }] },
    {
      color: '#000000',
      rects: [
        { x: 1, y: 1.5, width: 2, height: 1 },
        { x: 4, y: 2, width: 1, height: 1 },
      ],
    },
  ],
};

describe('the SVG text', () => {
  it('writes every rectangle of every layer, one path per layer, and nothing between them', () => {
    expect(toSvg(MODULE_SCENE)).toBe(
      `<svg xmlns="${SVG_NAMESPACE}" viewBox="0 0 6 6" shape-rendering="crispEdges">` +
        '<path fill="#ffffff" d="M0 0h6v6h-6z"/>' +
        '<path fill="#000000" d="M1 1.5h2v1h-2zM4 2h1v1h-1z"/>' +
        '</svg>',
    );
  });

  it('cuts a number to three decimals and keeps none that are zero', () => {
    const scene: Scene = {
      side: 10,
      layers: [{ color: '#123456', rects: [{ x: 2 / 7, y: 1.0004, width: 0.5, height: 3 / 7 }] }],
    };
    expect(toSvg(scene)).toContain('d="M0.286 1h0.5v0.429h-0.5z"');
  });

  it('is an empty document body for a scene without layers', () => {
    expect(toSvg({ side: 3, layers: [] })).toBe(
      `<svg xmlns="${SVG_NAMESPACE}" viewBox="0 0 3 3" shape-rendering="crispEdges"></svg>`,
    );
  });
});

describe('a colour', () => {
  it('is #rrggbb in any case and nothing around it', () => {
    expect(parseHexColor('#000000')).toEqual([0, 0, 0]);
    expect(parseHexColor('#AbCdEf')).toEqual([0xab, 0xcd, 0xef]);
    expect(parseHexColor('#0a0b0c')).toEqual([10, 11, 12]);
    for (const bad of [
      'x#112233',
      '#112233x',
      ' #112233',
      '#112233 ',
      '#11223',
      '#1122334',
      '112233',
      '#11223g',
      '',
    ]) {
      expect(() => parseHexColor(bad), bad).toThrow('not a #rrggbb colour');
    }
  });
});

describe('the raster', () => {
  const scene: Scene = {
    side: 3,
    layers: [
      { color: '#ffffff', rects: [{ x: 0, y: 0, width: 3, height: 3 }] },
      { color: '#000000', rects: [{ x: 1, y: 1, width: 1, height: 1 }] },
    ],
  };

  it('takes one pixel per module', () => {
    const raster = rasterise(scene, 1);
    expect(raster.width).toBe(3);
    expect([...raster.pixels]).toEqual([0, 0, 0, 0, 1, 0, 0, 0, 0]);
  });

  it('refuses a scale that is not a whole number of at least 1', () => {
    for (const scale of [0, -1, 0.5, 1.5, Number.NaN]) {
      expect(() => rasterise(scene, scale), String(scale)).toThrow(RangeError);
    }
  });

  it('paints a pixel whose index the palette lacks white', () => {
    const raster: Raster = {
      width: 3,
      height: 1,
      palette: [[1, 2, 3]],
      pixels: Uint8Array.of(0, 1, 200),
    };
    expect([...toRgba(raster)]).toEqual([1, 2, 3, 255, 255, 255, 255, 255, 255, 255, 255, 255]);
  });
});

describe('the PNG palette', () => {
  const picture = (colors: number): Raster => ({
    width: 1,
    height: 1,
    palette: Array.from({ length: colors }, () => [1, 2, 3] as const),
    pixels: Uint8Array.of(0),
  });

  it('has 1 to 256 colours', async () => {
    await expect(encodePng(picture(1))).resolves.toBeInstanceOf(Uint8Array);
    await expect(encodePng(picture(256))).resolves.toBeInstanceOf(Uint8Array);
    await expect(encodePng(picture(0))).rejects.toThrow('1 to 256 colours, got 0');
    await expect(encodePng(picture(257))).rejects.toThrow('1 to 256 colours, got 257');
  });
});

describe('the matrix', () => {
  it('takes a text of exactly the longest length and refuses one character more', () => {
    expect(MAX_TEXT_LENGTH).toBe(4000);
    // Digits are the densest: this many fit in a code at level L, so only the limit can refuse them.
    expect(encodeMatrix('1'.repeat(4000), 'L')).toMatchObject({ ok: true });
    expect(encodeMatrix('1'.repeat(4001), 'L')).toEqual({ ok: false, error: 'too-long' });
    expect(encodeMatrix('1'.repeat(4000), 'H')).toEqual({ ok: false, error: 'too-long' });
  });

  it('keeps the level that was asked for, even when a stronger one fits in the same version', () => {
    const text = 'hello';
    const asked = encodeMatrix(text, 'L');
    if (!asked.ok) {
      throw new Error('no matrix');
    }
    const plain = encode(text, { ecc: 'L', border: 0, boostEcc: false });
    const boosted = encode(text, { ecc: 'L', border: 0, boostEcc: true });
    // The two differ, so the comparison below tells which one the tool asked for.
    expect(plain.data).not.toEqual(boosted.data);
    expect(asked.matrix.modules).toEqual(plain.data);
    expect(asked.matrix.ecc).toBe('L');
  });
});

describe('the lists of choices', () => {
  it('name every kind of payload, every Wi-Fi security and every style', () => {
    expect(PAYLOAD_KINDS).toEqual(['text', 'wifi', 'contact']);
    expect(WIFI_SECURITIES).toEqual(['WPA', 'WEP', 'nopass']);
    expect(QR_STYLES).toEqual(['raw', 'stuffcloud']);
  });
});

describe('the contact card', () => {
  const empty: ContactFields = {
    firstName: '',
    lastName: '',
    organisation: '',
    phone: '',
    email: '',
    website: '',
  };

  it('takes the white space off every field', () => {
    const result = contactPayload({
      firstName: ' Ada ',
      lastName: '  Lovelace ',
      organisation: ' Analytical Engines ',
      phone: ' +49 30 1234 ',
      email: ' ada@example.com ',
      website: ' https://example.com/ada ',
    });
    expect(result).toEqual({
      ok: true,
      text: [
        'BEGIN:VCARD',
        'VERSION:3.0',
        'N:Lovelace;Ada;;;',
        'FN:Ada Lovelace',
        'ORG:Analytical Engines',
        'TEL:+49 30 1234',
        'EMAIL:ada@example.com',
        'URL:https://example.com/ada',
        'END:VCARD',
      ].join('\r\n'),
    });
  });

  it('leaves out a field of white space only', () => {
    const result = contactPayload({
      ...empty,
      firstName: 'Ada',
      phone: '   ',
      email: ' \t ',
      website: '  ',
    });
    expect(result).toEqual({
      ok: true,
      text: ['BEGIN:VCARD', 'VERSION:3.0', 'N:;Ada;;;', 'FN:Ada', 'END:VCARD'].join('\r\n'),
    });
  });

  it('needs a name or an organisation, and white space is none', () => {
    expect(contactPayload(empty)).toEqual({ ok: false, error: { code: 'contact' } });
    expect(
      contactPayload({ ...empty, firstName: ' ', lastName: '  ', organisation: '   ' }),
    ).toEqual({ ok: false, error: { code: 'contact' } });
    expect(contactPayload({ ...empty, lastName: ' B ' })).toMatchObject({ ok: true });
    expect(contactPayload({ ...empty, organisation: ' Org ' })).toMatchObject({ ok: true });
    expect(contactPayload({ ...empty, organisation: ' Org ' })).toEqual({
      ok: true,
      text: ['BEGIN:VCARD', 'VERSION:3.0', 'N:;;;;', 'FN:Org', 'ORG:Org', 'END:VCARD'].join('\r\n'),
    });
  });
});

/** The cells (`column,row`, without the quiet zone) a layer paints. */
function cellsOf(rects: readonly Rect[]): Set<string> {
  const cells = new Set<string>();
  for (const rect of rects) {
    expect(rect.height).toBe(1);
    for (let at = 0; at < rect.width; at += 1) {
      const cell = `${String(rect.x - QUIET_ZONE + at)},${String(rect.y - QUIET_ZONE)}`;
      expect(cells.has(cell), `${cell} is painted twice`).toBe(false);
      cells.add(cell);
    }
  }
  return cells;
}

function matrixOf(size: number, dark: (column: number, row: number) => boolean): QrMatrix {
  return {
    size,
    version: (size - 17) / 4,
    ecc: 'H',
    modules: Array.from({ length: size }, (_, row) =>
      Array.from({ length: size }, (__, column) => dark(column, row)),
    ),
  };
}

/** The 7 by 7 squares of the finder patterns, as a plain test on a cell. */
function isFinder(size: number, column: number, row: number): boolean {
  const left = column < 7 || column >= size - 7;
  const top = row < 7;
  const bottom = row >= size - 7;
  return (left && top) || (column < 7 && bottom);
}

describe('the cells of the stuffcloud style', () => {
  const noArt = { width: 1, height: 1, cells: [{ x: 0, y: 0, width: 1, color: '#123456' }] };

  it.each([21, 25, 29])(
    'puts the finder squares in magenta and the rest in violet (size %i)',
    (size) => {
      const full = matrixOf(size, () => true);
      const scene = buildScene(full, 'stuffcloud', noArt);
      const violet = scene.layers.find((layer) => layer.color === VIOLET_MODULE);
      const magenta = scene.layers.find((layer) => layer.color === MAGENTA_FINDER);
      const expectedViolet = new Set<string>();
      const expectedMagenta = new Set<string>();
      for (let row = 0; row < size; row += 1) {
        for (let column = 0; column < size; column += 1) {
          (isFinder(size, column, row) ? expectedMagenta : expectedViolet).add(
            `${String(column)},${String(row)}`,
          );
        }
      }
      expect(cellsOf(violet?.rects ?? [])).toEqual(expectedViolet);
      expect(cellsOf(magenta?.rects ?? [])).toEqual(expectedMagenta);
      expect(expectedMagenta.size).toBe(147);
    },
  );

  it('paints the dark modules of the raw style and no other, runs reaching both edges included', () => {
    const dark = (column: number, row: number): boolean =>
      (column * 7 + row * 3) % 5 < 2 || column === 20;
    const scene = buildScene(matrixOf(21, dark), 'raw');
    const layer = scene.layers[1];
    expect(layer?.color).toBe(RAW_MODULE);
    const expected = new Set<string>();
    for (let row = 0; row < 21; row += 1) {
      for (let column = 0; column < 21; column += 1) {
        if (dark(column, row)) {
          expected.add(`${String(column)},${String(row)}`);
        }
      }
    }
    expect(cellsOf(layer?.rects ?? [])).toEqual(expected);
  });

  it('starts with one background rectangle of the whole picture', () => {
    for (const style of ['raw', 'stuffcloud'] as const) {
      const scene = buildScene(
        matrixOf(21, () => false),
        style,
        noArt,
      );
      expect(scene.side).toBe(29);
      expect(scene.layers[0]).toEqual({
        color: BACKGROUND,
        rects: [{ x: 0, y: 0, width: 29, height: 29 }],
      });
    }
  });

  it('has no rectangle for a code without dark modules', () => {
    const scene = buildScene(
      matrixOf(21, () => false),
      'raw',
    );
    expect(scene.layers[1]?.rects).toEqual([]);
  });
});

describe('buildQr of an empty text', () => {
  it('is empty in both styles, with no scan', () => {
    let scans = 0;
    const scan = (): boolean => {
      scans += 1;
      return true;
    };
    expect(buildQr('', { style: 'stuffcloud', ecc: 'M' }, scan)).toEqual({
      ok: false,
      error: 'empty',
    });
    expect(buildQr('', { style: 'raw', ecc: 'L' }, scan)).toEqual({ ok: false, error: 'empty' });
    expect(scans).toBe(0);
  });
});
