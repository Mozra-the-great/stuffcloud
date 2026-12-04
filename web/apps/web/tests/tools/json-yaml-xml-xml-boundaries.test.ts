import { describe, expect, it, vi } from 'vitest';
import {
  MAX_XML_DEPTH,
  parseXml,
  setOwn,
  writeXml,
  type XmlError,
  type XmlSource,
  type XmlWriteError,
  type XmlWriteOptions,
} from '../../src/tools/json-yaml-xml/xml.ts';

// What xml-lib.test.ts leaves open (issue #162, StrykerJS survivors): line and column after every kind
// of line break, the exact offsets of errors after a comment, a CDATA section or an instruction,
// references and where they go wrong, the shape of an error (a field that is absent is absent),
// attribute syntax, the paths of write errors, and the limits at exactly the limit.

function read(text: string): unknown {
  const result = parseXml(text);
  if (!result.ok) {
    throw new Error(`not parsed: ${JSON.stringify(result.error)}`);
  }
  return result.value;
}

function fails(text: string): XmlError {
  const result = parseXml(text);
  if (result.ok) {
    throw new Error(`parsed without an error: ${JSON.stringify(result.value)}`);
  }
  return result.error;
}

const pretty: XmlWriteOptions = { indent: 2, rootName: 'root', declaration: false };
const compact: XmlWriteOptions = { indent: 0, rootName: 'root', declaration: false };

function write(value: XmlSource, options = pretty): string {
  const result = writeXml(value, options);
  if (!result.ok) {
    throw new Error(`not written: ${JSON.stringify(result.error)}`);
  }
  return result.text;
}

function writeFails(value: XmlSource, options = pretty): XmlWriteError {
  const result = writeXml(value, options);
  if (result.ok) {
    throw new Error(`written without an error: ${result.text}`);
  }
  return result.error;
}

describe('line and column', () => {
  it('counts a line feed, a carriage return alone and a carriage return with a line feed once each', () => {
    // After `\r` alone (line 2), `\r\n` (line 3): the mismatched `</c>` is on line 3, column 3.
    expect(fails('<a>\r<b/>\r\n</c>')).toMatchObject({ code: 'mismatchedTag', line: 3, column: 3 });
    expect(fails('<a>\n<b/>\n</c>')).toMatchObject({ code: 'mismatchedTag', line: 3, column: 3 });
    expect(fails('<a>\r\r</c>')).toMatchObject({ code: 'mismatchedTag', line: 3, column: 3 });
    expect(fails('<a>\r\n\r\n</c>')).toMatchObject({ code: 'mismatchedTag', line: 3, column: 3 });
  });

  it('does not count the line break that the error is at', () => {
    // `<a/` and then a line feed: the error is at the line feed, which is still on line 1.
    expect(fails('<a/\n>')).toMatchObject({
      code: 'badAttribute',
      line: 1,
      column: 4,
      found: '\n',
    });
    expect(fails('<a/\r>')).toMatchObject({
      code: 'badAttribute',
      line: 1,
      column: 4,
      found: '\r',
    });
  });

  it('puts an error at the end of the text after the last line', () => {
    expect(fails('<a>\n<b>')).toMatchObject({
      code: 'unexpectedEnd',
      line: 2,
      column: 4,
      found: 'b',
    });
  });
});

describe('the shape of an error', () => {
  it('has what the error says and nothing else', () => {
    expect(fails('<a/><b/>')).toStrictEqual({
      code: 'multipleRoots',
      offset: 4,
      line: 1,
      column: 5,
    });
    expect(fails('<a></b>')).toStrictEqual({
      code: 'mismatchedTag',
      offset: 5,
      line: 1,
      column: 6,
      found: 'b',
      expected: 'a',
    });
    expect(fails('<a>')).toStrictEqual({
      code: 'unexpectedEnd',
      offset: 3,
      line: 1,
      column: 4,
      found: 'a',
    });
  });

  it('lets an error that is not the reader’s own through', () => {
    expect(() => parseXml(undefined as unknown as string)).toThrow(TypeError);
  });
});

