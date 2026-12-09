import { beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import { FormatUnsupportedError } from '../../src/images/codec.ts';
import { sameFormat } from '../../src/images/formats.ts';
import { ImageTooLargeError, MAX_PIXELS, MAX_SIDE } from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import {
  editFile,
  inspectFile,
  issueOf,
  OutputTooLargeError,
  previewFile,
  previewSize,
  shape,
  type EditDeps,
} from '../../src/tools/image-edit/edit.ts';
import { editIssueText } from '../../src/tools/image-edit/issues.ts';
import { HEADER_BYTES, MAX_FILE_BYTES } from '../../src/tools/image-edit/limits.ts';
import type { EditIssue, EditSettings } from '../../src/tools/image-edit/types.ts';
import { bmp, gif, jpeg, jpegTurned, png, webp } from '../image-fixtures.ts';
import { flat, numbered, pixelAt } from '../raster-helpers.ts';

const SAME: EditSettings = {
  orientation: { turns: 0, mirrored: false },
  crop: { kind: 'none' },
  resize: { mode: 'none' },
  format: 'same',
  quality: 90,
};

function blobOf(bytes: Uint8Array<ArrayBuffer>): Blob {
  return new Blob([bytes]);
}

/** Decoding and saving stand-ins: the picture is what the test says; the file is the format and the size. */
function fakeDeps(raster: Raster): {
  deps: EditDeps;
  decode: ReturnType<typeof vi.fn>;
  encode: ReturnType<typeof vi.fn>;
} {
  const decode = vi.fn((): Promise<Raster> => Promise.resolve(raster));
  const encode = vi.fn((shaped: Raster, format: string): Promise<Blob> =>
    Promise.resolve(new Blob([`${format}:${String(shaped.width)}x${String(shaped.height)}`])),
  );
  return { deps: { decode, encode }, decode, encode };
}

beforeEach(() => {
  i18n.setLocale('en');
});

describe('issueOf', () => {
  it('names each failure the visitor can do something about', () => {
    expect(issueOf(new ImageTooLargeError())).toBe('too-many-pixels');
    expect(issueOf(new OutputTooLargeError())).toBe('output-too-large');
    expect(issueOf(new FormatUnsupportedError('webp'))).toBe('format-unsupported');
  });

  it('calls a memory error of a browser by its name, and nothing else a memory error', () => {
    for (const message of [
      'Array buffer allocation failed',
      'allocation size overflow',
      'Out of memory',
      'Invalid array length',
      'Invalid typed array length: buffer length',
    ]) {
      expect(issueOf(new RangeError(message)), message).toBe('out-of-memory');
    }
    expect(issueOf(new RangeError('index out of bounds'))).toBe('failed');
    // Only a RangeError counts.
    expect(issueOf(new Error('allocation failed'))).toBe('failed');
    expect(issueOf(new TypeError('out of memory'))).toBe('failed');
    expect(issueOf('boom')).toBe('failed');
    expect(issueOf(undefined)).toBe('failed');
  });

  it('gives the errors their names', () => {
    expect(new OutputTooLargeError().name).toBe('OutputTooLargeError');
    expect(new OutputTooLargeError().message).toMatch(/too many pixels/);
  });
});

describe('inspectFile', () => {
  it('reports the format and the size of each kind of picture', async () => {
    const cases = [
      { file: png(40, 30), format: 'png', width: 40, height: 30 },
      { file: jpeg({ width: 64, height: 48 }), format: 'jpeg', width: 64, height: 48 },
      { file: gif(5, 6), format: 'gif', width: 5, height: 6 },
      { file: bmp(7, 8), format: 'bmp', width: 7, height: 8 },
      { file: webp('lossy', 9, 10), format: 'webp', width: 9, height: 10 },
    ] as const;
    for (const { file, ...expected } of cases) {
      expect(await inspectFile({ kind: 'inspect', file: blobOf(file) })).toEqual({
        kind: 'inspect',
        ok: true,
        ...expected,
      });
    }
  });

  it('reports a JPEG stored on its side the way it is shown', async () => {
    for (const value of [1, 2, 3, 4]) {
      expect(
        await inspectFile({ kind: 'inspect', file: blobOf(jpegTurned(64, 48, value)) }),
      ).toMatchObject({ width: 64, height: 48 });
    }
    for (const value of [5, 6, 7, 8]) {
      expect(
        await inspectFile({ kind: 'inspect', file: blobOf(jpegTurned(64, 48, value)) }),
      ).toMatchObject({ width: 48, height: 64 });
    }
  });

  it('refuses what is not a picture, a file over the size limit, and a picture over the pixel limits', async () => {
    const fail = (issue: EditIssue): unknown => ({ kind: 'inspect', ok: false, issue });
    expect(await inspectFile({ kind: 'inspect', file: new Blob(['plain text']) })).toEqual(
      fail('unsupported'),
    );
    expect(await inspectFile({ kind: 'inspect', file: new Blob([]) })).toEqual(fail('unsupported'));
    const huge = new Blob([]);
    Object.defineProperty(huge, 'size', { value: MAX_FILE_BYTES + 1 });
    expect(await inspectFile({ kind: 'inspect', file: huge })).toEqual(fail('too-large'));
    // At the limit the file is looked at (and found not to be a picture).
    const atLimit = new Blob([]);
    Object.defineProperty(atLimit, 'size', { value: MAX_FILE_BYTES });
    expect(await inspectFile({ kind: 'inspect', file: atLimit })).toEqual(fail('unsupported'));

    expect(await inspectFile({ kind: 'inspect', file: blobOf(png(MAX_SIDE + 1, 1)) })).toEqual(
      fail('too-many-pixels'),
    );
    expect(
      await inspectFile({ kind: 'inspect', file: blobOf(png(10_000, MAX_PIXELS / 10_000 + 1)) }),
    ).toEqual(fail('too-many-pixels'));
    expect(await inspectFile({ kind: 'inspect', file: blobOf(png(MAX_SIDE, 3000)) })).toMatchObject(
      { ok: true },
    );
  });

  it('reads only the start of a file', async () => {
    const slice = vi.fn((_start: number, end: number) => new Blob([png(2, 2)]).slice(0, end));
    const file = Object.assign(new Blob([png(2, 2)]), { slice });
    await inspectFile({ kind: 'inspect', file });
    expect(slice).toHaveBeenCalledWith(0, HEADER_BYTES);
  });

  it('turns a failing read into an issue', async () => {
    const file = Object.assign(new Blob(['x']), {
      slice: (): never => {
        throw new RangeError('Array buffer allocation failed');
      },
    });
    expect(await inspectFile({ kind: 'inspect', file })).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'out-of-memory',
    });
  });
});

