import { defineMessages, type ScopeKey } from '../scope.ts';
import { messages as pdf } from '../shared/pdf.ts';
import type { Message } from '../types.ts';

/** English texts of the background remover: the source of the keys. */
export const en = {
  'bg.drop': 'Drop an image here',
  'bg.dropButton': 'Choose an image',
  'bg.rejected': {
    one: '{count} file was skipped: this tool takes one image (JPEG, PNG, WebP, GIF or BMP) at a time.',
    other:
      '{count} files were skipped: this tool takes one image (JPEG, PNG, WebP, GIF or BMP) at a time.',
  },
  'bg.list': 'Picture',
  'bg.reading': 'Reading file…',
  'bg.meta': '{width} × {height} px · {size}',
  'bg.removeLabel': 'Remove {name}',
  'bg.remove': 'Remove',
  'bg.added': '{name} added.',
  'bg.removed': '{name} removed.',
  'bg.issue.unsupported':
    '{name} is not an image this tool can read (JPEG, PNG, WebP, GIF or BMP) or it is damaged.',
  'bg.issue.tooLarge': '{name} is larger than {size}.',
  'bg.issue.tooManyPixels':
    '{name} has too many pixels: at most {max} megapixels and {side} pixels on a side.',
  'bg.issue.memory':
    'The browser ran out of memory while working on {name}. Close other tabs or use a smaller picture.',
  'bg.issue.model':
    'The model could not be loaded. Check your connection and try again. Your picture was not uploaded.',
  'bg.issue.failed':
    'Your browser could not read or cut {name}. Try another picture. Nothing was uploaded.',
  'bg.crashed':
    'Something went wrong while cutting out the background. Nothing was uploaded. Please try again.',
  'bg.settings': 'Settings',
  'bg.edges': 'Edges',
  'bg.edges.soft': 'Soft (fine hair and fur, a gentle fade)',
  'bg.edges.sharp': 'Sharp (a clean cut, as for a sticker)',
  'bg.edges.hint': 'Soft keeps the model’s fade at the edge; sharp makes it a clear line.',
  'bg.limits':
    'Works best when one subject stands out from its background. Fine hair, fur and a background that looks like the subject give rough edges.',
  'bg.download.note':
    'The first cut downloads the model once, about {size}. Your browser keeps it, and later cuts need no download. Your picture is not uploaded.',
  'bg.download.cached': 'The model is already in this browser. Nothing is downloaded.',
  'bg.original': 'Original',
  'bg.original.alt': 'The original picture {name}',
  'bg.result': 'Result',
  'bg.result.alt': 'The picture {name} with the background removed, on a chequered backdrop',
  'bg.cut': 'Remove background',
  'bg.working': 'Cutting out the background…',
  'bg.phase.download': 'Downloading the model: {loaded} of {of}',
  'bg.phase.finding': 'Finding the subject…',
  'bg.phase.cutting': 'Cutting the background out…',
  'bg.phase.saving': 'Saving the PNG…',
  'bg.phase.done': 'Almost done…',
  'bg.done': 'Done: {name} is ready, {width} × {height} px, {size}.',
  'bg.cancelled': 'Cancelled.',
  'bg.outdated': 'The picture or the settings changed, so the result is out of date. Cut it again.',
  'bg.needOne': 'Add an image to begin.',
  'bg.download': 'Download {name}',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'bg.drop': 'Bild hier ablegen',
  'bg.dropButton': 'Bild auswählen',
  'bg.rejected': {
    one: '{count} Datei wurde übersprungen: Dieses Werkzeug nimmt immer nur ein Bild (JPEG, PNG, WebP, GIF oder BMP).',
    other:
      '{count} Dateien wurden übersprungen: Dieses Werkzeug nimmt immer nur ein Bild (JPEG, PNG, WebP, GIF oder BMP).',
  },
  'bg.list': 'Bild',
  'bg.reading': 'Datei wird gelesen …',
  'bg.meta': '{width} × {height} px · {size}',
  'bg.removeLabel': '{name} entfernen',
  'bg.remove': 'Entfernen',
  'bg.added': '{name} hinzugefügt.',
  'bg.removed': '{name} entfernt.',
  'bg.issue.unsupported':
    '{name} ist kein Bild, das dieses Werkzeug lesen kann (JPEG, PNG, WebP, GIF oder BMP), oder es ist beschädigt.',
  'bg.issue.tooLarge': '{name} ist größer als {size}.',
  'bg.issue.tooManyPixels':
    '{name} hat zu viele Pixel: höchstens {max} Megapixel und {side} Pixel pro Seite.',
  'bg.issue.memory':
    'Dem Browser ist beim Bearbeiten von {name} der Speicher ausgegangen. Schließe andere Tabs oder nimm ein kleineres Bild.',
  'bg.issue.model':
    'Das Modell konnte nicht geladen werden. Prüfe deine Verbindung und versuche es erneut. Dein Bild wurde nicht hochgeladen.',
  'bg.issue.failed':
    'Dein Browser konnte {name} nicht lesen oder freistellen. Probiere ein anderes Bild. Nichts wurde hochgeladen.',
  'bg.crashed':
    'Beim Entfernen des Hintergrunds ist etwas schiefgegangen. Nichts wurde hochgeladen. Bitte versuche es erneut.',
  'bg.settings': 'Einstellungen',
  'bg.edges': 'Kanten',
  'bg.edges.soft': 'Weich (feine Haare und Fell, ein sanfter Übergang)',
  'bg.edges.sharp': 'Scharf (ein sauberer Schnitt, wie bei einem Sticker)',
  'bg.edges.hint':
    'Weich behält den Übergang des Modells an der Kante, scharf macht daraus eine klare Linie.',
  'bg.limits':
    'Funktioniert am besten, wenn sich ein Motiv klar vom Hintergrund abhebt. Feine Haare, Fell und ein Hintergrund, der dem Motiv ähnelt, ergeben unsaubere Kanten.',
  'bg.download.note':
    'Der erste Schnitt lädt das Modell einmal herunter, etwa {size}. Dein Browser behält es, spätere Schnitte brauchen keinen Download. Dein Bild wird nicht hochgeladen.',
  'bg.download.cached': 'Das Modell ist schon in diesem Browser. Es wird nichts heruntergeladen.',
  'bg.original': 'Original',
  'bg.original.alt': 'Das Originalbild {name}',
  'bg.result': 'Ergebnis',
  'bg.result.alt': 'Das Bild {name} ohne Hintergrund, vor einem Schachbrettmuster',
  'bg.cut': 'Hintergrund entfernen',
  'bg.working': 'Hintergrund wird entfernt …',
  'bg.phase.download': 'Modell wird geladen: {loaded} von {of}',
  'bg.phase.finding': 'Motiv wird gesucht …',
  'bg.phase.cutting': 'Hintergrund wird ausgeschnitten …',
  'bg.phase.saving': 'PNG wird gespeichert …',
  'bg.phase.done': 'Gleich fertig …',
  'bg.done': 'Fertig: {name} ist bereit, {width} × {height} px, {size}.',
  'bg.cancelled': 'Abgebrochen.',
  'bg.outdated':
    'Das Bild oder die Einstellungen haben sich geändert, das Ergebnis ist also nicht mehr aktuell. Schneide es erneut aus.',
  'bg.needOne': 'Füge ein Bild hinzu, um zu beginnen.',
  'bg.download': '{name} herunterladen',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