describe('text and elements', () => {
  it('joins the pieces of text of an element with attributes as they are, and trims them when elements are inside', () => {
    expect(read('<a b="1">x<![CDATA[y]]>z</a>')).toEqual({ a: { '@_b': '1', '#text': 'xyz' } });
    expect(read('<a b="1"> x </a>')).toEqual({ a: { '@_b': '1', '#text': ' x ' } });
    expect(read('<a> x <b/> y <![CDATA[ z ]]></a>')).toEqual({ a: { b: '', '#text': 'x y z' } });
  });

  it('keeps an empty first of several equal elements', () => {
    expect(read('<a><b/><b>1</b></a>')).toEqual({ a: { b: ['', '1'] } });
    expect(read('<a><b/></a>')).toEqual({ a: { b: '' } });
  });

  it('points at the first character of text outside the root', () => {
    expect(fails('<a/> x')).toMatchObject({ code: 'textOutsideRoot', offset: 5, column: 6 });
    expect(fails('<a/>\n\n  x')).toMatchObject({ code: 'textOutsideRoot', line: 3, column: 3 });
  });

  it('sets a property for a name such as __proto__ that stays writable and configurable', () => {
    const target: Record<string, number> = {};
    setOwn(target, '__proto__', 1);
    expect(Object.getOwnPropertyDescriptor(target, '__proto__')).toEqual({
      value: 1,
      enumerable: true,
      writable: true,
      configurable: true,
    });
    expect(Object.getPrototypeOf(target)).toBe(Object.prototype);
  });
});

describe('comments, CDATA sections and instructions that follow one another', () => {
  it('reads a comment after text that ends like a comment', () => {
    expect(read('<a>-->x<!--c--></a>')).toEqual({ a: '-->x' });
  });

  it('reads a CDATA section straight after another', () => {
    expect(read('<a><![CDATA[x]]><![CDATA[y]]></a>')).toEqual({ a: 'xy' });
  });

  it('reads an instruction straight after another', () => {
    expect(read('<?x?><?y?><a/>')).toEqual({ a: '' });
    expect(read('<a/><?x?><?y?>')).toEqual({ a: '' });
  });

  it('points at the double hyphen in a comment', () => {
    expect(fails('<a/><!-- x -- y -->')).toMatchObject({
      code: 'badCharacter',
      offset: 11,
      found: '--',
    });
  });

  it('turns every kind of line break in a CDATA section into one line feed', () => {
    expect(read('<a><![CDATA[x\ry\r\nz]]></a>')).toEqual({ a: 'x\ny\nz' });
    expect(read('<a>x\ry\r\nz</a>')).toEqual({ a: 'x\ny\nz' });
  });
});

describe('references', () => {
  it('names the reference that is wrong, and no more than it', () => {
    expect(fails('<a>&amp; &bogus;</a>')).toMatchObject({
      code: 'badReference',
      found: '&bogus;',
      offset: 9,
    });
    expect(fails('<a>&amp; &bogus and more</a>')).toMatchObject({
      code: 'badReference',
      found: '&bogus',
    });
    expect(fails(`<a>&${'x'.repeat(60)}</a>`).found).toBe(`&${'x'.repeat(39)}`);
  });

  it('does not take text that only contains a number reference for one', () => {
    expect(fails('<a>&a#5;</a>')).toMatchObject({ code: 'badReference', found: '&a#5;' });
    expect(fails('<a>&#65x;</a>')).toMatchObject({ code: 'badReference', found: '&#65x;' });
    expect(fails('<a>&#x41g;</a>')).toMatchObject({ code: 'badReference', found: '&#x41g;' });
    expect(fails('<a>&#;</a>')).toMatchObject({ code: 'badReference', found: '&#;' });
  });

  it('reads the last code point there is, and not one more', () => {
    expect(read('<a>&#x10FFFF;</a>')).toEqual({ a: '\u{10ffff}' });
    expect(read('<a>&#1114111;</a>')).toEqual({ a: '\u{10ffff}' });
    expect(fails('<a>&#x110000;</a>')).toMatchObject({ code: 'badReference', found: '&#x110000;' });
  });

  it('says where a reference to a character that is not allowed is', () => {
    expect(fails('<a>x&#0;</a>')).toMatchObject({ code: 'badReference', offset: 4, column: 5 });
    expect(fails('<a b="xy&#0;"/>')).toMatchObject({ code: 'badReference', offset: 8, column: 9 });
  });

  it('reads the five names and the two number forms, also in an attribute', () => {
    expect(read('<a b="&lt;&gt;&amp;&quot;&apos;&#65;&#x42;">&lt;&#67;</a>')).toEqual({
      a: { '@_b': '<>&"\'AB', '#text': '<C' },
    });
  });
});

describe('attributes', () => {
  it('refuses a name that is not followed by an equals sign', () => {
    expect(fails('<a b c="1"/>')).toMatchObject({ code: 'badAttribute', offset: 3, found: 'b' });
    expect(fails('<a b""1"/>')).toMatchObject({ code: 'badAttribute', offset: 3, found: 'b' });
    expect(fails('<a b></a>')).toMatchObject({ code: 'badAttribute', offset: 3, found: 'b' });
  });

  it('turns every kind of white space in a value into one space per line end or tab', () => {
    expect(read('<a b="x\ty\nz\rw\r\nv"/>')).toEqual({ a: { '@_b': 'x y z w v' } });
  });

  it('reads a value in either kind of quotes, with the other kind inside', () => {
    expect(read(`<a b='x"y' c="x'y"/>`)).toEqual({ a: { '@_b': 'x"y', '@_c': "x'y" } });
  });
});

