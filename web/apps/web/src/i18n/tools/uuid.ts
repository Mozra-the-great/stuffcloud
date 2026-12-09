import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the uuid tool: the source of the keys. */
export const en = {
  'uuid.version': 'Version',
  'uuid.version.v4': 'Version 4 (random)',
  'uuid.version.v7': 'Version 7 (time stamp, sortable)',
  'uuid.count': 'How many',
  'uuid.countHint': 'From {min} to {max}.',
  'uuid.countError': 'Enter a whole number from {min} to {max}.',
  'uuid.uppercase': 'Uppercase letters',
  'uuid.hyphens': 'Hyphens',
  'uuid.generate': 'Generate new UUIDs',
  'uuid.announceV4': {
    one: 'Generated {count} version 4 UUID.',
    other: 'Generated {count} version 4 UUIDs.',
  },
  'uuid.announceV7': {
    one: 'Generated {count} version 7 UUID.',
    other: 'Generated {count} version 7 UUIDs, in order.',
  },
  'uuid.result': 'Your UUIDs',
  'uuid.list': 'UUIDs, one per line',
  'uuid.copy': 'Copy all UUIDs',
  'uuid.copiedValue': 'the UUIDs',
  'uuid.download': 'Download as .txt',
  'uuid.noteV4':
    'Made here, in your browser, from its secure random number generator. Nothing is stored or sent.',
  'uuid.noteV7':
    'The first 48 bits are the time in milliseconds, the rest is random and counts up inside one millisecond, so the UUIDs sort in the order they were made, also over several clicks. Nothing is stored or sent.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'uuid.version': 'Version',
  'uuid.version.v4': 'Version 4 (zufällig)',
  'uuid.version.v7': 'Version 7 (Zeitstempel, sortierbar)',
  'uuid.count': 'Wie viele',
  'uuid.countHint': 'Von {min} bis {max}.',
  'uuid.countError': 'Gib eine ganze Zahl von {min} bis {max} ein.',
  'uuid.uppercase': 'Großbuchstaben',
  'uuid.hyphens': 'Bindestriche',
  'uuid.generate': 'Neue UUIDs erzeugen',
  'uuid.announceV4': {
    one: '{count} UUID der Version 4 erzeugt.',
    other: '{count} UUIDs der Version 4 erzeugt.',
  },
  'uuid.announceV7': {
    one: '{count} UUID der Version 7 erzeugt.',
    other: '{count} UUIDs der Version 7 erzeugt, in aufsteigender Reihenfolge.',
  },
  'uuid.result': 'Deine UUIDs',
  'uuid.list': 'UUIDs, eine pro Zeile',
  'uuid.copy': 'Alle UUIDs kopieren',
  'uuid.copiedValue': 'die UUIDs',
  'uuid.download': 'Als .txt herunterladen',
  'uuid.noteV4':
    'Hier im Browser mit dessen sicherem Zufallsgenerator erzeugt. Nichts wird gespeichert oder gesendet.',
  'uuid.noteV7':
    'Die ersten 48 Bit sind die Zeit in Millisekunden, der Rest ist zufällig und zählt innerhalb einer Millisekunde hoch. So sortieren die UUIDs in der Reihenfolge, in der sie entstanden sind, auch über mehrere Klicks. Nichts wird gespeichert oder gesendet.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
