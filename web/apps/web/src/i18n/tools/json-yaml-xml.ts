import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the json-yaml-xml tool: the source of the keys. */
export const en = {
  'convert.from': 'Convert from',
  'convert.to': 'Convert to',
  'convert.format.json': 'JSON',
  'convert.format.yaml': 'YAML',
  'convert.format.xml': 'XML',
  'convert.input': 'Input',
  'convert.result': 'Result',
  'convert.swap': 'Swap formats and use the result as the input',
  'convert.indent': 'Indentation',
  'convert.indent.2': '2 spaces',
  'convert.indent.4': '4 spaces',
  'convert.indent.tab': 'Tab (not for YAML)',
  'convert.indent.min': 'Minified (JSON and XML)',
  'convert.sort': 'Sort the keys',
  'convert.rootName': 'Name of the XML root element',
  'convert.rootNameHint':
    'Used when the document does not have one single root of its own, for example a list.',
  'convert.rootNameInvalid': 'This is not a valid XML element name.',
  'convert.declaration': 'Write the XML declaration',
  'convert.typed': 'Read numbers and true or false in XML as such, not as text',
  'convert.done': 'Converted from {from} to {to}.',
  'convert.timeout':
    'Stopped after {seconds} seconds: this document is too complex to convert here.',
  'convert.failed': 'The conversion failed.',
  'convert.copy': 'Copy result',
  'convert.copied': 'the result',
  'convert.download': 'Download result',
  'convert.note.bigNumbers': {
    one: '{count} number has more digits than a JavaScript number can hold and was rounded.',
    other: '{count} numbers have more digits than a JavaScript number can hold and were rounded.',
  },
  'convert.note.nulls': {
    one: '{count} null was written as an empty element, and reads back as empty text.',
    other: '{count} nulls were written as empty elements, and read back as empty text.',
  },
  'convert.note.xml':
    'XML is read without DTDs and without entities of its own, on purpose: nothing can be fetched and no document can blow itself up. An attribute becomes a key that starts with @_ and the text next to it a key called #text.',
  'convert.error.at': '{message} (line {line}, column {column})',
  'convert.error.read': '{format} input: {message}',
  'convert.error.write': 'This cannot be written as {format}: {message}',
  'convert.error.inputTooLarge': 'The text is longer than {max} characters.',
  'convert.error.tooDeep': 'The document is nested deeper than {max} levels.',
  'convert.error.tooManyValues':
    'The document has more than {max} values once shared values are expanded.',
  'convert.error.tooLarge': 'The result would be longer than {max} characters.',
  'convert.error.notFinite': 'The number {found} cannot be written in JSON or XML (at {path}).',
  'convert.error.notData': 'The value at {path} is not plain data ({found}).',
  'yaml.error.empty': 'There is no YAML in the text.',
  'yaml.error.tooDeep': 'The nesting is deeper than {max} levels.',
  'yaml.error.aliasLimit':
    'This document uses its aliases so often that it would grow without bound (a YAML bomb). More than {max} uses are refused.',
  'xml.error.empty': 'There is no XML in the text.',
  'xml.error.noRoot': 'The document has no root element.',
  'xml.error.multipleRoots': 'There is more than one root element; there must be exactly one.',
  'xml.error.textOutsideRoot': 'There is text outside the root element.',
  'xml.error.unexpectedEnd': 'The element {found} is never closed.',
  'xml.error.unterminated': 'A tag, comment or section starts here but never ends.',
  'xml.error.mismatchedTag': 'The closing tag {found} does not match the open element {expected}.',
  'xml.error.unmatchedClose': 'The closing tag {found} has no opening tag.',
  'xml.error.badName': 'A valid name was expected here, not {found}.',
  'xml.error.badNameEnd': 'A valid name was expected here, but the text ends.',
  'xml.error.badAttribute':
    'Not a valid attribute near {found}. Attributes look like name="value" and are separated by spaces.',
  'xml.error.duplicateAttribute': 'The attribute {found} appears twice on one element.',
  'xml.error.badReference':
    '{found} is not a known entity. Only the five predefined ones (lt, gt, amp, quot, apos) and character references such as &#65; are supported.',
  'xml.error.badCharacter': '{found} is not allowed here.',
  'xml.error.dtd':
    'A DOCTYPE with an internal subset (entity declarations) is not supported. That is deliberate: entities can be used to blow a document up, and external ones to read files.',
  'xml.error.tooDeep': 'The nesting is deeper than {max} levels.',
  'xml.write.badName':
    '{found} is not a valid XML element or attribute name (at {path}). Rename the key.',
  'xml.write.badCharacter': '{found} cannot be written in XML (at {path}).',
  'xml.write.nestedArray': 'A list inside a list cannot be written as XML (at {path}).',
  'xml.write.attributeValue':
    'An attribute (a key starting with @_) or #text must be plain text, not a list or an object (at {path}).',
  'xml.write.tooDeep': 'The nesting is deeper than {max} levels (at {path}).',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'convert.from': 'Umwandeln von',
  'convert.to': 'Umwandeln in',
  'convert.format.json': 'JSON',
  'convert.format.yaml': 'YAML',
  'convert.format.xml': 'XML',
  'convert.input': 'Eingabe',
  'convert.result': 'Ergebnis',
  'convert.swap': 'Formate tauschen und das Ergebnis als Eingabe verwenden',
  'convert.indent': 'Einrückung',
  'convert.indent.2': '2 Leerzeichen',
  'convert.indent.4': '4 Leerzeichen',
  'convert.indent.tab': 'Tabulator (nicht für YAML)',
  'convert.indent.min': 'Minimiert (JSON und XML)',
  'convert.sort': 'Schlüssel sortieren',
  'convert.rootName': 'Name des XML-Wurzelelements',
  'convert.rootNameHint':
    'Wird verwendet, wenn das Dokument keine eigene einzelne Wurzel hat, zum Beispiel eine Liste.',
  'convert.rootNameInvalid': 'Das ist kein gültiger XML-Elementname.',
  'convert.declaration': 'XML-Deklaration schreiben',
  'convert.typed': 'Zahlen und true oder false in XML als solche lesen, nicht als Text',
  'convert.done': 'Von {from} nach {to} umgewandelt.',
  'convert.timeout':
    'Nach {seconds} Sekunden abgebrochen: Dieses Dokument ist zu komplex, um es hier umzuwandeln.',
  'convert.failed': 'Die Umwandlung ist fehlgeschlagen.',
  'convert.copy': 'Ergebnis kopieren',
  'convert.copied': 'das Ergebnis',
  'convert.download': 'Ergebnis herunterladen',
  'convert.note.bigNumbers': {
    one: '{count} Zahl hat mehr Stellen, als eine JavaScript-Zahl fassen kann, und wurde gerundet.',
    other:
      '{count} Zahlen haben mehr Stellen, als eine JavaScript-Zahl fassen kann, und wurden gerundet.',
  },
  'convert.note.nulls': {
    one: '{count} null wurde als leeres Element geschrieben und wird als leerer Text zurückgelesen.',
    other:
      '{count} null-Werte wurden als leere Elemente geschrieben und werden als leerer Text zurückgelesen.',
  },
  'convert.note.xml':
    'XML wird absichtlich ohne DTDs und ohne eigene Entitäten gelesen: Es kann nichts nachgeladen werden, und kein Dokument kann sich aufblähen. Ein Attribut wird zu einem Schlüssel, der mit @_ beginnt, und der Text daneben zu einem Schlüssel namens #text.',
  'convert.error.at': '{message} (Zeile {line}, Spalte {column})',
  'convert.error.read': 'Eingabe als {format}: {message}',
  'convert.error.write': 'Das lässt sich nicht als {format} schreiben: {message}',
  'convert.error.inputTooLarge': 'Der Text ist länger als {max} Zeichen.',
  'convert.error.tooDeep': 'Das Dokument ist tiefer als {max} Ebenen verschachtelt.',
  'convert.error.tooManyValues':
    'Das Dokument hat mehr als {max} Werte, wenn gemeinsam genutzte Werte aufgelöst werden.',
  'convert.error.tooLarge': 'Das Ergebnis wäre länger als {max} Zeichen.',
  'convert.error.notFinite':
    'Die Zahl {found} lässt sich nicht in JSON oder XML schreiben (bei {path}).',
  'convert.error.notData': 'Der Wert bei {path} sind keine einfachen Daten ({found}).',
  'yaml.error.empty': 'Im Text steht kein YAML.',
  'yaml.error.tooDeep': 'Die Verschachtelung ist tiefer als {max} Ebenen.',
  'yaml.error.aliasLimit':
    'Dieses Dokument nutzt seine Aliase so oft, dass es unbegrenzt wachsen würde (eine YAML-Bombe). Mehr als {max} Verwendungen werden abgelehnt.',
  'xml.error.empty': 'Im Text steht kein XML.',
  'xml.error.noRoot': 'Das Dokument hat kein Wurzelelement.',
  'xml.error.multipleRoots': 'Es gibt mehr als ein Wurzelelement; es muss genau eines geben.',
  'xml.error.textOutsideRoot': 'Außerhalb des Wurzelelements steht Text.',
  'xml.error.unexpectedEnd': 'Das Element {found} wird nie geschlossen.',
  'xml.error.unterminated': 'Hier beginnt ein Tag, Kommentar oder Abschnitt, der nie endet.',
  'xml.error.mismatchedTag':
    'Das schließende Tag {found} passt nicht zum offenen Element {expected}.',
  'xml.error.unmatchedClose': 'Das schließende Tag {found} hat kein öffnendes Tag.',
  'xml.error.badName': 'Hier wurde ein gültiger Name erwartet, nicht {found}.',
  'xml.error.badNameEnd': 'Hier wurde ein gültiger Name erwartet, aber der Text endet.',
  'xml.error.badAttribute':
    'Kein gültiges Attribut bei {found}. Attribute sehen so aus: name="wert", getrennt durch Leerzeichen.',
  'xml.error.duplicateAttribute': 'Das Attribut {found} steht zweimal an einem Element.',
  'xml.error.badReference':
    '{found} ist keine bekannte Entität. Unterstützt werden nur die fünf vordefinierten (lt, gt, amp, quot, apos) und Zeichenverweise wie &#65;.',
  'xml.error.badCharacter': '{found} ist hier nicht erlaubt.',
  'xml.error.dtd':
    'Ein DOCTYPE mit internem Subset (Entitätsdeklarationen) wird nicht unterstützt. Das ist Absicht: Mit Entitäten lässt sich ein Dokument aufblähen, mit externen lassen sich Dateien lesen.',
  'xml.error.tooDeep': 'Die Verschachtelung ist tiefer als {max} Ebenen.',
  'xml.write.badName':
    '{found} ist kein gültiger XML-Element- oder Attributname (bei {path}). Benenne den Schlüssel um.',
  'xml.write.badCharacter': '{found} lässt sich nicht in XML schreiben (bei {path}).',
  'xml.write.nestedArray':
    'Eine Liste in einer Liste lässt sich nicht als XML schreiben (bei {path}).',
  'xml.write.attributeValue':
    'Ein Attribut (ein Schlüssel mit @_ am Anfang) oder #text muss einfacher Text sein, keine Liste und kein Objekt (bei {path}).',
  'xml.write.tooDeep': 'Die Verschachtelung ist tiefer als {max} Ebenen (bei {path}).',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
