import { describe, expect, it } from 'vitest';
import {
  fitsGamut,
  formatNumber,
  hslToRgb,
  oklchToRgb,
  parseColor,
  rgbToOklch,
  type ColorErrorCode,
  type Rgb,
} from '../../src/tools/color/color.ts';
import { ColorEntry } from '../../src/tools/color/color-entry.svelte.ts';
import { CHECK_KEYS, ERROR_KEYS } from '../../src/tools/color/messages.ts';

// What the other colour tests leave open (issue #162, StrykerJS survivors): the edges of every range
// the parser checks, the shapes of a number and of a function call it accepts or refuses, the edges of
// the gamut and of the lightness 1, the starting state of an entry and the message keys.

const rgb = (r: number, g: number, b: number): Rgb => ({ r, g, b });

function rgbOf(text: string): Rgb {
  const parsed = parseColor(text);
  if (!parsed.ok) {
    throw new Error(`${text} is not a colour: ${parsed.error}`);
  }
  return parsed.rgb;
}

function errorOf(text: string): ColorErrorCode {
  const parsed = parseColor(text);
  if (parsed.ok) {
    throw new Error(`${text} is a colour`);
  }
  return parsed.error;
}

describe('the alpha value', () => {
  it.each([
    ['rgb(1 2 3 / 1deg)', 'syntax'],
    ['rgb(1 2 3 / -0.5)', 'syntax'],
    ['rgb(1 2 3 / -1%)', 'syntax'],
    ['rgb(1 2 3 / 2)', 'syntax'],
    ['rgb(1 2 3 / 1.0001)', 'syntax'],
    ['rgb(1 2 3 / 101%)', 'syntax'],
    ['rgb(1 2 3 / x)', 'syntax'],
    ['rgb(1 2 3 / )', 'syntax'],
    ['rgb(1 2 3 / 0.5)', 'alpha'],
    ['rgb(1 2 3 / 0)', 'alpha'],
    ['rgb(1 2 3 / 0%)', 'alpha'],
    ['rgba(1, 2, 3, 0.999)', 'alpha'],
    ['rgb(1 2 3 1 / 1)', 'syntax'],
    ['rgb(1 2 3 1 / 0.5)', 'syntax'],
    ['rgb(1 2 3 4 5)', 'syntax'],
    ['cmyk(0 0 0 0 / 1)', 'syntax'],
    ['cmyk(0 0 0 0 1)', 'syntax'],
  ] as const)('%s is refused as %s', (text, code) => {
    expect(errorOf(text)).toBe(code);
  });

  it.each([
    'rgb(1 2 3 / 1)',
    'rgb(1 2 3 / 100%)',
    'rgb(1 2 3 / 1.0)',
    'rgb(1 2 3/1)',
    'rgba(1, 2, 3, 1)',
    'rgba(1 2 3 / 1)',
    'hsl(10 20% 30% / 1)',
    'hsla(10, 20%, 30%, 1)',
    'oklch(50% 0.1 30 / 1)',
    'oklch(0.5, 0.1, 30, 1)',
    'oklch(0.5 0.1 30 / 100%)',
  ])('%s is a colour', (text) => {
    expect(parseColor(text).ok).toBe(true);
  });
});

describe('the channels of rgb()', () => {
  it.each([
    ['rgb(256 0 0)', 'range'],
    ['rgb(0 256 0)', 'range'],
    ['rgb(0 0 256)', 'range'],
    ['rgb(-1 0 0)', 'range'],
    ['rgb(0 -1 0)', 'range'],
    ['rgb(0 0 -1)', 'range'],
    ['rgb(101% 0 0)', 'range'],
    ['rgb(0 101% 0)', 'range'],
    ['rgb(0 0 101%)', 'range'],
    ['rgb(1e10 0 0)', 'range'],
    ['rgb(10 20deg 30)', 'syntax'],
    ['rgb(10deg 20 30)', 'syntax'],
    ['rgb(10 20 30deg)', 'syntax'],
  ] as const)('%s is refused as %s', (text, code) => {
    expect(errorOf(text)).toBe(code);
  });

  it('takes both edges of every channel and a percentage of 255', () => {
    expect(rgbOf('rgb(0 0 0)')).toEqual(rgb(0, 0, 0));
    expect(rgbOf('rgb(255 255 255)')).toEqual(rgb(255, 255, 255));
    expect(rgbOf('rgb(100% 0% 50%)')).toEqual(rgb(255, 0, 128));
    expect(rgbOf('rgb(0 255 0)')).toEqual(rgb(0, 255, 0));
    expect(rgbOf('rgb(0 0 255)')).toEqual(rgb(0, 0, 255));
  });
});

