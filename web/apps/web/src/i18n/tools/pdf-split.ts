import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as pdf } from '../shared/pdf.ts';

/** English texts of the pdf-split tool: the source of the keys. */
export const en = {
  'pdf.split.mode': 'Split by',
  'pdf.split.mode.ranges': 'Page ranges',
  'pdf.split.mode.every': 'Every N pages',
  'pdf.split.mode.selection': 'Selected pages',
  'pdf.split.rangesLabel': 'Page ranges',
  'pdf.split.rangesHint': 'For example 1-3, 5, 8-. Each range becomes its own PDF.',
  'pdf.split.everyLabel': 'Pages per file',
  'pdf.split.everyHint': 'The last file may have fewer pages.',
  'pdf.split.selectHint': 'Select the pages you want. They become one new PDF.',
  'pdf.split.pageLabel': 'Page {page}',
  'pdf.split.preview': { one: 'This makes {count} file.', other: 'This makes {count} files.' },
  'pdf.split.start': 'Split',
  'pdf.split.working': 'Splitting…',
  'pdf.split.cancelled': 'Split cancelled.',
  'pdf.split.done': { one: 'Created {count} PDF.', other: 'Created {count} PDFs.' },
  'pdf.split.results': 'Result files',
  'pdf.split.zip': 'Download all as ZIP ({size})',
  'pdf.split.downloadFile': 'Download {name}',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pdf.split.mode': 'Teilen nach',
  'pdf.split.mode.ranges': 'Seitenbereichen',
  'pdf.split.mode.every': 'Alle N Seiten',
  'pdf.split.mode.selection': 'Ausgewählten Seiten',
  'pdf.split.rangesLabel': 'Seitenbereiche',
  'pdf.split.rangesHint': 'Zum Beispiel 1-3, 5, 8-. Jeder Bereich wird ein eigenes PDF.',
  'pdf.split.everyLabel': 'Seiten pro Datei',
  'pdf.split.everyHint': 'Die letzte Datei kann weniger Seiten haben.',
  'pdf.split.selectHint': 'Wähle die gewünschten Seiten aus. Sie werden ein neues PDF.',
  'pdf.split.pageLabel': 'Seite {page}',
  'pdf.split.preview': { one: 'Das ergibt {count} Datei.', other: 'Das ergibt {count} Dateien.' },
  'pdf.split.start': 'Teilen',
  'pdf.split.working': 'Wird geteilt…',
  'pdf.split.cancelled': 'Teilen abgebrochen.',
  'pdf.split.done': { one: '{count} PDF erstellt.', other: '{count} PDFs erstellt.' },
  'pdf.split.results': 'Ergebnisdateien',
  'pdf.split.zip': 'Alle als ZIP herunterladen ({size})',
  'pdf.split.downloadFile': '{name} herunterladen',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
