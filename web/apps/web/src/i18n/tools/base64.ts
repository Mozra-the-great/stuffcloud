import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the base64 tool: the source of the keys. */
export const en = {
  'base64.direction': 'Direction',
  'base64.direction.encode': 'Encode to Base64',
  'base64.direction.decode': 'Decode from Base64',
  'base64.source': 'Source',
  'base64.source.text': 'Text',
  'base64.source.file': 'File',
  'base64.textEncode': 'Text to encode',
  'base64.textEncodeHint': 'Written as UTF-8 before it is encoded.',
  'base64.textDecode': 'Base64 to decode',
  'base64.textDecodeHint':
    'Both alphabets work, white space is ignored, padding may be missing, and a data URI is understood.',
  'base64.urlSafe': 'URL-safe alphabet (- and _ instead of + and /)',
  'base64.padding': 'Add = padding',
  'base64.lines': 'Line breaks',
  'base64.lines.none': 'None',
  'base64.lines.76': 'Every 76 characters (MIME)',
  'base64.lines.64': 'Every 64 characters (PEM)',
  'base64.dataUri': 'Write as a data URI (standard alphabet, with padding)',
  'base64.mediaType': 'Media type of the data URI',
  'base64.mediaTypeHint': 'For a file it starts as the file’s own type.',
  'base64.mediaTypeInvalid': 'This is not a valid media type, such as text/plain.',
  'base64.choose': 'Choose a file',
  'base64.dropEncode': 'Drop a file to encode here, or choose one.',
  'base64.dropDecode': 'Drop a text file that holds Base64 here, or choose one.',
  'base64.result': 'Result',
  'base64.resultText': 'Decoded text',
  'base64.copy': 'Copy result',
  'base64.copied': 'the result',
  'base64.downloadText': 'Download as a text file',
  'base64.downloadFile': 'Download the decoded file',
  'base64.working': 'Working on {name}',
  'base64.cancel': 'Cancel',
  'base64.cancelled': 'Cancelled.',
  'base64.failed': 'The file could not be read.',
  'base64.textTooLong': 'The text is longer than {max} characters. Use a file instead.',
  'base64.fileTooBig': 'This file is larger than {size}.',
  'base64.announce.encoded': 'Encoded {bytes} bytes into {chars} characters.',
  'base64.announce.decodedText': 'Decoded {bytes} bytes as text.',
  'base64.announce.decodedBinary': 'Decoded {bytes} bytes of binary data.',
  'base64.binary':
    'This is not text (it is not valid UTF-8). It is {bytes} bytes long. The first bytes are {head}.',
  'base64.mediaTypeFound': 'The data URI says the type is {type}.',
  'base64.truncated':
    'Showing the first {shown} of {total} characters. Copy and download use the whole result.',
  'base64.error.at': '{message} (line {line}, column {column})',
  'base64.error.empty': 'There is nothing to decode.',
  'base64.error.invalidChar': '{found} is not a Base64 character.',
  'base64.error.badLength':
    'The length is not valid for Base64: a text cannot be one character more than a multiple of four.',
  'base64.error.badPadding':
    'The = padding is in the wrong place: it may only close the text, at most two of them.',
  'base64.error.mixedAlphabet':
    '{found} belongs to the other alphabet. A text uses either + and / or - and _, not both.',
  'base64.error.notBase64DataUri':
    'This data URI is not Base64 (it has no ;base64). Only Base64 data URIs are decoded here.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'base64.direction': 'Richtung',
  'base64.direction.encode': 'In Base64 kodieren',
  'base64.direction.decode': 'Aus Base64 dekodieren',
  'base64.source': 'Quelle',
  'base64.source.text': 'Text',
  'base64.source.file': 'Datei',
  'base64.textEncode': 'Zu kodierender Text',
  'base64.textEncodeHint': 'Wird vor dem Kodieren als UTF-8 geschrieben.',
  'base64.textDecode': 'Zu dekodierendes Base64',
  'base64.textDecodeHint':
    'Beide Alphabete funktionieren, Leerraum wird ignoriert, das Padding darf fehlen, und eine Data-URI wird verstanden.',
  'base64.urlSafe': 'URL-sicheres Alphabet (- und _ statt + und /)',
  'base64.padding': '=-Padding anhängen',
  'base64.lines': 'Zeilenumbrüche',
  'base64.lines.none': 'Keine',
  'base64.lines.76': 'Alle 76 Zeichen (MIME)',
  'base64.lines.64': 'Alle 64 Zeichen (PEM)',
  'base64.dataUri': 'Als Data-URI schreiben (Standardalphabet, mit Padding)',
  'base64.mediaType': 'Medientyp der Data-URI',
  'base64.mediaTypeHint': 'Bei einer Datei beginnt er mit dem Typ der Datei selbst.',
  'base64.mediaTypeInvalid': 'Das ist kein gültiger Medientyp, etwa text/plain.',
  'base64.choose': 'Datei wählen',
  'base64.dropEncode': 'Zieh eine Datei zum Kodieren hierher oder wähle eine.',
  'base64.dropDecode': 'Zieh eine Textdatei mit Base64 hierher oder wähle eine.',
  'base64.result': 'Ergebnis',
  'base64.resultText': 'Dekodierter Text',
  'base64.copy': 'Ergebnis kopieren',
  'base64.copied': 'das Ergebnis',
  'base64.downloadText': 'Als Textdatei herunterladen',
  'base64.downloadFile': 'Dekodierte Datei herunterladen',
  'base64.working': 'Arbeite an {name}',
  'base64.cancel': 'Abbrechen',
  'base64.cancelled': 'Abgebrochen.',
  'base64.failed': 'Die Datei konnte nicht gelesen werden.',
  'base64.textTooLong': 'Der Text ist länger als {max} Zeichen. Nimm stattdessen eine Datei.',
  'base64.fileTooBig': 'Diese Datei ist größer als {size}.',
  'base64.announce.encoded': '{bytes} Bytes in {chars} Zeichen kodiert.',
  'base64.announce.decodedText': '{bytes} Bytes als Text dekodiert.',
  'base64.announce.decodedBinary': '{bytes} Bytes Binärdaten dekodiert.',
  'base64.binary':
    'Das ist kein Text (kein gültiges UTF-8). Es sind {bytes} Bytes. Die ersten Bytes sind {head}.',
  'base64.mediaTypeFound': 'Die Data-URI nennt den Typ {type}.',
  'base64.truncated':
    'Gezeigt werden die ersten {shown} von {total} Zeichen. Kopieren und Herunterladen verwenden das ganze Ergebnis.',
  'base64.error.at': '{message} (Zeile {line}, Spalte {column})',
  'base64.error.empty': 'Es gibt nichts zu dekodieren.',
  'base64.error.invalidChar': '{found} ist kein Base64-Zeichen.',
  'base64.error.badLength':
    'Die Länge ist für Base64 nicht gültig: Ein Text kann nicht ein Zeichen mehr als ein Vielfaches von vier haben.',
  'base64.error.badPadding':
    'Das =-Padding steht an der falschen Stelle: Es darf nur den Text abschließen, höchstens zwei.',
  'base64.error.mixedAlphabet':
    '{found} gehört zum anderen Alphabet. Ein Text nutzt entweder + und / oder - und _, nicht beides.',
  'base64.error.notBase64DataUri':
    'Diese Data-URI ist kein Base64 (es fehlt ;base64). Hier werden nur Base64-Data-URIs dekodiert.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
