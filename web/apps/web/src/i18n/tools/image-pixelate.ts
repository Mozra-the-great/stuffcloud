import { defineMessages, type ScopeKey } from '../scope.ts';
import { messages as pdf } from '../shared/pdf.ts';
import type { Message } from '../types.ts';

/** English texts of the pixel-art tool: the source of the keys. */
export const en = {
  'pixel.drop': 'Drop an image here',
  'pixel.dropButton': 'Choose an image',
  'pixel.rejected': {
    one: '{count} file was skipped: this tool takes one image (JPEG, PNG, WebP, GIF or BMP) at a time.',
    other:
      '{count} files were skipped: this tool takes one image (JPEG, PNG, WebP, GIF or BMP) at a time.',
  },
  'pixel.reading': 'Reading file…',
  'pixel.meta': '{width} × {height} px · {size}',
  'pixel.removeLabel': 'Remove {name}',
  'pixel.remove': 'Remove',
  'pixel.added': '{name} added.',
  'pixel.removed': '{name} removed.',
  'pixel.issue.unsupported':
    '{name} is not an image this tool can read (JPEG, PNG, WebP, GIF or BMP) or it is damaged.',
  'pixel.issue.tooLarge': '{name} is larger than {size}.',
  'pixel.issue.tooManyPixels':
    '{name} has too many pixels: at most {max} megapixels and {side} pixels on a side.',
  'pixel.issue.outputTooLarge':
    'The PNG for {name} would have more than {max} megapixels or more than {side} pixels on a side. Choose a smaller size.',
  'pixel.issue.memory':
    'The browser ran out of memory while working on {name}. Close other tabs or use a smaller picture.',
  'pixel.issue.failed':
    'Your browser could not read or save {name}. Try another picture. Nothing was uploaded.',
  'pixel.crashed':
    'Something went wrong while making the pixel art. Nothing was uploaded. Please try again.',
  'pixel.settings': 'Settings',
  'pixel.columns': 'Cells across',
  'pixel.columns.hint':
    'How many blocks the picture is made of from left to right. Fewer cells look more blocky.',
  'pixel.colours': 'Colours',
  'pixel.colours.none': 'No limit',
  'pixel.colours.count': '{count} colours',
  'pixel.colours.hint':
    'The most colours the result may use. They are chosen from the picture itself.',
  'pixel.dither': 'Dithering',
  'pixel.dither.none': 'None',
  'pixel.dither.ordered': 'Ordered (a fixed pattern)',
  'pixel.dither.diffusion': 'Error diffusion (Floyd–Steinberg)',
  'pixel.dither.hint':
    'Mixes the colours of the palette in a pattern to suggest the ones that were dropped. It is the same every time.',
  'pixel.dither.needsLimit': 'Dithering only does something when the colours are limited.',
  'pixel.scale': 'Size of the PNG',
  'pixel.scale.1': 'Grid only (one pixel for each cell)',
  'pixel.scale.n': '{n} times (each cell is {n} pixels wide)',
  'pixel.scale.original': 'Same size as the original',
  'pixel.size': 'The PNG will be {width} × {height} px.',
  'pixel.size.tooBig':
    'This size is too large: at most {max} megapixels and {side} pixels on a side.',
  'pixel.preview': 'Preview',
  'pixel.preview.alt': {
    one: 'Pixel art of {name}: {columns} × {rows} cells, {count} colour',
    other: 'Pixel art of {name}: {columns} × {rows} cells, {count} colours',
  },
  'pixel.preview.status': {
    one: 'Preview updated: {columns} × {rows} cells, {count} colour.',
    other: 'Preview updated: {columns} × {rows} cells, {count} colours.',
  },
  'pixel.preview.drawing': 'Drawing the preview…',
  'pixel.preview.failed': 'The preview could not be drawn. The picture itself is fine.',
  'pixel.save': 'Make PNG',
  'pixel.working': 'Making the PNG…',
  'pixel.done': 'Done: {name} is ready, {width} × {height} px, {size}.',
  'pixel.cancelled': 'Cancelled.',
  'pixel.outdated':
    'The settings or the picture changed, so the PNG is out of date. Make it again.',
  'pixel.needOne': 'Add an image to begin.',
  'pixel.result': 'Result',
  'pixel.download': 'Download {name}',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pixel.drop': 'Bild hier ablegen',
  'pixel.dropButton': 'Bild auswählen',
  'pixel.rejected': {
    one: '{count} Datei wurde übersprungen: Dieses Werkzeug nimmt immer nur ein Bild (JPEG, PNG, WebP, GIF oder BMP).',
    other:
      '{count} Dateien wurden übersprungen: Dieses Werkzeug nimmt immer nur ein Bild (JPEG, PNG, WebP, GIF oder BMP).',
  },
  'pixel.reading': 'Datei wird gelesen …',
  'pixel.meta': '{width} × {height} px · {size}',
  'pixel.removeLabel': '{name} entfernen',
  'pixel.remove': 'Entfernen',
  'pixel.added': '{name} hinzugefügt.',
  'pixel.removed': '{name} entfernt.',
  'pixel.issue.unsupported':
    '{name} ist kein Bild, das dieses Werkzeug lesen kann (JPEG, PNG, WebP, GIF oder BMP), oder es ist beschädigt.',
  'pixel.issue.tooLarge': '{name} ist größer als {size}.',
  'pixel.issue.tooManyPixels':
    '{name} hat zu viele Pixel: höchstens {max} Megapixel und {side} Pixel pro Seite.',
  'pixel.issue.outputTooLarge':
    'Das PNG für {name} hätte mehr als {max} Megapixel oder mehr als {side} Pixel pro Seite. Wähle eine kleinere Größe.',
  'pixel.issue.memory':
    'Dem Browser ist beim Bearbeiten von {name} der Speicher ausgegangen. Schließe andere Tabs oder nimm ein kleineres Bild.',
  'pixel.issue.failed':
    'Dein Browser konnte {name} nicht lesen oder speichern. Probiere ein anderes Bild. Nichts wurde hochgeladen.',
  'pixel.crashed':
    'Beim Erzeugen der Pixelgrafik ist etwas schiefgegangen. Nichts wurde hochgeladen. Bitte versuche es erneut.',
  'pixel.settings': 'Einstellungen',
  'pixel.columns': 'Zellen in der Breite',
  'pixel.columns.hint':
    'Aus wie vielen Blöcken das Bild von links nach rechts besteht. Weniger Zellen sehen gröber aus.',
  'pixel.colours': 'Farben',
  'pixel.colours.none': 'Keine Grenze',
  'pixel.colours.count': '{count} Farben',
  'pixel.colours.hint':
    'Die meisten Farben, die das Ergebnis verwenden darf. Sie werden aus dem Bild selbst gewählt.',
  'pixel.dither': 'Dithering',
  'pixel.dither.none': 'Aus',
  'pixel.dither.ordered': 'Geordnet (festes Muster)',
  'pixel.dither.diffusion': 'Fehlerverteilung (Floyd–Steinberg)',
  'pixel.dither.hint':
    'Mischt die Farben der Palette in einem Muster, um die weggelassenen anzudeuten. Es ist jedes Mal gleich.',
  'pixel.dither.needsLimit': 'Dithering bewirkt nur etwas, wenn die Farben begrenzt sind.',
  'pixel.scale': 'Größe des PNG',
  'pixel.scale.1': 'Nur das Raster (ein Pixel pro Zelle)',
  'pixel.scale.n': '{n}-fach (jede Zelle ist {n} Pixel breit)',
  'pixel.scale.original': 'Gleiche Größe wie das Original',
  'pixel.size': 'Das PNG wird {width} × {height} px groß.',
  'pixel.size.tooBig':
    'Diese Größe ist zu groß: höchstens {max} Megapixel und {side} Pixel pro Seite.',
  'pixel.preview': 'Vorschau',
  'pixel.preview.alt': {
    one: 'Pixelgrafik von {name}: {columns} × {rows} Zellen, {count} Farbe',
    other: 'Pixelgrafik von {name}: {columns} × {rows} Zellen, {count} Farben',
  },
  'pixel.preview.status': {
    one: 'Vorschau aktualisiert: {columns} × {rows} Zellen, {count} Farbe.',
    other: 'Vorschau aktualisiert: {columns} × {rows} Zellen, {count} Farben.',
  },
  'pixel.preview.drawing': 'Vorschau wird gezeichnet …',
  'pixel.preview.failed':
    'Die Vorschau konnte nicht gezeichnet werden. Mit dem Bild selbst ist alles in Ordnung.',
  'pixel.save': 'PNG erstellen',
  'pixel.working': 'PNG wird erstellt …',
  'pixel.done': 'Fertig: {name} ist bereit, {width} × {height} px, {size}.',
  'pixel.cancelled': 'Abgebrochen.',
  'pixel.outdated':
    'Die Einstellungen oder das Bild haben sich geändert, das PNG ist also nicht mehr aktuell. Erstelle es erneut.',
  'pixel.needOne': 'Füge ein Bild hinzu, um zu beginnen.',
  'pixel.result': 'Ergebnis',
  'pixel.download': '{name} herunterladen',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
