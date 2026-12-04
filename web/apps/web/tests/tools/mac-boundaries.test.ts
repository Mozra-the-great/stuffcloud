import { describe, expect, it } from 'vitest';
import {
  MAC_STYLES,
  formatMac,
  parseMac,
  type Mac,
  type MacErrorCode,
} from '../../src/tools/mac/mac.ts';
import { OuiIndex, parseCsv, parseOui } from '../../src/tools/mac/oui.ts';
import { MAX_FILES } from '../../src/tools/mac/oui.ts';
import { isInput } from '../../src/tools/mac/task.ts';
import { talkToWorker } from '../worker-entry.ts';
import { csvFile } from './mac-fixtures.ts';

// What the other MAC tests leave open (issue #162, StrykerJS survivors): where a dot, a group of four
// digits and a group of two meet, a text with an odd number of digits, the line endings and the empty
// rows of a CSV file, the header of a vendor list with padding and capitals, a row without the
// column, the lookup of a local address and of an assignment the registry lacks, the guard on the
// worker input and `worker.ts` run as a worker.

function errorOf(text: string): MacErrorCode | undefined {
  const parsed = parseMac(text);
  return parsed.ok ? undefined : parsed.error;
}

function bytesOf(text: string): readonly number[] {
  const parsed = parseMac(text);
  if (!parsed.ok) {
    throw new Error(`${text}: ${parsed.error}`);
  }
  return parsed.mac.bytes;
}

describe('the groups of an address', () => {
  it.each([
    ['aa.bb.cc.dd.ee.ff', 'group'],
    ['a.b.c.d.e.f', 'group'],
    ['aabb.cc.dd', 'group'],
    ['aabb.ccdd.ee', 'group'],
    ['aabb.ccd.eeff', 'group'],
    ['aabb-cc-dd', 'group'],
    ['abc:de:f0:12:34:56', 'group'],
    ['aabb-ccdd-ee', 'group'],
    ['aabbc-ccdd-eeff', 'group'],
    ['aa:bb:cc:dd:ee:', 'group'],
    ['aa::bb:cc:dd:ee', 'group'],
    ['aabb.ccdd', 'length'],
    ['aa:bb:cc', 'length'],
    ['aabbccddeeffa', 'length'],
    ['aabbccddeef', 'length'],
    ['aabbccddeeff00', 'length'],
    ['a', 'length'],
    ['aabb:ccdd:eeff:0011:2233', 'length'],
    ['aa:bb:cc:dd:ee:ff:00', 'length'],
    ['aa:bb-cc', 'separators'],
    ['aa:bb:cc.dd', 'separators'],
    ['aa bb cc dd ee ff', 'characters'],
    ['aa:bb:cc:dd:ee:gg', 'characters'],
    ['aabbccddeegg', 'characters'],
    ['', 'empty'],
    ['   ', 'empty'],
  ] as const)('%j is refused as %s', (text, code) => {
    expect(errorOf(text)).toBe(code);
  });

  it.each([
    ['aabb.ccdd.eeff', [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]],
    ['aabb-ccdd-eeff', [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]],
    ['aabb:ccdd:eeff', [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]],
    ['AABB.CCDD.EEFF.0011', [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00, 0x11]],
    ['aa-bb-cc-dd-ee-ff', [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]],
    ['0:1:2:a:b:c', [0, 1, 2, 10, 11, 12]],
    ['aabbccddeeff', [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]],
    ['aabbccddeeff0011', [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00, 0x11]],
    ['  aa:bb:cc:dd:ee:ff  ', [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]],
  ])('reads %j', (text, bytes) => {
    expect(bytesOf(text)).toEqual(bytes);
  });
});

describe('writing an address', () => {
  it('lists the six styles', () => {
    expect(MAC_STYLES).toEqual([
      'colon-lower',
      'colon-upper',
      'dash-upper',
      'dot-lower',
      'bare-lower',
      'bare-upper',
    ]);
  });

  it('writes the dotted style in groups of four digits, and leaves out a rest of fewer', () => {
    expect(formatMac({ bytes: [1, 2, 3, 4, 5, 6] }, 'dot-lower')).toBe('0102.0304.0506');
    expect(formatMac({ bytes: [1, 2, 3] }, 'dot-lower')).toBe('0102');
    expect(formatMac({ bytes: [1] }, 'dot-lower')).toBe('');
    expect(formatMac({ bytes: [] }, 'dot-lower')).toBe('');
  });
});

