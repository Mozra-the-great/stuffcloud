import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as pdf } from '../shared/pdf.ts';

/** English texts of the pdf-merge tool: the source of the keys. */
export const en = {
  'pdf.drop.many': 'Drop PDFs here',
  'pdf.drop.manyButton': 'Choose PDFs',
  'pdf.issue.theFiles': 'the files',
  'pdf.merge.list': 'PDFs to merge, in this order',
  'pdf.merge.reading': 'Reading file…',
  'pdf.merge.upLabel': 'Move {name} up',
  'pdf.merge.downLabel': 'Move {name} down',
  'pdf.merge.removeLabel': 'Remove {name}',
  'pdf.merge.moved': '{name} is now number {position} of {total}.',
  'pdf.merge.removed': '{name} removed.',
  'pdf.merge.cleared': 'All files removed.',
  'pdf.merge.added': { one: '{count} PDF added.', other: '{count} PDFs added.' },
  'pdf.merge.refused':
    'Some files were not added: at most {max} files and {size} together can be merged at once.',
  'pdf.merge.start': 'Merge',
  'pdf.merge.clear': 'Remove all',
  'pdf.merge.needTwo': 'Add at least two PDFs to merge them.',
  'pdf.merge.working': 'Merging…',
  'pdf.merge.done': 'Merged {files} files into one PDF: {pages} pages, {size}.',
  'pdf.merge.cancelled': 'Merge cancelled.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pdf.drop.many': 'PDFs hier ablegen',
  'pdf.drop.manyButton': 'PDFs wählen',
  'pdf.issue.theFiles': 'die Dateien',
  'pdf.merge.list': 'PDFs zum Zusammenfügen, in dieser Reihenfolge',
  'pdf.merge.reading': 'Datei wird gelesen…',
  'pdf.merge.upLabel': '{name} nach oben',
  'pdf.merge.downLabel': '{name} nach unten',
  'pdf.merge.removeLabel': '{name} entfernen',
  'pdf.merge.moved': '{name} steht jetzt an Stelle {position} von {total}.',
  'pdf.merge.removed': '{name} entfernt.',
  'pdf.merge.cleared': 'Alle Dateien entfernt.',
  'pdf.merge.added': { one: '{count} PDF hinzugefügt.', other: '{count} PDFs hinzugefügt.' },
  'pdf.merge.refused':
    'Einige Dateien wurden nicht hinzugefügt: Auf einmal lassen sich höchstens {max} Dateien und zusammen {size} zusammenfügen.',
  'pdf.merge.start': 'Zusammenfügen',
  'pdf.merge.clear': 'Alle entfernen',
  'pdf.merge.needTwo': 'Füge mindestens zwei PDFs hinzu, um sie zusammenzufügen.',
  'pdf.merge.working': 'Wird zusammengefügt…',
  'pdf.merge.done': '{files} Dateien zu einem PDF zusammengefügt: {pages} Seiten, {size}.',
  'pdf.merge.cancelled': 'Zusammenfügen abgebrochen.',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
