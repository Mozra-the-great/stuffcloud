import { describe, expect, it } from 'vitest';
import { DIALECTS, tokenize, type Dialect } from '../../src/tools/sql-formatter/tokens.ts';

// What the other SQL formatter tests leave open (issue #162, StrykerJS survivors): what every rule
// of every dialect reads. Each case names the dialects that read the text alike; a token is
// `kind:"text"`, with `/nl` for a token that has a line break before it.

const SHORT: Readonly<Record<Dialect, string>> = {
  standard: 'std',
  postgresql: 'pg',
  mysql: 'my',
  sqlite: 'lite',
  sqlserver: 'ms',
  oracle: 'ora',
};

interface Case {
  readonly sql: string;
  /** The dialects (short names, or `all`) mapped to the tokens they read. */
  readonly by: Readonly<Record<string, string>>;
}

function read(sql: string, dialect: Dialect): string {
  return tokenize(sql, dialect)
    .map(
      (token) => `${token.kind}:${JSON.stringify(token.text)}${token.newlineBefore ? '/nl' : ''}`,
    )
    .join(' ');
}

const CASES: readonly Case[] = [
  {
    sql: 'a #c\nb',
    by: {
      'std pg lite ora': 'word:"a" operator:"#" word:"c" word:"b"/nl',
      my: 'word:"a" lineComment:"#c" word:"b"/nl',
      ms: 'word:"a" word:"#c" word:"b"/nl',
    },
  },
  {
    sql: 'a ## c',
    by: {
      'std pg lite ms ora': 'word:"a" operator:"#" operator:"#" word:"c"',
      my: 'word:"a" lineComment:"## c"',
    },
  },
  {
    sql: '#c',
    by: { 'std pg lite ora': 'operator:"#" word:"c"', my: 'lineComment:"#c"', ms: 'word:"#c"' },
  },
  { sql: 'a -- c  \nb', by: { all: 'word:"a" lineComment:"-- c" word:"b"/nl' } },
  { sql: 'a --c\rb', by: { all: 'word:"a" lineComment:"--c" word:"b"/nl' } },
  { sql: 'a --c\r\nb', by: { all: 'word:"a" lineComment:"--c" word:"b"/nl' } },
  { sql: 'a --c', by: { all: 'word:"a" lineComment:"--c"' } },
  { sql: '--', by: { all: 'lineComment:"--"' } },
  { sql: 'a\rb', by: { all: 'word:"a" word:"b"/nl' } },
  { sql: 'a\nb', by: { all: 'word:"a" word:"b"/nl' } },
  { sql: 'a\r\nb', by: { all: 'word:"a" word:"b"/nl' } },
  { sql: 'a /* c */ b', by: { all: 'word:"a" blockComment:"/* c */" word:"b"' } },
  { sql: 'a /* c\rd */ b', by: { all: 'word:"a" blockComment:"/* c\\rd */" word:"b"/nl' } },
  { sql: 'a /* c\nd */ b', by: { all: 'word:"a" blockComment:"/* c\\nd */" word:"b"/nl' } },
  { sql: 'a /* c', by: { all: 'word:"a" blockComment:"/* c"' } },
  { sql: '*//* x', by: { all: 'operator:"*" operator:"/" blockComment:"/* x"' } },
  { sql: '/*/ x', by: { all: 'blockComment:"/*/ x"' } },
  { sql: '/**/', by: { all: 'blockComment:"/**/"' } },
  { sql: '/* x */*/', by: { all: 'blockComment:"/* x */" operator:"*" operator:"/"' } },
  { sql: 'a/*b*/c', by: { all: 'word:"a" blockComment:"/*b*/" word:"c"' } },
  { sql: '"a b"', by: { 'std pg lite ms ora': 'quoted:"\\"a b\\""', my: 'string:"\\"a b\\""' } },
  {
    sql: '"a""b"',
    by: { 'std pg lite ms ora': 'quoted:"\\"a\\"\\"b\\""', my: 'string:"\\"a\\"\\"b\\""' },
  },
  {
    sql: '"a\\"b"',
    by: {
      'std pg lite ms ora': 'quoted:"\\"a\\\\\\"" word:"b" quoted:"\\""',
      my: 'string:"\\"a\\\\\\"b\\""',
    },
  },
  { sql: '"a b', by: { 'std pg lite ms ora': 'quoted:"\\"a b"', my: 'string:"\\"a b"' } },
  {
    sql: '`a b`',
    by: {
      'std pg ms ora': 'operator:"`" word:"a" word:"b" operator:"`"',
      'my lite': 'quoted:"`a b`"',
    },
  },
  {
    sql: '`a``b`',
    by: {
      'std pg ms ora': 'operator:"`" word:"a" operator:"`" operator:"`" word:"b" operator:"`"',
      'my lite': 'quoted:"`a``b`"',
    },
  },
  {
    sql: '`a\\`b`',
    by: {
      'std pg ms ora': 'operator:"`" word:"a" operator:"\\\\" operator:"`" word:"b" operator:"`"',
      'my lite': 'quoted:"`a\\\\`" word:"b" quoted:"`"',
    },
  },
  {
    sql: '`a b',
    by: { 'std pg ms ora': 'operator:"`" word:"a" word:"b"', 'my lite': 'quoted:"`a b"' },
  },
  {
    sql: '[a b]',
    by: { 'std pg my ora': 'punct:"[" word:"a" word:"b" punct:"]"', 'lite ms': 'quoted:"[a b]"' },
  },
  {
    sql: '[a b',
    by: { 'std pg my ora': 'punct:"[" word:"a" word:"b"', 'lite ms': 'quoted:"[a b"' },
  },
  {
    sql: '][a b]',
    by: {
      'std pg my ora': 'punct:"]" punct:"[" word:"a" word:"b" punct:"]"',
      'lite ms': 'punct:"]" quoted:"[a b]"',
    },
  },
  {
    sql: '[a]]b]',
    by: {
      'std pg my ora': 'punct:"[" word:"a" punct:"]" punct:"]" word:"b" punct:"]"',
      'lite ms': 'quoted:"[a]" punct:"]" word:"b" punct:"]"',
    },
  },
  { sql: "'a''b'", by: { all: "string:\"'a''b'\"" } },
  {
    sql: "'a\\'b'",
    by: { 'std pg lite ms ora': 'string:"\'a\\\\\'" string:"b\'"', my: "string:\"'a\\\\'b'\"" },
  },
  { sql: "'a\\\\' b", by: { all: 'string:"\'a\\\\\\\\\'" word:"b"' } },
  { sql: "'abc", by: { all: 'string:"\'abc"' } },
  { sql: "'a\\", by: { all: 'string:"\'a\\\\"' } },
  { sql: "''", by: { all: 'string:"\'\'"' } },
  {
    sql: '"a \\" b"',
    by: {
      'std pg lite ms ora': 'quoted:"\\"a \\\\\\"" word:"b" quoted:"\\""',
      my: 'string:"\\"a \\\\\\" b\\""',
    },
  },
  { sql: "E'a\\'b'", by: { all: "string:\"E'a\\\\'b'\"" } },
  { sql: "e'a\\'b'", by: { all: "string:\"e'a\\\\'b'\"" } },
  {
    sql: "N'a\\'b'",
    by: { 'std pg lite ms ora': 'string:"N\'a\\\\\'" string:"b\'"', my: "string:\"N'a\\\\'b'\"" },
  },
  { sql: "n'a''b'", by: { all: "string:\"n'a''b'\"" } },
  { sql: "B'10'", by: { all: 'string:"B\'10\'"' } },
  { sql: "b'10'", by: { all: 'string:"b\'10\'"' } },
  { sql: "X'1F'", by: { all: 'string:"X\'1F\'"' } },
  { sql: "x'1f'", by: { all: 'string:"x\'1f\'"' } },
  { sql: "U&'a'", by: { all: 'string:"U&\'a\'"' } },
  { sql: "u&'a'", by: { all: 'string:"u&\'a\'"' } },
  { sql: "Z'a'", by: { all: 'word:"Z" string:"\'a\'"' } },
  { sql: "ax'b'", by: { all: 'word:"ax" string:"\'b\'"' } },
  { sql: "a E'x'", by: { all: 'word:"a" string:"E\'x\'"' } },
  { sql: "1e'x'", by: { all: 'number:"1" word:"e" string:"\'x\'"' } },
  {
    sql: "$e'x'",
    by: {
      'std pg my ms ora': 'operator:"$" word:"e" string:"\'x\'"',
      lite: 'placeholder:"$e" string:"\'x\'"',
    },
  },
  { sql: "e'x' e'y'", by: { all: 'string:"e\'x\'" string:"e\'y\'"' } },
  { sql: "N&'x'", by: { all: 'string:"N&\'x\'"' } },
  { sql: "E&'x'", by: { all: 'string:"E&\'x\'"' } },
  { sql: "ee'x'", by: { all: 'word:"ee" string:"\'x\'"' } },
  { sql: "x'abc", by: { all: 'string:"x\'abc"' } },
  {
    sql: '$$x y$$',
    by: {
      'std my ms ora': 'operator:"$" operator:"$" word:"x" word:"y$$"',
      pg: 'string:"$$x y$$"',
      lite: 'operator:"$" placeholder:"$x" word:"y$$"',
    },
  },
  {
    sql: '$tag$ x $tag$',
    by: {
      'std my ms ora': 'operator:"$" word:"tag$" word:"x" operator:"$" word:"tag$"',
      pg: 'string:"$tag$ x $tag$"',
      lite: 'placeholder:"$tag" operator:"$" word:"x" placeholder:"$tag" operator:"$"',
    },
  },
  {
    sql: '$a$b$a$',
    by: {
      'std my ms ora': 'operator:"$" word:"a$b$a$"',
      pg: 'string:"$a$b$a$"',
      lite: 'placeholder:"$a" placeholder:"$b" placeholder:"$a" operator:"$"',
    },
  },
  {
    sql: '$tag$ x',
    by: {
      'std my ms ora': 'operator:"$" word:"tag$" word:"x"',
      pg: 'string:"$tag$ x"',
      lite: 'placeholder:"$tag" operator:"$" word:"x"',
    },
  },
  {
    sql: '$$x',
    by: {
      'std my ms ora': 'operator:"$" operator:"$" word:"x"',
      pg: 'string:"$$x"',
      lite: 'operator:"$" placeholder:"$x"',
    },
  },
  {
    sql: 'a + $$b$$',
    by: {
      'std my ms ora': 'word:"a" operator:"+" operator:"$" operator:"$" word:"b$$"',
      pg: 'word:"a" operator:"+" string:"$$b$$"',
      lite: 'word:"a" operator:"+" operator:"$" placeholder:"$b" operator:"$" operator:"$"',
    },
  },
  { sql: 'a$$b', by: { all: 'word:"a$$b"' } },
  { sql: '$1', by: { 'std pg': 'placeholder:"$1"', 'my lite ms ora': 'operator:"$" number:"1"' } },
  {
    sql: '$12',
    by: { 'std pg': 'placeholder:"$12"', 'my lite ms ora': 'operator:"$" number:"12"' },
  },
  { sql: '$', by: { all: 'operator:"$"' } },
  { sql: '$a', by: { 'std pg my ms ora': 'operator:"$" word:"a"', lite: 'placeholder:"$a"' } },
  { sql: '$ a', by: { all: 'operator:"$" word:"a"' } },
  { sql: '$_x', by: { 'std pg my ms ora': 'operator:"$" word:"_x"', lite: 'placeholder:"$_x"' } },
  {
    sql: '$$$$',
    by: {
      'std my lite ms ora': 'operator:"$" operator:"$" operator:"$" operator:"$"',
      pg: 'string:"$$$$"',
    },
  },
  { sql: '?', by: { 'std my lite ms': 'placeholder:"?"', 'pg ora': 'operator:"?"' } },
  {
    sql: '?1',
    by: {
      'std my lite': 'placeholder:"?1"',
      'pg ora': 'operator:"?" number:"1"',
      ms: 'placeholder:"?" number:"1"',
    },
  },
  {
    sql: '??',
    by: {
      'std my lite ms': 'placeholder:"?" placeholder:"?"',
      'pg ora': 'operator:"?" operator:"?"',
    },
  },
  { sql: '%s', by: { 'std pg my lite': 'placeholder:"%s"', 'ms ora': 'operator:"%" word:"s"' } },
  {
    sql: '%(name)s',
    by: {
      'std pg my lite': 'placeholder:"%(name)s"',
      'ms ora': 'operator:"%" punct:"(" word:"name" punct:")" word:"s"',
    },
  },
  { sql: '%(1x)s', by: { all: 'operator:"%" punct:"(" number:"1" word:"x" punct:")" word:"s"' } },
  { sql: '%()s', by: { all: 'operator:"%" punct:"(" punct:")" word:"s"' } },
  { sql: '%(a b)s', by: { all: 'operator:"%" punct:"(" word:"a" word:"b" punct:")" word:"s"' } },
  { sql: '%d', by: { all: 'operator:"%" word:"d"' } },
  {
    sql: ':name',
    by: { 'std pg lite ora': 'placeholder:":name"', 'my ms': 'operator:":" word:"name"' },
  },
  { sql: ':1', by: { 'std pg my lite ms': 'operator:":" number:"1"', ora: 'placeholder:":1"' } },
  { sql: ':', by: { all: 'operator:":"' } },
  { sql: ': a', by: { all: 'operator:":" word:"a"' } },
  { sql: '::int', by: { all: 'operator:"::" word:"int"' } },
  { sql: 'a::int', by: { all: 'word:"a" operator:"::" word:"int"' } },
  {
    sql: '@name',
    by: { 'std my lite ms': 'placeholder:"@name"', 'pg ora': 'operator:"@" word:"name"' },
  },
  {
    sql: '@@name',
    by: {
      'std lite': 'operator:"@" placeholder:"@name"',
      'pg ora': 'operator:"@" operator:"@" word:"name"',
      'my ms': 'placeholder:"@@name"',
    },
  },
  { sql: '@', by: { all: 'operator:"@"' } },
  { sql: '@@', by: { all: 'operator:"@" operator:"@"' } },
  { sql: '@1', by: { all: 'operator:"@" number:"1"' } },
  { sql: '@@1', by: { all: 'operator:"@" operator:"@" number:"1"' } },
  { sql: '@ a', by: { all: 'operator:"@" word:"a"' } },
  {
    sql: '?x',
    by: { 'std my lite ms': 'placeholder:"?" word:"x"', 'pg ora': 'operator:"?" word:"x"' },
  },
  {
    sql: 'x?',
    by: { 'std my lite ms': 'word:"x" placeholder:"?"', 'pg ora': 'word:"x" operator:"?"' },
  },
  {
    sql: '$name',
    by: { 'std pg my ms ora': 'operator:"$" word:"name"', lite: 'placeholder:"$name"' },
  },
  {
    sql: ':na_me2',
    by: { 'std pg lite ora': 'placeholder:":na_me2"', 'my ms': 'operator:":" word:"na_me2"' },
  },
  {
    sql: '@na_me2',
    by: { 'std my lite ms': 'placeholder:"@na_me2"', 'pg ora': 'operator:"@" word:"na_me2"' },
  },
  {
    sql: '%(na_me2)s',
    by: {
      'std pg my lite': 'placeholder:"%(na_me2)s"',
      'ms ora': 'operator:"%" punct:"(" word:"na_me2" punct:")" word:"s"',
    },
  },
  {
    sql: '%s%s',
    by: {
      'std pg my lite': 'placeholder:"%s" placeholder:"%s"',
      'ms ora': 'operator:"%" word:"s" operator:"%" word:"s"',
    },
  },
  {
    sql: '?12 ?',
    by: {
      'std my lite': 'placeholder:"?12" placeholder:"?"',
      'pg ora': 'operator:"?" number:"12" operator:"?"',
      ms: 'placeholder:"?" number:"12" placeholder:"?"',
    },
  },
  {
    sql: '+ %s',
    by: {
      'std pg my lite': 'operator:"+" placeholder:"%s"',
      'ms ora': 'operator:"+" operator:"%" word:"s"',
    },
  },
  {
    sql: '+ %(n)s',
    by: {
      'std pg my lite': 'operator:"+" placeholder:"%(n)s"',
      'ms ora': 'operator:"+" operator:"%" punct:"(" word:"n" punct:")" word:"s"',
    },
  },
  {
    sql: '+ $1',
    by: {
      'std pg': 'operator:"+" placeholder:"$1"',
      'my lite ms ora': 'operator:"+" operator:"$" number:"1"',
    },
  },
  {
    sql: '+ :a',
    by: {
      'std pg lite ora': 'operator:"+" placeholder:":a"',
      'my ms': 'operator:"+" operator:":" word:"a"',
    },
  },
  {
    sql: '+ :1',
    by: {
      'std pg my lite ms': 'operator:"+" operator:":" number:"1"',
      ora: 'operator:"+" placeholder:":1"',
    },
  },
  {
    sql: '+ @a',
    by: {
      'std my lite ms': 'operator:"+" placeholder:"@a"',
      'pg ora': 'operator:"+" operator:"@" word:"a"',
    },
  },
  {
    sql: '+ @@a',
    by: {
      'std lite': 'operator:"+" operator:"@" placeholder:"@a"',
      'pg ora': 'operator:"+" operator:"@" operator:"@" word:"a"',
      'my ms': 'operator:"+" placeholder:"@@a"',
    },
  },
  {
    sql: '+ $a',
    by: {
      'std pg my ms ora': 'operator:"+" operator:"$" word:"a"',
      lite: 'operator:"+" placeholder:"$a"',
    },
  },
  {
    sql: '+ ?',
    by: { 'std my lite ms': 'operator:"+" placeholder:"?"', 'pg ora': 'operator:"+" operator:"?"' },
  },
  {
    sql: '+ ?1',
    by: {
      'std my lite': 'operator:"+" placeholder:"?1"',
      'pg ora': 'operator:"+" operator:"?" number:"1"',
      ms: 'operator:"+" placeholder:"?" number:"1"',
    },
  },
  {
    sql: ', ?',
    by: { 'std my lite ms': 'punct:"," placeholder:"?"', 'pg ora': 'punct:"," operator:"?"' },
  },
  { sql: ':12', by: { 'std pg my lite ms': 'operator:":" number:"12"', ora: 'placeholder:":12"' } },
  {
    sql: ':123 x',
    by: {
      'std pg my lite ms': 'operator:":" number:"123" word:"x"',
      ora: 'placeholder:":123" word:"x"',
    },
  },
  { sql: '12.5', by: { all: 'number:"12.5"' } },
  { sql: '.55', by: { all: 'number:".55"' } },
  { sql: '1.55', by: { all: 'number:"1.55"' } },
  { sql: '12.50e10', by: { all: 'number:"12.50e10"' } },
  { sql: '1', by: { all: 'number:"1"' } },
  { sql: '12', by: { all: 'number:"12"' } },
  { sql: '1.', by: { all: 'number:"1."' } },
  { sql: '1.5', by: { all: 'number:"1.5"' } },
  { sql: '.5', by: { all: 'number:".5"' } },
  { sql: '1.5.2', by: { all: 'number:"1.5" number:".2"' } },
  { sql: '1e5', by: { all: 'number:"1e5"' } },
  { sql: '1E5', by: { all: 'number:"1E5"' } },
  { sql: '1e+5', by: { all: 'number:"1e+5"' } },
  { sql: '1E-5', by: { all: 'number:"1E-5"' } },
  { sql: '1e', by: { all: 'number:"1" word:"e"' } },
  { sql: '1e+', by: { all: 'number:"1" word:"e" operator:"+"' } },
  { sql: '12e', by: { all: 'number:"12" word:"e"' } },
  { sql: '1.e5', by: { all: 'number:"1.e5"' } },
  { sql: '.5e3', by: { all: 'number:".5e3"' } },
  { sql: '1.5e3', by: { all: 'number:"1.5e3"' } },
  { sql: '0x1F', by: { all: 'number:"0x1F"' } },
  { sql: '0X1f', by: { all: 'number:"0X1f"' } },
  { sql: '0x', by: { all: 'number:"0" word:"x"' } },
  { sql: '0xg', by: { all: 'number:"0" word:"xg"' } },
  { sql: '1x', by: { all: 'number:"1" word:"x"' } },
  { sql: '10', by: { all: 'number:"10"' } },
  { sql: '1e55', by: { all: 'number:"1e55"' } },
  { sql: '1e5e5', by: { all: 'number:"1e5" word:"e5"' } },
  { sql: '1.5e+10', by: { all: 'number:"1.5e+10"' } },
  { sql: ' .', by: { all: 'punct:"."' } },
  { sql: 'a.b', by: { all: 'word:"a" punct:"." word:"b"' } },
  { sql: 'a .5', by: { all: 'word:"a" number:".5"' } },
  { sql: '.a', by: { all: 'punct:"." word:"a"' } },
  { sql: '1..2', by: { all: 'number:"1." number:".2"' } },
  { sql: '-1', by: { all: 'operator:"-" number:"1"' } },
  { sql: 'abc', by: { all: 'word:"abc"' } },
  { sql: '_x', by: { all: 'word:"_x"' } },
  { sql: 'a1', by: { all: 'word:"a1"' } },
  { sql: 'a$b', by: { all: 'word:"a$b"' } },
  { sql: 'a·b', by: { all: 'word:"a·b"' } },
  { sql: 'école', by: { all: 'word:"école"' } },
  { sql: '1a', by: { all: 'number:"1" word:"a"' } },
  { sql: 'a b', by: { all: 'word:"a" word:"b"' } },
  {
    sql: '#tmp',
    by: {
      'std pg lite ora': 'operator:"#" word:"tmp"',
      my: 'lineComment:"#tmp"',
      ms: 'word:"#tmp"',
    },
  },
  {
    sql: '##tmp',
    by: {
      'std pg lite ora': 'operator:"#" operator:"#" word:"tmp"',
      my: 'lineComment:"##tmp"',
      ms: 'word:"##tmp"',
    },
  },
  {
    sql: '###t',
    by: {
      'std pg lite ora': 'operator:"#" operator:"#" operator:"#" word:"t"',
      my: 'lineComment:"###t"',
      ms: 'operator:"#" word:"##t"',
    },
  },
  { sql: '#', by: { 'std pg lite ms ora': 'operator:"#"', my: 'lineComment:"#"' } },
  { sql: '##', by: { 'std pg lite ms ora': 'operator:"#" operator:"#"', my: 'lineComment:"##"' } },
  { sql: '# t', by: { 'std pg lite ms ora': 'operator:"#" word:"t"', my: 'lineComment:"# t"' } },
  { sql: '#1', by: { 'std pg lite ms ora': 'operator:"#" number:"1"', my: 'lineComment:"#1"' } },
  {
    sql: 'a#b',
    by: {
      'std pg lite ora': 'word:"a" operator:"#" word:"b"',
      my: 'word:"a" lineComment:"#b"',
      ms: 'word:"a" word:"#b"',
    },
  },
  {
    sql: '+#x',
    by: {
      'std pg lite ora': 'operator:"+" operator:"#" word:"x"',
      my: 'operator:"+" lineComment:"#x"',
      ms: 'operator:"+" word:"#x"',
    },
  },
  {
    sql: '(#x)',
    by: {
      'std pg lite ora': 'punct:"(" operator:"#" word:"x" punct:")"',
      my: 'punct:"(" lineComment:"#x)"',
      ms: 'punct:"(" word:"#x" punct:")"',
    },
  },
  {
    sql: '#éx',
    by: { 'std pg lite ora': 'operator:"#" word:"éx"', my: 'lineComment:"#éx"', ms: 'word:"#éx"' },
  },
  {
    sql: '##_x',
    by: {
      'std pg lite ora': 'operator:"#" operator:"#" word:"_x"',
      my: 'lineComment:"##_x"',
      ms: 'word:"##_x"',
    },
  },
  {
    sql: '##1',
    by: { 'std pg lite ms ora': 'operator:"#" operator:"#" number:"1"', my: 'lineComment:"##1"' },
  },
  {
    sql: '(),;.[]',
    by: {
      'std pg my ora': 'punct:"(" punct:")" punct:"," punct:";" punct:"." punct:"[" punct:"]"',
      'lite ms': 'punct:"(" punct:")" punct:"," punct:";" punct:"." quoted:"[]"',
    },
  },
  {
    sql: 'a[1]',
    by: {
      'std pg my ora': 'word:"a" punct:"[" number:"1" punct:"]"',
      'lite ms': 'word:"a" quoted:"[1]"',
    },
  },
  { sql: 'a<=b', by: { all: 'word:"a" operator:"<=" word:"b"' } },
  { sql: 'a<>b', by: { all: 'word:"a" operator:"<>" word:"b"' } },
  { sql: 'a!=b', by: { all: 'word:"a" operator:"!=" word:"b"' } },
  { sql: 'a>=b', by: { all: 'word:"a" operator:">=" word:"b"' } },
  { sql: 'a||b', by: { all: 'word:"a" operator:"||" word:"b"' } },
  { sql: 'a&&b', by: { all: 'word:"a" operator:"&&" word:"b"' } },
  { sql: 'a->b', by: { all: 'word:"a" operator:"->" word:"b"' } },
  { sql: 'a->>b', by: { all: 'word:"a" operator:"->>" word:"b"' } },
  {
    sql: 'a#>b',
    by: {
      'std pg lite ms ora': 'word:"a" operator:"#>" word:"b"',
      my: 'word:"a" lineComment:"#>b"',
    },
  },
  {
    sql: 'a#>>b',
    by: {
      'std pg lite ms ora': 'word:"a" operator:"#>>" word:"b"',
      my: 'word:"a" lineComment:"#>>b"',
    },
  },
  { sql: 'a<=>b', by: { all: 'word:"a" operator:"<=>" word:"b"' } },
  { sql: 'a!~*b', by: { all: 'word:"a" operator:"!~*" word:"b"' } },
  { sql: 'a!~b', by: { all: 'word:"a" operator:"!~" word:"b"' } },
  { sql: 'a~*b', by: { all: 'word:"a" operator:"~*" word:"b"' } },
  { sql: 'a<<b', by: { all: 'word:"a" operator:"<<" word:"b"' } },
  { sql: 'a>>b', by: { all: 'word:"a" operator:">>" word:"b"' } },
  { sql: 'a>>=b', by: { all: 'word:"a" operator:">>=" word:"b"' } },
  { sql: 'a<<=b', by: { all: 'word:"a" operator:"<<=" word:"b"' } },
  { sql: 'a@>b', by: { all: 'word:"a" operator:"@>" word:"b"' } },
  { sql: 'a<@b', by: { all: 'word:"a" operator:"<@" word:"b"' } },
  {
    sql: 'a?|b',
    by: {
      'std my lite ms': 'word:"a" placeholder:"?" operator:"|" word:"b"',
      'pg ora': 'word:"a" operator:"?|" word:"b"',
    },
  },
  {
    sql: 'a?&b',
    by: {
      'std my lite ms': 'word:"a" placeholder:"?" operator:"&" word:"b"',
      'pg ora': 'word:"a" operator:"?&" word:"b"',
    },
  },
  { sql: 'a**b', by: { all: 'word:"a" operator:"**" word:"b"' } },
  { sql: 'a==b', by: { all: 'word:"a" operator:"==" word:"b"' } },
  { sql: 'a=>b', by: { all: 'word:"a" operator:"=>" word:"b"' } },
  { sql: 'a:=b', by: { all: 'word:"a" operator:":=" word:"b"' } },
  { sql: 'a...b', by: { all: 'word:"a" punct:"." punct:"." punct:"." word:"b"' } },
  { sql: '\\x', by: { all: 'operator:"\\\\" word:"x"' } },
  { sql: '§', by: { all: 'operator:"§"' } },
  { sql: 'a\tb', by: { all: 'word:"a" word:"b"' } },
  { sql: 'a b', by: { all: 'word:"a" word:"b"' } },
  { sql: 'a b', by: { all: 'word:"a" word:"b"' } },
  { sql: '', by: { all: '' } },
];

