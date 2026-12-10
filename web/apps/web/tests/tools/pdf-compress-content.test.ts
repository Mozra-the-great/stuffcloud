import { describe, expect, it } from 'vitest';
import {
  IDENTITY,
  multiply,
  readContent,
  type ContentEvent,
  type Matrix,
} from '../../src/tools/pdf-compress/content.ts';
import { random, whole } from '../raster-helpers.ts';

/** The events of a page description given as text (every character one byte). */
function events(text: string): ContentEvent[] {
  const found: ContentEvent[] = [];
  readContent(
    Uint8Array.from(text, (character) => character.charCodeAt(0)),
    (event) => {
      found.push(event);
    },
  );
  return found;
}

const SAVE: ContentEvent = { kind: 'save' };
const RESTORE: ContentEvent = { kind: 'restore' };
const draw = (name: string): ContentEvent => ({ kind: 'draw', name });
const concat = (...matrix: number[]): ContentEvent => ({
  kind: 'concat',
  matrix: matrix as unknown as Matrix,
});

describe('multiply', () => {
  it('leaves a matrix as it is when it is multiplied by the identity, from either side', () => {
    const matrix: Matrix = [2, 3, 5, 7, 11, 13];
    expect(multiply(matrix, IDENTITY)).toEqual(matrix);
    expect(multiply(IDENTITY, matrix)).toEqual(matrix);
  });

  it('applies the first matrix first: scale, then move, is not move, then scale', () => {
    const scale: Matrix = [2, 0, 0, 3, 0, 0];
    const move: Matrix = [1, 0, 0, 1, 10, 20];
    expect(multiply(scale, move)).toEqual([2, 0, 0, 3, 10, 20]);
    expect(multiply(move, scale)).toEqual([2, 0, 0, 3, 20, 60]);
  });

  it('turns a quarter and scales, with every entry of the product in its place', () => {
    const first: Matrix = [1, 2, 3, 4, 5, 6];
    const second: Matrix = [7, 8, 9, 10, 11, 12];
    expect(multiply(first, second)).toEqual([25, 28, 57, 64, 100, 112]);
  });
});

