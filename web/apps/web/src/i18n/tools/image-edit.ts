import { defineMessages, type ScopeKey } from '../scope.ts';
import { messages as pdf } from '../shared/pdf.ts';
import type { Message } from '../types.ts';

/** English texts of the image editor: the source of the keys. */
export const en = {
  'imgedit.drop': 'Drop images here',
  'imgedit.dropButton': 'Choose images',
  'imgedit.notImage': {
    one: '{count} file was skipped because it is not a supported image (JPEG, PNG, WebP, GIF or BMP).',
    other:
      '{count} files were skipped because they are not supported images (JPEG, PNG, WebP, GIF or BMP).',
  },
  'imgedit.list': 'Images',
  'imgedit.reading': 'Reading file…',
  'imgedit.meta': '{width} × {height} px · {size}',
  'imgedit.removeLabel': 'Remove {name}',
  'imgedit.remove': 'Remove',
  'imgedit.added': { one: '{count} image added.', other: '{count} images added.' },
  'imgedit.removed': '{name} removed.',
  'imgedit.cleared': 'All images removed.',
  'imgedit.refused':
    'Some files were not added: one job takes at most {max} images, {fileSize} for each and {size} together.',
  'imgedit.issue.unsupported':
    '{name} is not an image this tool can read (JPEG, PNG, WebP, GIF or BMP) or it is damaged.',
  'imgedit.issue.tooLarge': '{name} is larger than {size}.',
  'imgedit.issue.tooManyPixels':
    '{name} has too many pixels: at most {max} megapixels and {side} pixels on a side.',
  'imgedit.issue.outputTooLarge':
    'The result for {name} would have more than {max} megapixels or more than {side} pixels on a side. Choose a smaller size.',
  'imgedit.issue.memory':
    'The browser ran out of memory while working on {name}. Close other tabs or use smaller pictures.',
  'imgedit.issue.format':
    'This browser cannot save {name} in the chosen format. Choose PNG or JPG instead.',
  'imgedit.issue.failed':
    'Your browser could not read or save {name}. Try another format. Nothing was uploaded.',
  'imgedit.crashed':
    'Something went wrong while editing the images. Nothing was uploaded. Please try again.',
  'imgedit.issue.resultsTooLarge':
    'The results are too large together: the limit is {size}. Edit fewer pictures at a time or choose a smaller size.',
  'imgedit.preview': 'Preview',
  'imgedit.save': 'Output',
  'imgedit.preview.alt': 'Preview of {name}, {width} × {height} px',
  'imgedit.preview.drawing': 'Drawing the preview…',
  'imgedit.preview.failed': 'The preview could not be drawn. The picture itself is fine.',
  'imgedit.preview.batch': 'The preview shows {name}. The settings apply to all {count} images.',
  'imgedit.turn': 'Turn and flip',
  'imgedit.turnLeft': 'Rotate left',
  'imgedit.turnRight': 'Rotate right',
  'imgedit.flipH': 'Flip left to right',
  'imgedit.flipV': 'Flip top to bottom',
  'imgedit.turnReset': 'Undo turning and flipping',
  'imgedit.turned.left': 'Rotated left.',
  'imgedit.turned.right': 'Rotated right.',
  'imgedit.flipped.h': 'Flipped left to right.',
  'imgedit.flipped.v': 'Flipped top to bottom.',
  'imgedit.turned.reset': 'Turning and flipping undone.',
  'imgedit.state.original': 'Now in its original position.',
  'imgedit.state.turned': 'Now turned {angle}° clockwise.',
  'imgedit.state.mirrored': 'Now mirrored.',
  'imgedit.state.mirroredTurned': 'Now mirrored and turned {angle}° clockwise.',
  'imgedit.number.less': 'Decrease',
  'imgedit.number.more': 'Increase',
  'imgedit.number.invalid': 'Enter a number.',
  'imgedit.number.min': 'Enter a number of at least {min}.',
  'imgedit.number.max': 'Enter a number of at most {max}.',
  'imgedit.crop': 'Crop',
  'imgedit.crop.preset': 'Crop to',
  'imgedit.crop.free': 'Free',
  'imgedit.crop.original': 'Original (no crop)',
  'imgedit.crop.r1x1': '1:1 (square)',
  'imgedit.crop.r4x3': '4:3',
  'imgedit.crop.r3x2': '3:2',
  'imgedit.crop.r16x9': '16:9',
  'imgedit.crop.hint': 'Drag the frame on the preview or type the numbers below.',
  'imgedit.crop.touch': 'Move the frame by touch',
  'imgedit.crop.touchHint':
    'Off: a swipe over the preview scrolls the page, and you set the frame with the numbers below. On: a swipe moves the frame instead of scrolling.',
  'imgedit.crop.batchHint':
    'With several images the crop is centred on each of them, so a free crop is for one image.',
  'imgedit.crop.area': 'Crop area in pixels',
  'imgedit.crop.x': 'Left',
  'imgedit.crop.y': 'Top',
  'imgedit.crop.width': 'Width',
  'imgedit.crop.height': 'Height',
  'imgedit.crop.none': 'No crop: the whole picture is kept.',
  'imgedit.crop.status': 'Crop area: {width} × {height} px, {x} from the left, {y} from the top.',
  'imgedit.resize': 'Size',
  'imgedit.resize.mode': 'Resize',
  'imgedit.resize.sides': 'Size in pixels',
  'imgedit.resize.none': 'Keep the size',
  'imgedit.resize.pixels': 'Set in pixels',
  'imgedit.resize.percent': 'Set in percent',
  'imgedit.resize.width': 'Width (px)',
  'imgedit.resize.height': 'Height (px)',
  'imgedit.resize.lock': 'Keep the proportions',
  'imgedit.resize.lockHint':
    'On: the picture is scaled to fit the sides you enter, and a side you leave empty follows. Off: a side you leave empty stays as it is.',
  'imgedit.resize.percentLabel': 'Percent',
  'imgedit.resize.percentHint': 'From 1 to {max}. 50 halves the size, 200 doubles it.',
  'imgedit.resize.needSide': 'Enter a width or a height.',
  'imgedit.resize.result': 'Result: {width} × {height} px',
  'imgedit.resize.resultFor': 'Result for {name}: {width} × {height} px',
  'imgedit.resize.tooBig':
    'The result would be too large: at most {max} megapixels and {side} pixels on a side.',
  'imgedit.format': 'Save as',
  'imgedit.format.same': 'Same as the image (GIF and BMP become PNG)',
  'imgedit.format.png': 'PNG (lossless)',
  'imgedit.format.jpeg': 'JPG',
  'imgedit.format.webp': 'WebP',
  'imgedit.quality': 'Quality',
  'imgedit.qualityHint': 'From 1 to 100. Higher is sharper and larger.',
  'imgedit.jpegNote': 'A JPG cannot be transparent: transparent parts become white.',
  'imgedit.start': 'Apply changes',
  'imgedit.clear': 'Remove all',
  'imgedit.needOne': 'Add at least one image to start.',
  'imgedit.working': 'Editing…',
  'imgedit.done': {
    one: 'Done: {count} image edited, {size}.',
    other: 'Done: {count} images edited, {size}.',
  },
  'imgedit.cancelled': 'Cancelled.',
  'imgedit.outdated':
    'The settings or the images changed, so the results are not up to date. Apply the changes again.',
  'imgedit.results': 'Results',
  'imgedit.zip': 'Download all as ZIP ({size})',
  'imgedit.download': 'Download {name}',
  'imgedit.noZip':
    'The pictures are too large together for one ZIP file. Download them one by one.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'imgedit.drop': 'Bilder hier ablegen',
  'imgedit.dropButton': 'Bilder auswählen',
  'imgedit.notImage': {
    one: '{count} Datei wurde übersprungen, weil sie kein unterstütztes Bild ist (JPEG, PNG, WebP, GIF oder BMP).',
    other:
      '{count} Dateien wurden übersprungen, weil sie keine unterstützten Bilder sind (JPEG, PNG, WebP, GIF oder BMP).',
  },
  'imgedit.list': 'Bilder',
  'imgedit.reading': 'Datei wird gelesen …',
  'imgedit.meta': '{width} × {height} px · {size}',
  'imgedit.removeLabel': '{name} entfernen',
  'imgedit.remove': 'Entfernen',
  'imgedit.added': { one: '{count} Bild hinzugefügt.', other: '{count} Bilder hinzugefügt.' },
  'imgedit.removed': '{name} entfernt.',
  'imgedit.cleared': 'Alle Bilder entfernt.',
  'imgedit.refused':
    'Einige Dateien wurden nicht hinzugefügt: Ein Auftrag nimmt höchstens {max} Bilder, {fileSize} je Datei und {size} insgesamt.',
  'imgedit.issue.unsupported':
    '{name} ist kein Bild, das dieses Werkzeug lesen kann (JPEG, PNG, WebP, GIF oder BMP), oder die Datei ist beschädigt.',
  'imgedit.issue.tooLarge': '{name} ist größer als {size}.',
  'imgedit.issue.tooManyPixels':
    '{name} hat zu viele Pixel: höchstens {max} Megapixel und {side} Pixel an einer Seite.',
  'imgedit.issue.outputTooLarge':
    'Das Ergebnis für {name} hätte mehr als {max} Megapixel oder mehr als {side} Pixel an einer Seite. Wähle eine kleinere Größe.',
  'imgedit.issue.memory':
    'Dem Browser ging bei {name} der Speicher aus. Schließe andere Tabs oder nimm kleinere Bilder.',
  'imgedit.issue.format':
    'Dieser Browser kann {name} nicht im gewählten Format speichern. Wähle stattdessen PNG oder JPG.',
  'imgedit.issue.failed':
    'Dein Browser konnte {name} nicht lesen oder speichern. Versuche ein anderes Format. Es wurde nichts hochgeladen.',
  'imgedit.crashed':
    'Bei der Bearbeitung der Bilder ist etwas schiefgegangen. Es wurde nichts hochgeladen. Bitte versuche es noch einmal.',
  'imgedit.issue.resultsTooLarge':
    'Die Ergebnisse sind zusammen zu groß: Das Limit ist {size}. Bearbeite weniger Bilder auf einmal oder wähle eine kleinere Größe.',
  'imgedit.preview': 'Vorschau',
  'imgedit.save': 'Ausgabe',
  'imgedit.preview.alt': 'Vorschau von {name}, {width} × {height} px',
  'imgedit.preview.drawing': 'Vorschau wird gezeichnet …',
  'imgedit.preview.failed':
    'Die Vorschau konnte nicht gezeichnet werden. Das Bild selbst ist in Ordnung.',
  'imgedit.preview.batch':
    'Die Vorschau zeigt {name}. Die Einstellungen gelten für alle {count} Bilder.',
  'imgedit.turn': 'Drehen und spiegeln',
  'imgedit.turnLeft': 'Nach links drehen',
  'imgedit.turnRight': 'Nach rechts drehen',
  'imgedit.flipH': 'Links-rechts spiegeln',
  'imgedit.flipV': 'Oben-unten spiegeln',
  'imgedit.turnReset': 'Drehen und Spiegeln zurücksetzen',
  'imgedit.turned.left': 'Nach links gedreht.',
  'imgedit.turned.right': 'Nach rechts gedreht.',
  'imgedit.flipped.h': 'Links-rechts gespiegelt.',
  'imgedit.flipped.v': 'Oben-unten gespiegelt.',
  'imgedit.turned.reset': 'Drehen und Spiegeln zurückgesetzt.',
  'imgedit.state.original': 'Jetzt in der ursprünglichen Lage.',
  'imgedit.state.turned': 'Jetzt um {angle}° im Uhrzeigersinn gedreht.',
  'imgedit.state.mirrored': 'Jetzt gespiegelt.',
  'imgedit.state.mirroredTurned': 'Jetzt gespiegelt und um {angle}° im Uhrzeigersinn gedreht.',
  'imgedit.number.less': 'Verringern',
  'imgedit.number.more': 'Erhöhen',
  'imgedit.number.invalid': 'Gib eine Zahl ein.',
  'imgedit.number.min': 'Gib eine Zahl ab {min} ein.',
  'imgedit.number.max': 'Gib eine Zahl bis höchstens {max} ein.',
  'imgedit.crop': 'Zuschneiden',
  'imgedit.crop.preset': 'Zuschneiden auf',
  'imgedit.crop.free': 'Frei',
  'imgedit.crop.original': 'Original (kein Zuschnitt)',
  'imgedit.crop.r1x1': '1:1 (quadratisch)',
  'imgedit.crop.r4x3': '4:3',
  'imgedit.crop.r3x2': '3:2',
  'imgedit.crop.r16x9': '16:9',
  'imgedit.crop.hint': 'Ziehe den Rahmen in der Vorschau oder gib unten die Zahlen ein.',
  'imgedit.crop.touch': 'Rahmen per Touch verschieben',
  'imgedit.crop.touchHint':
    'Aus: Wischen über die Vorschau scrollt die Seite, den Rahmen stellst du mit den Zahlen darunter ein. An: Wischen verschiebt den Rahmen, statt zu scrollen.',
  'imgedit.crop.batchHint':
    'Bei mehreren Bildern wird der Zuschnitt auf jedem Bild zentriert, ein freier Zuschnitt gilt deshalb nur für ein Bild.',
  'imgedit.crop.area': 'Zuschnitt in Pixeln',
  'imgedit.crop.x': 'Links',
  'imgedit.crop.y': 'Oben',
  'imgedit.crop.width': 'Breite',
  'imgedit.crop.height': 'Höhe',
  'imgedit.crop.none': 'Kein Zuschnitt: das ganze Bild bleibt erhalten.',
  'imgedit.crop.status': 'Zuschnitt: {width} × {height} px, {x} von links, {y} von oben.',
  'imgedit.resize': 'Größe',
  'imgedit.resize.mode': 'Größe ändern',
  'imgedit.resize.sides': 'Größe in Pixeln',
  'imgedit.resize.none': 'Größe beibehalten',
  'imgedit.resize.pixels': 'In Pixeln festlegen',
  'imgedit.resize.percent': 'In Prozent festlegen',
  'imgedit.resize.width': 'Breite (px)',
  'imgedit.resize.height': 'Höhe (px)',
  'imgedit.resize.lock': 'Seitenverhältnis beibehalten',
  'imgedit.resize.lockHint':
    'An: Das Bild wird so skaliert, dass es in die eingegebenen Seiten passt, und eine leere Seite folgt. Aus: Eine leere Seite bleibt, wie sie ist.',
  'imgedit.resize.percentLabel': 'Prozent',
  'imgedit.resize.percentHint': 'Von 1 bis {max}. 50 halbiert die Größe, 200 verdoppelt sie.',
  'imgedit.resize.needSide': 'Gib eine Breite oder eine Höhe ein.',
  'imgedit.resize.result': 'Ergebnis: {width} × {height} px',
  'imgedit.resize.resultFor': 'Ergebnis für {name}: {width} × {height} px',
  'imgedit.resize.tooBig':
    'Das Ergebnis wäre zu groß: höchstens {max} Megapixel und {side} Pixel an einer Seite.',
  'imgedit.format': 'Speichern als',
  'imgedit.format.same': 'Wie das Bild (GIF und BMP werden PNG)',
  'imgedit.format.png': 'PNG (verlustfrei)',
  'imgedit.format.jpeg': 'JPG',
  'imgedit.format.webp': 'WebP',
  'imgedit.quality': 'Qualität',
  'imgedit.qualityHint': 'Von 1 bis 100. Höher ist schärfer und größer.',
  'imgedit.jpegNote': 'Ein JPG kann nicht transparent sein: Transparente Stellen werden weiß.',
  'imgedit.start': 'Änderungen anwenden',
  'imgedit.clear': 'Alle entfernen',
  'imgedit.needOne': 'Füge mindestens ein Bild hinzu, um zu beginnen.',
  'imgedit.working': 'Wird bearbeitet …',
  'imgedit.done': {
    one: 'Fertig: {count} Bild bearbeitet, {size}.',
    other: 'Fertig: {count} Bilder bearbeitet, {size}.',
  },
  'imgedit.cancelled': 'Abgebrochen.',
  'imgedit.outdated':
    'Die Einstellungen oder die Bilder haben sich geändert, die Ergebnisse sind also nicht mehr aktuell. Wende die Änderungen erneut an.',
  'imgedit.results': 'Ergebnisse',
  'imgedit.zip': 'Alle als ZIP herunterladen ({size})',
  'imgedit.download': '{name} herunterladen',
  'imgedit.noZip':
    'Die Bilder sind zusammen zu groß für eine ZIP-Datei. Lade sie einzeln herunter.',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
