import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import type { ConvertError, Input } from '../../src/tools/json-yaml-xml/convert.ts';
import { convertErrorText } from '../../src/tools/json-yaml-xml/messages.ts';
import { talkToWorkerDetailed } from '../worker-entry.ts';

// What the other message tests leave open (issue #162, StrykerJS survivors): what is said when an
// error leaves out a field, which of the write messages is picked for which format, and which
// position is worth telling; and that the worker file checks what it is sent.

afterEach(() => {
  i18n.setLocale('en');
});

function read(code: string, rest: Partial<ConvertError> = {}): ConvertError {
  return { where: 'read', format: 'xml', code, ...rest };
}

describe('convertErrorText: an XML error that leaves a field out', () => {
  it('shows an empty tag for an element that is not named', () => {
    expect(convertErrorText(read('unexpectedEnd'))).toBe(
      'XML input: The element <> is never closed.',
    );
  });

  it('shows nothing where a character is not named, and the null character where a bad one is not', () => {
    expect(convertErrorText(read('badAttribute'))).toContain('Not a valid attribute near . ');
    expect(convertErrorText(read('badCharacter'))).toBe('XML input: U+0000 is not allowed here.');
  });
});

describe('convertErrorText: what cannot be written', () => {
  it('picks the XML wording only for XML', () => {
    const write = (format: ConvertError['format'], code: string): string =>
      convertErrorText({ where: 'write', format, code, path: '$.a', found: 'x' });
    expect(write('xml', 'tooDeep')).toContain('The nesting is deeper than');
    expect(write('json', 'tooDeep')).toBe(
      'This cannot be written as JSON: The value at $.a is not plain data (x).',
    );
    expect(write('json', 'nestedArray')).toBe(
      'This cannot be written as JSON: The value at $.a is not plain data (x).',
    );
  });

  it('says the root and nothing found when the error has neither', () => {
    expect(convertErrorText({ where: 'write', format: 'json', code: 'notData' })).toBe(
      'This cannot be written as JSON: The value at $ is not plain data ().',
    );
  });
});

describe('convertErrorText: the position', () => {
  it('is told only when both the line and the column are known', () => {
    const text = (rest: Partial<ConvertError>): string => convertErrorText(read('noRoot', rest));
    expect(text({ line: 2, column: 3 })).toContain('(line 2, column 3)');
    expect(text({ line: 2 })).not.toContain('line');
    expect(text({ column: 3 })).not.toContain('column');
    expect(text({})).not.toContain('(');
  });
});

describe('the worker file', () => {
  it('answers from worker.ts: a conversion, and a refusal of what is no input', async () => {
    const input: Input = {
      from: 'json',
      to: 'yaml',
      text: '{"a":1}',
      indent: 2,
      sortKeys: false,
      rootName: 'root',
      typed: false,
      declaration: false,
    };
    const replies = await talkToWorkerDetailed(
      () => import('../../src/tools/json-yaml-xml/worker.ts'),
      [
        { type: 'run', id: 1, input },
        { type: 'run', id: 2, input: { ...input, from: 'csv' } },
      ],
    );
    const answer = (id: number): unknown =>
      replies
        .map((reply) => reply.message as { id: number; type: string })
        .find((message) => message.id === id && message.type !== 'progress');
    expect(answer(1)).toEqual({
      type: 'result',
      id: 1,
      output: { ok: true, text: 'a: 1\n', notes: [] },
    });
    expect(answer(2)).toEqual({
      type: 'error',
      id: 2,
      message: 'the worker received input it cannot work with',
    });
  });
});
