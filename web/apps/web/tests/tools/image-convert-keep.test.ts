import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import { FORMAT_INFO } from '../../src/images/formats.ts';
import { crc32 } from '../../src/pdf/crc32.ts';
import { convertFile, type ConvertDeps } from '../../src/tools/image-convert/convert.ts';
import { keptText } from '../../src/tools/image-convert/kept.ts';
import {
  CLICK_GRACE_MS,
  watchPresses,
  type PressGate,
} from '../../src/tools/image-convert/press.ts';
import type { ConvertOutput, ConvertSettings } from '../../src/tools/image-convert/types.ts';
import {
  exifWith,
  iptcWith,
  jpegBlocks,
  pngBlocks,
  PRIVATE,
  xmpWith,
  type Blocks,
  type Names,
} from '../credit-builders.ts';
import { gif, jpeg } from '../image-fixtures.ts';
import { jpegWith, plainWebp, pngOf, pngWith, webpWith } from '../metadata-builders.ts';
import { readMetadata } from '../metadata-reader.ts';
import { flat, random, whole } from '../raster-helpers.ts';

/** Keeping author and copyright through a conversion (issue #285, ADR 0028), and what the page says about it. */

const NAMES = { author: 'Jane Example', copyright: '© 2026 Jane Example' } as const;
const BOTH = { author: true, copyright: true } as const;
const NOTHING = { author: false, copyright: false } as const;
const DIRT = { orientation: 6, gps: true, xmp: true, icc: true, text: true } as const;
const PICTURE = flat(8, 4, [10, 20, 30, 255]);

/** The encoders write everything an encoder might add besides the picture. */
const deps: ConvertDeps = {
  decode: () => Promise.resolve(PICTURE),
  encode: (raster, format) => {
    const bytes =
      format === 'png'
        ? pngWith(pngOf(raster), DIRT)
        : format === 'jpeg'
          ? jpegWith(jpeg({ width: raster.width, height: raster.height }), DIRT)
          : webpWith(plainWebp(), raster.width, raster.height, DIRT);
    return Promise.resolve(new Blob([bytes], { type: FORMAT_INFO[format].mime }));
  },
  encodeAvif: () => Promise.resolve(new Uint8Array([9, 9, 9])),
  optimisePng: (png) => Promise.resolve(new Uint8Array(png)),
};

async function convert(file: Blob, settings: Partial<ConvertSettings>): Promise<ConvertOutput> {
  return convertFile(
    {
      kind: 'convert',
      file,
      settings: { format: 'png', quality: 80, optimisePng: false, keep: NOTHING, ...settings },
      compare: null,
    },
    deps,
    { progress: vi.fn() },
  );
}

async function bytesOf(output: ConvertOutput): Promise<Uint8Array<ArrayBuffer>> {
  if (!output.ok) {
    throw new Error(`conversion failed: ${output.issue}`);
  }
  return new Uint8Array(await output.blob.arrayBuffer());
}

/** A JPEG that names both in every block it can have, each among things nobody asked to keep. */
function camera(names: Names, blocks: (names: Names) => Blocks = everywhere): Blob {
  return new Blob([jpegBlocks(jpeg({ width: 8, height: 4 }), blocks(names))]);
}
const everywhere = (names: Names): Blocks => ({
  exif: exifWith(names),
  xmp: xmpWith(names),
  iptc: iptcWith(names),
});

beforeEach(() => {
  i18n.setLocale('en');
});

