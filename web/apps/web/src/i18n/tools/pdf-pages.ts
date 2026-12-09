import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as pdf } from '../shared/pdf.ts';

/** English texts of the pdf-pages tool: the source of the keys. */
export const en = {
  'pdf.pages.summary': {
    one: '{count} of {total} page kept',
    other: '{count} of {total} pages kept',
  },
  'pdf.pages.actions': 'Page actions',
  'pdf.pages.group.select': 'Selection',
  'pdf.pages.group.turn': 'Turn and delete',
  'pdf.pages.group.move': 'Order',
  'pdf.pages.group.history': 'History',
  'pdf.pages.selectAll': 'Select all',
  'pdf.pages.selectNone': 'Select none',
  'pdf.pages.turnLeft': 'Turn left',
  'pdf.pages.turnRight': 'Turn right',
  'pdf.pages.delete': 'Delete',
  'pdf.pages.earlier': 'Move earlier',
  'pdf.pages.later': 'Move later',
  'pdf.pages.toStart': 'To the start',
  'pdf.pages.toEnd': 'To the end',
  'pdf.pages.position': 'Move selected pages to position',
  'pdf.pages.moveHere': 'Move',
  'pdf.pages.positionError': 'Enter a whole number from 1 to {max}.',
  'pdf.pages.undo': 'Undo',
  'pdf.pages.redo': 'Redo',
  'pdf.pages.nothingToUndo': 'Nothing to undo.',
  'pdf.pages.nothingToRedo': 'Nothing to redo.',
  'pdf.pages.undone': 'Undone: {action}',
  'pdf.pages.redone': 'Redone: {action}',
  'pdf.pages.needSelection': 'Select one or more pages first.',
  'pdf.pages.none': 'All pages are deleted. Undo to bring them back.',
  'pdf.pages.unchanged': 'The PDF is unchanged so far.',
  'pdf.pages.save': 'Save PDF',
  'pdf.pages.saving': 'Saving…',
  'pdf.pages.saved': 'Saved: {pages} pages, {size}.',
  'pdf.pages.cancelled': 'Saving cancelled.',
  'pdf.thumbs.failed': 'Some page pictures could not be drawn. The pages themselves are fine.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pdf.pages.summary': {
    one: '{count} von {total} Seite behalten',
    other: '{count} von {total} Seiten behalten',
  },
  'pdf.pages.actions': 'Seitenaktionen',
  'pdf.pages.group.select': 'Auswahl',
  'pdf.pages.group.turn': 'Drehen und löschen',
  'pdf.pages.group.move': 'Reihenfolge',
  'pdf.pages.group.history': 'Verlauf',
  'pdf.pages.selectAll': 'Alle auswählen',
  'pdf.pages.selectNone': 'Keine auswählen',
  'pdf.pages.turnLeft': 'Nach links drehen',
  'pdf.pages.turnRight': 'Nach rechts drehen',
  'pdf.pages.delete': 'Löschen',
  'pdf.pages.earlier': 'Eine Stelle vor',
  'pdf.pages.later': 'Eine Stelle zurück',
  'pdf.pages.toStart': 'An den Anfang',
  'pdf.pages.toEnd': 'Ans Ende',
  'pdf.pages.position': 'Ausgewählte Seiten an Position verschieben',
  'pdf.pages.moveHere': 'Verschieben',
  'pdf.pages.positionError': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'pdf.pages.undo': 'Rückgängig',
  'pdf.pages.redo': 'Wiederholen',
  'pdf.pages.nothingToUndo': 'Nichts zum Rückgängigmachen.',
  'pdf.pages.nothingToRedo': 'Nichts zum Wiederholen.',
  'pdf.pages.undone': 'Rückgängig gemacht: {action}',
  'pdf.pages.redone': 'Wiederholt: {action}',
  'pdf.pages.needSelection': 'Wähle zuerst eine oder mehrere Seiten aus.',
  'pdf.pages.none': 'Alle Seiten sind gelöscht. Mit Rückgängig holst du sie zurück.',
  'pdf.pages.unchanged': 'Das PDF ist bisher unverändert.',
  'pdf.pages.save': 'PDF speichern',
  'pdf.pages.saving': 'Wird gespeichert…',
  'pdf.pages.saved': 'Gespeichert: {pages} Seiten, {size}.',
  'pdf.pages.cancelled': 'Speichern abgebrochen.',
  'pdf.thumbs.failed':
    'Einige Seitenbilder konnten nicht gezeichnet werden. Die Seiten selbst sind in Ordnung.',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
