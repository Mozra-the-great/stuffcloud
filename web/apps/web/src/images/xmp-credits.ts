import { parseXml, type XmlObject, type XmlValue } from '../tools/json-yaml-xml/xml.ts';
import { creditsOf, decodeText, type CreditField, type Credits } from './credits.ts';

/**
 * Author (`dc:creator`) and copyright (`dc:rights`) in an XMP packet. The XML goes through the
 * converter's own reader (no DTD, no entities of a document, no DOM, a nesting limit), as in the PDF
 * metadata tool. Only these two properties are looked at; everything else in the packet is left behind.
 */

function isObject(value: XmlValue | undefined): value is XmlObject {
  return typeof value === 'object' && !Array.isArray(value);
}

/** The values of a repeated element as a list. */
function listOf(value: XmlValue | undefined): readonly (XmlValue | undefined)[] {
  return Array.isArray(value) ? (value as readonly XmlValue[]) : [value];
}

/** The text of an element, with or without attributes (`xml:lang`); a structure has none. */
function textOf(value: XmlValue | undefined): string {
  const text = isObject(value) ? value['#text'] : value;
  return typeof text === 'string' ? text : '';
}

/** The items of an `rdf:Seq`, `rdf:Bag` or `rdf:Alt`, or the plain text of the property. */
function itemsOf(value: XmlValue | undefined): string[] {
  const list = isObject(value)
    ? (value['rdf:Seq'] ?? value['rdf:Bag'] ?? value['rdf:Alt'])
    : undefined;
  return isObject(list) ? listOf(list['rdf:li']).map(textOf) : [textOf(value)];
}

/** What the XMP `packet` says about author and copyright; nothing when it is not readable XML. */
export function readXmpCredits(packet: Uint8Array): Credits {
  const texts: Record<CreditField, string[]> = { author: [], copyright: [] };
  // Some writers end the packet with zero bytes, which XML does not allow.
  const parsed = parseXml(decodeText(packet).replaceAll('\0', ''));
  if (!parsed.ok) {
    return {};
  }
  // The root is `x:xmpmeta` around `rdf:RDF`, or `rdf:RDF` itself.
  for (const root of [parsed.value, ...Object.values(parsed.value)]) {
    const rdf = isObject(root) ? root['rdf:RDF'] : undefined;
    for (const description of listOf(isObject(rdf) ? rdf['rdf:Description'] : undefined)) {
      if (isObject(description)) {
        // One by one: a hostile packet can list more authors than a call takes arguments.
        for (const author of itemsOf(description['dc:creator'] ?? description['@_dc:creator'])) {
          texts.author.push(author);
        }
        // The copyright is one text in several languages: the first one is the default.
        const rights = itemsOf(description['dc:rights'] ?? description['@_dc:rights']);
        texts.copyright.push(...rights.slice(0, 1));
      }
    }
  }
  return creditsOf(texts);
}
