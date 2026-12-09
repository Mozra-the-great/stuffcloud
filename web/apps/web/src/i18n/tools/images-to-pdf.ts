import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as pdf } from '../shared/pdf.ts';

/** English texts of the images-to-pdf tool: the source of the keys. */
export const en = {
  'img2pdf.drop': 'Drop images here',
  'img2pdf.dropButton': 'Choose images',
  'img2pdf.notImage': {
    one: '{count} file was skipped because it is not a supported image (JPEG, PNG, WebP, GIF or BMP).',
    other:
      '{count} files were skipped because they are not supported images (JPEG, PNG, WebP, GIF or BMP).',
  },
  'img2pdf.list': 'Images, one per page, in this order',
  'img2pdf.reading': 'Reading file…',
  'img2pdf.meta': '{width} × {height} px · {size}',
  'img2pdf.upLabel': 'Move {name} up',
  'img2pdf.downLabel': 'Move {name} down',
  'img2pdf.removeLabel': 'Remove {name}',
  'img2pdf.added': { one: '{count} image added.', other: '{count} images added.' },
  'img2pdf.moved': '{name} is now number {position} of {total}.',
  'img2pdf.removed': '{name} removed.',
  'img2pdf.cleared': 'All images removed.',
  'img2pdf.outdated':
    'The choices or the images changed, so the PDF is not up to date. Make it again.',
  'img2pdf.refused':
    'Some files were not added: one PDF takes at most {max} images and {size} of files together.',
  'img2pdf.issue.unsupported':
    '{name} is not an image this tool can read (JPEG, PNG, WebP, GIF or BMP) or it is damaged.',
  'img2pdf.issue.tooManyPixels':
    '{name} has too many pixels: at most {max} megapixels, or {jpeg} for a JPEG.',
  'img2pdf.issue.tooLarge': 'The images are too large together: the limit is {size} for one PDF.',
  'img2pdf.issue.memory':
    'The browser ran out of memory while working on {name}. Close other tabs or use fewer or smaller images.',
  'img2pdf.issue.failed':
    'Your browser could not read {name}. Try saving it as a JPEG or PNG first. Nothing was uploaded.',
  'img2pdf.issue.theImages': 'the images',
  'img2pdf.size': 'Page size',
  'img2pdf.size.fit': 'Same size as the image',
  'img2pdf.size.a4': 'A4',
  'img2pdf.size.letter': 'Letter',
  'img2pdf.orientation': 'Orientation',
  'img2pdf.orientation.auto': 'Automatic (by image)',
  'img2pdf.orientation.portrait': 'Portrait',
  'img2pdf.orientation.landscape': 'Landscape',
  'img2pdf.margin': 'Margin (mm)',
  'img2pdf.marginHint':
    'A whole number from 0 to {max}. With “Same size as the image” it is added around the image.',
  'img2pdf.marginError': 'Enter a whole number from 0 to {max}.',
  'img2pdf.dpi': 'Resolution of a fitted page',
  'img2pdf.dpi.option': '{dpi} dpi',
  'img2pdf.dpiHint':
    'Decides how large the page becomes: the higher the resolution, the smaller the page. 150 dpi suits most photos.',
  'img2pdf.start': 'Make PDF',
  'img2pdf.clear': 'Remove all',
  'img2pdf.needOne': 'Add at least one image to make a PDF.',
  'img2pdf.working': 'Making the PDF…',
  'img2pdf.done': {
    one: 'PDF made: {count} page, {size}.',
    other: 'PDF made: {count} pages, {size}.',
  },
  'img2pdf.cancelled': 'Cancelled.',
  'img2pdf.download': 'Download {name}',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'img2pdf.drop': 'Bilder hier ablegen',
  'img2pdf.dropButton': 'Bilder wählen',
  'img2pdf.notImage': {
    one: '{count} Datei wurde übersprungen, weil sie kein unterstütztes Bild ist (JPEG, PNG, WebP, GIF oder BMP).',
    other:
      '{count} Dateien wurden übersprungen, weil sie keine unterstützten Bilder sind (JPEG, PNG, WebP, GIF oder BMP).',
  },
  'img2pdf.list': 'Bilder, eins pro Seite, in dieser Reihenfolge',
  'img2pdf.reading': 'Datei wird gelesen…',
  'img2pdf.meta': '{width} × {height} px · {size}',
  'img2pdf.upLabel': '{name} nach oben',
  'img2pdf.downLabel': '{name} nach unten',
  'img2pdf.removeLabel': '{name} entfernen',
  'img2pdf.added': { one: '{count} Bild hinzugefügt.', other: '{count} Bilder hinzugefügt.' },
  'img2pdf.moved': '{name} steht jetzt an Stelle {position} von {total}.',
  'img2pdf.removed': '{name} entfernt.',
  'img2pdf.cleared': 'Alle Bilder entfernt.',
  'img2pdf.outdated':
    'Die Einstellungen oder die Bilder haben sich geändert, das PDF ist nicht mehr aktuell. Erstelle es noch einmal.',
  'img2pdf.refused':
    'Einige Dateien wurden nicht hinzugefügt: Ein PDF kann höchstens {max} Bilder und insgesamt {size} aufnehmen.',
  'img2pdf.issue.unsupported':
    '{name} ist kein Bild, das dieses Werkzeug lesen kann (JPEG, PNG, WebP, GIF oder BMP), oder die Datei ist beschädigt.',
  'img2pdf.issue.tooManyPixels':
    '{name} hat zu viele Pixel: höchstens {max} Megapixel, bei einem JPEG {jpeg}.',
  'img2pdf.issue.tooLarge':
    'Die Bilder sind zusammen zu groß: Das Limit für ein PDF liegt bei {size}.',
  'img2pdf.issue.memory':
    'Dem Browser ist bei {name} der Speicher ausgegangen. Schließe andere Tabs oder nimm weniger oder kleinere Bilder.',
  'img2pdf.issue.failed':
    'Dein Browser konnte {name} nicht lesen. Speichere es zuerst als JPEG oder PNG. Es wurde nichts hochgeladen.',
  'img2pdf.issue.theImages': 'die Bilder',
  'img2pdf.size': 'Seitengröße',
  'img2pdf.size.fit': 'So groß wie das Bild',
  'img2pdf.size.a4': 'A4',
  'img2pdf.size.letter': 'Letter',
  'img2pdf.orientation': 'Ausrichtung',
  'img2pdf.orientation.auto': 'Automatisch (nach Bild)',
  'img2pdf.orientation.portrait': 'Hochformat',
  'img2pdf.orientation.landscape': 'Querformat',
  'img2pdf.margin': 'Rand (mm)',
  'img2pdf.marginHint':
    'Eine ganze Zahl von 0 bis {max}. Bei „So groß wie das Bild“ kommt der Rand um das Bild hinzu.',
  'img2pdf.marginError': 'Gib eine ganze Zahl von 0 bis {max} ein.',
  'img2pdf.dpi': 'Auflösung einer angepassten Seite',
  'img2pdf.dpi.option': '{dpi} dpi',
  'img2pdf.dpiHint':
    'Legt fest, wie groß die Seite wird: je höher die Auflösung, desto kleiner die Seite. 150 dpi passt für die meisten Fotos.',
  'img2pdf.start': 'PDF erstellen',
  'img2pdf.clear': 'Alle entfernen',
  'img2pdf.needOne': 'Füge mindestens ein Bild hinzu, um ein PDF zu erstellen.',
  'img2pdf.working': 'PDF wird erstellt…',
  'img2pdf.done': {
    one: 'PDF erstellt: {count} Seite, {size}.',
    other: 'PDF erstellt: {count} Seiten, {size}.',
  },
  'img2pdf.cancelled': 'Abgebrochen.',
  'img2pdf.download': '{name} herunterladen',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
