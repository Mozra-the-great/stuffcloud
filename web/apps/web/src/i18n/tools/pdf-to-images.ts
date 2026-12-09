import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as pdf } from '../shared/pdf.ts';

/** English texts of the pdf-to-images tool: the source of the keys. */
export const en = {
  'pdf2img.reading': 'Reading {name}…',
  'pdf2img.opened': { one: '{name} opened: {count} page.', other: '{name} opened: {count} pages.' },
  'pdf2img.format': 'Image format',
  'pdf2img.format.png': 'PNG (lossless)',
  'pdf2img.format.jpeg': 'JPG',
  'pdf2img.format.webp': 'WebP',
  'pdf2img.quality': 'Quality',
  'pdf2img.qualityHint': 'From 1 to 100. Higher is sharper and larger.',
  'pdf2img.qualityError': 'Enter a whole number from 1 to 100.',
  'pdf2img.dpi': 'Resolution',
  'pdf2img.dpi.option': '{dpi} dpi',
  'pdf2img.dpiHint':
    'Pixels per inch: 150 reads well on screen, 300 suits printing. An A4 page at 150 dpi is 1240 × 1754 pixels.',
  'pdf2img.pages': 'Pages',
  'pdf2img.pages.all': 'All pages',
  'pdf2img.pages.range': 'Page range',
  'pdf2img.rangesLabel': 'Page ranges',
  'pdf2img.rangesHint': 'For example 1-3, 5, 8-. Every page you name becomes one image.',
  'pdf2img.tooMany':
    'That is {count} pages; at most {max} can be converted at once. Choose “Page range” to convert a part.',
  'pdf2img.preview': { one: 'This makes {count} image.', other: 'This makes {count} images.' },
  'pdf2img.start': 'Convert',
  'pdf2img.working': 'Converting…',
  'pdf2img.cancelled': 'Conversion cancelled.',
  'pdf2img.done': {
    one: 'Created {count} image, {size}.',
    other: 'Created {count} images, {size}.',
  },
  'pdf2img.noZip': 'The images are too large together for one ZIP file. Download them one by one.',
  'pdf2img.results': 'Images',
  'pdf2img.zip': 'Download all as ZIP ({size})',
  'pdf2img.downloadFile': 'Download {name}',
  'pdf2img.meta': '{width} × {height} px · {size}',
  'pdf2img.issue.pageTooLarge':
    'Page {page} would be too large at {dpi} dpi. At most {max} dpi works for it: choose a lower resolution or leave the page out.',
  'pdf2img.issue.format': 'This browser cannot save {format} images. Choose PNG or JPG.',
  'pdf2img.issue.outputTooLarge':
    'The images would be larger than {size} together. Choose fewer pages or a lower resolution.',
  'pdf2img.issue.page': 'Page {page} of {name} could not be drawn.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pdf2img.reading': '{name} wird gelesen…',
  'pdf2img.opened': {
    one: '{name} geöffnet: {count} Seite.',
    other: '{name} geöffnet: {count} Seiten.',
  },
  'pdf2img.format': 'Bildformat',
  'pdf2img.format.png': 'PNG (verlustfrei)',
  'pdf2img.format.jpeg': 'JPG',
  'pdf2img.format.webp': 'WebP',
  'pdf2img.quality': 'Qualität',
  'pdf2img.qualityHint': 'Von 1 bis 100. Höher ist schärfer und größer.',
  'pdf2img.qualityError': 'Gib eine ganze Zahl von 1 bis 100 ein.',
  'pdf2img.dpi': 'Auflösung',
  'pdf2img.dpi.option': '{dpi} dpi',
  'pdf2img.dpiHint':
    'Pixel pro Zoll: 150 liest sich gut am Bildschirm, 300 passt zum Drucken. Eine A4-Seite hat bei 150 dpi 1240 × 1754 Pixel.',
  'pdf2img.pages': 'Seiten',
  'pdf2img.pages.all': 'Alle Seiten',
  'pdf2img.pages.range': 'Seitenbereich',
  'pdf2img.rangesLabel': 'Seitenbereiche',
  'pdf2img.rangesHint': 'Zum Beispiel 1-3, 5, 8-. Jede genannte Seite wird ein Bild.',
  'pdf2img.tooMany':
    'Das sind {count} Seiten; auf einmal lassen sich höchstens {max} umwandeln. Wähle „Seitenbereich“, um einen Teil umzuwandeln.',
  'pdf2img.preview': { one: 'Das ergibt {count} Bild.', other: 'Das ergibt {count} Bilder.' },
  'pdf2img.start': 'In Bilder umwandeln',
  'pdf2img.working': 'Wird umgewandelt…',
  'pdf2img.cancelled': 'Umwandeln abgebrochen.',
  'pdf2img.done': {
    one: '{count} Bild erstellt, {size}.',
    other: '{count} Bilder erstellt, {size}.',
  },
  'pdf2img.noZip':
    'Die Bilder sind zusammen zu groß für eine ZIP-Datei. Lade sie einzeln herunter.',
  'pdf2img.results': 'Bilder',
  'pdf2img.zip': 'Alle als ZIP herunterladen ({size})',
  'pdf2img.downloadFile': '{name} herunterladen',
  'pdf2img.meta': '{width} × {height} px · {size}',
  'pdf2img.issue.pageTooLarge':
    'Seite {page} wäre bei {dpi} dpi zu groß. Für sie geht höchstens {max} dpi: Wähle eine niedrigere Auflösung oder lass die Seite weg.',
  'pdf2img.issue.format':
    'Dieser Browser kann keine {format}-Bilder speichern. Wähle PNG oder JPG.',
  'pdf2img.issue.outputTooLarge':
    'Die Bilder wären zusammen größer als {size}. Wähle weniger Seiten oder eine niedrigere Auflösung.',
  'pdf2img.issue.page': 'Seite {page} von {name} konnte nicht gezeichnet werden.',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
