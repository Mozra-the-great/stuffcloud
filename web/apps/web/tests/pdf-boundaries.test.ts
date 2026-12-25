import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { buildFiles, inspectFile } from '../src/pdf/client.ts';
import { formatBytes } from '../src/pdf/format.ts';
import { canRedo, canUndo, commit, redo, startHistory, undo } from '../src/pdf/history.ts';
import { isAbort } from '../src/pdf/issues.ts';
import { parsePosition } from '../src/pdf/page-actions.ts';
import { rotate, shift } from '../src/pdf/page-edit.ts';
import { parseRanges } from '../src/pdf/ranges.ts';
import { planSplit, type SplitInput } from '../src/pdf/split-plan.ts';
import { isPdfInput } from '../src/pdf/task.ts';
import { drawThumb } from '../src/pdf/thumb-draw.ts';
import { isThumbInput } from '../src/pdf/thumb-input.ts';
import { ThumbnailStore } from '../src/pdf/thumbs.svelte.ts';
import type { PdfInput, PdfOutput, PdfRunner, ThumbInput, ThumbOutput } from '../src/pdf/types.ts';
import { buildZip, ZipLimitError, type ZipEntry } from '../src/pdf/zip.ts';
import { makeEncryptedPdf, makePdf, pdfFile } from './pdf-fixtures.ts';
import { fakeBitmap, fakeThumbs, inProcessOps } from './pdf-helpers.ts';

// The edges of the small PDF modules that the first measurement of mutation testing found open (#162).

const runners = vi.hoisted(
  (): {
    ops: unknown;
    thumbs: unknown;
    createOps: Mock<() => void>;
    createThumbs: Mock<() => void>;
  } => ({
    ops: undefined,
    thumbs: undefined,
    createOps: vi.fn<() => void>(),
    createThumbs: vi.fn<() => void>(),
  }),
);

vi.mock('../src/pdf/runners.ts', () => ({
  createOpsRunner: () => {
    runners.createOps();
    return runners.ops;
  },
  createThumbRunner: () => {
    runners.createThumbs();
    return runners.thumbs;
  },
}));

const { SingleDocument } = await import('../src/pdf/session.svelte.ts');

describe('planSplit: the number of pages per file', () => {
  const input = (everyText: string, pageCount = 100): SplitInput => ({
    mode: 'every',
    fileName: 'report.pdf',
    pageCount,
    rangesText: '',
    everyText,
    selected: new Set(),
  });

  it('takes the number with white space around it, and says nothing for white space alone', () => {
    const plan = planSplit(input(' 3 ', 10));
    expect(plan.ok && plan.outputs.map((output) => output.name)).toEqual([
      'report_part-1.pdf',
      'report_part-2.pdf',
      'report_part-3.pdf',
      'report_part-4.pdf',
    ]);
    expect(planSplit(input('   '))).toEqual({ ok: false, message: '' });
    expect(planSplit(input(''))).toEqual({ ok: false, message: '' });
  });

  it('takes a number of several digits, up to nine', () => {
    const plan = planSplit(input('12'));
    expect(plan.ok && plan.outputs).toHaveLength(9);
    // More than there are pages is the same sentence as any other number that does not fit.
    const nine = planSplit(input('000000003', 10));
    expect(nine.ok && nine.outputs).toHaveLength(4);
  });

  it.each(['1e1', '0x10', '+3', '3.0', '3x', 'x3', '1234567890', '-3', '3 4'])(
    'does not read "%s" as a number, however JavaScript reads it',
    (text) => {
      const plan = planSplit(input(text, 2000));
      expect(plan.ok).toBe(false);
      expect(!plan.ok && plan.message).not.toBe('');
    },
  );
});

describe('parsePosition', () => {
  it.each([
    ['12', 20, 12],
    [' 7 ', 20, 7],
    ['1', 20, 1],
    ['20', 20, 20],
    ['0', 20, undefined],
    ['21', 20, undefined],
    ['', 20, undefined],
    ['1e1', 20, undefined],
    ['+3', 20, undefined],
    ['3.0', 20, undefined],
    ['1234567890', 2_000_000_000, undefined],
  ])('reads "%s" among %i pages as %s', (text, max, expected) => {
    expect(parsePosition(text, max)).toBe(expected);
  });
});

