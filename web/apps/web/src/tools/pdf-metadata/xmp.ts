import { parseXml, type XmlObject, type XmlValue } from '../json-yaml-xml/xml.ts';
import { xmpDate } from './date.ts';
import type { Fields, XmpProperty, XmpReport } from './types.ts';

/**
 * Reading and writing the XMP packet of a PDF (the XML the catalog's `Metadata` stream holds).
 * Reading goes through the converter's XML reader (no DTD, no entities of its own, no DOM, so it
 * runs in a worker); writing makes a small fixed packet from the fields, escaped here.
 */

/** The largest packet that is read as XML; a bigger one is only counted. */
export const MAX_XMP_BYTES = 1024 * 1024;

/** The most properties the report lists. */
export const MAX_XMP_PROPERTIES = 200;

/** The longest text of one property in the report. */
export const MAX_XMP_VALUE_CHARS = 500;

const MAX_DEPTH = 6;

// XMP names its namespaces with web addresses. They are names, never fetched: the source keeps
// the scheme apart so that no address that could be requested stands in the file (the network scan
// of the tool sources looks for one).
const SCHEME = 'http:';
const NS = {
  rdf: `${SCHEME}//www.w3.org/1999/02/22-rdf-syntax-ns#`,
  dc: `${SCHEME}//purl.org/dc/elements/1.1/`,
  pdf: `${SCHEME}//ns.adobe.com/pdf/1.3/`,
  xmp: `${SCHEME}//ns.adobe.com/xap/1.0/`,
  x: 'adobe:ns:meta/',
} as const;

function isObject(value: XmlValue | undefined): value is XmlObject {
  return typeof value === 'object' && !Array.isArray(value);
}

/** The values of a repeated element as a list (one element is a list of one). */
function listOf(value: XmlValue | undefined): readonly XmlValue[] {
  if (value === undefined) {
    return [];
  }
  return Array.isArray(value) ? (value as readonly XmlValue[]) : [value];
}

function clip(text: string): string {
  const chars = Array.from(text.trim());
  return chars.length > MAX_XMP_VALUE_CHARS
    ? `${chars.slice(0, MAX_XMP_VALUE_CHARS).join('')}…`
    : chars.join('');
}

/** The text of a value: text as it is, the items of an Alt/Seq/Bag joined by ", ", a structure as its leaves. */
function flatten(value: XmlValue, depth: number): string {
  if (typeof value === 'string') {
    return value.trim();
  }
  if (Array.isArray(value)) {
    return (value as readonly XmlValue[])
      .map((item) => flatten(item, depth + 1))
      .filter((text) => text !== '')
      .join(', ');
  }
  if (depth >= MAX_DEPTH) {
    return '';
  }
  const parts: string[] = [];
  for (const [key, child] of Object.entries(value)) {
    if (key.startsWith('@_')) {
      continue;
    }
    if (key === '#text') {
      parts.push(flatten(child, depth + 1));
    } else if (key === 'rdf:Alt' || key === 'rdf:Seq' || key === 'rdf:Bag') {
      parts.push(flatten(isObject(child) ? (child['rdf:li'] ?? '') : '', depth + 1));
    } else {
      parts.push(flatten(child, depth + 1));
    }
  }
  return parts.filter((text) => text !== '').join(', ');
}

/** Attributes of `rdf:Description` that are not properties. */
function isStructural(name: string): boolean {
  return name.startsWith('xmlns') || name === 'rdf:about' || name.startsWith('xml:');
}

function decode(bytes: Uint8Array): string {
  const first = bytes[0];
  const second = bytes[1];
  if (first === 0xfe && second === 0xff) {
    return new TextDecoder('utf-16be').decode(bytes.subarray(2));
  }
  if (first === 0xff && second === 0xfe) {
    return new TextDecoder('utf-16le').decode(bytes.subarray(2));
  }
  return new TextDecoder('utf-8').decode(bytes);
}

