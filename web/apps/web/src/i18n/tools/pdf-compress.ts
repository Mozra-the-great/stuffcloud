import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as pdf } from '../shared/pdf.ts';

/**
 * English texts of what the tool shows inside its own page (its name, description and keywords
 * stay in the shell catalogues, which the list and the search read). This file loads with the
 * tool, never with the shell: only the files of src/tools/pdf-compress/ import it. Keys are
 * `pdfcomp.<name>`; a text with a number reads `{count}` and has plural forms.
 */
export const en = {
  'pdfcomp.reading': 'Reading {name}…',
  'pdfcomp.opened': {
    one: '{name} opened: {count} page.',
    other: '{name} opened: {count} pages.',
  },
  'pdfcomp.survey.some': {
    one: '{count} picture can be made smaller. Together it takes {size} of the file.',
    other: '{count} pictures can be made smaller. Together they take {size} of the file.',
  },
  'pdfcomp.survey.none':
    'This file has no pictures that this tool can make smaller. It can only pack the file more tightly, which usually saves little.',
  'pdfcomp.signed':
    'This file is digitally signed. A compressed copy no longer carries a valid signature.',
  'pdfcomp.preset': 'How strongly should it be compressed?',
  'pdfcomp.preset.low': 'Low compression',
  'pdfcomp.preset.low.hint':
    'Best quality. Pictures keep up to {dpi} dpi and are saved with JPEG quality {quality}.',
  'pdfcomp.preset.medium': 'Medium compression',
  'pdfcomp.preset.medium.hint':
    'Pictures are reduced to {dpi} dpi and saved with JPEG quality {quality}. Good for screens and e-mail.',
  'pdfcomp.preset.high': 'High compression',
  'pdfcomp.preset.high.hint':
    'The smallest file. Pictures are reduced to {dpi} dpi and saved with JPEG quality {quality}; fine detail in pictures is lost.',
  'pdfcomp.how':
    'Pictures are saved again as JPEG at the resolution they are shown at (pictures in CMYK keep their inks and are only reduced); text, fonts, links and bookmarks are not touched. The file never leaves this browser.',
  'pdfcomp.start': 'Compress',
  'pdfcomp.working': 'Compressing…',
  'pdfcomp.cancelled': 'Cancelled.',
  'pdfcomp.done': 'Compressed: {name}, {before} to {after} ({percent} % smaller).',
  'pdfcomp.noGain':
    '{name} is already about as small as this setting can make it: the compressed copy would be {after}, the original is {before}. Try a stronger setting.',
  'pdfcomp.result': 'Result',
  'pdfcomp.downloadFile': 'Download {name}',
  'pdfcomp.report': 'What was done',
  'pdfcomp.report.recompressed': {
    one: '{count} picture was made smaller: {before} to {after}.',
    other: '{count} pictures were made smaller: {before} to {after}.',
  },
  'pdfcomp.report.kept': {
    one: '{count} picture was kept as it was: the new version was not clearly smaller or not good enough.',
    other:
      '{count} pictures were kept as they were: the new versions were not clearly smaller or not good enough.',
  },
  'pdfcomp.report.untouched': {
    one: '{count} picture was left alone: it is in a format or has a colour profile this tool does not change, or could not be read.',
    other:
      '{count} pictures were left alone: they are in formats or have colour profiles this tool does not change, or could not be read.',
  },
  'pdfcomp.report.none': 'The file has no pictures. Its objects were packed more tightly.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pdfcomp.reading': '{name} wird gelesen…',
  'pdfcomp.opened': {
    one: '{name} geöffnet: {count} Seite.',
    other: '{name} geöffnet: {count} Seiten.',
  },
  'pdfcomp.survey.some': {
    one: '{count} Bild lässt sich verkleinern. Es belegt {size} der Datei.',
    other: '{count} Bilder lassen sich verkleinern. Zusammen belegen sie {size} der Datei.',
  },
  'pdfcomp.survey.none':
    'Diese Datei hat keine Bilder, die sich mit diesem Werkzeug verkleinern lassen. Es kann die Datei nur dichter packen, das bringt meist wenig.',
  'pdfcomp.signed':
    'Diese Datei ist digital signiert. Eine komprimierte Kopie trägt keine gültige Signatur mehr.',
  'pdfcomp.preset': 'Wie stark soll komprimiert werden?',
  'pdfcomp.preset.low': 'Schwache Kompression',
  'pdfcomp.preset.low.hint':
    'Beste Qualität. Bilder behalten bis zu {dpi} dpi und werden mit JPEG-Qualität {quality} gespeichert.',
  'pdfcomp.preset.medium': 'Mittlere Kompression',
  'pdfcomp.preset.medium.hint':
    'Bilder werden auf {dpi} dpi verkleinert und mit JPEG-Qualität {quality} gespeichert. Gut für Bildschirm und E-Mail.',
  'pdfcomp.preset.high': 'Starke Kompression',
  'pdfcomp.preset.high.hint':
    'Die kleinste Datei. Bilder werden auf {dpi} dpi verkleinert und mit JPEG-Qualität {quality} gespeichert; feine Details in Bildern gehen verloren.',
  'pdfcomp.how':
    'Bilder werden in der Auflösung, in der sie angezeigt werden, neu als JPEG gespeichert (Bilder in CMYK behalten ihre Druckfarben und werden nur verkleinert); Text, Schriften, Links und Lesezeichen bleiben unberührt. Die Datei verlässt diesen Browser nie.',
  'pdfcomp.start': 'Komprimieren',
  'pdfcomp.working': 'Wird komprimiert…',
  'pdfcomp.cancelled': 'Abgebrochen.',
  'pdfcomp.done': 'Komprimiert: {name}, {before} auf {after} ({percent} % kleiner).',
  'pdfcomp.noGain':
    '{name} ist schon fast so klein, wie es diese Einstellung schafft: Die komprimierte Kopie wäre {after} groß, das Original ist {before}. Probiere eine stärkere Einstellung.',
  'pdfcomp.result': 'Ergebnis',
  'pdfcomp.downloadFile': '{name} herunterladen',
  'pdfcomp.report': 'Was gemacht wurde',
  'pdfcomp.report.recompressed': {
    one: '{count} Bild wurde verkleinert: {before} auf {after}.',
    other: '{count} Bilder wurden verkleinert: {before} auf {after}.',
  },
  'pdfcomp.report.kept': {
    one: '{count} Bild blieb, wie es war: Die neue Fassung war nicht deutlich kleiner oder nicht gut genug.',
    other:
      '{count} Bilder blieben, wie sie waren: Die neuen Fassungen waren nicht deutlich kleiner oder nicht gut genug.',
  },
  'pdfcomp.report.untouched': {
    one: '{count} Bild blieb unangetastet: Es hat ein Format oder ein Farbprofil, das dieses Werkzeug nicht ändert, oder war nicht lesbar.',
    other:
      '{count} Bilder blieben unangetastet: Sie haben Formate oder Farbprofile, die dieses Werkzeug nicht ändert, oder waren nicht lesbar.',
  },
  'pdfcomp.report.none': 'Die Datei hat keine Bilder. Ihre Objekte wurden dichter gepackt.',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