describe('parseRanges: a page without a dash', () => {
  it('is one page, and a dash with nothing behind it runs to the end', () => {
    expect(parseRanges('5', 9)).toEqual({ ok: true, ranges: [{ from: 5, to: 5 }] });
    expect(parseRanges('5-', 9)).toEqual({ ok: true, ranges: [{ from: 5, to: 9 }] });
    expect(parseRanges('5 - ', 9)).toEqual({ ok: true, ranges: [{ from: 5, to: 9 }] });
    expect(parseRanges('5-7', 9)).toEqual({ ok: true, ranges: [{ from: 5, to: 7 }] });
  });
});

describe('client: an answer of the wrong kind', () => {
  const answering = (output: PdfOutput): PdfRunner<PdfInput, PdfOutput> => ({
    run: () => Promise.resolve(output),
    terminate: vi.fn(),
  });

  it('is refused with a sentence for the job', async () => {
    await expect(
      inspectFile(answering({ kind: 'build', ok: true, files: [] }), new Blob([])),
    ).rejects.toThrow(new TypeError('the worker answered an inspect job with something else'));
    await expect(
      buildFiles(answering({ kind: 'inspect', ok: false, issue: 'broken' }), [], []),
    ).rejects.toThrow(new TypeError('the worker answered a build job with something else'));
  });
});

describe('formatBytes: digits after the point', () => {
  it('shows one for a unit above bytes and none for bytes', () => {
    expect(formatBytes(1536, 'en')).toBe('1.5kB');
    expect(formatBytes(1024 * 1024 * 1.26, 'en')).toBe('1.3MB');
    expect(formatBytes(2 * 1024 ** 3, 'en')).toBe('2GB');
    expect(formatBytes(1023, 'en')).toBe('1,023B');
    expect(formatBytes(1.5, 'en')).toBe('2B');
  });
});

describe('history: redo keeps the way back', () => {
  it('puts the state it leaves into the past again', () => {
    const history = commit(commit(startHistory('a', 1), 'b', 2), 'c', 3);
    const back = undo(undo(history));
    expect(back.present.value).toBe('a');
    expect(canUndo(back)).toBe(false);
    const forward = redo(back);
    expect(forward.present.value).toBe('b');
    expect(forward.past.map((entry) => entry.value)).toEqual(['a']);
    expect(forward.future.map((entry) => entry.value)).toEqual(['c']);
    expect(canUndo(forward)).toBe(true);
    expect(canRedo(forward)).toBe(true);
  });
});

describe('isAbort', () => {
  it.each([
    [new DOMException('x', 'AbortError'), true],
    [{ name: 'AbortError' }, true],
    [{ name: 'TypeError' }, false],
    [{ message: 'AbortError' }, false],
    ['AbortError', false],
    [null, false],
    [undefined, false],
    [42, false],
  ])('answers for %o', (error, expected) => {
    expect(isAbort(error)).toBe(expected);
  });
});

describe('page-edit: moving a selection', () => {
  const pages = [0, 1, 2, 3].map((id) => ({ id, turn: 0 }));
  const ids = (list: readonly { id: number }[]): number[] => list.map((page) => page.id);

  it('moves a block one place and keeps one at the edge where it is', () => {
    expect(ids(shift(pages, new Set([1, 2]), -1))).toEqual([1, 2, 0, 3]);
    expect(ids(shift(pages, new Set([1, 2]), 1))).toEqual([0, 3, 1, 2]);
    expect(ids(shift(pages, new Set([0, 1]), -1))).toEqual([0, 1, 2, 3]);
    expect(ids(shift(pages, new Set([2, 3]), 1))).toEqual([0, 1, 2, 3]);
    expect(ids(shift([], new Set([0]), 1))).toEqual([]);
  });

  it('turns only the pages asked for', () => {
    expect(rotate(pages, new Set([1]), 90).map((page) => page.turn)).toEqual([0, 90, 0, 0]);
  });
});

