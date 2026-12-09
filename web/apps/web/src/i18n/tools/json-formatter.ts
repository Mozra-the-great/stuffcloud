import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the json-formatter tool: the source of the keys. */
export const en = {
  'json.input': 'JSON',
  'json.result': 'Result',
  'json.indent': 'Layout',
  'json.indent.2': '2 spaces',
  'json.indent.4': '4 spaces',
  'json.indent.tab': 'Tab',
  'json.indent.min': 'Minified (one line)',
  'json.sort': 'Sort the keys',
  'json.strict': 'Strict JSON only (no comments, no JSON5)',
  'json.tooLong': 'The text is longer than {max} characters.',
  'json.valid': 'Valid JSON. {count} values, nested {depth} deep.',
  'json.validLoose': 'Valid, but not strict JSON: it uses {features}. The result is strict JSON.',
  'json.warn.duplicates': {
    one: '{count} key appears twice in the same object. Most programs keep only the last one.',
    other: '{count} keys appear twice in the same object. Most programs keep only the last one.',
  },
  'json.warn.bigNumbers': {
    one: '{count} number has more digits than a JavaScript number can hold. The result keeps it exactly as written.',
    other:
      '{count} numbers have more digits than a JavaScript number can hold. The result keeps them exactly as written.',
  },
  'json.goToError': 'Go to the error',
  'json.useAsInput': 'Use the result as the input',
  'json.copy': 'Copy result',
  'json.copied': 'the JSON',
  'json.download': 'Download result',
  'json.pathAtCursor': 'Path at the cursor: {path}',
  'json.pathFind': 'Find a value by its path',
  'json.pathFindHint': 'For example $.items[0].name or $["a key"].',
  'json.pathInvalid': 'This is not a valid path (problem at character {position}).',
  'json.pathNone': 'There is no value at this path.',
  'json.pathValue': 'Value at this path',
  'json.error.at': '{message} (line {line}, column {column})',
  'json.error.empty': 'There is no JSON in the text.',
  'json.error.unexpectedEnd': 'The text ends too early. Expected {expected}.',
  'json.error.unexpectedChar': 'Unexpected {found}. Expected {expected}.',
  'json.error.badNumber': '{found} is not a valid number.',
  'json.error.badEscape': '{found} is not a valid escape in a string.',
  'json.error.badUnicode':
    'A unicode escape in a string needs four hexadecimal digits (an escape with x needs two).',
  'json.error.controlChar':
    'A string contains the control character {found}. Write it as an escape instead.',
  'json.error.unterminatedString': 'A string is not closed.',
  'json.error.unterminatedComment': 'A comment is not closed.',
  'json.error.tooDeep': 'The nesting is deeper than {max} levels.',
  'json.error.feature': 'Strict JSON does not allow {feature}.',
  'json.error.notRepresentable': '{found} cannot be written in JSON.',
  'json.expected.value': 'a value',
  'json.expected.valueOrBracket': 'a value or the closing bracket',
  'json.expected.key': 'a key in quotes',
  'json.expected.keyOrBrace': 'a key in quotes or the closing brace',
  'json.expected.colon': 'a colon',
  'json.expected.commaOrBracket': 'a comma or the closing bracket',
  'json.expected.commaOrBrace': 'a comma or the closing brace',
  'json.expected.end': 'the end of the text',
  'json.feature.comment': 'comments',
  'json.feature.trailingComma': 'trailing commas',
  'json.feature.singleQuote': 'single-quoted strings',
  'json.feature.unquotedKey': 'keys without quotes',
  'json.feature.number': 'JSON5 numbers (such as +1, .5 or 0x1F)',
  'json.feature.stringSyntax': 'JSON5 string syntax (such as x escapes or line continuations)',
  'json.feature.whitespace': 'unusual white space',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'json.input': 'JSON',
  'json.result': 'Ergebnis',
  'json.indent': 'Darstellung',
  'json.indent.2': '2 Leerzeichen',
  'json.indent.4': '4 Leerzeichen',
  'json.indent.tab': 'Tabulator',
  'json.indent.min': 'Minimiert (eine Zeile)',
  'json.sort': 'Schlüssel sortieren',
  'json.strict': 'Nur striktes JSON (keine Kommentare, kein JSON5)',
  'json.tooLong': 'Der Text ist länger als {max} Zeichen.',
  'json.valid': 'Gültiges JSON. {count} Werte, {depth} Ebenen tief.',
  'json.validLoose':
    'Gültig, aber kein striktes JSON: Es verwendet {features}. Das Ergebnis ist striktes JSON.',
  'json.warn.duplicates': {
    one: '{count} Schlüssel kommt im selben Objekt zweimal vor. Die meisten Programme behalten nur den letzten.',
    other:
      '{count} Schlüssel kommen im selben Objekt zweimal vor. Die meisten Programme behalten nur den jeweils letzten.',
  },
  'json.warn.bigNumbers': {
    one: '{count} Zahl hat mehr Stellen, als eine JavaScript-Zahl fassen kann. Das Ergebnis behält sie genau so, wie sie geschrieben ist.',
    other:
      '{count} Zahlen haben mehr Stellen, als eine JavaScript-Zahl fassen kann. Das Ergebnis behält sie genau so, wie sie geschrieben sind.',
  },
  'json.goToError': 'Zum Fehler springen',
  'json.useAsInput': 'Ergebnis als Eingabe verwenden',
  'json.copy': 'Ergebnis kopieren',
  'json.copied': 'das JSON',
  'json.download': 'Ergebnis herunterladen',
  'json.pathAtCursor': 'Pfad am Cursor: {path}',
  'json.pathFind': 'Einen Wert über seinen Pfad finden',
  'json.pathFindHint': 'Zum Beispiel $.items[0].name oder $["ein Schlüssel"].',
  'json.pathInvalid': 'Das ist kein gültiger Pfad (Problem bei Zeichen {position}).',
  'json.pathNone': 'Unter diesem Pfad gibt es keinen Wert.',
  'json.pathValue': 'Wert unter diesem Pfad',
  'json.error.at': '{message} (Zeile {line}, Spalte {column})',
  'json.error.empty': 'Im Text steht kein JSON.',
  'json.error.unexpectedEnd': 'Der Text endet zu früh. Erwartet wurde {expected}.',
  'json.error.unexpectedChar': 'Unerwartet: {found}. Erwartet wurde {expected}.',
  'json.error.badNumber': '{found} ist keine gültige Zahl.',
  'json.error.badEscape': '{found} ist keine gültige Escape-Sequenz in einem String.',
  'json.error.badUnicode':
    'Eine Unicode-Escape-Sequenz in einem String braucht vier Hexadezimalziffern (eine mit x braucht zwei).',
  'json.error.controlChar':
    'Ein String enthält das Steuerzeichen {found}. Schreibe es stattdessen als Escape-Sequenz.',
  'json.error.unterminatedString': 'Ein String wird nicht geschlossen.',
  'json.error.unterminatedComment': 'Ein Kommentar wird nicht geschlossen.',
  'json.error.tooDeep': 'Die Verschachtelung ist tiefer als {max} Ebenen.',
  'json.error.feature': 'In striktem JSON nicht erlaubt: {feature}.',
  'json.error.notRepresentable': '{found} lässt sich nicht in JSON schreiben.',
  'json.expected.value': 'ein Wert',
  'json.expected.valueOrBracket': 'ein Wert oder die schließende eckige Klammer',
  'json.expected.key': 'ein Schlüssel in Anführungszeichen',
  'json.expected.keyOrBrace':
    'ein Schlüssel in Anführungszeichen oder die schließende geschweifte Klammer',
  'json.expected.colon': 'ein Doppelpunkt',
  'json.expected.commaOrBracket': 'ein Komma oder die schließende eckige Klammer',
  'json.expected.commaOrBrace': 'ein Komma oder die schließende geschweifte Klammer',
  'json.expected.end': 'das Ende des Texts',
  'json.feature.comment': 'Kommentare',
  'json.feature.trailingComma': 'Kommas am Ende',
  'json.feature.singleQuote': 'Strings in einfachen Anführungszeichen',
  'json.feature.unquotedKey': 'Schlüssel ohne Anführungszeichen',
  'json.feature.number': 'JSON5-Zahlen (etwa +1, .5 oder 0x1F)',
  'json.feature.stringSyntax': 'JSON5-String-Syntax (etwa x-Escapes oder Zeilenfortsetzungen)',
  'json.feature.whitespace': 'ungewöhnliche Leerzeichen',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
