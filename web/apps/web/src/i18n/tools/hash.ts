import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the hash tool: the source of the keys. */
export const en = {
  'hash.mode': 'Hash a',
  'hash.mode.text': 'Text',
  'hash.mode.file': 'File',
  'hash.text': 'Text to hash',
  'hash.textHint': 'The digests below follow as you type. The text is hashed as UTF-8.',
  'hash.dropHint': 'Drop a file here',
  'hash.choose': 'Choose a file',
  'hash.file': 'File: {name}',
  'hash.fileSize': 'File: {name}, {size} bytes',
  'hash.progress': 'Hashing {name}',
  'hash.progressText': '{done} of {total} bytes',
  'hash.cancel': 'Cancel',
  'hash.cancelled': 'Cancelled. The file was not hashed.',
  'hash.failed': 'The input could not be hashed. Try again, or choose another file.',
  'hash.announce.text': 'The digests of the text are ready.',
  'hash.announce.file': 'The digests of {name} are ready.',
  'hash.results': 'Digests',
  'hash.format': 'Show as',
  'hash.format.hex': 'Hex, lowercase',
  'hash.format.hexUpper': 'Hex, uppercase',
  'hash.format.base64': 'Base64',
  'hash.copy': 'Copy {algorithm}',
  'hash.sha1Note':
    'SHA-1 is only good for catching accidents (a broken download). Collisions can be made on purpose, so it proves nothing against someone who tampers with a file: use SHA-256 or longer for that.',
  'hash.compare': 'Compare',
  'hash.compare.label': 'Checksum you were given',
  'hash.compare.hint':
    'Paste a hex digest of 40, 64, 96 or 128 digits. Case, spaces, colons and dashes do not matter.',
  'hash.compare.invalid':
    'This is not a hex digest of 40, 64, 96 or 128 digits (SHA-1, SHA-256, SHA-384 or SHA-512).',
  'hash.compare.match': 'It matches {algorithm}.',
  'hash.compare.none': 'It does not match any digest above.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'hash.mode': 'Hashen von',
  'hash.mode.text': 'Text',
  'hash.mode.file': 'Datei',
  'hash.text': 'Text zum Hashen',
  'hash.textHint': 'Die Hashes unten folgen beim Tippen. Der Text wird als UTF-8 gehasht.',
  'hash.dropHint': 'Datei hierher ziehen',
  'hash.choose': 'Datei wählen',
  'hash.file': 'Datei: {name}',
  'hash.fileSize': 'Datei: {name}, {size} Bytes',
  'hash.progress': '{name} wird gehasht',
  'hash.progressText': '{done} von {total} Bytes',
  'hash.cancel': 'Abbrechen',
  'hash.cancelled': 'Abgebrochen. Die Datei wurde nicht gehasht.',
  'hash.failed':
    'Die Eingabe konnte nicht gehasht werden. Versuche es erneut oder wähle eine andere Datei.',
  'hash.announce.text': 'Die Hashes des Textes sind fertig.',
  'hash.announce.file': 'Die Hashes von {name} sind fertig.',
  'hash.results': 'Hashes',
  'hash.format': 'Darstellung',
  'hash.format.hex': 'Hex, Kleinbuchstaben',
  'hash.format.hexUpper': 'Hex, Großbuchstaben',
  'hash.format.base64': 'Base64',
  'hash.copy': '{algorithm} kopieren',
  'hash.sha1Note':
    'SHA-1 taugt nur dazu, Versehen zu erkennen (ein kaputter Download). Kollisionen lassen sich gezielt erzeugen, es beweist also nichts gegen jemanden, der eine Datei absichtlich verändert: Dafür SHA-256 oder länger nehmen.',
  'hash.compare': 'Vergleichen',
  'hash.compare.label': 'Vorgegebene Prüfsumme',
  'hash.compare.hint':
    'Einen Hex-Hash mit 40, 64, 96 oder 128 Stellen einfügen. Groß- und Kleinschreibung, Leerzeichen, Doppelpunkte und Bindestriche spielen keine Rolle.',
  'hash.compare.invalid':
    'Das ist kein Hex-Hash mit 40, 64, 96 oder 128 Stellen (SHA-1, SHA-256, SHA-384 oder SHA-512).',
  'hash.compare.match': 'Er passt zu {algorithm}.',
  'hash.compare.none': 'Er passt zu keinem der Hashes oben.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
