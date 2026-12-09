import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as pdf } from '../shared/pdf.ts';

/** English texts of the pdf-metadata tool: the source of the keys. */
export const en = {
  'pdfmeta.reading': 'Reading {name}…',
  'pdfmeta.opened': {
    one: '{name} opened: {count} page.',
    other: '{name} opened: {count} pages.',
  },
  'pdfmeta.summary': 'What the file says about itself',
  'pdfmeta.created': 'Created',
  'pdfmeta.modified': 'Modified',
  'pdfmeta.other': 'Other entries',
  'pdfmeta.other.item': '{key}: {value}',
  'pdfmeta.xmp.none': 'No XMP block.',
  'pdfmeta.xmp.summary': {
    one: 'XMP block: {count} property, {size}',
    other: 'XMP block: {count} properties, {size}',
  },
  'pdfmeta.xmp.unreadable': 'XMP block: {size}, could not be read.',
  'pdfmeta.xmp.truncated': 'Only the first {count} properties are listed.',
  'pdfmeta.xmp.list': 'Properties of the XMP block',
  'pdfmeta.private': {
    one: 'Private data of programs in {count} place.',
    other: 'Private data of programs in {count} places.',
  },
  'pdfmeta.noPrivate': 'No private data of programs.',
  'pdfmeta.id': 'The file has an ID that tells copies of a document apart.',
  'pdfmeta.noId': 'The file has no ID.',
  'pdfmeta.signed':
    'This file is digitally signed. A changed copy no longer carries a valid signature.',
  'pdfmeta.mode': 'What do you want to do?',
  'pdfmeta.mode.edit': 'Edit the entries',
  'pdfmeta.mode.strip': 'Remove all metadata',
  'pdfmeta.field.title': 'Title',
  'pdfmeta.field.author': 'Author',
  'pdfmeta.field.subject': 'Subject',
  'pdfmeta.field.keywords': 'Keywords',
  'pdfmeta.field.creator': 'Created with',
  'pdfmeta.field.creatorHint': 'The program that made the original document.',
  'pdfmeta.field.producer': 'Converted by',
  'pdfmeta.field.producerHint': 'The program that wrote the PDF.',
  'pdfmeta.editHint':
    'An empty entry is removed. If the file has an XMP block, it is rewritten to say the same; its other properties are dropped. The dates and the other entries stay.',
  'pdfmeta.stripHint':
    'Removes title, author, subject, keywords, “Created with” and “Converted by”, the other entries and both dates, the XMP block, the private data of programs and the file ID. Pages, text, pictures, bookmarks and attachments stay as they are; comments keep their author and date; metadata inside a picture (such as the EXIF data of a photo) is not touched.',
  'pdfmeta.noChange': 'Change at least one entry to create a copy.',
  'pdfmeta.start.edit': 'Create a copy with these entries',
  'pdfmeta.start.strip': 'Create a copy without metadata',
  'pdfmeta.working.edit': 'Creating the copy…',
  'pdfmeta.working.strip': 'Removing the metadata…',
  'pdfmeta.cancelled': 'Cancelled.',
  'pdfmeta.done.edit': 'Copy created: {name} ({size}).',
  'pdfmeta.done.strip': 'The metadata is removed: {name} ({size}).',
  'pdfmeta.result': 'Result',
  'pdfmeta.downloadFile': 'Download {name}',
  'pdfmeta.strip.current': 'What is removed',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pdfmeta.reading': '{name} wird gelesen…',
  'pdfmeta.opened': {
    one: '{name} geöffnet: {count} Seite.',
    other: '{name} geöffnet: {count} Seiten.',
  },
  'pdfmeta.summary': 'Was die Datei über sich selbst sagt',
  'pdfmeta.created': 'Erstellt',
  'pdfmeta.modified': 'Geändert',
  'pdfmeta.other': 'Weitere Angaben',
  'pdfmeta.other.item': '{key}: {value}',
  'pdfmeta.xmp.none': 'Kein XMP-Block.',
  'pdfmeta.xmp.summary': {
    one: 'XMP-Block: {count} Eigenschaft, {size}',
    other: 'XMP-Block: {count} Eigenschaften, {size}',
  },
  'pdfmeta.xmp.unreadable': 'XMP-Block: {size}, konnte nicht gelesen werden.',
  'pdfmeta.xmp.truncated': 'Nur die ersten {count} Eigenschaften sind aufgelistet.',
  'pdfmeta.xmp.list': 'Eigenschaften des XMP-Blocks',
  'pdfmeta.private': {
    one: 'Private Daten von Programmen an {count} Stelle.',
    other: 'Private Daten von Programmen an {count} Stellen.',
  },
  'pdfmeta.noPrivate': 'Keine privaten Daten von Programmen.',
  'pdfmeta.id': 'Die Datei hat eine ID, an der sich Kopien eines Dokuments unterscheiden lassen.',
  'pdfmeta.noId': 'Die Datei hat keine ID.',
  'pdfmeta.signed':
    'Diese Datei ist digital signiert. Eine geänderte Kopie trägt keine gültige Signatur mehr.',
  'pdfmeta.mode': 'Was möchtest du tun?',
  'pdfmeta.mode.edit': 'Angaben bearbeiten',
  'pdfmeta.mode.strip': 'Alle Metadaten entfernen',
  'pdfmeta.field.title': 'Titel',
  'pdfmeta.field.author': 'Autor',
  'pdfmeta.field.subject': 'Betreff',
  'pdfmeta.field.keywords': 'Stichwörter',
  'pdfmeta.field.creator': 'Erstellt mit',
  'pdfmeta.field.creatorHint': 'Das Programm, das das ursprüngliche Dokument gemacht hat.',
  'pdfmeta.field.producer': 'Umgewandelt von',
  'pdfmeta.field.producerHint': 'Das Programm, das das PDF geschrieben hat.',
  'pdfmeta.editHint':
    'Eine leere Angabe wird entfernt. Hat die Datei einen XMP-Block, wird er neu geschrieben und sagt dasselbe; seine übrigen Eigenschaften entfallen. Die Datumsangaben und die weiteren Angaben bleiben.',
  'pdfmeta.stripHint':
    'Entfernt Titel, Autor, Betreff, Stichwörter, „Erstellt mit“ und „Umgewandelt von“, die weiteren Angaben und beide Datumsangaben, den XMP-Block, die privaten Daten von Programmen und die Datei-ID. Seiten, Text, Bilder, Lesezeichen und Anhänge bleiben unverändert; Kommentare behalten Autor und Datum; Metadaten in einem Bild (etwa die EXIF-Daten eines Fotos) werden nicht angefasst.',
  'pdfmeta.noChange': 'Ändere mindestens eine Angabe, um eine Kopie zu erstellen.',
  'pdfmeta.start.edit': 'Kopie mit diesen Angaben erstellen',
  'pdfmeta.start.strip': 'Kopie ohne Metadaten erstellen',
  'pdfmeta.working.edit': 'Kopie wird erstellt…',
  'pdfmeta.working.strip': 'Metadaten werden entfernt…',
  'pdfmeta.cancelled': 'Abgebrochen.',
  'pdfmeta.done.edit': 'Kopie erstellt: {name} ({size}).',
  'pdfmeta.done.strip': 'Die Metadaten sind entfernt: {name} ({size}).',
  'pdfmeta.result': 'Ergebnis',
  'pdfmeta.downloadFile': '{name} herunterladen',
  'pdfmeta.strip.current': 'Das wird entfernt',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
