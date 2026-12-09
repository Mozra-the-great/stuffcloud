import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the PDF tools share: the source of the keys. */
export const en = {
  'pdf.drop.one': 'Drop a PDF here',
  'pdf.drop.oneButton': 'Choose a PDF',
  'pdf.drop.notPdf': {
    one: '{count} file was skipped because it is not a PDF.',
    other: '{count} files were skipped because they are not PDFs.',
  },
  'pdf.file.meta': { one: '{count} page · {size}', other: '{count} pages · {size}' },
  'pdf.action.cancel': 'Cancel',
  'pdf.action.download': 'Download',
  'pdf.progress': 'Progress',
  'pdf.progress.steps': '{completed} of {total} steps',
  'pdf.move.up': 'Up',
  'pdf.move.down': 'Down',
  'pdf.remove': 'Remove',
  'pdf.issue.encrypted':
    '{name} is protected with a password or encrypted. Remove the protection first, then try again.',
  'pdf.issue.broken': '{name} could not be read: it is damaged or not a PDF.',
  'pdf.issue.empty': '{name} has no pages.',
  'pdf.issue.tooLarge':
    '{name} is too large to work on in this browser tab. The limit is {size} of files and {pages} pages at a time.',
  'pdf.issue.memory':
    'The browser ran out of memory while working on {name}. Close other tabs or use a smaller file.',
  'pdf.issue.failed':
    'Something went wrong while working on the PDF. Nothing was uploaded. Please try again.',
  'pdf.split.reading': 'Reading {name}…',
  'pdf.split.opened': {
    one: '{name} opened: {count} page.',
    other: '{name} opened: {count} pages.',
  },
  'pdf.split.everyError': 'Enter a whole number from 1 to {max}.',
  'pdf.split.grid': 'Pages of {name}',
  'pdf.split.selected': { one: '{count} page selected', other: '{count} pages selected' },
  'pdf.range.empty': 'Enter at least one page or range.',
  'pdf.range.syntax': '“{text}” is not a page or a range.',
  'pdf.range.reversed': '“{text}” runs backwards: write the smaller page first.',
  'pdf.range.outside': 'Page {page} does not exist: this PDF has {total} pages.',
  'pdf.range.tooMany': 'That would make more than {max} files.',
  'pdf.pages.keys':
    'Arrow keys move between pages, Space selects, Shift extends the selection, Ctrl+A selects all. With Alt and an arrow key the page moves.',
  'pdf.pages.reorderHint': 'Hold Alt and press an arrow key to move this page.',
  'pdf.pages.pageLabel': 'Position {position}: page {page}',
  'pdf.pages.pageLabelTurned':
    'Position {position}: page {page}, turned {degrees} degrees clockwise',
  'pdf.pages.did.start': 'Opened.',
  'pdf.pages.did.left': { one: 'Turned {count} page left.', other: 'Turned {count} pages left.' },
  'pdf.pages.did.right': {
    one: 'Turned {count} page right.',
    other: 'Turned {count} pages right.',
  },
  'pdf.pages.did.deleted': { one: 'Deleted {count} page.', other: 'Deleted {count} pages.' },
  'pdf.pages.did.earlier': {
    one: 'Moved {count} page one place earlier.',
    other: 'Moved {count} pages one place earlier.',
  },
  'pdf.pages.did.later': {
    one: 'Moved {count} page one place later.',
    other: 'Moved {count} pages one place later.',
  },
  'pdf.pages.did.toStart': {
    one: 'Moved {count} page to the start.',
    other: 'Moved {count} pages to the start.',
  },
  'pdf.pages.did.toEnd': {
    one: 'Moved {count} page to the end.',
    other: 'Moved {count} pages to the end.',
  },
  'pdf.pages.did.movedTo': {
    one: 'Moved {count} page to position {position}.',
    other: 'Moved {count} pages to position {position}.',
  },
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pdf.drop.one': 'Ein PDF hier ablegen',
  'pdf.drop.oneButton': 'PDF wählen',
  'pdf.drop.notPdf': {
    one: '{count} Datei wurde übersprungen, weil sie kein PDF ist.',
    other: '{count} Dateien wurden übersprungen, weil sie keine PDFs sind.',
  },
  'pdf.file.meta': { one: '{count} Seite · {size}', other: '{count} Seiten · {size}' },
  'pdf.action.cancel': 'Abbrechen',
  'pdf.action.download': 'Herunterladen',
  'pdf.progress': 'Fortschritt',
  'pdf.progress.steps': '{completed} von {total} Schritten',
  'pdf.move.up': 'Nach oben',
  'pdf.move.down': 'Nach unten',
  'pdf.remove': 'Entfernen',
  'pdf.issue.encrypted':
    '{name} ist mit einem Passwort geschützt oder verschlüsselt. Entferne zuerst den Schutz und versuche es dann noch einmal.',
  'pdf.issue.broken': '{name} konnte nicht gelesen werden: Die Datei ist beschädigt oder kein PDF.',
  'pdf.issue.empty': '{name} hat keine Seiten.',
  'pdf.issue.tooLarge':
    '{name} ist zu groß für die Bearbeitung in diesem Browser-Tab. Das Limit liegt bei {size} Dateien und {pages} Seiten auf einmal.',
  'pdf.issue.memory':
    'Dem Browser ist bei {name} der Speicher ausgegangen. Schließe andere Tabs oder nimm eine kleinere Datei.',
  'pdf.issue.failed':
    'Bei der Bearbeitung des PDFs ist etwas schiefgegangen. Es wurde nichts hochgeladen. Bitte versuche es noch einmal.',
  'pdf.split.reading': '{name} wird gelesen…',
  'pdf.split.opened': {
    one: '{name} geöffnet: {count} Seite.',
    other: '{name} geöffnet: {count} Seiten.',
  },
  'pdf.split.everyError': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'pdf.split.grid': 'Seiten von {name}',
  'pdf.split.selected': { one: '{count} Seite ausgewählt', other: '{count} Seiten ausgewählt' },
  'pdf.range.empty': 'Gib mindestens eine Seite oder einen Bereich ein.',
  'pdf.range.syntax': '„{text}“ ist keine Seite und kein Bereich.',
  'pdf.range.reversed': '„{text}“ läuft rückwärts: Schreibe die kleinere Seite zuerst.',
  'pdf.range.outside': 'Seite {page} gibt es nicht: Dieses PDF hat {total} Seiten.',
  'pdf.range.tooMany': 'Das ergäbe mehr als {max} Dateien.',
  'pdf.pages.keys':
    'Pfeiltasten wechseln zwischen den Seiten, die Leertaste wählt aus, Umschalt erweitert die Auswahl, Strg+A wählt alle. Mit Alt und einer Pfeiltaste wandert die Seite.',
  'pdf.pages.reorderHint':
    'Alt gedrückt halten und eine Pfeiltaste drücken, um diese Seite zu verschieben.',
  'pdf.pages.pageLabel': 'Position {position}: Seite {page}',
  'pdf.pages.pageLabelTurned':
    'Position {position}: Seite {page}, {degrees} Grad im Uhrzeigersinn gedreht',
  'pdf.pages.did.start': 'Geöffnet.',
  'pdf.pages.did.left': {
    one: '{count} Seite nach links gedreht.',
    other: '{count} Seiten nach links gedreht.',
  },
  'pdf.pages.did.right': {
    one: '{count} Seite nach rechts gedreht.',
    other: '{count} Seiten nach rechts gedreht.',
  },
  'pdf.pages.did.deleted': { one: '{count} Seite gelöscht.', other: '{count} Seiten gelöscht.' },
  'pdf.pages.did.earlier': {
    one: '{count} Seite eine Stelle nach vorn verschoben.',
    other: '{count} Seiten eine Stelle nach vorn verschoben.',
  },
  'pdf.pages.did.later': {
    one: '{count} Seite eine Stelle nach hinten verschoben.',
    other: '{count} Seiten eine Stelle nach hinten verschoben.',
  },
  'pdf.pages.did.toStart': {
    one: '{count} Seite an den Anfang verschoben.',
    other: '{count} Seiten an den Anfang verschoben.',
  },
  'pdf.pages.did.toEnd': {
    one: '{count} Seite ans Ende verschoben.',
    other: '{count} Seiten ans Ende verschoben.',
  },
  'pdf.pages.did.movedTo': {
    one: '{count} Seite an Position {position} verschoben.',
    other: '{count} Seiten an Position {position} verschoben.',
  },
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