describe('convertFile with something to keep', () => {
  it.each(['png', 'jpeg', 'webp'] as const)(
    'writes the two texts into a %s and nothing else, by the independent reader',
    async (format) => {
      const output = await convert(camera(NAMES), { format, keep: BOTH });
      const bytes = await bytesOf(output);
      expect(output).toMatchObject({ kept: NAMES, crc32: crc32(bytes), width: 8, height: 4 });
      const report = readMetadata(bytes);
      expect(report.kind).toBe(format);
      expect(report.found).toEqual(['exif']);
      expect(report.exif).toEqual([
        {
          entries: [
            { tag: 0x013b, text: `${NAMES.author}\0` },
            { tag: 0x8298, text: `${NAMES.copyright}\0` },
          ],
          stray: 0,
        },
      ]);
      // The proof is not vacuous: the original has all of it, and none of it is in the result.
      const original = Buffer.from(await camera(NAMES).arrayBuffer());
      for (const text of Object.values(PRIVATE)) {
        expect(original.includes(text), text).toBe(true);
        expect(Buffer.from(bytes).includes(text), text).toBe(false);
      }
    },
  );

  it('keeps one of them when only one is wanted, wherever it stands', async () => {
    for (const blocks of [
      everywhere,
      (names: Names): Blocks => ({ xmp: xmpWith(names) }),
      (names: Names): Blocks => ({ iptc: iptcWith(names) }),
    ]) {
      for (const field of ['author', 'copyright'] as const) {
        const output = await convert(camera(NAMES, blocks), {
          keep: { ...NOTHING, [field]: true },
        });
        expect(output).toMatchObject({ kept: { [field]: NAMES[field] } });
        const [exif] = readMetadata(await bytesOf(output)).exif;
        expect(exif?.entries).toEqual([
          { tag: field === 'author' ? 0x013b : 0x8298, text: `${NAMES[field]}\0` },
        ]);
      }
    }
  });

  it('gives the very same file as without the choice when the original has nothing to keep', async () => {
    const plain = await bytesOf(await convert(camera({}), { keep: NOTHING }));
    expect(readMetadata(plain).found).toEqual([]);
    for (const file of [camera({}), new Blob([gif(8, 4)])]) {
      const output = await convert(file, { keep: BOTH });
      expect(output).toMatchObject({ kept: {} });
      expect(await bytesOf(output)).toEqual(plain);
    }
  });

  it('does not even look when nothing is wanted: the file is read for its header only', async () => {
    const file = camera(NAMES);
    const whole = vi.spyOn(file, 'arrayBuffer');
    const output = await convert(file, { keep: NOTHING });
    expect(output).toMatchObject({ kept: {} });
    expect(readMetadata(await bytesOf(output)).found).toEqual([]);
    expect(whole).not.toHaveBeenCalled();
    await convert(file, { keep: { author: true, copyright: false } });
    await convert(file, { keep: { author: false, copyright: true } });
    expect(whole).toHaveBeenCalledTimes(2);
  });

  it('fails the picture when the block cannot be put into the file, instead of saving it without', async () => {
    // The fake encoder's file is no AVIF file.
    expect(await convert(camera(NAMES), { format: 'avif', keep: BOTH })).toEqual({
      kind: 'convert',
      ok: false,
      issue: 'failed',
    });
    expect(await convert(camera({}), { format: 'avif', keep: BOTH })).toMatchObject({ ok: true });
  });

  it('keeps whatever text is there, and only that (property)', async () => {
    const next = random(285_002);
    const letters = Array.from('aZ09 é名😀©"\'(){}/\\%$');
    const text = (): string =>
      Array.from(
        { length: whole(next, 1, 40) },
        () => letters[whole(next, 0, letters.length - 1)] ?? '',
      ).join('');
    for (let run = 0; run < 60; run += 1) {
      const names = { author: `a${text()}z`, copyright: `c${text()}z` };
      const clean = (value: string): string => value.replace(/ +/g, ' ');
      const source =
        next() < 0.5
          ? camera(names, (given) => ({ exif: exifWith(given, next() < 0.5) }))
          : new Blob([
              pngBlocks(pngOf(PICTURE), {
                text: [
                  ['Author', names.author],
                  ['Location', PRIVATE.place],
                  ['Copyright', names.copyright],
                ],
              }),
            ]);
      const format = (['png', 'jpeg', 'webp'] as const)[whole(next, 0, 2)] ?? 'png';
      const report = readMetadata(await bytesOf(await convert(source, { format, keep: BOTH })));
      expect(report.found).toEqual(['exif']);
      expect(report.exif).toEqual([
        {
          entries: [
            { tag: 0x013b, text: `${clean(names.author)}\0` },
            { tag: 0x8298, text: `${clean(names.copyright)}\0` },
          ],
          stray: 0,
        },
      ]);
    }
  });
});