describe('previewSize', () => {
  it('fits the longer side and keeps the proportions, never enlarging', () => {
    expect(previewSize(2000, 1000, 1000)).toEqual({ width: 1000, height: 500 });
    expect(previewSize(1000, 2000, 1000)).toEqual({ width: 500, height: 1000 });
    expect(previewSize(1000, 1000, 1000)).toEqual({ width: 1000, height: 1000 });
    expect(previewSize(300, 200, 1000)).toEqual({ width: 300, height: 200 });
    expect(previewSize(10_000, 3, 1000)).toEqual({ width: 1000, height: 1 });
    expect(previewSize(1001, 1, 1000)).toEqual({ width: 1000, height: 1 });
  });
});

describe('previewFile', () => {
  it('decodes the file and hands back a copy made to fit, with the size of the whole picture', async () => {
    const { deps, decode } = fakeDeps(numbered(8, 4));
    const file = blobOf(png(8, 4));
    const output = await previewFile({ kind: 'preview', file, maxSide: 4 }, deps);
    expect(decode).toHaveBeenCalledWith(file);
    expect(output).toMatchObject({ kind: 'preview', ok: true, width: 8, height: 4 });
    if (!output.ok) {
      throw new Error('preview failed');
    }
    expect([output.raster.width, output.raster.height]).toEqual([4, 2]);
    expect(output.raster.data).toHaveLength(4 * 2 * 4);
  });

  it('leaves a small picture as it is', async () => {
    const source = numbered(3, 2);
    const { deps } = fakeDeps(source);
    const output = await previewFile(
      { kind: 'preview', file: blobOf(png(3, 2)), maxSide: 1024 },
      deps,
    );
    if (!output.ok) {
      throw new Error('preview failed');
    }
    expect(Array.from(output.raster.data)).toEqual(Array.from(source.data));
  });

  it('reports a file that is not usable without decoding it', async () => {
    const { deps, decode } = fakeDeps(numbered(2, 2));
    expect(
      await previewFile({ kind: 'preview', file: new Blob(['no']), maxSide: 10 }, deps),
    ).toEqual({ kind: 'preview', ok: false, issue: 'unsupported' });
    expect(decode).not.toHaveBeenCalled();
  });

  it('turns a failing decoder into an issue', async () => {
    const deps: EditDeps = {
      decode: () => Promise.reject(new Error('cannot decode')),
      encode: () => Promise.reject(new Error('unused')),
    };
    expect(
      await previewFile({ kind: 'preview', file: blobOf(png(2, 2)), maxSide: 10 }, deps),
    ).toEqual({ kind: 'preview', ok: false, issue: 'failed' });
  });
});

