import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import type { MessageKey } from '../../src/i18n/tools/image-edit.ts';
import { turnStatus } from '../../src/tools/image-edit/announce.ts';
import {
  flip,
  rotate,
  UNCHANGED,
  type Orientation,
  type Turns,
} from '../../src/tools/image-edit/geometry.ts';

afterEach(() => {
  i18n.setLocale('en');
});

const every: Orientation[] = [0, 1, 2, 3].flatMap((turns) =>
  [false, true].map((mirrored) => ({ turns: turns as Turns, mirrored })),
);

describe('turnStatus', () => {
  it('says the action and where the picture stands, in English', () => {
    expect(turnStatus('imgedit.turned.right', { turns: 1, mirrored: false })).toBe(
      'Rotated right. Now turned 90° clockwise.',
    );
    expect(turnStatus('imgedit.turned.left', { turns: 3, mirrored: false })).toBe(
      'Rotated left. Now turned 270° clockwise.',
    );
    expect(turnStatus('imgedit.turned.right', { turns: 2, mirrored: false })).toBe(
      'Rotated right. Now turned 180° clockwise.',
    );
    expect(turnStatus('imgedit.turned.right', UNCHANGED)).toBe(
      'Rotated right. Now in its original position.',
    );
    expect(turnStatus('imgedit.flipped.h', { turns: 0, mirrored: true })).toBe(
      'Flipped left to right. Now mirrored.',
    );
    expect(turnStatus('imgedit.flipped.v', { turns: 2, mirrored: true })).toBe(
      'Flipped top to bottom. Now mirrored and turned 180° clockwise.',
    );
  });

  it('says it in German too', () => {
    i18n.setLocale('de');
    expect(turnStatus('imgedit.turned.right', { turns: 1, mirrored: false })).toBe(
      'Nach rechts gedreht. Jetzt um 90° im Uhrzeigersinn gedreht.',
    );
    expect(turnStatus('imgedit.turned.left', UNCHANGED)).toBe(
      'Nach links gedreht. Jetzt in der ursprünglichen Lage.',
    );
    expect(turnStatus('imgedit.flipped.h', { turns: 0, mirrored: true })).toBe(
      'Links-rechts gespiegelt. Jetzt gespiegelt.',
    );
    expect(turnStatus('imgedit.flipped.v', { turns: 3, mirrored: true })).toBe(
      'Oben-unten gespiegelt. Jetzt gespiegelt und um 270° im Uhrzeigersinn gedreht.',
    );
  });

  it('gives a different text for every orientation', () => {
    for (const locale of ['en', 'de'] as const) {
      i18n.setLocale(locale);
      const texts = every.map((orientation) => turnStatus('imgedit.turned.right', orientation));
      expect(new Set(texts).size, locale).toBe(every.length);
    }
  });

  it('never says the same twice when one button is pressed twice in a row, from any start', () => {
    const presses: readonly [MessageKey, (at: Orientation) => Orientation][] = [
      ['imgedit.turned.left', (at) => rotate(at, 'anticlockwise')],
      ['imgedit.turned.right', (at) => rotate(at, 'clockwise')],
      ['imgedit.flipped.h', (at) => flip(at, 'horizontal')],
      ['imgedit.flipped.v', (at) => flip(at, 'vertical')],
    ];
    for (const locale of ['en', 'de'] as const) {
      i18n.setLocale(locale);
      for (const start of every) {
        for (const [action, press] of presses) {
          const once = press(start);
          const twice = press(once);
          expect(turnStatus(action, once), `${locale} ${action}`).not.toBe(
            turnStatus(action, twice),
          );
        }
      }
    }
  });
});
