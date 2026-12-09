import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the timestamp tool: the source of the keys. */
export const en = {
  'timestamp.input': 'Timestamp or date',
  'timestamp.inputHint':
    'An epoch number (seconds or milliseconds) or an ISO 8601 date such as 2026-06-01T10:00:00Z. Without an offset, a time is read in the time zone below.',
  'timestamp.unit': 'Unit of an epoch number',
  'timestamp.unit.auto': 'Detect it',
  'timestamp.unit.seconds': 'Seconds',
  'timestamp.unit.milliseconds': 'Milliseconds',
  'timestamp.timeZone': 'Time zone',
  'timestamp.now': 'Use the current time',
  'timestamp.announce.now': 'The input is now the current time.',
  'timestamp.announce': '{iso}, {relative}.',
  'timestamp.results': 'The moment',
  'timestamp.results.caption': 'The moment in several formats',
  'timestamp.col.format': 'Format',
  'timestamp.col.value': 'Value',
  'timestamp.col.copy': 'Copy',
  'timestamp.row.seconds': 'Epoch seconds',
  'timestamp.row.milliseconds': 'Epoch milliseconds',
  'timestamp.row.isoUtc': 'ISO 8601, UTC',
  'timestamp.row.isoZone': 'ISO 8601 in {zone}',
  'timestamp.row.local': 'In words, {zone}',
  'timestamp.row.http': 'HTTP date (GMT)',
  'timestamp.copy.seconds': 'Copy epoch seconds',
  'timestamp.copy.milliseconds': 'Copy epoch milliseconds',
  'timestamp.copy.isoUtc': 'Copy ISO 8601 in UTC',
  'timestamp.copy.isoZone': 'Copy ISO 8601 with offset',
  'timestamp.copy.local': 'Copy date in words',
  'timestamp.copy.http': 'Copy HTTP date',
  'timestamp.note.seconds': 'Read as seconds since 1970 (a number below 100 billion).',
  'timestamp.note.milliseconds':
    'Read as milliseconds since 1970 (a number of 100 billion or more). Choose the unit above to read it the other way.',
  'timestamp.note.ambiguous':
    'This clock time happens twice in {zone} (the clocks go back). The earlier moment is shown.',
  'timestamp.error.empty': 'Enter a timestamp or a date.',
  'timestamp.error.tooLong': 'This is too long (at most {max} characters).',
  'timestamp.error.format':
    'This is neither a number nor an ISO 8601 date such as 2026-06-01 or 2026-06-01T10:00:00Z.',
  'timestamp.error.range':
    'This number is outside what a date can hold (about 275,000 years either side of 1970).',
  'timestamp.error.date': 'This calendar date does not exist.',
  'timestamp.error.time': 'The time must be from 00:00:00 to 23:59:59.',
  'timestamp.error.offset': 'The offset must be from -23:59 to +23:59.',
  'timestamp.error.gap':
    'This clock time does not exist in {zone} (the clocks skip it when they go forward).',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'timestamp.input': 'Zeitstempel oder Datum',
  'timestamp.inputHint':
    'Eine Epoch-Zahl (Sekunden oder Millisekunden) oder ein ISO-8601-Datum wie 2026-06-01T10:00:00Z. Ohne Offset wird eine Uhrzeit in der Zeitzone unten gelesen.',
  'timestamp.unit': 'Einheit einer Epoch-Zahl',
  'timestamp.unit.auto': 'Automatisch erkennen',
  'timestamp.unit.seconds': 'Sekunden',
  'timestamp.unit.milliseconds': 'Millisekunden',
  'timestamp.timeZone': 'Zeitzone',
  'timestamp.now': 'Aktuelle Zeit verwenden',
  'timestamp.announce.now': 'Die Eingabe ist jetzt die aktuelle Zeit.',
  'timestamp.announce': '{iso}, {relative}.',
  'timestamp.results': 'Der Zeitpunkt',
  'timestamp.results.caption': 'Der Zeitpunkt in mehreren Formaten',
  'timestamp.col.format': 'Format',
  'timestamp.col.value': 'Wert',
  'timestamp.col.copy': 'Kopieren',
  'timestamp.row.seconds': 'Epoch-Sekunden',
  'timestamp.row.milliseconds': 'Epoch-Millisekunden',
  'timestamp.row.isoUtc': 'ISO 8601, UTC',
  'timestamp.row.isoZone': 'ISO 8601 in {zone}',
  'timestamp.row.local': 'In Worten, {zone}',
  'timestamp.row.http': 'HTTP-Datum (GMT)',
  'timestamp.copy.seconds': 'Epoch-Sekunden kopieren',
  'timestamp.copy.milliseconds': 'Epoch-Millisekunden kopieren',
  'timestamp.copy.isoUtc': 'ISO 8601 in UTC kopieren',
  'timestamp.copy.isoZone': 'ISO 8601 mit Offset kopieren',
  'timestamp.copy.local': 'Datum in Worten kopieren',
  'timestamp.copy.http': 'HTTP-Datum kopieren',
  'timestamp.note.seconds': 'Als Sekunden seit 1970 gelesen (eine Zahl unter 100 Milliarden).',
  'timestamp.note.milliseconds':
    'Als Millisekunden seit 1970 gelesen (eine Zahl ab 100 Milliarden). Wähle oben die Einheit, um sie anders zu lesen.',
  'timestamp.note.ambiguous':
    'Diese Uhrzeit gibt es in {zone} zweimal (die Uhren werden zurückgestellt). Der frühere Zeitpunkt wird gezeigt.',
  'timestamp.error.empty': 'Gib einen Zeitstempel oder ein Datum ein.',
  'timestamp.error.tooLong': 'Das ist zu lang (höchstens {max} Zeichen).',
  'timestamp.error.format':
    'Das ist weder eine Zahl noch ein ISO-8601-Datum wie 2026-06-01 oder 2026-06-01T10:00:00Z.',
  'timestamp.error.range':
    'Diese Zahl liegt außerhalb dessen, was ein Datum fassen kann (etwa 275.000 Jahre beiderseits von 1970).',
  'timestamp.error.date': 'Dieses Kalenderdatum gibt es nicht.',
  'timestamp.error.time': 'Die Uhrzeit muss von 00:00:00 bis 23:59:59 reichen.',
  'timestamp.error.offset': 'Der Offset muss von -23:59 bis +23:59 reichen.',
  'timestamp.error.gap':
    'Diese Uhrzeit gibt es in {zone} nicht (die Uhren überspringen sie beim Vorstellen).',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
