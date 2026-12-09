import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the diff tool: the source of the keys. */
export const en = {
  'diff.texts': 'Texts',
  'diff.before': 'Original',
  'diff.after': 'Changed',
  'diff.options': 'Options',
  'diff.unit': 'Compare by',
  'diff.unit.lines': 'Lines',
  'diff.unit.words': 'Words',
  'diff.view': 'View',
  'diff.view.sideBySide': 'Side by side',
  'diff.view.inline': 'Inline',
  'diff.ignoreWhitespace': 'Ignore white space',
  'diff.showAll': 'Show unchanged lines too',
  'diff.result': 'Differences',
  'diff.working': 'Comparing…',
  'diff.identical': 'The texts are identical.',
  'diff.summary.lines': 'Lines: {added} added, {removed} removed.',
  'diff.summary.words': 'Words: {added} added, {removed} removed.',
  'diff.degraded':
    'The texts share too little to be lined up in the time allowed, so everything is shown as replaced.',
  'diff.truncated': 'Only the first {count} rows are shown.',
  'diff.skipped': {
    one: '{count} unchanged line',
    other: '{count} unchanged lines',
  },
  'diff.removedLine': 'Removed line',
  'diff.addedLine': 'Added line',
  'diff.table.sideBySide': 'Differences, side by side',
  'diff.table.inline': 'Differences, inline',
  'diff.change': 'Change',
  'diff.line': 'Line',
  'diff.tooLong': 'This text is longer than {max} characters.',
  'diff.timeout': 'Stopped after {seconds} seconds. Compare shorter texts.',
  'diff.failed': 'The comparison could not be run. Change a text and try again.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'diff.texts': 'Texte',
  'diff.before': 'Original',
  'diff.after': 'Geändert',
  'diff.options': 'Optionen',
  'diff.unit': 'Vergleichen nach',
  'diff.unit.lines': 'Zeilen',
  'diff.unit.words': 'Wörtern',
  'diff.view': 'Ansicht',
  'diff.view.sideBySide': 'Nebeneinander',
  'diff.view.inline': 'Untereinander',
  'diff.ignoreWhitespace': 'Leerraum ignorieren',
  'diff.showAll': 'Auch unveränderte Zeilen zeigen',
  'diff.result': 'Unterschiede',
  'diff.working': 'Vergleiche …',
  'diff.identical': 'Die Texte sind gleich.',
  'diff.summary.lines': 'Zeilen: {added} hinzugekommen, {removed} entfernt.',
  'diff.summary.words': 'Wörter: {added} hinzugekommen, {removed} entfernt.',
  'diff.degraded':
    'Die Texte haben zu wenig gemeinsam, um sie in der erlaubten Zeit abzugleichen. Deshalb wird alles als ersetzt gezeigt.',
  'diff.truncated': 'Nur die ersten {count} Zeilen der Ansicht werden gezeigt.',
  'diff.skipped': {
    one: '{count} unveränderte Zeile',
    other: '{count} unveränderte Zeilen',
  },
  'diff.removedLine': 'Entfernte Zeile',
  'diff.addedLine': 'Hinzugefügte Zeile',
  'diff.table.sideBySide': 'Unterschiede, nebeneinander',
  'diff.table.inline': 'Unterschiede, untereinander',
  'diff.change': 'Änderung',
  'diff.line': 'Zeile',
  'diff.tooLong': 'Dieser Text ist länger als {max} Zeichen.',
  'diff.timeout': 'Nach {seconds} Sekunden abgebrochen. Vergleiche kürzere Texte.',
  'diff.failed':
    'Der Vergleich konnte nicht ausgeführt werden. Ändere einen Text und versuche es erneut.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