describe('the document type', () => {
  it('skips one without a subset, whatever quotes it has', () => {
    expect(read(`<!DOCTYPE a SYSTEM 'a[b>c'><a/>`)).toEqual({ a: '' });
    expect(read('<!DOCTYPE a SYSTEM "a[b>c"><a/>')).toEqual({ a: '' });
    expect(read('<!DOCTYPE a><a/>')).toEqual({ a: '' });
  });

  it('refuses one with a subset', () => {
    expect(fails('<!DOCTYPE a [<!ENTITY x "y">]><a/>')).toMatchObject({ code: 'dtd', offset: 0 });
  });

  it('reads on when the text ends inside it as an error at its start', () => {
    expect(fails('<!DOCTYPE a')).toMatchObject({ code: 'unterminated', offset: 0 });
    expect(fails('<!DOCTYPE a "x')).toMatchObject({ code: 'unterminated', offset: 0 });
  });
});

describe('white space between the parts of a tag', () => {
  it('reads a tag that ends the text where white space would go on', () => {
    expect(fails('<a ')).toMatchObject({ code: 'unterminated', offset: 0 });
    expect(fails('<a b="1" ')).toMatchObject({ code: 'unterminated', offset: 0 });
    expect(fails('</a ')).toMatchObject({ code: 'unterminated', offset: 0 });
  });
});

describe('what the writer says about a value it cannot write', () => {
  it('names the path of every kind of key and of a list', () => {
    expect(writeFails({ a: { bc: [[1]] } })).toStrictEqual({
      code: 'nestedArray',
      path: '$.a.bc[0]',
    });
    expect(writeFails({ a: { _$1: [[1]] } }).path).toBe('$.a._$1[0]');
    expect(writeFails({ a: { 'b-c': [[1]] } }).path).toBe('$.a["b-c"][0]');
    expect(writeFails({ a: { '1b': 1 } })).toStrictEqual({
      code: 'badName',
      path: '$.a["1b"]',
      found: '1b',
    });
  });

  it('names the root of a plain value and of a list', () => {
    expect(writeFails('x\u0001')).toStrictEqual({
      code: 'badCharacter',
      path: '$',
      found: 'U+0001',
    });
    expect(writeFails([[1]])).toStrictEqual({ code: 'nestedArray', path: '$.item[0]' });
    expect(writeFails([1, [2]]).path).toBe('$.item[1]');
  });

  it('writes the code point of a character that is not allowed in capital letters', () => {
    expect(writeFails('\u000b').found).toBe('U+000B');
    expect(writeFails('￾').found).toBe('U+FFFE');
    expect(writeFails({ a: '\u001f' }).found).toBe('U+001F');
  });

  it('puts the value in front of an error that has none', () => {
    expect(writeFails(Number.NaN)).toStrictEqual({ code: 'notFinite', path: '$', found: 'NaN' });
    expect(writeFails({ a: { '@_b': { c: 1 } } })).toStrictEqual({
      code: 'attributeValue',
      path: '$.a["@_b"]',
    });
  });

  it('lets an error that is not the writer’s own through', () => {
    const hostile = {
      get a(): never {
        throw new TypeError('boom');
      },
    };
    expect(() => writeXml(hostile, pretty)).toThrow('boom');
  });

  it('works on an empty object as the document', () => {
    expect(write({}, compact)).toBe('<root/>');
    expect(write({}, pretty)).toBe('<root/>');
  });
});

describe('the depth of the output', () => {
  const chain = (depth: number): XmlSource => {
    let value: XmlSource = 1;
    for (let level = 0; level < depth; level += 1) {
      value = { a: value };
    }
    return value;
  };

  it('writes the deepest nesting and refuses one level more', () => {
    expect(write(chain(MAX_XML_DEPTH + 1), compact).startsWith('<a><a>')).toBe(true);
    expect(writeFails(chain(MAX_XML_DEPTH + 2), compact)).toMatchObject({ code: 'tooDeep' });
  });
});

describe('the cache of names that are valid', () => {
  it('checks a name once, however many times it is used', () => {
    const test = vi.spyOn(RegExp.prototype, 'test');
    try {
      const items = new Array<number>(500).fill(1);
      expect(write({ list: items, other: { list: items } }, compact).length).toBeGreaterThan(500);
      // `list`, `other` and the root: the names are checked once each, not once per item.
      expect(test.mock.calls.length).toBeLessThanOrEqual(4);
    } finally {
      test.mockRestore();
    }
  });
});