describe('the numbers a value can be written as', () => {
  it.each([
    ['rgb(.5 0 0)', rgb(1, 0, 0)],
    ['rgb(.55 0 0)', rgb(1, 0, 0)],
    ['rgb(.25 0 0)', rgb(0, 0, 0)],
    ['rgb(5. 0 0)', rgb(5, 0, 0)],
    ['rgb(+5 0 0)', rgb(5, 0, 0)],
    ['rgb(-0 0 0)', rgb(0, 0, 0)],
    ['rgb(1e2 0 0)', rgb(100, 0, 0)],
    ['rgb(1E2 0 0)', rgb(100, 0, 0)],
    ['rgb(1e+2 0 0)', rgb(100, 0, 0)],
    ['rgb(1e-1 0 0)', rgb(0, 0, 0)],
    ['rgb(10e-1 0 0)', rgb(1, 0, 0)],
    ['rgb(2.5e1 0 0)', rgb(25, 0, 0)],
    ['rgb(1e01 0 0)', rgb(10, 0, 0)],
    ['rgb(1e12 0 0)', undefined],
    ['rgb(100 DEG 0)', undefined],
    ['rgb(1.2.3 0 0)', undefined],
    ['rgb(x5 0 0)', undefined],
    ['rgb(5x 0 0)', undefined],
    ['rgb(1e 0 0)', undefined],
    ['rgb(1e+ 0 0)', undefined],
    ['rgb(e5 0 0)', undefined],
    ['rgb(.e2 0 0)', undefined],
    ['rgb(. 0 0)', undefined],
    ['rgb(+ 0 0)', undefined],
    ['rgb(0x10 0 0)', undefined],
    ['rgb(5%% 0 0)', undefined],
  ] as const)('%s', (text, expected) => {
    const parsed = parseColor(text);
    if (expected === undefined) {
      expect(parsed.ok && text).toBe(false);
    } else {
      expect(parsed).toMatchObject({ ok: true, rgb: expected });
    }
  });

  it('reads a leading dot in every function', () => {
    expect(parseColor('oklch(.5 .1 30)')).toMatchObject({ ok: true });
    expect(parseColor('oklch(.5 .1 30.5deg)')).toMatchObject({ ok: true });
    expect(parseColor('hsl(.5 .5% .5%)')).toMatchObject({ ok: true });
    expect(rgbOf('hsl(.5 .5% 50%)')).toEqual(rgb(128, 127, 127));
  });

  it('writes the unit in any case', () => {
    expect(rgbOf('hsl(120DEG 100% 50%)')).toEqual(rgb(0, 255, 0));
    expect(rgbOf('rgb(100% 0% 0%)')).toEqual(rgb(255, 0, 0));
  });
});

describe('the shape of a function call', () => {
  it.each([
    'xrgb(1 2 3)',
    '1rgb(1 2 3)',
    ' x rgb(1 2 3)',
    'foo rgb(1 2 3)',
    'rgb(1 2 3) x',
    'rgb(1 2 3))',
    'rgb(1 2 3)(',
    'rgb((1 2 3)',
    'rgb(1 (2) 3)',
    'rgb 1 2 3',
    'rgb(1 2 3',
    'banana(1 2 3)',
    'constructor(1 2 3)',
    'Constructor(1 2 3)',
    'rgb',
    '(1 2 3)',
  ])('%s is no known function', (text) => {
    expect(errorOf(text)).toBe('unknown');
  });

  it('reads the name in any case and white space and commas between the values', () => {
    expect(rgbOf('RGB(1 2 3)')).toEqual(rgb(1, 2, 3));
    expect(rgbOf('Rgb( 1 , 2 , 3 )')).toEqual(rgb(1, 2, 3));
    expect(rgbOf('rgb(1,,2,3)')).toEqual(rgb(1, 2, 3));
    expect(rgbOf('rgb(1 ,\t 2\n3)')).toEqual(rgb(1, 2, 3));
    expect(rgbOf('rgb(1,2,3,)')).toEqual(rgb(1, 2, 3));
    expect(rgbOf('  rgb(1 2 3)  ')).toEqual(rgb(1, 2, 3));
  });

  it('counts the values of each function', () => {
    expect(errorOf('rgb(1 2)')).toBe('syntax');
    expect(errorOf('rgb()')).toBe('syntax');
    expect(errorOf('hsl(1 2%)')).toBe('syntax');
    expect(errorOf('oklch(1 2)')).toBe('syntax');
    expect(errorOf('cmyk(1 2 3)')).toBe('syntax');
    expect(errorOf('cmyk(1 2 3 4 5)')).toBe('syntax');
  });
});