describe('what every dialect reads', () => {
  it.each(CASES.map((entry) => [entry.sql, entry] as const))('%j', (_sql, entry) => {
    const expected = new Map<Dialect, string>();
    for (const [names, tokens] of Object.entries(entry.by)) {
      for (const dialect of DIALECTS) {
        if (names === 'all' || names.split(' ').includes(SHORT[dialect])) {
          expected.set(dialect, tokens);
        }
      }
    }
    expect(expected.size).toBe(DIALECTS.length);
    for (const dialect of DIALECTS) {
      expect(read(entry.sql, dialect), dialect).toBe(expected.get(dialect));
    }
  });
});

describe('operators', () => {
  // Oracle reads neither a comment at `#` nor a placeholder at `?`, so every operator can be read there.
  const LONG = [
    ...['<<=', '>>=', '->>', '#>>', '<=>', '!~*'],
    ...['<=', '>=', '<>', '!=', '||', '&&', '::', '->', '#>', '=>', ':=', '!~', '~*', '<<', '>>'],
    ...['@>', '<@', '?|', '?&', '**', '=='],
  ];

  it.each(LONG)('reads %s as one, at the end of the text and before anything else', (operator) => {
    for (const after of ['', ' ', 'b', '1', '(', '+', '=', '<']) {
      if (!LONG.includes(operator + after)) {
        expect(read(operator + after, 'oracle').split(' ')[0]).toBe(
          `operator:${JSON.stringify(operator)}`,
        );
      }
    }
  });

  it('reads the longest one, and what is left on its own', () => {
    const texts = (sql: string): string[] => tokenize(sql, 'oracle').map(({ text }) => text);
    expect(texts('<<=>>=')).toEqual(['<<=', '>>=']);
    expect(texts('<<<=')).toEqual(['<<', '<=']);
    expect(texts('->>>')).toEqual(['->>', '>']);
    expect(texts('<=>=')).toEqual(['<=>', '=']);
    expect(texts('!~**')).toEqual(['!~*', '*']);
    expect(texts('=-+/%')).toEqual(['=', '-', '+', '/', '%']);
    expect(texts('<+=')).toEqual(['<', '+', '=']);
  });
});