describe('isPdfInput', () => {
  const part = { source: 0, pages: [{ index: 0, turn: 0 }] };
  const build = (overrides: Record<string, unknown> = {}): unknown => ({
    kind: 'build',
    withChecksums: false,
    sources: [new Blob([])],
    outputs: [{ name: 'a.pdf', parts: [part] }],
    ...overrides,
  });

  it('accepts a job of either kind', () => {
    expect(isPdfInput({ kind: 'inspect', file: new Blob([]) })).toBe(true);
    expect(isPdfInput(build())).toBe(true);
    expect(isPdfInput(build({ outputs: [] }))).toBe(true);
  });

  it.each([undefined, null, 'build', 42, [], {}])('refuses %o', (value) => {
    expect(isPdfInput(value)).toBe(false);
  });

  it('needs the kind to be one of the two', () => {
    expect(isPdfInput(build({ kind: 'other' }))).toBe(false);
    expect(isPdfInput({ kind: 'inspect', file: 'x' })).toBe(false);
    expect(isPdfInput(build({ withChecksums: 'yes' }))).toBe(false);
    expect(isPdfInput(build({ sources: ['x'] }))).toBe(false);
  });

  it('checks every output, every part and every page, not only one of them', () => {
    const goodSpec = { name: 'a.pdf', parts: [part] };
    expect(isPdfInput(build({ outputs: [goodSpec, { name: 5, parts: [] }] }))).toBe(false);
    expect(isPdfInput(build({ outputs: [goodSpec, { name: 'b.pdf', parts: 'x' }] }))).toBe(false);
    expect(
      isPdfInput(
        build({ outputs: [{ name: 'a.pdf', parts: [part, { source: 'x', pages: [] }] }] }),
      ),
    ).toBe(false);
    expect(
      isPdfInput(build({ outputs: [{ name: 'a.pdf', parts: [part, { source: 0, pages: 'x' }] }] })),
    ).toBe(false);
    expect(
      isPdfInput(
        build({
          outputs: [
            {
              name: 'a.pdf',
              parts: [
                {
                  source: 0,
                  pages: [
                    { index: 0, turn: 0 },
                    { index: 'a', turn: 0 },
                  ],
                },
              ],
            },
          ],
        }),
      ),
    ).toBe(false);
    expect(
      isPdfInput(
        build({
          outputs: [
            {
              name: 'a.pdf',
              parts: [
                {
                  source: 0,
                  pages: [
                    { index: 0, turn: 0 },
                    { index: 1, turn: '0' },
                  ],
                },
              ],
            },
          ],
        }),
      ),
    ).toBe(false);
    expect(
      isPdfInput(
        build({
          outputs: [
            { name: 'a.pdf', parts: [{ source: 0, pages: [{ index: 0, turn: 0 }, null] }] },
          ],
        }),
      ),
    ).toBe(false);
  });
});

describe('isThumbInput', () => {
  const valid = { file: new Blob([]), pages: [0, 1], width: 320 };

  it('accepts a job and refuses what is not one', () => {
    expect(isThumbInput(valid)).toBe(true);
    for (const value of [undefined, null, 'x', 42]) {
      expect(isThumbInput(value), String(value)).toBe(false);
    }
    expect(isThumbInput({ ...valid, width: '320' })).toBe(false);
    expect(isThumbInput({ ...valid, width: Number.NaN })).toBe(false);
    expect(isThumbInput({ ...valid, width: Infinity })).toBe(false);
    expect(isThumbInput({ ...valid, width: 15 })).toBe(false);
    expect(isThumbInput({ ...valid, width: 16 })).toBe(true);
    expect(isThumbInput({ ...valid, width: 2048 })).toBe(true);
    expect(isThumbInput({ ...valid, width: 2049 })).toBe(false);
    expect(isThumbInput({ ...valid, file: 'x' })).toBe(false);
    expect(isThumbInput({ ...valid, pages: 'x' })).toBe(false);
  });
});

describe('drawThumb: the calls on the canvas', () => {
  it('asks for a 2D context and brackets the drawing with save and restore, also when it fails', () => {
    const calls: string[] = [];
    const context = {
      save: (): void => void calls.push('save'),
      restore: (): void => void calls.push('restore'),
      translate: (): void => void calls.push('translate'),
      rotate: (): void => void calls.push('rotate'),
      drawImage: (): void => void calls.push('drawImage'),
    };
    const getContext = vi.fn(() => context);
    const canvas = { width: 0, height: 0, getContext } as unknown as HTMLCanvasElement;
    drawThumb(canvas, fakeBitmap(20, 30), 90);
    expect(getContext).toHaveBeenCalledWith('2d');
    expect(calls).toEqual(['save', 'translate', 'rotate', 'drawImage', 'restore']);

    calls.length = 0;
    context.drawImage = (): void => {
      calls.push('drawImage');
      throw new DOMException('released', 'InvalidStateError');
    };
    drawThumb(canvas, fakeBitmap(20, 30), 0);
    expect(calls).toEqual(['save', 'translate', 'rotate', 'drawImage', 'restore']);
  });
});