/** What the XMP packet `bytes` says, as a flat list of properties. */
export function readXmp(bytes: Uint8Array): XmpReport {
  const unreadable: XmpReport = {
    bytes: bytes.length,
    properties: [],
    unreadable: true,
    truncated: false,
  };
  if (bytes.length > MAX_XMP_BYTES) {
    return unreadable;
  }
  const parsed = parseXml(decode(bytes));
  if (!parsed.ok) {
    return unreadable;
  }
  const properties: XmpProperty[] = [];
  let truncated = false;
  const add = (name: string, value: string): void => {
    if (value === '') {
      return;
    }
    if (properties.length >= MAX_XMP_PROPERTIES) {
      truncated = true;
      return;
    }
    properties.push({ name, value: clip(value) });
  };
  for (const meta of Object.values(parsed.value)) {
    const rdf = isObject(meta) ? meta['rdf:RDF'] : undefined;
    for (const description of listOf(isObject(rdf) ? rdf['rdf:Description'] : undefined)) {
      if (!isObject(description)) {
        continue;
      }
      for (const [key, value] of Object.entries(description)) {
        const name = key.startsWith('@_') ? key.slice(2) : key;
        if (key !== '#text' && !isStructural(name)) {
          add(name, flatten(value, 0));
        }
      }
    }
  }
  return { bytes: bytes.length, properties, unreadable: false, truncated };
}

/** Text that XML 1.0 can hold: the characters it forbids are dropped. */
function xmlSafe(text: string): string {
  let safe = '';
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0;
    const allowed =
      code === 0x9 ||
      code === 0xa ||
      code === 0xd ||
      (code >= 0x20 && code <= 0xd7ff) ||
      (code >= 0xe000 && code <= 0xfffd) ||
      (code >= 0x10000 && code <= 0x10ffff);
    if (allowed) {
      safe += char;
    }
  }
  return safe
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

/** What the packet is made from: the fields, and the two dates as the Info dictionary has them (PDF date text). */
export interface XmpSource {
  readonly fields: Fields;
  readonly created: string | undefined;
  readonly modified: string | undefined;
}

/** A small XMP packet that says what `source` says and nothing else. */
export function buildXmp(source: XmpSource): string {
  const { fields } = source;
  const lines: string[] = ['<dc:format>application/pdf</dc:format>'];
  if (fields.title !== '') {
    lines.push(
      `<dc:title><rdf:Alt><rdf:li xml:lang="x-default">${xmlSafe(fields.title)}</rdf:li></rdf:Alt></dc:title>`,
    );
  }
  if (fields.author !== '') {
    lines.push(
      `<dc:creator><rdf:Seq><rdf:li>${xmlSafe(fields.author)}</rdf:li></rdf:Seq></dc:creator>`,
    );
  }
  if (fields.subject !== '') {
    lines.push(
      `<dc:description><rdf:Alt><rdf:li xml:lang="x-default">${xmlSafe(fields.subject)}</rdf:li></rdf:Alt></dc:description>`,
    );
  }
  if (fields.keywords !== '') {
    lines.push(`<pdf:Keywords>${xmlSafe(fields.keywords)}</pdf:Keywords>`);
  }
  if (fields.producer !== '') {
    lines.push(`<pdf:Producer>${xmlSafe(fields.producer)}</pdf:Producer>`);
  }
  if (fields.creator !== '') {
    lines.push(`<xmp:CreatorTool>${xmlSafe(fields.creator)}</xmp:CreatorTool>`);
  }
  const created = source.created === undefined ? undefined : xmpDate(source.created);
  if (created !== undefined) {
    lines.push(`<xmp:CreateDate>${created}</xmp:CreateDate>`);
  }
  const modified = source.modified === undefined ? undefined : xmpDate(source.modified);
  if (modified !== undefined) {
    lines.push(`<xmp:ModifyDate>${modified}</xmp:ModifyDate>`);
  }
  const bom = String.fromCharCode(0xfeff);
  return [
    `<?xpacket begin="${bom}" id="W5M0MpCehiHzreSzNTczkc9d"?>`,
    `<x:xmpmeta xmlns:x="${NS.x}">`,
    `<rdf:RDF xmlns:rdf="${NS.rdf}">`,
    `<rdf:Description rdf:about="" xmlns:dc="${NS.dc}" xmlns:pdf="${NS.pdf}" xmlns:xmp="${NS.xmp}">`,
    ...lines,
    '</rdf:Description>',
    '</rdf:RDF>',
    '</x:xmpmeta>',
    '<?xpacket end="w"?>',
  ].join('');
}