describe('readContent: the four operators', () => {
  it('reports save, restore, concat and draw in the order they stand', () => {
    expect(events('q 1 0 0 1 10 20 cm /Im1 Do Q')).toEqual([
      SAVE,
      concat(1, 0, 0, 1, 10, 20),
      draw('Im1'),
      RESTORE,
    ]);
  });

  it('reads the six numbers in front of cm, however many there are before them', () => {
    expect(events('9 8 1 0 0 1 5 6 cm')).toEqual([concat(1, 0, 0, 1, 5, 6)]);
  });

  it('ignores a cm with fewer than six numbers, or with something else among them, at any of the six places', () => {
    expect(events('1 0 0 1 5 cm')).toEqual([]);
    expect(events('cm')).toEqual([]);
    for (let place = 0; place < 6; place += 1) {
      const operands = ['1', '2', '3', '4', '5', '6'];
      operands[place] = '/X';
      expect(events(`${operands.join(' ')} cm`), `place ${String(place)}`).toEqual([]);
    }
    expect(events('1 2 3 4 5 6 7 cm')).toEqual([concat(2, 3, 4, 5, 6, 7)]);
  });

  it('reads signs, decimal points and leading or trailing points as numbers', () => {
    expect(events('+1 -2 .5 3. -.25 4.5 cm')).toEqual([concat(1, -2, 0.5, 3, -0.25, 4.5)]);
  });

  it('does not take other spellings for numbers: an operator in their place ends the operands', () => {
    expect(events('1 0 0 1 1e5 0 cm')).toEqual([]);
    expect(events('1 0 0 1 --5 0 cm')).toEqual([]);
    expect(events('1 0 0 1 1-2 0 cm')).toEqual([]);
    expect(events('1 0 0 1 . 0 cm')).toEqual([]);
  });

  it('clears the operands at every other operator', () => {
    expect(events('1 0 0 1 0 0 re 5 cm')).toEqual([]);
    expect(events('/Im1 gs Do')).toEqual([]);
    expect(events('/Im1 q Do')).toEqual([SAVE]);
  });

  it('takes the last operand of Do as the name, and ignores a Do without a name', () => {
    expect(events('/A /B Do')).toEqual([draw('B')]);
    expect(events('5 Do')).toEqual([]);
    expect(events('Do')).toEqual([]);
  });

  it('decodes #xx in names and keeps what is not an escape', () => {
    expect(events('/Im#201 Do')).toEqual([draw('Im 1')]);
    expect(events('/Im#zz Do')).toEqual([draw('Im#zz')]);
    expect(events('/Im#4A#6b Do')).toEqual([draw('ImJk')]);
  });

  it('ends a name at a delimiter or a space, and an empty name is a name', () => {
    expect(events('/Im1/Im2 Do')).toEqual([draw('Im2')]);
    expect(events('/Im1[ Do')).toEqual([draw('Im1')]);
    expect(events('/ Do')).toEqual([draw('')]);
    expect(events('/Im1Do')).toEqual([]);
  });

  it('ends a word at every delimiter, whatever follows it', () => {
    const cases: [string, ContentEvent[]][] = [
      ['q(x)Q', [SAVE, RESTORE]],
      ['q)Q', [SAVE, RESTORE]],
      ['q<41>Q', [SAVE, RESTORE]],
      ['q>Q', [SAVE, RESTORE]],
      ['q[Q', [SAVE, RESTORE]],
      ['q]Q', [SAVE, RESTORE]],
      ['q{Q', [SAVE, RESTORE]],
      ['q}Q', [SAVE, RESTORE]],
      ['q/X Q', [SAVE, RESTORE]],
      ['q%comment\nQ', [SAVE, RESTORE]],
      ['/X/Y Do', [draw('Y')]],
      ['/X(a)Do', [draw('X')]],
      ['/X]Do', [draw('X')]],
      ['/X}Do', [draw('X')]],
      ['/X<Do', [draw('X')]],
      ['/X[Do', [draw('X')]],
      ['/X{Do', [draw('X')]],
      ['/X)Do', [draw('X')]],
      ['/X>Do', [draw('X')]],
      ['/X%c\nDo', [draw('X')]],
    ];
    for (const [text, expected] of cases) {
      expect(events(text), text).toEqual(expected);
    }
  });

  it('does not take the letters of other words for operators', () => {
    expect(events('qq Qs cmx Doo q1 1Q')).toEqual([]);
  });

  it('reads every white space character as a separator', () => {
    for (const space of ['\u0000', '\t', '\n', '\f', '\r', ' ', '\r\n']) {
      expect(events(['1', '0', '0', '1', '2', '3', 'cm'].join(space))).toEqual([
        concat(1, 0, 0, 1, 2, 3),
      ]);
    }
  });
});

