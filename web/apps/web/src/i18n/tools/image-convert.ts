import { defineMessages, type ScopeKey } from '../scope.ts';
import { messages as pdf } from '../shared/pdf.ts';
import type { Message } from '../types.ts';

/**
 * English texts of what the tool shows inside its own page (its name, description and keywords
 * stay in the shell catalogues, which the list and the search read). This file loads with the
 * tool, never with the shell: only the files of src/tools/image-convert/ import it. Keys are
 * `imgconv.<name>`; a text with a number reads `{count}` and has plural forms.
 */
export const en = {
  'imgconv.drop': 'Drop images here',
  'imgconv.dropButton': 'Choose images',
  'imgconv.notImage': {
    one: '{count} file was skipped because it is not a supported image (JPEG, PNG, WebP, AVIF, GIF or BMP).',
    other:
      '{count} files were skipped because they are not supported images (JPEG, PNG, WebP, AVIF, GIF or BMP).',
  },
  'imgconv.list': 'Images',
  'imgconv.reading': 'Reading file…',
  'imgconv.meta': '{width} × {height} px · {size}',
  'imgconv.removeLabel': 'Remove {name}',
  'imgconv.remove': 'Remove',
  'imgconv.added': { one: '{count} image added.', other: '{count} images added.' },
  'imgconv.removed': '{name} removed.',
  'imgconv.cleared': 'All images removed.',
  'imgconv.refused':
    'Some files were not added: one job takes at most {max} images, {fileSize} for each and {size} together.',
  'imgconv.issue.unsupported':
    '{name} is not an image this tool can read (JPEG, PNG, WebP, AVIF, GIF or BMP) or it is damaged.',
  'imgconv.issue.tooLarge': '{name} is larger than {size}.',
  'imgconv.issue.tooManyPixels':
    '{name} has too many pixels: at most {max} megapixels and {side} pixels on a side.',
  'imgconv.issue.avifTooLarge':
    '{name} has more than {max} megapixels, which is too many to save as AVIF. Choose another format.',
  'imgconv.issue.optimiseTooLarge':
    '{name} has more than {max} megapixels, which is too many for “Smaller PNG files”. Turn that off or choose another format.',
  'imgconv.issue.memory':
    'The browser ran out of memory while working on {name}. Close other tabs, use smaller pictures or choose a lighter format.',
  'imgconv.issue.format':
    'This browser cannot save {name} in the chosen format. Choose another format.',
  'imgconv.issue.failed':
    'Your browser could not read or save {name}. Try another format. Nothing was uploaded.',
  'imgconv.issue.resultsTooLarge':
    'The results are too large together: the limit is {size}. Convert fewer pictures at a time.',
  'imgconv.output': 'Output',
  'imgconv.format': 'Save as',
  'imgconv.format.same': 'Same as the image (GIF and BMP become PNG)',
  'imgconv.format.png': 'PNG (lossless)',
  'imgconv.format.jpeg': 'JPG',
  'imgconv.format.webp': 'WebP',
  'imgconv.format.avif': 'AVIF (smallest, slow)',
  'imgconv.quality': 'Quality',
  'imgconv.qualityHint':
    'From 1 to 100. Higher is sharper and larger. The scales of the formats differ: the preset of each format gives a similar look.',
  'imgconv.optimise': 'Smaller PNG files',
  'imgconv.optimiseHint':
    'Rewrites the PNG with exactly the same pixels and fewer bytes. Takes a few seconds for each picture. The first time, the tool loads the optimiser ({size}, once).',
  'imgconv.avifNote':
    'AVIF files are the smallest, but saving one takes a while, a large picture some ten seconds. The first time, the tool loads the AVIF encoder ({size}, once). Pictures above {max} megapixels cannot be saved as AVIF.',
  'imgconv.jpegNote': 'A JPG cannot be transparent: transparent parts become white.',
  'imgconv.privacy': 'Metadata',
  'imgconv.privacy.text':
    'The new files carry no metadata: no camera or phone data (EXIF), no location (GPS), no time, no text notes or XMP, no thumbnail and no colour profile. A picture that was stored sideways is turned upright first, so it does not change its look. Only what you tick here is kept.',
  'imgconv.keep': 'Keep from the original',
  'imgconv.keep.author': 'Author',
  'imgconv.keep.copyright': 'Copyright notice',
  'imgconv.keep.hint':
    'If the original names an author or a copyright notice (in EXIF, XMP, IPTC or PNG text), the tool writes that text into the new file, up to {max} characters, and shows it to you. This works for PNG, JPG, WebP and AVIF results; GIF and BMP originals hold no such text. Everything else stays out, also when it stands right next to it: location, device and serial number, time, thumbnail, other notes.',
  'imgconv.kept.both': 'Kept: author “{author}” and copyright notice “{copyright}”.',
  'imgconv.kept.author': 'Kept: author “{author}”.',
  'imgconv.kept.copyright': 'Kept: copyright notice “{copyright}”.',
  'imgconv.missing.both':
    'The original names no author and no copyright notice, so nothing was kept.',
  'imgconv.missing.author': 'The original names no author.',
  'imgconv.missing.copyright': 'The original has no copyright notice.',
  'imgconv.privacy.colour':
    'Colours are converted to sRGB, the colour space of web pages and most programs, and the file does not name a profile. A picture that came in another colour space (such as Display P3) keeps its look in browsers but may show its colours slightly differently in programs that expect a profile. The old profile cannot be kept: it describes the old colour values, and with the new ones it would show wrong colours.',
  'imgconv.compare': 'Before and after',
  'imgconv.compare.file': 'Picture to compare',
  'imgconv.compare.drawing': 'Converting for the preview…',
  'imgconv.compare.failed': 'The preview could not be drawn. The conversion itself may still work.',
  'imgconv.compare.unavailable':
    'The result could not be read back for the comparison. The file itself is fine.',
  'imgconv.compare.live':
    'The size is that of the real result, calculated again when you change a setting.',
  'imgconv.view': 'Show',
  'imgconv.view.original': 'Original',
  'imgconv.view.result': 'Result',
  'imgconv.view.difference': 'Difference',
  'imgconv.compare.alt.original': 'Original of {name}, {width} × {height} px',
  'imgconv.compare.alt.result': 'Result for {name}, {width} × {height} px, {format}',
  'imgconv.compare.alt.difference':
    'Difference between the original and the result for {name}: black where they agree, lighter where they differ',
  'imgconv.compare.sizes': 'Original {before}, result {after}: {change}.',
  'imgconv.change.smaller': '{percent} % smaller',
  'imgconv.change.larger': '{percent} % larger',
  'imgconv.change.same': 'the same size',
  'imgconv.compare.larger':
    'The result is larger than the original. Choose a lower quality or another format, or keep the original.',
  'imgconv.compare.psnr':
    'Similarity (PSNR): {value} dB. Above about 40 dB the eye hardly sees a difference.',
  'imgconv.compare.identical': 'The result has exactly the same pixels as the original.',
  'imgconv.compare.gain':
    'The difference view shows every difference {gain} times stronger than it is. Black means no difference.',
  'imgconv.start': 'Convert all',
  'imgconv.clear': 'Remove all',
  'imgconv.needOne': 'Add at least one image to start.',
  'imgconv.working': 'Converting…',
  'imgconv.status.working': 'Converting…',
  'imgconv.status.done': '{before} → {after} ({change})',
  'imgconv.done': {
    one: 'Done: {count} image converted, {before} became {after}.',
    other: 'Done: {count} images converted, {before} became {after}.',
  },
  'imgconv.done.failed': {
    one: '{count} could not be converted.',
    other: '{count} could not be converted.',
  },
  'imgconv.done.kept': {
    one: '{count} file carries the author or copyright notice you wanted to keep.',
    other: '{count} files carry the author or copyright notice you wanted to keep.',
  },
  'imgconv.done.keptNone': 'No original names what you wanted to keep.',
  'imgconv.cancelled': 'Cancelled.',
  'imgconv.reset': 'The settings changed, so the converted images were discarded.',
  'imgconv.zip': 'Download all as ZIP ({size})',
  'imgconv.download': 'Download {name}',
  'imgconv.noZip':
    'The pictures are too large together for one ZIP file. Download them one by one.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'imgconv.drop': 'Bilder hier ablegen',
  'imgconv.dropButton': 'Bilder auswählen',
  'imgconv.notImage': {
    one: '{count} Datei wurde übersprungen, weil sie kein unterstütztes Bild ist (JPEG, PNG, WebP, AVIF, GIF oder BMP).',
    other:
      '{count} Dateien wurden übersprungen, weil sie keine unterstützten Bilder sind (JPEG, PNG, WebP, AVIF, GIF oder BMP).',
  },
  'imgconv.list': 'Bilder',
  'imgconv.reading': 'Datei wird gelesen …',
  'imgconv.meta': '{width} × {height} px · {size}',
  'imgconv.removeLabel': '{name} entfernen',
  'imgconv.remove': 'Entfernen',
  'imgconv.added': { one: '{count} Bild hinzugefügt.', other: '{count} Bilder hinzugefügt.' },
  'imgconv.removed': '{name} entfernt.',
  'imgconv.cleared': 'Alle Bilder entfernt.',
  'imgconv.refused':
    'Einige Dateien wurden nicht hinzugefügt: Ein Auftrag nimmt höchstens {max} Bilder, {fileSize} je Datei und {size} insgesamt.',
  'imgconv.issue.unsupported':
    '{name} ist kein Bild, das dieses Werkzeug lesen kann (JPEG, PNG, WebP, AVIF, GIF oder BMP), oder die Datei ist beschädigt.',
  'imgconv.issue.tooLarge': '{name} ist größer als {size}.',
  'imgconv.issue.tooManyPixels':
    '{name} hat zu viele Pixel: höchstens {max} Megapixel und {side} Pixel an einer Seite.',
  'imgconv.issue.avifTooLarge':
    '{name} hat mehr als {max} Megapixel, das ist zu viel für AVIF. Wähle ein anderes Format.',
  'imgconv.issue.optimiseTooLarge':
    '{name} hat mehr als {max} Megapixel, das ist zu viel für „Kleinere PNG-Dateien“. Schalte das aus oder wähle ein anderes Format.',
  'imgconv.issue.memory':
    'Dem Browser ging bei {name} der Speicher aus. Schließe andere Tabs, nimm kleinere Bilder oder ein leichteres Format.',
  'imgconv.issue.format':
    'Dieser Browser kann {name} nicht im gewählten Format speichern. Wähle ein anderes Format.',
  'imgconv.issue.failed':
    'Dein Browser konnte {name} nicht lesen oder speichern. Versuche ein anderes Format. Es wurde nichts hochgeladen.',
  'imgconv.issue.resultsTooLarge':
    'Die Ergebnisse sind zusammen zu groß: Das Limit ist {size}. Konvertiere weniger Bilder auf einmal.',
  'imgconv.output': 'Ausgabe',
  'imgconv.format': 'Speichern als',
  'imgconv.format.same': 'Wie das Bild (GIF und BMP werden PNG)',
  'imgconv.format.png': 'PNG (verlustfrei)',
  'imgconv.format.jpeg': 'JPG',
  'imgconv.format.webp': 'WebP',
  'imgconv.format.avif': 'AVIF (am kleinsten, langsam)',
  'imgconv.quality': 'Qualität',
  'imgconv.qualityHint':
    'Von 1 bis 100. Höher ist schärfer und größer. Die Skalen der Formate sind verschieden: Die Voreinstellung jedes Formats ergibt einen ähnlichen Eindruck.',
  'imgconv.optimise': 'Kleinere PNG-Dateien',
  'imgconv.optimiseHint':
    'Schreibt das PNG mit genau denselben Pixeln und weniger Bytes neu. Dauert einige Sekunden je Bild. Beim ersten Mal lädt das Werkzeug den Optimierer ({size}, einmalig).',
  'imgconv.avifNote':
    'AVIF-Dateien sind am kleinsten, aber das Speichern dauert, bei einem großen Bild etwa zehn Sekunden. Beim ersten Mal lädt das Werkzeug den AVIF-Encoder ({size}, einmalig). Bilder über {max} Megapixel lassen sich nicht als AVIF speichern.',
  'imgconv.jpegNote': 'Ein JPG kann nicht transparent sein: Transparente Stellen werden weiß.',
  'imgconv.privacy': 'Metadaten',
  'imgconv.privacy.text':
    'Die neuen Dateien tragen keine Metadaten: keine Kamera- oder Handydaten (EXIF), keinen Ort (GPS), keine Zeit, keine Textnotizen oder XMP, keine Vorschaubilder und kein Farbprofil. Ein Bild, das seitlich gespeichert war, wird zuerst aufgerichtet und sieht daher nicht anders aus. Behalten wird nur, was du hier ankreuzt.',
  'imgconv.keep': 'Aus dem Original behalten',
  'imgconv.keep.author': 'Urheber',
  'imgconv.keep.copyright': 'Copyright-Hinweis',
  'imgconv.keep.hint':
    'Nennt das Original einen Urheber oder einen Copyright-Hinweis (in EXIF, XMP, IPTC oder PNG-Text), schreibt das Werkzeug diesen Text in die neue Datei, höchstens {max} Zeichen, und zeigt ihn dir. Das geht bei PNG, JPG, WebP und AVIF als Ergebnis; GIF- und BMP-Originale enthalten keinen solchen Text. Alles andere bleibt draußen, auch wenn es direkt daneben steht: Ort, Gerät und Seriennummer, Zeit, Vorschaubild, andere Notizen.',
  'imgconv.kept.both': 'Behalten: Urheber „{author}“ und Copyright-Hinweis „{copyright}“.',
  'imgconv.kept.author': 'Behalten: Urheber „{author}“.',
  'imgconv.kept.copyright': 'Behalten: Copyright-Hinweis „{copyright}“.',
  'imgconv.missing.both':
    'Das Original nennt weder Urheber noch Copyright-Hinweis, es wurde also nichts behalten.',
  'imgconv.missing.author': 'Das Original nennt keinen Urheber.',
  'imgconv.missing.copyright': 'Das Original hat keinen Copyright-Hinweis.',
  'imgconv.privacy.colour':
    'Die Farben werden nach sRGB umgerechnet, den Farbraum von Webseiten und den meisten Programmen, und die Datei nennt kein Profil. Ein Bild aus einem anderen Farbraum (etwa Display P3) sieht im Browser gleich aus, kann in Programmen, die ein Profil erwarten, aber etwas andere Farben zeigen. Das alte Profil lässt sich nicht behalten: Es beschreibt die alten Farbwerte und würde mit den neuen falsche Farben zeigen.',
  'imgconv.compare': 'Vorher und nachher',
  'imgconv.compare.file': 'Bild zum Vergleichen',
  'imgconv.compare.drawing': 'Wird für die Vorschau umgewandelt …',
  'imgconv.compare.failed':
    'Die Vorschau konnte nicht gezeichnet werden. Die Umwandlung selbst kann trotzdem klappen.',
  'imgconv.compare.unavailable':
    'Das Ergebnis konnte für den Vergleich nicht zurückgelesen werden. Die Datei selbst ist in Ordnung.',
  'imgconv.compare.live':
    'Die Größe ist die des echten Ergebnisses und wird neu berechnet, wenn du eine Einstellung änderst.',
  'imgconv.view': 'Anzeigen',
  'imgconv.view.original': 'Original',
  'imgconv.view.result': 'Ergebnis',
  'imgconv.view.difference': 'Unterschied',
  'imgconv.compare.alt.original': 'Original von {name}, {width} × {height} px',
  'imgconv.compare.alt.result': 'Ergebnis für {name}, {width} × {height} px, {format}',
  'imgconv.compare.alt.difference':
    'Unterschied zwischen Original und Ergebnis für {name}: schwarz, wo sie übereinstimmen, heller, wo sie sich unterscheiden',
  'imgconv.compare.sizes': 'Original {before}, Ergebnis {after}: {change}.',
  'imgconv.change.smaller': '{percent} % kleiner',
  'imgconv.change.larger': '{percent} % größer',
  'imgconv.change.same': 'gleich groß',
  'imgconv.compare.larger':
    'Das Ergebnis ist größer als das Original. Wähle eine niedrigere Qualität oder ein anderes Format, oder behalte das Original.',
  'imgconv.compare.psnr':
    'Ähnlichkeit (PSNR): {value} dB. Über etwa 40 dB sieht das Auge kaum einen Unterschied.',
  'imgconv.compare.identical': 'Das Ergebnis hat genau dieselben Pixel wie das Original.',
  'imgconv.compare.gain':
    'Die Unterschied-Ansicht zeigt jeden Unterschied {gain}-mal stärker, als er ist. Schwarz heißt: kein Unterschied.',
  'imgconv.start': 'Alle umwandeln',
  'imgconv.clear': 'Alle entfernen',
  'imgconv.needOne': 'Füge mindestens ein Bild hinzu, um zu beginnen.',
  'imgconv.working': 'Wird umgewandelt …',
  'imgconv.status.working': 'Wird umgewandelt …',
  'imgconv.status.done': '{before} → {after} ({change})',
  'imgconv.done': {
    one: 'Fertig: {count} Bild umgewandelt, aus {before} wurden {after}.',
    other: 'Fertig: {count} Bilder umgewandelt, aus {before} wurden {after}.',
  },
  'imgconv.done.failed': {
    one: '{count} ließ sich nicht umwandeln.',
    other: '{count} ließen sich nicht umwandeln.',
  },
  'imgconv.done.kept': {
    one: '{count} Datei trägt den Urheber oder Copyright-Hinweis, den du behalten wolltest.',
    other: '{count} Dateien tragen den Urheber oder Copyright-Hinweis, den du behalten wolltest.',
  },
  'imgconv.done.keptNone': 'Kein Original nennt, was du behalten wolltest.',
  'imgconv.cancelled': 'Abgebrochen.',
  'imgconv.reset':
    'Die Einstellungen haben sich geändert, die umgewandelten Bilder wurden verworfen.',
  'imgconv.zip': 'Alle als ZIP herunterladen ({size})',
  'imgconv.download': '{name} herunterladen',
  'imgconv.noZip':
    'Die Bilder sind zusammen zu groß für eine ZIP-Datei. Lade sie einzeln herunter.',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this tool, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