describe('hsl()', () => {
  it.each([
    ['hsl(0 0% 0%)', rgb(0, 0, 0)],
    ['hsl(0 0% 100%)', rgb(255, 255, 255)],
    ['hsl(0 0% 50%)', rgb(128, 128, 128)],
    ['hsl(0 50% 0%)', rgb(0, 0, 0)],
    ['hsl(0 50% 100%)', rgb(255, 255, 255)],
    ['hsl(0 100% 50%)', rgb(255, 0, 0)],
    ['hsl(-120 100% 50%)', rgb(0, 0, 255)],
    ['hsl(480 100% 50%)', rgb(0, 255, 0)],
  ] as const)('%s', (text, expected) => {
    expect(rgbOf(text)).toEqual(expected);
  });

  it.each([
    'hsl(0 -1% 50%)',
    'hsl(0 101% 50%)',
    'hsl(0 50% -1%)',
    'hsl(0 50% 101%)',
    'hsl(0 -0.01 50)',
    'hsl(0 50 100.01)',
  ])('%s is out of range', (text) => {
    expect(errorOf(text)).toBe('range');
  });

  it.each(['hsl(10% 50% 50%)', 'hsl(10 50deg 50%)', 'hsl(10 50% 50deg)'])(
    '%s is a syntax error',
    (text) => {
      expect(errorOf(text)).toBe('syntax');
    },
  );

  it('turns a hue that is not a number into black, not into NaN', () => {
    expect(hslToRgb({ h: Number.NaN, s: 50, l: 50 })).toEqual(rgb(64, 64, 64));
    expect(hslToRgb({ h: Number.POSITIVE_INFINITY, s: 50, l: 50 })).toEqual(rgb(64, 64, 64));
  });

  it('wraps a hue just under zero to the full circle, which is red', () => {
    expect(hslToRgb({ h: -1e-20, s: 100, l: 50 })).toEqual(rgb(255, 0, 0));
  });
});

describe('oklch()', () => {
  it.each([
    ['oklch(0 0 0)', rgb(0, 0, 0)],
    ['oklch(1 0 0)', rgb(255, 255, 255)],
    ['oklch(100% 0 0)', rgb(255, 255, 255)],
    ['oklch(0% 0 0)', rgb(0, 0, 0)],
  ] as const)('%s', (text, expected) => {
    expect(rgbOf(text)).toEqual(expected);
  });

  it('takes a chroma of 1 and refuses more, and refuses a lightness outside 0 to 1', () => {
    expect(parseColor('oklch(0.5 1 0)')).toMatchObject({ ok: true, inGamut: false });
    expect(parseColor('oklch(0.5 250% 0)')).toMatchObject({ ok: true, inGamut: false });
    expect(errorOf('oklch(0.5 1.0001 0)')).toBe('range');
    expect(errorOf('oklch(0.5 251% 0)')).toBe('range');
    expect(errorOf('oklch(0.5 -0.1 0)')).toBe('range');
    expect(errorOf('oklch(1.0001 0 0)')).toBe('range');
    expect(errorOf('oklch(-0.1 0 0)')).toBe('range');
    expect(errorOf('oklch(101% 0 0)')).toBe('range');
  });

  it('reads a chroma in percent as that share of 0.4', () => {
    const percent = parseColor('oklch(60% 50% 30)');
    const plain = parseColor('oklch(0.6 0.2 30)');
    expect(percent).toEqual(plain);
  });

  it.each(['oklch(1deg 0.1 30)', 'oklch(0.5 0.1deg 30)', 'oklch(0.5 0.1 30%)'])(
    '%s is a syntax error',
    (text) => {
      expect(errorOf(text)).toBe('syntax');
    },
  );
});

describe('cmyk()', () => {
  it.each([
    ['cmyk(0 0 0 0)', rgb(255, 255, 255)],
    ['cmyk(0 0 0 100)', rgb(0, 0, 0)],
    ['cmyk(0% 100% 100% 0%)', rgb(255, 0, 0)],
    ['cmyk(100 100 100 0)', rgb(0, 0, 0)],
  ] as const)('%s', (text, expected) => {
    expect(rgbOf(text)).toEqual(expected);
  });

  it.each(['cmyk(-1 0 0 0)', 'cmyk(0 -1 0 0)', 'cmyk(0 0 -1 0)', 'cmyk(0 0 0 -1)'])(
    '%s is below the range',
    (text) => {
      expect(errorOf(text)).toBe('range');
    },
  );

  it.each(['cmyk(101 0 0 0)', 'cmyk(0 101 0 0)', 'cmyk(0 0 101 0)', 'cmyk(0 0 0 100.5)'])(
    '%s is above the range',
    (text) => {
      expect(errorOf(text)).toBe('range');
    },
  );
});