describe('a CSV file', () => {
  const rowsOf = (text: string): readonly (readonly string[])[] | undefined => {
    const parsed = parseCsv(text);
    return parsed.ok ? parsed.rows : undefined;
  };

  it.each([
    ['a\r\nb\r\n', [['a'], ['b']]],
    ['a\rb\r', [['a'], ['b']]],
    ['a\nb\n', [['a'], ['b']]],
    ['a\r\n\r\nb', [['a'], ['b']]],
    ['a\n\n\nb', [['a'], ['b']]],
    ['\r\n', []],
    ['\n', []],
    ['', []],
    ['a', [['a']]],
    [',\n', [['', '']]],
    ['a,\r\n', [['a', '']]],
    [',a', [['', 'a']]],
    ['""\n', [['']]],
    ['"",""\r\n', [['', '']]],
    ['""', [['']]],
    ['"a\r\nb",c\r\nd', [['a\r\nb', 'c'], ['d']]],
    ['"a""b"\n', [['a"b']]],
    ['"a"""\n', [['a"']]],
    ['a"b,c', [['a"b', 'c']]],
    ['﻿a,b', [['a', 'b']]],
  ] as const)('reads %j', (text, rows) => {
    expect(rowsOf(text)).toEqual(rows);
  });

  it('refuses a quote that is never closed', () => {
    expect(parseCsv('"abc')).toEqual({ ok: false, error: 'unterminated' });
    expect(parseCsv('a,"b\nc')).toEqual({ ok: false, error: 'unterminated' });
    expect(parseCsv('"a""')).toEqual({ ok: false, error: 'unterminated' });
  });
});

describe('a vendor list', () => {
  it('needs a header, with both columns', () => {
    expect(parseOui('')).toEqual({ ok: false, error: 'columns' });
    expect(parseOui('﻿')).toEqual({ ok: false, error: 'columns' });
    expect(parseOui('\r\n\r\n')).toEqual({ ok: false, error: 'columns' });
    expect(parseOui('Assignment\r\n00A0B0')).toEqual({ ok: false, error: 'columns' });
    expect(parseOui('Organization Name\r\nName')).toEqual({ ok: false, error: 'columns' });
    expect(parseOui('Assignment,Organization Name\r\n')).toEqual({ ok: false, error: 'empty' });
  });

  it('reads a header and a prefix with spaces around them and in any case', () => {
    const parsed = parseOui(
      'Registry, ASSIGNMENT ,  Organisation Name \r\nMA-L, 00a0b0 , Example Ltd\r\n',
    );
    expect(parsed).toEqual({ ok: true, prefixes: ['00A0B0'], names: ['Example Ltd'], skipped: 0 });
  });

  it('counts a row without the column of the assignment or of the name as skipped', () => {
    const parsed = parseOui(
      [
        'Registry,Assignment,Organization Name',
        'MA-L',
        'MA-L,00A0B0',
        'MA-L,00A0B1,Short Name',
      ].join('\n'),
    );
    expect(parsed).toEqual({ ok: true, prefixes: ['00A0B1'], names: ['Short Name'], skipped: 2 });
  });

  it('reads a row whose columns come in another order', () => {
    expect(parseOui('Organization Name,Assignment\nExample Ltd,00A0B0')).toEqual({
      ok: true,
      prefixes: ['00A0B0'],
      names: ['Example Ltd'],
      skipped: 0,
    });
  });
});