describe('readContent: what is read past', () => {
  it('skips strings, with nested brackets and escapes', () => {
    expect(events('(q Do cm) Tj (a ) b) Tj q')).toEqual([SAVE]);
    expect(events('((q)) Tj /X Do')).toEqual([draw('X')]);
    expect(events('(\\) q ) Tj Q')).toEqual([RESTORE]);
    expect(events('(\\\\) Tj Q')).toEqual([RESTORE]);
  });

  it('reads a string to its own closing bracket, not the first one', () => {
    expect(events('(q)')).toEqual([]);
    expect(events('((a) q)')).toEqual([]);
    expect(events('(a (b (c) q) q) Q')).toEqual([RESTORE]);
  });

  it('stops at a string that never ends', () => {
    expect(events('q (never ends q Q')).toEqual([SAVE]);
    expect(events('q (\\')).toEqual([SAVE]);
  });

  it('skips comments up to the end of the line, a carriage return included', () => {
    expect(events('% q cm Do\nQ')).toEqual([RESTORE]);
    expect(events('% q Q\rq')).toEqual([SAVE]);
    expect(events('q % rest of the file')).toEqual([SAVE]);
  });

  it('skips hexadecimal strings, and a dictionary or array is no operator', () => {
    expect(events('<7151> Tj Q')).toEqual([RESTORE]);
    expect(events('<7151')).toEqual([]);
    expect(events('<< /A /B >> BDC q')).toEqual([SAVE]);
    expect(events('[ (a) -20 (b) ] TJ Q')).toEqual([RESTORE]);
    expect(events('{ q } Q')).toEqual([SAVE, RESTORE]);
    expect(events(') ] > Q')).toEqual([RESTORE]);
  });

  it('skips an inline image, the bytes of its data included', () => {
    const data = String.fromCharCode(0x71, 0x51, 0x20, 0x45, 0x49, 0x78, 0x00);
    expect(events(`q BI /W 2 /H 2 /BPC 8 /CS /G ID ${data} EI Q`)).toEqual([SAVE, RESTORE]);
    // `EI` inside the data without white space around it does not end it.
    expect(events('BI /W 1 ID xEIx EI Q')).toEqual([RESTORE]);
    expect(events('BI /W 1 ID EIx EI Q')).toEqual([RESTORE]);
    expect(events('BI /W 1 ID  EI')).toEqual([]);
    // The end of the stream counts as white space after `EI`.
    expect(events('q BI /W 1 ID abc EI')).toEqual([SAVE]);
  });

  it('ends an inline image only at an EI that has white space on both sides, and goes on right after it', () => {
    // Each fake end holds an operator behind it that must not be read.
    expect(events('BI ID Ex q EI Q')).toEqual([RESTORE]);
    expect(events('BI ID xEI q EI Q')).toEqual([RESTORE]);
    expect(events('BI ID EIx q EI Q')).toEqual([RESTORE]);
    expect(events('BI ID xEIx q EI Q')).toEqual([RESTORE]);
    expect(events('BI ID I q EI Q')).toEqual([RESTORE]);
    // The word right in front of the end, and the one right behind it, are not part of the image.
    expect(events('BI ID q EI Q')).toEqual([RESTORE]);
    expect(events('BI ID abc EI q')).toEqual([SAVE]);
    expect(events('BI ID abc EI\nq')).toEqual([SAVE]);
  });

  it('stops at an inline image that never ends', () => {
    expect(events('q BI /W 1 ID abc')).toEqual([SAVE]);
    expect(events('q BI')).toEqual([SAVE]);
  });

  it('reads an empty stream and a stream of white space as nothing', () => {
    expect(events('')).toEqual([]);
    expect(events(' \n\t')).toEqual([]);
  });
});

describe('readContent: a generated page description reads back as it was written', () => {
  const NOISE = [
    '(text \\) with q and Do) Tj',
    '[(a) -120 (b)] TJ',
    '/F1 12 Tf',
    '0 0 100 100 re f',
    '% a comment with Do and Q\n',
    '<71 51 44 6f> Tj',
    '<< /MCID 3 >> BDC',
    'EMC',
    '0.5 g',
    'BI /W 1 /H 1 /BPC 8 /CS /G ID q Q Do EI',
    '1 0 0 1 0 0 re',
  ];

  it('finds every operator through noise, in any spacing', () => {
    for (let seed = 1; seed <= 200; seed += 1) {
      const next = random(seed);
      const expected: ContentEvent[] = [];
      const parts: string[] = [];
      for (let step = 0; step < whole(next, 1, 40); step += 1) {
        const choice = whole(next, 0, 4);
        if (choice === 0) {
          parts.push('q');
          expected.push(SAVE);
        } else if (choice === 1) {
          parts.push('Q');
          expected.push(RESTORE);
        } else if (choice === 2) {
          const matrix = Array.from({ length: 6 }, () => whole(next, -500, 500) / 4);
          parts.push(`${matrix.join(' ')} cm`);
          expected.push(concat(...matrix));
        } else if (choice === 3) {
          const name = `Im${String(whole(next, 0, 99))}`;
          parts.push(`/${name} Do`);
          expected.push(draw(name));
        } else {
          parts.push(NOISE[whole(next, 0, NOISE.length - 1)] ?? '');
        }
      }
      const separators = ['\n', ' ', '\r\n', '\t', '  '];
      let text = '';
      for (const part of parts) {
        text += part + (separators[whole(next, 0, separators.length - 1)] ?? ' ');
      }
      expect(events(text)).toEqual(expected);
    }
  });
});
