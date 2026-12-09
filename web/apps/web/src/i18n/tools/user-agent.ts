import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the user-agent tool: the source of the keys. */
export const en = {
  'ua.input': 'User-agent string',
  'ua.inputHint': 'Paste the User-Agent header of a request, or read your own.',
  'ua.use': 'Use my browser',
  'ua.useHint': 'Reads the user-agent string of this browser. It stays on this page.',
  'ua.clear': 'Clear',
  'ua.tooLong': 'This text is too long for a user-agent string (at most {max} characters).',
  'ua.result': 'Result',
  'ua.col.field': 'Field',
  'ua.col.value': 'Value',
  'ua.empty': 'Paste a user-agent string to see what it says.',
  'ua.unknown': 'Not recognised',
  'ua.row.browser': 'Browser',
  'ua.row.engine': 'Engine',
  'ua.row.os': 'Operating system',
  'ua.row.device': 'Device',
  'ua.row.type': 'Type',
  'ua.row.cpu': 'CPU architecture',
  'ua.type.desktop': 'Computer',
  'ua.type.mobile': 'Phone',
  'ua.type.tablet': 'Tablet',
  'ua.type.tv': 'TV',
  'ua.type.console': 'Game console',
  'ua.type.wearable': 'Wearable',
  'ua.type.bot': 'Crawler or bot',
  'ua.type.library': 'Program or library',
  'ua.type.unknown': 'Unknown',
  'ua.notes': 'Notes',
  'ua.note.windows': 'Windows 10 and Windows 11 send the same version (10.0), so they look alike.',
  'ua.note.macos':
    'Browsers report macOS 10.15.7 whatever the real version is, so the macOS version is not known.',
  'ua.note.reduced': 'This browser sends a reduced user-agent string: the device model is hidden.',
  'ua.note.spoofable':
    'A user-agent string can say anything its sender likes: take the result as a hint.',
  'ua.copy': 'Copy result',
  'ua.announce.full': '{browser} on {os}, {type}',
  'ua.announce.browser': '{browser}, {type}',
  'ua.announce.os': '{os}, {type}',
  'ua.announce.none': 'Nothing in this string is recognised.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'ua.input': 'User-Agent-String',
  'ua.inputHint': 'Füge den User-Agent-Header einer Anfrage ein oder lies deinen eigenen aus.',
  'ua.use': 'Meinen Browser verwenden',
  'ua.useHint': 'Liest den User-Agent-String dieses Browsers aus. Er bleibt auf dieser Seite.',
  'ua.clear': 'Leeren',
  'ua.tooLong': 'Dieser Text ist zu lang für einen User-Agent-String (höchstens {max} Zeichen).',
  'ua.result': 'Ergebnis',
  'ua.col.field': 'Feld',
  'ua.col.value': 'Wert',
  'ua.empty': 'Füge einen User-Agent-String ein, um zu sehen, was er sagt.',
  'ua.unknown': 'Nicht erkannt',
  'ua.row.browser': 'Browser',
  'ua.row.engine': 'Engine',
  'ua.row.os': 'Betriebssystem',
  'ua.row.device': 'Gerät',
  'ua.row.type': 'Art',
  'ua.row.cpu': 'CPU-Architektur',
  'ua.type.desktop': 'Computer',
  'ua.type.mobile': 'Smartphone',
  'ua.type.tablet': 'Tablet',
  'ua.type.tv': 'Fernseher',
  'ua.type.console': 'Spielkonsole',
  'ua.type.wearable': 'Wearable',
  'ua.type.bot': 'Crawler oder Bot',
  'ua.type.library': 'Programm oder Bibliothek',
  'ua.type.unknown': 'Unbekannt',
  'ua.notes': 'Hinweise',
  'ua.note.windows':
    'Windows 10 und Windows 11 senden dieselbe Version (10.0) und sehen daher gleich aus.',
  'ua.note.macos':
    'Browser melden macOS 10.15.7, egal welche Version wirklich läuft; die macOS-Version ist daher unbekannt.',
  'ua.note.reduced':
    'Dieser Browser sendet einen verkürzten User-Agent-String: Das Gerätemodell ist verborgen.',
  'ua.note.spoofable':
    'Ein User-Agent-String kann alles sagen, was sein Absender will: Nimm das Ergebnis als Hinweis.',
  'ua.copy': 'Ergebnis kopieren',
  'ua.announce.full': '{browser} auf {os}, {type}',
  'ua.announce.browser': '{browser}, {type}',
  'ua.announce.os': '{os}, {type}',
  'ua.announce.none': 'In diesem String wird nichts erkannt.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