describe('keptText', () => {
  it('says nothing when nothing was wanted', () => {
    expect(keptText(NOTHING, {})).toBe('');
  });

  it('shows what was kept, word for word, and names what the original did not have', () => {
    expect(keptText(BOTH, NAMES)).toBe(
      'Kept: author “Jane Example” and copyright notice “© 2026 Jane Example”.',
    );
    expect(keptText(BOTH, { author: 'A' })).toBe(
      'Kept: author “A”. The original has no copyright notice.',
    );
    expect(keptText(BOTH, { copyright: 'C' })).toBe(
      'Kept: copyright notice “C”. The original names no author.',
    );
    expect(keptText(BOTH, {})).toBe(
      'The original names no author and no copyright notice, so nothing was kept.',
    );
    expect(keptText({ author: true, copyright: false }, { author: 'A' })).toBe('Kept: author “A”.');
    expect(keptText({ author: true, copyright: false }, {})).toBe('The original names no author.');
    expect(keptText({ author: false, copyright: true }, {})).toBe(
      'The original has no copyright notice.',
    );
  });

  it('shows a text with a placeholder in it as it is', () => {
    expect(keptText({ author: true, copyright: false }, { author: '{copyright}' })).toBe(
      'Kept: author “{copyright}”.',
    );
  });

  it('speaks German too', () => {
    i18n.setLocale('de');
    expect(keptText(BOTH, { author: 'A' })).toBe(
      'Behalten: Urheber „A“. Das Original hat keinen Copyright-Hinweis.',
    );
  });
});

describe('watchPresses', () => {
  let gate: PressGate;
  let passed: boolean;

  const fire = (type: string, target: EventTarget = document.body): void => {
    target.dispatchEvent(new Event(type, { bubbles: true }));
  };
  /** Asks the gate and notes when it lets through. */
  const ask = async (): Promise<void> => {
    passed = false;
    void gate.released().then(() => {
      passed = true;
    });
    await vi.advanceTimersByTimeAsync(0);
  };

  beforeEach(() => {
    vi.useFakeTimers();
    gate = watchPresses(window);
  });
  afterEach(() => {
    gate.stop();
    document.body.replaceChildren();
    vi.useRealTimers();
  });

  it('lets everything through while nothing is pressed', async () => {
    await ask();
    expect(passed).toBe(true);
  });

  it.each(['pointerup', 'pointercancel', 'blur'])(
    'waits while something is pressed and until its click was handled (%s)',
    async (end) => {
      fire('pointerdown');
      await ask();
      await vi.advanceTimersByTimeAsync(10_000);
      expect(passed).toBe(false);
      fire(end, end === 'blur' ? window : document.body);
      await vi.advanceTimersByTimeAsync(CLICK_GRACE_MS - 1);
      expect(passed).toBe(false);
      await vi.advanceTimersByTimeAsync(1);
      expect(passed).toBe(true);
      await ask();
      expect(passed).toBe(true);
    },
  );

  it('goes on waiting when the next press starts right after the first one', async () => {
    fire('pointerdown');
    await ask();
    fire('pointerup');
    await vi.advanceTimersByTimeAsync(CLICK_GRACE_MS - 1);
    fire('pointerdown');
    await vi.advanceTimersByTimeAsync(CLICK_GRACE_MS * 2);
    expect(passed).toBe(false);
    fire('pointerup');
    await vi.advanceTimersByTimeAsync(CLICK_GRACE_MS - 1);
    fire('pointerup');
    await vi.advanceTimersByTimeAsync(CLICK_GRACE_MS - 1);
    expect(passed).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(passed).toBe(true);
  });

  it('lets all that wait through, each once', async () => {
    const go = vi.fn();
    fire('pointerdown');
    void gate.released().then(go);
    void gate.released().then(go);
    fire('pointerup');
    await vi.advanceTimersByTimeAsync(CLICK_GRACE_MS);
    expect(go).toHaveBeenCalledTimes(2);
  });

  it('does not wait for a slider, which is held while its result is watched', async () => {
    const add = (type: string): HTMLInputElement => {
      const input = document.createElement('input');
      input.type = type;
      document.body.append(input);
      return input;
    };
    fire('pointerdown', add('range'));
    await ask();
    expect(passed).toBe(true);
    fire('pointerdown', add('checkbox'));
    await ask();
    expect(passed).toBe(false);
  });

  it('leaves no timer behind when it is stopped right after a release', () => {
    fire('pointerdown');
    fire('pointerup');
    expect(vi.getTimerCount()).toBe(1);
    gate.stop();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('lets everything through and listens no more once it is stopped', async () => {
    fire('pointerdown');
    await ask();
    gate.stop();
    await vi.advanceTimersByTimeAsync(0);
    expect(passed).toBe(true);
    fire('pointerdown');
    await ask();
    expect(passed).toBe(true);
    fire('pointerup');
    expect(vi.getTimerCount()).toBe(0);
  });
});