describe('the gamut', () => {
  it('takes linear light up to the slack on both edges, in every channel', () => {
    const slack = 5e-4;
    for (let channel = 0; channel < 3; channel += 1) {
      const at = (value: number): [number, number, number] => {
        const linear: [number, number, number] = [0.5, 0.5, 0.5];
        linear[channel] = value;
        return linear;
      };
      expect(fitsGamut(at(-slack))).toBe(true);
      expect(fitsGamut(at(1 + slack))).toBe(true);
      expect(fitsGamut(at(-slack * 1.01))).toBe(false);
      expect(fitsGamut(at(1 + slack * 1.01))).toBe(false);
      expect(fitsGamut(at(-1))).toBe(false);
      expect(fitsGamut(at(2))).toBe(false);
      expect(fitsGamut(at(0))).toBe(true);
      expect(fitsGamut(at(1))).toBe(true);
    }
  });

  it('puts a colour over the top in the gamut when it is above one channel only', () => {
    const result = oklchToRgb({ l: 0.99, c: 0.3, h: 100 });
    expect(result.inGamut).toBe(false);
    expect(result.rgb.r).toBeLessThanOrEqual(255);
  });

  it('is never in gamut at a lightness of 1 with chroma, however little', () => {
    expect(oklchToRgb({ l: 1, c: 0, h: 0 })).toEqual({ rgb: rgb(255, 255, 255), inGamut: true });
    expect(oklchToRgb({ l: 1, c: 0.00001, h: 40 })).toEqual({
      rgb: rgb(255, 255, 255),
      inGamut: false,
    });
    expect(oklchToRgb({ l: 1.5, c: 0.00001, h: 40 })).toEqual({
      rgb: rgb(255, 255, 255),
      inGamut: false,
    });
    expect(oklchToRgb({ l: 0, c: 0.00001, h: 40 })).toEqual({
      rgb: rgb(0, 0, 0),
      inGamut: false,
    });
  });

  it('bisects the chroma 32 times, not 33', () => {
    // A hue at which the channel 94 of blue is just below 93.5 after 32 steps and just above after 33 (the
    // arithmetic is that of IEEE 754 doubles, which every engine has alike).
    expect(oklchToRgb({ l: 0.5, c: 0.4, h: 0.4504219234422494 })).toEqual({
      rgb: rgb(181, 0, 94),
      inGamut: false,
    });
  });
});

describe('numbers as text', () => {
  it('never writes a minus zero', () => {
    expect(formatNumber(-0, 1)).toBe('0');
    expect(formatNumber(-0.04, 1)).toBe('0');
    expect(formatNumber(-0.0004, 3)).toBe('0');
    expect(formatNumber(-0.5, 0)).toBe('0');
  });

  it('keeps the sign of what is not zero', () => {
    expect(formatNumber(-0.06, 1)).toBe('-0.1');
    expect(formatNumber(-3, 0)).toBe('-3');
  });
});

describe('a grey', () => {
  it('has no hue and no chroma, whatever the noise of the matrices', () => {
    for (const value of [0, 1, 17, 128, 254, 255]) {
      expect(rgbToOklch(rgb(value, value, value))).toMatchObject({ c: 0, h: 0 });
    }
  });

  it('keeps the hue of a colour that is not', () => {
    expect(rgbToOklch(rgb(255, 0, 0)).h).toBeCloseTo(29.23, 2);
    expect(rgbToOklch(rgb(128, 128, 129)).c).toBeGreaterThan(0);
  });
});

describe('an entry', () => {
  it('starts as black in gamut when its first text is no colour, and keeps the text', () => {
    const entry = new ColorEntry('not a colour');
    expect(entry.text).toBe('not a colour');
    expect(entry.rgb).toEqual(rgb(0, 0, 0));
    expect(entry.inGamut).toBe(true);
    expect(entry.result).toEqual({ ok: false, error: 'unknown' });
  });

  it('keeps the last colour while the text is no colour, and the gamut flag with it', () => {
    const entry = new ColorEntry('oklch(0.5 0.4 30)');
    expect(entry.inGamut).toBe(false);
    const before = entry.rgb;
    entry.text = 'oklch(0.5 0.4 3';
    expect(entry.rgb).toEqual(before);
    expect(entry.inGamut).toBe(false);
    entry.text = '#ff0000';
    expect(entry.rgb).toEqual(rgb(255, 0, 0));
    expect(entry.inGamut).toBe(true);
    entry.setRgb(rgb(1, 2, 3));
    expect(entry.text).toBe('#010203');
  });
});

describe('the message keys', () => {
  it('name one message for every reason and every contrast check', () => {
    expect(ERROR_KEYS).toEqual({
      empty: 'color.error.empty',
      unknown: 'color.error.unknown',
      syntax: 'color.error.syntax',
      range: 'color.error.range',
      alpha: 'color.error.alpha',
    });
    expect(CHECK_KEYS).toEqual({
      'aa-normal': 'color.contrast.aaNormal',
      'aa-large': 'color.contrast.aaLarge',
      'aaa-normal': 'color.contrast.aaaNormal',
      'aaa-large': 'color.contrast.aaaLarge',
      ui: 'color.contrast.ui',
    });
  });
});