describe('ThumbnailStore: an answer that says no', () => {
  it('is a failure, also when the store was already let go', async () => {
    let answer: (output: ThumbOutput) => void = () => undefined;
    const runner: PdfRunner<ThumbInput, ThumbOutput> = {
      run: () =>
        new Promise<ThumbOutput>((resolve) => {
          answer = resolve;
        }),
      terminate: vi.fn(),
    };
    const store = new ThumbnailStore(runner, new Blob(['x']), 3);
    store.start();
    store.dispose();
    answer({ ok: false, issue: 'broken' });
    await vi.waitFor(() => {
      expect(store.failed).toBe(true);
    });
  });

  it('frees what it has and skips the pages that have no picture, also on dispose', async () => {
    const bitmap = fakeBitmap();
    const runner: PdfRunner<ThumbInput, ThumbOutput> = {
      run: () => Promise.resolve({ ok: true, thumbs: [{ page: 2, bitmap }] }),
      terminate: vi.fn(),
    };
    const store = new ThumbnailStore(runner, new Blob(['x']), 3);
    store.start();
    await vi.waitFor(() => {
      expect(store.bitmap(2)).toBe(bitmap);
    });
    expect(store.bitmap(0)).toBeUndefined();
    expect(store.bitmap(1)).toBeUndefined();
    expect(() => {
      store.dispose();
    }).not.toThrow();
    expect(bitmap.close).toHaveBeenCalledTimes(1);
    expect(store.bitmap(2)).toBeUndefined();
  });

  it('keeps no bitmap for a page it never asked for', () => {
    const store = new ThumbnailStore(fakeThumbs(), new Blob(['x']), 2);
    expect(store.bitmap(0)).toBeUndefined();
    expect(store.bitmap(5)).toBeUndefined();
    expect(store.failed).toBe(false);
  });
});

describe('SingleDocument: what it starts with and what it lets go of', () => {
  beforeEach(() => {
    runners.ops = inProcessOps();
    runners.thumbs = fakeThumbs();
    runners.createOps.mockClear();
    runners.createThumbs.mockClear();
  });

  it('starts with no rotations, no failure and no pictures', () => {
    const doc = new SingleDocument();
    expect(doc.rotations).toEqual([]);
    expect(doc.crashed).toBe(false);
    expect(doc.issue).toBeUndefined();
    expect(doc.thumbs).toBeUndefined();
  });

  it('draws nothing for a file that could not be opened', async () => {
    const doc = new SingleDocument();
    expect(await doc.open(pdfFile(await makeEncryptedPdf()))).toBe(false);
    expect(doc.file).toBeDefined();
    expect(doc.state).toBe('empty');
    doc.startThumbs();
    expect(doc.thumbs).toBeUndefined();
    expect(runners.createThumbs).not.toHaveBeenCalled();
  });

  it('draws nothing when it is ready but has no file', () => {
    const doc = new SingleDocument();
    doc.state = 'ready';
    doc.startThumbs();
    expect(doc.thumbs).toBeUndefined();
    expect(runners.createThumbs).not.toHaveBeenCalled();
  });

  it('forgets everything on dispose, without a close before it', async () => {
    const doc = new SingleDocument();
    await doc.open(pdfFile(await makePdf(2)));
    doc.startThumbs();
    expect(doc.thumbs).toBeDefined();
    doc.dispose();
    expect(doc.state).toBe('empty');
    expect(doc.file).toBeUndefined();
    expect(doc.pageCount).toBe(0);
    expect(doc.rotations).toEqual([]);
    expect(doc.thumbs).toBeUndefined();
  });
});