describe('shape', () => {
  it('turns, then crops, then resizes', () => {
    const source = numbered(4, 2);
    const result = shape(source, {
      ...SAME,
      orientation: { turns: 1, mirrored: false },
      crop: { kind: 'rect', rect: { x: 0, y: 0, width: 2, height: 2 } },
      resize: { mode: 'percent', percent: 100 },
    });
    // Turned clockwise the picture is 2 wide and 4 high; the top 2 x 2 is kept.
    expect([result.width, result.height]).toEqual([2, 2]);
    expect(pixelAt(result, 0, 0)).toEqual(pixelAt(source, 0, 1));
    expect(pixelAt(result, 1, 0)).toEqual(pixelAt(source, 0, 0));
    expect(pixelAt(result, 0, 1)).toEqual(pixelAt(source, 1, 1));
    expect(pixelAt(result, 1, 1)).toEqual(pixelAt(source, 1, 0));
  });

  it('resizes what is left after the crop', () => {
    const result = shape(flat(10, 10, [10, 20, 30, 255]), {
      ...SAME,
      crop: { kind: 'rect', rect: { x: 2, y: 2, width: 6, height: 4 } },
      resize: { mode: 'pixels', width: 3, height: null, lock: true },
    });
    expect([result.width, result.height]).toEqual([3, 2]);
    expect(pixelAt(result, 1, 1)).toEqual([10, 20, 30, 255]);
  });

  it('refuses a result with too many pixels before making it', () => {
    expect(() =>
      shape(flat(2, 2, [0, 0, 0, 255]), {
        ...SAME,
        resize: { mode: 'pixels', width: MAX_SIDE + 1, height: 1, lock: false },
      }),
    ).toThrow(OutputTooLargeError);
  });
});

describe('editFile', () => {
  const noProgress = { progress: vi.fn() };

  it('decodes, shapes, saves, and reports the finished file with its size and checksum', async () => {
    const { deps, encode } = fakeDeps(numbered(8, 4));
    const progress = vi.fn();
    const output = await editFile(
      {
        kind: 'edit',
        file: blobOf(png(8, 4)),
        settings: { ...SAME, resize: { mode: 'percent', percent: 50 }, quality: 70 },
      },
      deps,
      { progress },
    );
    expect(encode).toHaveBeenCalledTimes(1);
    const [shaped, format, quality] = encode.mock.calls[0] as [Raster, string, number];
    expect([shaped.width, shaped.height, format, quality]).toEqual([4, 2, 'png', 70]);
    if (!output.ok) {
      throw new Error('edit failed');
    }
    expect(output).toMatchObject({ kind: 'edit', format: 'png', width: 4, height: 2 });
    expect(await output.blob.text()).toBe('png:4x2');
    expect(output.crc32).toBe(crc('png:4x2'));
    expect(progress.mock.calls).toEqual([
      [1, 3],
      [2, 3],
      [3, 3],
    ]);
  });

  it('computes the checksum of the saved bytes', async () => {
    const { deps } = fakeDeps(flat(1, 1, [0, 0, 0, 255]));
    const file = blobOf(png(1, 1));
    const first = await editFile({ kind: 'edit', file, settings: SAME }, deps, noProgress);
    const second = await editFile(
      { kind: 'edit', file, settings: { ...SAME, format: 'jpeg' } },
      deps,
      noProgress,
    );
    if (!first.ok || !second.ok) {
      throw new Error('edit failed');
    }
    // CRC-32 of "png:1x1" and of "jpeg:1x1", computed independently.
    expect(first.crc32).toBe(crc(`png:1x1`));
    expect(second.crc32).toBe(crc(`jpeg:1x1`));
    expect(first.crc32).not.toBe(second.crc32);
  });

  it('keeps the format of a JPEG and a WebP, and makes PNG of the others, unless one is chosen', async () => {
    const formats: [Uint8Array<ArrayBuffer>, string][] = [
      [jpeg({ width: 2, height: 2 }), 'jpeg'],
      [webp('lossless', 2, 2), 'webp'],
      [png(2, 2), 'png'],
      [gif(2, 2), 'png'],
      [bmp(2, 2), 'png'],
    ];
    for (const [file, expected] of formats) {
      const { deps } = fakeDeps(flat(2, 2, [1, 2, 3, 255]));
      const output = await editFile(
        { kind: 'edit', file: blobOf(file), settings: SAME },
        deps,
        noProgress,
      );
      expect(output).toMatchObject({ ok: true, format: expected });
    }
    for (const format of ['png', 'jpeg', 'webp'] as const) {
      const { deps } = fakeDeps(flat(2, 2, [1, 2, 3, 255]));
      const output = await editFile(
        { kind: 'edit', file: blobOf(gif(2, 2)), settings: { ...SAME, format } },
        deps,
        noProgress,
      );
      expect(output).toMatchObject({ ok: true, format });
    }
    expect(sameFormat('gif')).toBe('png');
  });

  it('refuses a file that is not usable, and a result that will be too large, before decoding', async () => {
    const { deps, decode } = fakeDeps(flat(2, 2, [0, 0, 0, 255]));
    expect(
      await editFile({ kind: 'edit', file: new Blob(['nope']), settings: SAME }, deps, noProgress),
    ).toEqual({ kind: 'edit', ok: false, issue: 'unsupported' });
    expect(
      await editFile(
        {
          kind: 'edit',
          file: blobOf(png(100, 100)),
          settings: { ...SAME, resize: { mode: 'percent', percent: 1000 } },
        },
        deps,
        noProgress,
      ),
    ).toMatchObject({ ok: true });
    decode.mockClear();
    expect(
      await editFile(
        {
          kind: 'edit',
          file: blobOf(png(10_000, 4000)),
          settings: { ...SAME, resize: { mode: 'percent', percent: 200 } },
        },
        deps,
        noProgress,
      ),
    ).toEqual({ kind: 'edit', ok: false, issue: 'output-too-large' });
    expect(decode).not.toHaveBeenCalled();
  });

  it('judges the result size by the picture as shown, not as stored', async () => {
    const { deps } = fakeDeps(flat(2, 2, [0, 0, 0, 255]));
    // Stored 16000 x 2000 is shown 2000 x 16000: a width of 16000 with the height kept is 256 MP.
    const settings: EditSettings = {
      ...SAME,
      resize: { mode: 'pixels', width: 16_000, height: null, lock: false },
    };
    expect(
      await editFile(
        { kind: 'edit', file: blobOf(jpegTurned(16_000, 2000, 6)), settings },
        deps,
        noProgress,
      ),
    ).toEqual({ kind: 'edit', ok: false, issue: 'output-too-large' });
    // Stored upright, the same settings give 16000 x 2000.
    expect(
      await editFile(
        { kind: 'edit', file: blobOf(jpegTurned(16_000, 2000, 1)), settings },
        deps,
        noProgress,
      ),
    ).toMatchObject({ ok: true });
  });

  it('turns a failing decoder, encoder or format into an issue and stops reporting progress', async () => {
    const progress = vi.fn();
    const failing = (decode: EditDeps['decode'], encode: EditDeps['encode']): Promise<unknown> =>
      editFile(
        { kind: 'edit', file: blobOf(png(2, 2)), settings: SAME },
        { decode, encode },
        { progress },
      );
    const raster = flat(2, 2, [0, 0, 0, 255]);
    expect(
      await failing(
        () => Promise.reject(new Error('bad')),
        () => Promise.resolve(new Blob()),
      ),
    ).toMatchObject({ ok: false, issue: 'failed' });
    expect(progress).not.toHaveBeenCalled();
    expect(
      await failing(
        () => Promise.resolve(raster),
        () => Promise.reject(new FormatUnsupportedError('webp')),
      ),
    ).toMatchObject({ ok: false, issue: 'format-unsupported' });
    expect(progress.mock.calls).toEqual([
      [1, 3],
      [2, 3],
    ]);
    expect(
      await failing(
        () => Promise.reject(new ImageTooLargeError()),
        () => Promise.resolve(new Blob()),
      ),
    ).toMatchObject({ ok: false, issue: 'too-many-pixels' });
  });
});

