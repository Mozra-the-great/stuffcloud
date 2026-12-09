import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the url tool: the source of the keys. */
export const en = {
  'url.convert': 'Encode and decode',
  'url.text': 'Text',
  'url.tooLong': 'This text is too long (at most {max} characters).',
  'url.mode': 'Kind of encoding',
  'url.mode.component': 'URL component',
  'url.mode.componentHint':
    "Encodes everything except letters, digits and - _ . ! ~ * ' ( ). Use it for one value in a query string or path.",
  'url.mode.uri': 'Whole URL',
  'url.mode.uriHint':
    'Keeps the characters that give a URL its structure (: / ? # & = and more) and encodes the rest.',
  'url.mode.form': 'Form data',
  'url.mode.formHint':
    'Like a component, but a space becomes + (application/x-www-form-urlencoded, as in a web form).',
  'url.encode': 'Encode',
  'url.decode': 'Decode',
  'url.result': 'Result',
  'url.copy': 'Copy result',
  'url.copiedValue': 'the result',
  'url.announce.encoded': 'Encoded. The result is below.',
  'url.announce.decoded': 'Decoded. The result is below.',
  'url.error.surrogate':
    'This text contains half of a character pair (an unpaired surrogate) and cannot be encoded as UTF-8.',
  'url.error.malformed':
    'Cannot decode: the percent sequence at character {position} is not valid UTF-8 (a % must be followed by two hex digits).',
  'url.example': 'https://user@example.com:8443/a%20b/c?x=1&y=two+words&x=3#top',
  'url.parse': 'Parse a URL',
  'url.address': 'URL',
  'url.addressHint': 'A full address with its scheme, such as https://example.com/path?a=1.',
  'url.parse.invalid':
    'This is not a complete URL. It needs a scheme such as https:// at the start.',
  'url.parts.caption': 'The parts of the URL',
  'url.col.part': 'Part',
  'url.col.value': 'Value',
  'url.col.name': 'Name',
  'url.part.href': 'Normalised URL',
  'url.part.protocol': 'Scheme',
  'url.part.username': 'User name',
  'url.part.password': 'Password',
  'url.part.hostname': 'Host',
  'url.part.port': 'Port',
  'url.part.pathname': 'Path',
  'url.part.search': 'Query',
  'url.part.hash': 'Fragment',
  'url.part.origin': 'Origin',
  'url.params': 'Query parameters',
  'url.params.caption': 'The query parameters in order, decoded',
  'url.empty': '(empty)',
  'url.announce.parsed': {
    one: 'Parsed: host {host}, {count} query parameter.',
    other: 'Parsed: host {host}, {count} query parameters.',
  },
  'url.parse.note':
    'The URL is only read, never opened. The host is shown the way the browser writes it (an international name in its xn-- form).',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'url.convert': 'Kodieren und dekodieren',
  'url.text': 'Text',
  'url.tooLong': 'Dieser Text ist zu lang (höchstens {max} Zeichen).',
  'url.mode': 'Art der Kodierung',
  'url.mode.component': 'URL-Bestandteil',
  'url.mode.componentHint':
    "Kodiert alles außer Buchstaben, Ziffern und - _ . ! ~ * ' ( ). Für einen einzelnen Wert in einer Query oder einem Pfad.",
  'url.mode.uri': 'Ganze URL',
  'url.mode.uriHint':
    'Lässt die Zeichen stehen, die eine URL gliedern (: / ? # & = und mehr), und kodiert den Rest.',
  'url.mode.form': 'Formulardaten',
  'url.mode.formHint':
    'Wie ein Bestandteil, aber ein Leerzeichen wird zu + (application/x-www-form-urlencoded, wie in einem Webformular).',
  'url.encode': 'Kodieren',
  'url.decode': 'Dekodieren',
  'url.result': 'Ergebnis',
  'url.copy': 'Ergebnis kopieren',
  'url.copiedValue': 'das Ergebnis',
  'url.announce.encoded': 'Kodiert. Das Ergebnis steht darunter.',
  'url.announce.decoded': 'Dekodiert. Das Ergebnis steht darunter.',
  'url.error.surrogate':
    'Der Text enthält die Hälfte eines Zeichenpaars (ein einzelnes Surrogat) und lässt sich nicht als UTF-8 kodieren.',
  'url.error.malformed':
    'Dekodieren nicht möglich: Die Prozentfolge bei Zeichen {position} ist kein gültiges UTF-8 (auf ein % müssen zwei Hex-Ziffern folgen).',
  'url.example': 'https://user@example.com:8443/a%20b/c?x=1&y=two+words&x=3#top',
  'url.parse': 'URL zerlegen',
  'url.address': 'URL',
  'url.addressHint':
    'Eine vollständige Adresse mit Schema, zum Beispiel https://example.com/pfad?a=1.',
  'url.parse.invalid':
    'Das ist keine vollständige URL. Am Anfang muss ein Schema wie https:// stehen.',
  'url.parts.caption': 'Die Bestandteile der URL',
  'url.col.part': 'Bestandteil',
  'url.col.value': 'Wert',
  'url.col.name': 'Name',
  'url.part.href': 'Normalisierte URL',
  'url.part.protocol': 'Schema',
  'url.part.username': 'Benutzername',
  'url.part.password': 'Passwort',
  'url.part.hostname': 'Host',
  'url.part.port': 'Port',
  'url.part.pathname': 'Pfad',
  'url.part.search': 'Query',
  'url.part.hash': 'Fragment',
  'url.part.origin': 'Origin',
  'url.params': 'Query-Parameter',
  'url.params.caption': 'Die Query-Parameter der Reihe nach, dekodiert',
  'url.empty': '(leer)',
  'url.announce.parsed': {
    one: 'Zerlegt: Host {host}, {count} Query-Parameter.',
    other: 'Zerlegt: Host {host}, {count} Query-Parameter.',
  },
  'url.parse.note':
    'Die URL wird nur gelesen, nie geöffnet. Der Host steht so, wie der Browser ihn schreibt (ein internationaler Name in seiner xn--Form).',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