describe('the lookup of a vendor', () => {
  const mac = (text: string): Mac => ({ bytes: bytesOf(text) });

  it('finds the longest assignment, and falls through to the shorter ones', () => {
    const index = new OuiIndex(
      ['00A0B0', '00A0B0C', '00A0B0C1D', '08F1A2', '1C2D3E4'],
      ['Large', 'Medium', 'Small', 'Other', 'Other medium'],
    );
    expect(index.lookup(mac('00:a0:b0:c1:d2:e3'))).toEqual({
      name: 'Small',
      prefix: '00A0B0C1D',
      registry: 'MA-S',
    });
    expect(index.lookup(mac('00:a0:b0:c2:00:00'))).toEqual({
      name: 'Medium',
      prefix: '00A0B0C',
      registry: 'MA-M',
    });
    expect(index.lookup(mac('00:a0:b0:d0:00:00'))).toEqual({
      name: 'Large',
      prefix: '00A0B0',
      registry: 'MA-L',
    });
    expect(index.lookup(mac('08:f1:a2:00:00:00'))).toEqual({
      name: 'Other',
      prefix: '08F1A2',
      registry: 'MA-L',
    });
    expect(index.lookup(mac('1c:2d:3e:4f:00:00'))).toEqual({
      name: 'Other medium',
      prefix: '1C2D3E4',
      registry: 'MA-M',
    });
    expect(index.lookup(mac('08:f1:a3:00:00:00'))).toBeUndefined();
  });

  it('gives a locally administered address no vendor, whatever the list holds', () => {
    // 02:00:5e is the local form of 00:00:5e: with the local bit cleared it would be that assignment.
    const index = new OuiIndex(['00005E', '000000'], ['Listed', 'Zero']);
    expect(index.lookup(mac('00:00:5e:00:00:01'))).toMatchObject({ name: 'Listed' });
    expect(index.lookup(mac('02:00:5e:00:00:01'))).toBeUndefined();
    expect(index.lookup(mac('02:00:00:00:00:01'))).toBeUndefined();
    expect(index.lookup(mac('06:00:00:00:00:01'))).toBeUndefined();
  });

  it('ignores the group bit, which the registry lists as cleared', () => {
    const index = new OuiIndex(['00005E'], ['Listed']);
    expect(index.lookup(mac('01:00:5e:00:00:01'))).toMatchObject({ name: 'Listed' });
  });

  it('gives an entry without a name the empty name', () => {
    const index = new OuiIndex(['00005E', '08F1A2'], ['Only the first']);
    expect(index.size).toBe(2);
    expect(index.lookup(mac('08:f1:a2:00:00:00'))).toEqual({
      name: '',
      prefix: '08F1A2',
      registry: 'MA-L',
    });
  });
});

describe('the guard on the worker input', () => {
  const file = csvFile('oui.csv', 'x');

  it('takes 1 to 8 files and nothing else', () => {
    expect(isInput({ files: [file] })).toBe(true);
    expect(isInput({ files: Array.from({ length: MAX_FILES }, () => file) })).toBe(true);
    expect(isInput({ files: Array.from({ length: MAX_FILES + 1 }, () => file) })).toBe(false);
    expect(isInput({ files: [] })).toBe(false);
    expect(isInput({ files: [file, 'x'] })).toBe(false);
    expect(isInput({ files: [{ name: 'a', size: 1 }] })).toBe(false);
    expect(isInput({ files: 'oui.csv' })).toBe(false);
    expect(isInput({ files: file })).toBe(false);
    expect(isInput({})).toBe(false);
    expect(isInput(null)).toBe(false);
    expect(isInput(undefined)).toBe(false);
    expect(isInput('files')).toBe(false);
    expect(isInput(5)).toBe(false);
  });
});

describe('worker.ts', () => {
  it('reads the files of a request, and refuses input of the wrong shape', async () => {
    const replies = await talkToWorker(
      () => import('../../src/tools/mac/worker.ts'),
      [
        {
          type: 'run',
          id: 1,
          input: {
            files: [csvFile('oui.csv', 'Assignment,Organization Name\n00A0B0,Example Ltd\n')],
          },
        },
        { type: 'run', id: 2, input: { files: [] } },
      ],
      // Two messages of progress and the result of the first request, the refusal of the second.
      4,
    );
    const answer = (id: number): unknown =>
      replies.find(
        (message) =>
          (message as { id: number; type: string }).id === id &&
          (message as { type: string }).type !== 'progress',
      );
    expect(answer(1)).toMatchObject({
      type: 'result',
      id: 1,
      output: { ok: true, prefixes: ['00A0B0'], names: ['Example Ltd'] },
    });
    expect(answer(2)).toEqual({
      type: 'error',
      id: 2,
      message: 'the worker received input it cannot work with',
    });
  });
});
