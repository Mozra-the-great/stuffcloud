import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the mac tool: the source of the keys. */
export const en = {
  'mac.input': 'MAC addresses',
  'mac.inputHint':
    'One address per line, in any common spelling: 00:00:5e:00:53:01, 00-00-5E-00-53-01, 0000.5e00.5301 or 00005e005301.',
  'mac.results': 'Result',
  'mac.col.property': 'Property',
  'mac.col.value': 'Value',
  'mac.col.copy': 'Copy',
  'mac.col.input': 'Address',
  'mac.col.normal': 'Normalised',
  'mac.col.type': 'Type',
  'mac.col.admin': 'Administration',
  'mac.col.oui': 'OUI',
  'mac.col.vendor': 'Vendor',
  'mac.detail.caption': 'Details of the address',
  'mac.list.caption': 'The addresses',
  'mac.copy': 'Copy {name}',
  'mac.row.kind': 'Kind',
  'mac.row.colon': 'Colon, lower case',
  'mac.row.colonUpper': 'Colon, upper case',
  'mac.row.dash': 'Dash, upper case (IEEE)',
  'mac.row.dot': 'Dots (Cisco)',
  'mac.row.bare': 'No separator, lower case',
  'mac.row.bareUpper': 'No separator, upper case',
  'mac.row.transmission': 'Transmission',
  'mac.row.administration': 'Administration',
  'mac.row.oui': 'OUI prefix',
  'mac.row.vendor': 'Vendor',
  'mac.row.linkLocal': 'IPv6 link-local address built from it (EUI-64 method)',
  'mac.type.unicast': 'Unicast',
  'mac.type.multicast': 'Multicast',
  'mac.type.broadcast': 'Broadcast',
  'mac.type.unicast.detail': 'Unicast: sent to one device.',
  'mac.type.multicast.detail': 'Multicast: sent to a group of devices.',
  'mac.type.broadcast.detail': 'Broadcast: sent to every device on the link.',
  'mac.note.ipv4Multicast': 'This is the multicast address of an IPv4 multicast group (01:00:5e).',
  'mac.note.ipv6Multicast': 'This is the multicast address of an IPv6 multicast group (33:33).',
  'mac.admin.universal': 'Universal',
  'mac.admin.local': 'Local',
  'mac.admin.universal.detail':
    'Universally administered: the IEEE assigned the first three bytes (the OUI) to a vendor.',
  'mac.admin.local.detail':
    'Locally administered: set by the system or its owner, as with virtual machines and privacy addresses. The first bytes are not a vendor’s OUI.',
  'mac.announce.one': '{address}: {type}, {admin}.',
  'mac.announce.many': {
    one: '{count} address read.',
    other: '{count} addresses read.',
  },
  'mac.announce.partly': '{valid} of {total} addresses are valid.',
  'mac.error.empty': 'Enter a MAC address.',
  'mac.error.tooLong': 'This is too long for a MAC address.',
  'mac.error.characters': 'A MAC address has only the digits 0 to 9 and the letters a to f.',
  'mac.error.separators': 'Use one kind of separator: colons, dashes or dots.',
  'mac.error.group':
    'The groups of a MAC address have one or two digits, or four digits with dots.',
  'mac.error.length': 'A MAC address has 12 hexadecimal digits (EUI-48) or 16 (EUI-64).',
  'mac.list.tooLong': 'The input is longer than {max} characters.',
  'mac.list.tooMany': 'More than {max} addresses. Split the list.',
  'mac.vendor.title': 'Vendor names (optional)',
  'mac.vendor.explain':
    'stuffcloud ships no vendor list. For vendor names, download the lists yourself from the IEEE Registration Authority and choose them here: oui.csv (MA-L), mam.csv (MA-M) and oui36.csv (MA-S).',
  'mac.vendor.source': 'The IEEE Registration Authority publishes them:',
  'mac.vendor.privacy':
    'The files are read in this tab only. Nothing is uploaded, and nothing is kept once you close or reload the page.',
  'mac.vendor.drop': 'Drop the IEEE .csv files here',
  'mac.vendor.choose': 'Choose IEEE CSV files',
  'mac.vendor.loading': 'Reading the vendor lists…',
  'mac.vendor.loaded': {
    one: 'Vendor list loaded: {count} entry. It stays in this tab.',
    other: 'Vendor list loaded: {count} entries. It stays in this tab.',
  },
  'mac.vendor.files': 'Loaded files',
  'mac.vendor.file': '{name}: entries read: {entries}',
  'mac.vendor.fileSkipped': '{name}: entries read: {entries}, rows left out: {skipped}',
  'mac.vendor.remove': 'Remove the vendor list',
  'mac.vendor.removed': 'The vendor list was removed.',
  'mac.vendor.none': 'No vendor list loaded. Choose the IEEE lists below.',
  'mac.vendor.notFound': 'Not in the loaded lists',
  'mac.vendor.local': 'None: a locally administered address is not a vendor’s assignment',
  'mac.vendor.found': '{name} ({registry} {prefix})',
  'mac.vendor.error.columns':
    '{file} is not an IEEE vendor list: it needs the columns “Assignment” and “Organization Name”.',
  'mac.vendor.error.empty': '{file} has no usable entries.',
  'mac.vendor.error.unterminated': '{file} is damaged: a quotation mark is never closed.',
  'mac.vendor.error.tooLarge': '{file} is larger than {max} MB.',
  'mac.vendor.error.tooManyFiles': 'Choose at most {max} files at once.',
  'mac.vendor.error.notCsv': 'Only .csv files can be read.',
  'mac.vendor.error.timeout': 'Reading took longer than {seconds} seconds and was stopped.',
  'mac.vendor.error.failed': 'The files could not be read.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'mac.input': 'MAC-Adressen',
  'mac.inputHint':
    'Eine Adresse pro Zeile, in jeder üblichen Schreibweise: 00:00:5e:00:53:01, 00-00-5E-00-53-01, 0000.5e00.5301 oder 00005e005301.',
  'mac.results': 'Ergebnis',
  'mac.col.property': 'Eigenschaft',
  'mac.col.value': 'Wert',
  'mac.col.copy': 'Kopieren',
  'mac.col.input': 'Adresse',
  'mac.col.normal': 'Normalisiert',
  'mac.col.type': 'Art',
  'mac.col.admin': 'Verwaltung',
  'mac.col.oui': 'OUI',
  'mac.col.vendor': 'Hersteller',
  'mac.detail.caption': 'Details der Adresse',
  'mac.list.caption': 'Die Adressen',
  'mac.copy': '{name} kopieren',
  'mac.row.kind': 'Typ',
  'mac.row.colon': 'Doppelpunkt, klein',
  'mac.row.colonUpper': 'Doppelpunkt, groß',
  'mac.row.dash': 'Bindestrich, groß (IEEE)',
  'mac.row.dot': 'Punkte (Cisco)',
  'mac.row.bare': 'Ohne Trennzeichen, klein',
  'mac.row.bareUpper': 'Ohne Trennzeichen, groß',
  'mac.row.transmission': 'Übertragung',
  'mac.row.administration': 'Verwaltung',
  'mac.row.oui': 'OUI-Präfix',
  'mac.row.vendor': 'Hersteller',
  'mac.row.linkLocal': 'Daraus gebildete IPv6-Link-Local-Adresse (EUI-64-Verfahren)',
  'mac.type.unicast': 'Unicast',
  'mac.type.multicast': 'Multicast',
  'mac.type.broadcast': 'Broadcast',
  'mac.type.unicast.detail': 'Unicast: geht an ein einzelnes Gerät.',
  'mac.type.multicast.detail': 'Multicast: geht an eine Gruppe von Geräten.',
  'mac.type.broadcast.detail': 'Broadcast: geht an alle Geräte der Verbindung.',
  'mac.note.ipv4Multicast': 'Das ist die Multicast-Adresse einer IPv4-Multicast-Gruppe (01:00:5e).',
  'mac.note.ipv6Multicast': 'Das ist die Multicast-Adresse einer IPv6-Multicast-Gruppe (33:33).',
  'mac.admin.universal': 'Universell',
  'mac.admin.local': 'Lokal',
  'mac.admin.universal.detail':
    'Universell verwaltet: Die IEEE hat die ersten drei Bytes (die OUI) einem Hersteller zugewiesen.',
  'mac.admin.local.detail':
    'Lokal verwaltet: vom System oder seinem Besitzer gesetzt, etwa bei virtuellen Maschinen und Privacy-Adressen. Die ersten Bytes sind keine Hersteller-OUI.',
  'mac.announce.one': '{address}: {type}, {admin}.',
  'mac.announce.many': {
    one: '{count} Adresse gelesen.',
    other: '{count} Adressen gelesen.',
  },
  'mac.announce.partly': '{valid} von {total} Adressen sind gültig.',
  'mac.error.empty': 'Gib eine MAC-Adresse ein.',
  'mac.error.tooLong': 'Das ist zu lang für eine MAC-Adresse.',
  'mac.error.characters':
    'Eine MAC-Adresse enthält nur die Ziffern 0 bis 9 und die Buchstaben a bis f.',
  'mac.error.separators': 'Nimm nur eine Art Trennzeichen: Doppelpunkte, Bindestriche oder Punkte.',
  'mac.error.group':
    'Die Gruppen einer MAC-Adresse haben ein oder zwei Ziffern, mit Punkten vier Ziffern.',
  'mac.error.length': 'Eine MAC-Adresse hat 12 Hexadezimalziffern (EUI-48) oder 16 (EUI-64).',
  'mac.list.tooLong': 'Die Eingabe ist länger als {max} Zeichen.',
  'mac.list.tooMany': 'Mehr als {max} Adressen. Teile die Liste.',
  'mac.vendor.title': 'Herstellernamen (optional)',
  'mac.vendor.explain':
    'stuffcloud bringt keine Herstellerliste mit. Für Herstellernamen lädst du die Listen selbst bei der IEEE Registration Authority herunter und wählst sie hier aus: oui.csv (MA-L), mam.csv (MA-M) und oui36.csv (MA-S).',
  'mac.vendor.source': 'Die IEEE Registration Authority veröffentlicht sie:',
  'mac.vendor.privacy':
    'Die Dateien werden nur in diesem Tab gelesen. Nichts wird hochgeladen, und nichts bleibt erhalten, wenn du die Seite schließt oder neu lädst.',
  'mac.vendor.drop': 'IEEE-.csv-Dateien hier ablegen',
  'mac.vendor.choose': 'IEEE-CSV-Dateien wählen',
  'mac.vendor.loading': 'Die Herstellerlisten werden gelesen …',
  'mac.vendor.loaded': {
    one: 'Herstellerliste geladen: {count} Eintrag. Sie bleibt in diesem Tab.',
    other: 'Herstellerliste geladen: {count} Einträge. Sie bleibt in diesem Tab.',
  },
  'mac.vendor.files': 'Geladene Dateien',
  'mac.vendor.file': '{name}: gelesene Einträge: {entries}',
  'mac.vendor.fileSkipped': '{name}: gelesene Einträge: {entries}, ausgelassene Zeilen: {skipped}',
  'mac.vendor.remove': 'Herstellerliste entfernen',
  'mac.vendor.removed': 'Die Herstellerliste wurde entfernt.',
  'mac.vendor.none': 'Keine Herstellerliste geladen. Wähle unten die IEEE-Listen.',
  'mac.vendor.notFound': 'Nicht in den geladenen Listen',
  'mac.vendor.local':
    'Keiner: Eine lokal verwaltete Adresse ist keine Zuweisung an einen Hersteller',
  'mac.vendor.found': '{name} ({registry} {prefix})',
  'mac.vendor.error.columns':
    '{file} ist keine IEEE-Herstellerliste: Es fehlen die Spalten „Assignment“ und „Organization Name“.',
  'mac.vendor.error.empty': '{file} enthält keine brauchbaren Einträge.',
  'mac.vendor.error.unterminated':
    '{file} ist beschädigt: Ein Anführungszeichen wird nie geschlossen.',
  'mac.vendor.error.tooLarge': '{file} ist größer als {max} MB.',
  'mac.vendor.error.tooManyFiles': 'Wähle höchstens {max} Dateien auf einmal.',
  'mac.vendor.error.notCsv': 'Nur .csv-Dateien können gelesen werden.',
  'mac.vendor.error.timeout':
    'Das Lesen dauerte länger als {seconds} Sekunden und wurde abgebrochen.',
  'mac.vendor.error.failed': 'Die Dateien konnten nicht gelesen werden.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