/** CRC-32 (IEEE) of the UTF-8 text, written out here so the test does not lean on the code it checks. */
function crc(text: string): number {
  let value = 0xffffffff;
  for (const byte of new TextEncoder().encode(text)) {
    value ^= byte;
    for (let bit = 0; bit < 8; bit += 1) {
      value = value & 1 ? (value >>> 1) ^ 0xedb88320 : value >>> 1;
    }
  }
  return (value ^ 0xffffffff) >>> 0;
}

describe('editIssueText', () => {
  it('has a sentence for every issue, with the name or the limits in it', () => {
    const texts: [EditIssue, RegExp][] = [
      ['unsupported', /photo\.png/],
      ['too-large', /photo\.png.*128/],
      [
        'too-many-pixels',
        /photo\.png has too many pixels: at most 50 megapixels and 16,384 pixels/,
      ],
      ['output-too-large', /photo\.png/],
      ['out-of-memory', /photo\.png/],
      ['format-unsupported', /./],
      ['failed', /photo\.png/],
    ];
    for (const [issue, pattern] of texts) {
      expect(editIssueText(issue, 'photo.png'), issue).toMatch(pattern);
    }
    const all = new Set(texts.map(([issue]) => editIssueText(issue, 'photo.png')));
    expect(all.size).toBe(texts.length);
  });

  it('speaks German too', () => {
    i18n.setLocale('de');
    expect(editIssueText('unsupported', 'foto.png')).toContain('foto.png');
    expect(editIssueText('unsupported', 'foto.png')).not.toBe(
      (i18n.setLocale('en'), editIssueText('unsupported', 'foto.png')),
    );
  });
});