describe('buildZip: the bytes of the archive', () => {
  const le16 = (value: number): number[] => [value & 0xff, (value >> 8) & 0xff];
  const le32 = (value: number): number[] => [...le16(value & 0xffff), ...le16(value >>> 16)];
  const text = (value: string): number[] => [...new TextEncoder().encode(value)];

  it('writes every field of both headers and the end record, little-endian', async () => {
    const when = new Date(2025, 5, 6, 12, 30, 4);
    const time = (12 << 11) | (30 << 5) | 2;
    const date = ((2025 - 1980) << 9) | (6 << 5) | 6;
    const first: ZipEntry = {
      name: 'a.pdf',
      data: new Uint8Array([1, 2, 3]),
      size: 3,
      crc32: 0x01020304,
    };
    const second: ZipEntry = { name: 'ü', data: new Blob(['xy']), size: 2, crc32: 0xa0b0c0d0 };
    const bytes = new Uint8Array(await buildZip([first, second], when).arrayBuffer());

    const local = (entry: ZipEntry, name: number[]): number[] => [
      ...le32(0x04034b50),
      ...le16(20),
      ...le16(0x0800),
      ...le16(0),
      ...le16(time),
      ...le16(date),
      ...le32(entry.crc32),
      ...le32(entry.size),
      ...le32(entry.size),
      ...le16(name.length),
      ...le16(0),
      ...name,
    ];
    const central = (entry: ZipEntry, name: number[], offset: number): number[] => [
      ...le32(0x02014b50),
      ...le16(20),
      ...le16(20),
      ...le16(0x0800),
      ...le16(0),
      ...le16(time),
      ...le16(date),
      ...le32(entry.crc32),
      ...le32(entry.size),
      ...le32(entry.size),
      ...le16(name.length),
      ...le16(0),
      ...le16(0),
      ...le16(0),
      ...le16(0),
      ...le32(0),
      ...le32(offset),
      ...name,
    ];
    const nameA = text('a.pdf');
    const nameB = text('ü');
    const firstLocal = local(first, nameA);
    const secondLocal = local(second, nameB);
    const offsetB = firstLocal.length + 3;
    const directory = [...central(first, nameA, 0), ...central(second, nameB, offsetB)];
    const expected = [
      ...firstLocal,
      1,
      2,
      3,
      ...secondLocal,
      ...text('xy'),
      ...directory,
      ...le32(0x06054b50),
      ...le16(0),
      ...le16(0),
      ...le16(2),
      ...le16(2),
      ...le32(directory.length),
      ...le32(offsetB + secondLocal.length + 2),
      ...le16(0),
    ];
    expect([...bytes]).toEqual(expected);
  });

  it('takes 65 534 entries and refuses one more', () => {
    // The archive itself is not looked at here (a Blob of 131 000 parts is slow to make in jsdom).
    vi.stubGlobal(
      'Blob',
      class {
        constructor(readonly parts: readonly unknown[]) {}
      },
    );
    try {
      const one: ZipEntry = { name: 'f', data: new Uint8Array(0), size: 0, crc32: 0 };
      expect(() => buildZip(Array.from({ length: 0xfffe }, () => one))).not.toThrow();
      expect(() => buildZip(Array.from({ length: 0xffff }, () => one))).toThrow(
        new ZipLimitError('a ZIP archive holds at most 65534 files'),
      );
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('says how large packed content is, and with which method', async () => {
    const data = new Uint8Array([1, 2]);
    const both = buildZip([
      { name: 'a', data, size: 2, crc32: 7, unpacked: 9 },
      { name: 'b', data, size: 2, crc32: 7 },
    ]);
    const view = new DataView(await both.arrayBuffer());
    const directory = 2 * (30 + 1 + 2);
    const said = [0, 33].map((at) => [8, 18, 22].map((field) => view.getUint8(at + field)));
    const again = [0, 47].map((at) =>
      [10, 20, 24].map((field) => view.getUint8(directory + at + field)),
    );
    expect(said).toEqual([
      [8, 2, 9],
      [0, 2, 2],
    ]);
    expect(again).toEqual(said);
  });

  it('names its error, and refuses an archive of 4 GiB or more with a sentence', () => {
    expect(new ZipLimitError('x').name).toBe('ZipLimitError');
    const huge: ZipEntry = { name: 'big', data: new Uint8Array(0), size: 0x1_0000_0000, crc32: 0 };
    expect(() => buildZip([huge])).toThrow(
      new ZipLimitError('the archive would be larger than 4 GiB'),
    );
    const exact: ZipEntry = {
      name: 'big',
      data: new Uint8Array(0),
      size: 0xffff_ffff - 30 - 3,
      crc32: 0,
    };
    expect(() => buildZip([exact])).toThrow(ZipLimitError);
  });
});
