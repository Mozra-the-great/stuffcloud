import type { Message } from '../types.ts';
import type { MessageKey } from './en.ts';

/** German catalogue: exactly the keys of `en.ts` (the type makes a missing or extra key a compile error). */
export const de: Readonly<Record<MessageKey, Message>> = {
  'skip.toContent': 'Zum Inhalt springen',

  'nav.main': 'Hauptnavigation',
  'nav.tools': 'Tools',
  'nav.account': 'Konto',
  'nav.menu': 'Menü',

  'search.open': 'Tools durchsuchen',
  'search.title': 'Tools durchsuchen',
  'search.label': 'Suche',
  'search.close': 'Schließen',
  'search.results': 'Suchergebnisse',
  'search.none': 'Keine Tools gefunden',
  'search.count': { one: '{count} Tool gefunden', other: '{count} Tools gefunden' },

  'language.label': 'Sprache',

  'footer.tagline': 'GPL-3.0 · keine Tracker',
  'footer.source': 'Quellcode',
  'footer.privacy': 'Datenschutz',
  'footer.imprint': 'Impressum',

  'offline.title': 'Keine Verbindung',
  'offline.hint': 'Bereits geöffnete Tools funktionieren weiter.',
  'offline.back': 'Verbindung ist wieder da',

  'status.loading': 'Seite wird geladen',
  'status.navigated': 'Gewechselt zu {title}',
  'toast.region': 'Benachrichtigungen',
  'toast.dismiss': 'Schließen',

  'home.title': 'Deine Sachen in deiner Cloud.',
  'home.openTools': 'Tools öffnen',

  'tools.title': 'Tools',
  'tools.categories': 'Kategorien',
  'tools.all': 'Alle',
  'tools.empty': 'Noch keine Tools',
  'tools.count': { one: '{count} Tool', other: '{count} Tools' },

  'tool.localOnly': 'Deine Dateien bleiben in diesem Browser. Es wird nichts hochgeladen.',
  'tool.unsupported': 'Dieser Browser kann dieses Tool nicht ausführen. Es fehlt: {features}.',
  'capability.wasm': 'WebAssembly',
  'capability.webcrypto': 'Web Crypto (braucht eine sichere Verbindung)',
  'capability.worker': 'Web Workers',

  'category.pdf': 'PDF',
  'category.image': 'Bilder',
  'category.convert': 'Konvertieren',
  'category.parse': 'Auswerten',
  'category.network': 'Netzwerk',
  'category.text': 'Text',
  'category.extra': 'Extras',

  'notFound.title': 'Hier ist nichts',
  'notFound.home': 'Zu stuffcloud',

  'error.title': 'Etwas ist schiefgegangen',
  'error.retry': 'Erneut versuchen',

  'tool.pdf-merge.name': 'PDFs zusammenfügen',
  'tool.pdf-merge.description':
    'Mehrere PDFs in einer Reihenfolge deiner Wahl zu einem zusammenfügen. Lesezeichen und Formularfelder werden nicht übernommen.',
  'tool.pdf-merge.keywords': 'pdf zusammenfügen vereinen verbinden anhängen kombinieren',

  'tool.pdf-split.name': 'PDF teilen',
  'tool.pdf-split.description':
    'Ein PDF in mehrere Dateien teilen: nach Seitenbereichen, alle N Seiten oder nach einer Auswahl von Seiten. Lesezeichen und Formularfelder werden nicht übernommen.',
  'tool.pdf-split.keywords': 'pdf teilen trennen aufteilen extrahieren seiten bereiche',

  'tool.pdf-pages.name': 'PDF-Seiten drehen, löschen, sortieren',
  'tool.pdf-pages.description':
    'Seiten eines PDFs drehen, löschen und umordnen, mit Rückgängig. Lesezeichen und Formularfelder werden nicht übernommen.',
  'tool.pdf-pages.keywords': 'pdf drehen löschen entfernen sortieren umordnen verschieben seiten',

  'tool.images-to-pdf.name': 'Bilder zu PDF',
  'tool.images-to-pdf.description':
    'JPEG-, PNG-, WebP-, GIF- und BMP-Bilder in ein PDF legen, ein Bild pro Seite, in der Reihenfolge deiner Wahl. Seitengröße (A4, Letter oder die Größe jedes Bildes), Rand und Ausrichtung einstellbar. Ein JPEG kommt ohne neue Kompression und ohne seine Metadaten (Ort, Kamera) in die Datei, und die im Foto gespeicherte Drehung wird beachtet.',
  'tool.images-to-pdf.keywords':
    'bilder zu pdf jpg jpeg png webp gif bmp foto scan umwandeln zusammenfügen album',
  'tool.pdf-to-images.name': 'PDF zu Bildern',
  'tool.pdf-to-images.description':
    'Die Seiten eines PDFs in PNG-, JPG- oder WebP-Bilder umwandeln. Auflösung und Seiten sind wählbar; mehrere Bilder kommen als ein ZIP. Die Seiten werden auf weißem Grund gezeichnet.',
  'tool.pdf-to-images.keywords':
    'pdf zu bildern png jpg jpeg webp bild umwandeln exportieren seiten dpi zip',
  'tool.pdf-protect.name': 'PDF schützen',
  'tool.pdf-protect.description':
    'Ein PDF mit einem Passwort schützen oder ein bekanntes Passwort entfernen. AES-256-Verschlüsselung, auf Wunsch mit Einschränkungen für Drucken, Kopieren und Bearbeiten. Die Datei wird nie hochgeladen.',
  'tool.pdf-protect.keywords':
    'pdf passwort schützen verschlüsseln entschlüsseln entsperren sperren entfernen sicherheit aes berechtigungen einschränkungen',
  'tool.pdf-metadata.name': 'PDF-Metadaten',
  'tool.pdf-metadata.description':
    'Sieh, was ein PDF über sich selbst verrät: Titel, Autor, Programm, Datum, XMP-Block und private Daten. Bearbeite diese Angaben oder entferne sie alle. Die Datei wird nie hochgeladen.',
  'tool.pdf-metadata.keywords':
    'pdf metadaten eigenschaften titel autor betreff stichwörter xmp info entfernen löschen bereinigen datenschutz anonymisieren bearbeiten',
  'tool.pdf-compress.name': 'PDF komprimieren',
  'tool.pdf-compress.description':
    'Ein PDF verkleinern: Die Bilder darin werden auf die Auflösung reduziert, in der sie angezeigt werden, und neu gespeichert, in drei Stärken von bester Qualität bis kleinster Datei. Die Datei wird nie hochgeladen.',
  'tool.pdf-compress.keywords':
    'pdf komprimieren verkleinern kleiner größe scan gescannt email anhang optimieren dpi jpeg',
  'tool.image-edit.name': 'Bilder skalieren, zuschneiden, drehen',
  'tool.image-edit.description':
    'Bilder verkleinern oder vergrößern, den gewünschten Ausschnitt wählen, drehen und spiegeln. Ein Bild oder viele auf einmal (viele kommen als ein ZIP). JPEG, PNG, WebP, GIF und BMP gehen hinein; PNG, JPG und WebP kommen heraus. Die Bilder werden in deinem Browser bearbeitet, und die gespeicherten Dateien tragen keine Metadaten wie Ort oder Kamera.',
  'tool.image-edit.keywords':
    'bild foto skalieren größe ändern zuschneiden ausschnitt drehen spiegeln verkleinern vergrößern jpg jpeg png webp gif bmp stapel zip',
  'tool.image-convert.name': 'Bilder konvertieren und komprimieren',
  'tool.image-convert.description':
    'Bilder als PNG, JPG, WebP oder AVIF speichern, die Dateien verkleinern und alles entfernen, was Kamera oder Handy hineingeschrieben haben: Ort, Gerät, Zeit und Farbprofil. Ein Bild oder viele auf einmal (viele kommen als ein ZIP), mit der Größe vorher und nachher und einem Bild davon, was sich geändert hat. Alles geschieht in deinem Browser.',
  'tool.image-convert.keywords':
    'bild foto konvertieren umwandeln komprimieren verkleinern dateigröße optimieren png jpg jpeg webp avif exif gps metadaten entfernen löschen datenschutz bereinigen anonymisieren stapel zip',
  'tool.color.name': 'Farbwähler',
  'tool.color.description':
    'Farbe wählen und als HEX, RGB, HSL, OKLCH oder CMYK kopieren. Kontrast zweier Farben prüfen und eine Palette aus einem Bild ziehen.',
  'tool.color.keywords': 'farbe farbwähler hex rgb hsl oklch cmyk kontrast wcag palette',
  'tool.unit-converter.name': 'Einheitenumrechner',
  'tool.unit-converter.description':
    'Länge, Masse, Temperatur, Daten, Zeit, Geschwindigkeit, Fläche und Volumen umrechnen. Einheit suchen und Genauigkeit einstellen.',
  'tool.unit-converter.keywords':
    'umrechnen umrechnung einheit länge masse gewicht temperatur daten bytes zeit geschwindigkeit fläche volumen',
  'tool.copied': '{value} kopiert',
  'tool.copy': 'Kopieren',
  'tool.download': 'Herunterladen',
  'tool.downloadStarted': 'Download gestartet',
  'tool.downloadFailed': 'Datei konnte nicht gespeichert werden.',
  'tool.copyFailed': 'Kopieren nicht möglich. Text markieren und von Hand kopieren.',

  'tool.cron.name': 'CRON-Ausdruck',
  'tool.cron.description':
    'CRON-Ausdruck (5, 6 oder 7 Felder) prüfen, in Klartext lesen und sehen, wann er als Nächstes läuft, in jeder Zeitzone.',
  'tool.cron.keywords':
    'cron crontab zeitplan ausdruck quartz erklären nächste ausführung zeitzone scheduler',
  'tool.user-agent.name': 'User-Agent-Parser',
  'tool.user-agent.description':
    'Einen User-Agent-String in Browser, Engine, Betriebssystem und Gerät zerlegen oder den eigenen auslesen.',
  'tool.user-agent.keywords':
    'user agent useragent ua browser betriebssystem gerät engine parser bot crawler',

  'tool.hash.name': 'Hash und Prüfsumme',
  'tool.hash.description':
    'SHA-1, SHA-256, SHA-384 und SHA-512 von einem Text oder einer beliebig großen Datei berechnen und das Ergebnis mit einer vorgegebenen Prüfsumme vergleichen.',
  'tool.hash.keywords':
    'hash prüfsumme checksumme sha sha1 sha256 sha384 sha512 digest datei integrität prüfen download vergleichen',

  'tool.jwt.name': 'JWT-Decoder',
  'tool.jwt.description':
    'Header und Payload eines JSON Web Tokens lesen, sehen, wann es abläuft, und die Signatur mit einem eingefügten Schlüssel prüfen. Das Token verlässt deinen Browser nie.',
  'tool.jwt.keywords':
    'jwt json web token dekodieren decoder claims header payload signatur prüfen verifizieren hmac rsa ecdsa bearer exp',

  'tool.timestamp.name': 'Zeitstempel-Umrechner',
  'tool.timestamp.description':
    'Epoch-Sekunden oder -Millisekunden in ein lesbares Datum umrechnen oder ein ISO-8601-Datum in eine Epoch-Zahl, in jeder Zeitzone.',
  'tool.timestamp.keywords':
    'zeitstempel timestamp epoch unix zeit sekunden millisekunden iso 8601 datum zeitzone utc umrechnen datetime',

  'tool.url.name': 'URL-Kodierer und -Parser',
  'tool.url.description':
    'Text für die Verwendung in einer URL prozentkodieren oder dekodieren und eine URL in Schema, Host, Pfad, Query-Parameter und Fragment zerlegen.',
  'tool.url.keywords':
    'url uri kodieren dekodieren prozent escape query string parameter parsen host pfad fragment urlencode',

  'tool.regex.name': 'Regex-Tester',
  'tool.regex.description':
    'Einen regulären Ausdruck an eigenem Text ausprobieren: alle Treffer und Gruppen sehen, Flags setzen und das Muster Teil für Teil erklärt bekommen. Ein Muster, das sich festläuft, wird gestoppt.',
  'tool.regex.keywords':
    'regex regexp regulärer ausdruck muster treffer gruppen flags testen erklären lookahead backtracking',

  'tool.password.name': 'Passwortgenerator',
  'tool.password.description':
    'Starke Zufallspasswörter mit dem sicheren Zufallsgenerator deines Browsers erzeugen und sehen, wie viele Bit Entropie sie haben.',
  'tool.password.keywords':
    'passwort kennwort generator zufall sicher stark entropie sonderzeichen zeichen länge',

  'tool.json-yaml-xml.name': 'JSON-, YAML- und XML-Konverter',
  'tool.json-yaml-xml.description':
    'Wandle JSON, YAML und XML im Browser ineinander um. Ist ein Dokument fehlerhaft, siehst du wo und warum. Wähle die Einrückung, sortiere die Schlüssel, und ein großes Dokument wird im Hintergrund umgewandelt.',
  'tool.json-yaml-xml.keywords':
    'json yaml yml xml konvertieren konverter umwandeln umformen attribute dokument format',

  'tool.json-formatter.name': 'JSON-Formatierer und -Prüfer',
  'tool.json-formatter.description':
    'JSON formatieren, prüfen und minimieren, Schlüssel sortieren und den Pfad jedes Werts finden. Kommentare und JSON5 werden bei der Eingabe akzeptiert, und jeder Fehler nennt Zeile und Spalte.',
  'tool.json-formatter.keywords':
    'json formatieren formatierer verschönern prüfen validieren validator minimieren minify sortieren schlüssel pfad json5 kommentare lint',

  'tool.base64.name': 'Base64-Kodierer und -Dekodierer',
  'tool.base64.description':
    'Text oder eine Datei in Base64 kodieren und zurück dekodieren: URL-sicheres Alphabet, ohne Padding, mit Zeilenumbrüchen und als Data-URI. Alles passiert im Browser; eine Datei wird nie hochgeladen.',
  'tool.base64.keywords':
    'base64 kodieren dekodieren encoder decoder data uri url sicher mime pem binär datei text umwandeln',

  'tool.markdown.name': 'Markdown-Vorschau',
  'tool.markdown.description':
    'Schreibe Markdown und sieh es daneben gerendert, mit GitHub-Tabellen, Aufgabenlisten und Durchstreichen. Das Ergebnis ist von Skripten befreit und lädt nie ein Bild aus dem Internet. Kopiere es als HTML.',
  'tool.markdown.keywords':
    'markdown md vorschau rendern html github gfm tabelle aufgabenliste readme bereinigen kopieren',

  'tool.sql-formatter.name': 'SQL-Formatierer',
  'tool.sql-formatter.description':
    'SQL so setzen, dass man es lesen kann: eine Klausel pro Zeile, die Schlüsselwörter in der Schreibweise deiner Wahl, verschachtelte Abfragen eingerückt. Wähle einen Dialekt, oder schreibe alles wieder in eine Zeile.',
  'tool.sql-formatter.keywords':
    'sql formatieren formatierer verschönern minimieren abfrage select postgres postgresql mysql sqlite oracle sql server t-sql schlüsselwörter großschreibung',

  'tool.lorem.name': 'Lorem-ipsum-Generator',
  'tool.lorem.description':
    'Platzhaltertext für ein Layout: Wörter, Sätze oder Absätze, auf Wunsch mit dem klassischen Anfang.',
  'tool.lorem.keywords':
    'lorem ipsum platzhalter blindtext dummytext fülltext absätze sätze wörter generator',

  'tool.uuid.name': 'UUID-Generator',
  'tool.uuid.description':
    'Zufällige UUIDs (Version 4) oder nach Zeit sortierbare (Version 7), beliebig viele auf einmal.',
  'tool.uuid.keywords':
    'uuid guid generator zufall v4 v7 eindeutig kennung bezeichner menge zeitstempel sortierbar',

  'tool.qr.name': 'QR-Code-Generator',
  'tool.qr.description':
    'QR-Code für Text, Link, WLAN-Zugang oder Kontaktkarte als PNG oder SVG. Jeder Code wird vor dem Download auf Lesbarkeit geprüft.',
  'tool.qr.keywords':
    'qr code generator wlan wifi vcard kontakt url link text png svg scannen barcode',

  'tool.diff.name': 'Text-Vergleich',
  'tool.diff.description':
    'Zwei Texte zeilen- oder wortweise vergleichen, nebeneinander oder untereinander, und genau sehen, was sich geändert hat.',
  'tool.diff.keywords':
    'diff vergleichen vergleich unterschied änderungen text zeilen wörter nebeneinander untereinander',

  'tool.textops.name': 'Textwerkzeuge',
  'tool.textops.description':
    'Groß-/Kleinschreibung ändern, sortieren, doppelte Zeilen entfernen, trimmen, Zeilen nummerieren, suchen und ersetzen (auch mit Regex), Slugs bilden und Zeichen, Wörter und Zeilen zählen.',
  'tool.textops.keywords':
    'textwerkzeuge groß kleinschreibung sortieren zeilen duplikate doppelte entfernen trimmen zeilennummern suchen ersetzen regex slug zählen zeichen wörter',

  'tool.subnet.name': 'Subnetz-Rechner',
  'tool.subnet.description':
    'Netz, Broadcast-Adresse, Host-Bereich und Masken eines IPv4- oder IPv6-Netzes berechnen, in Subnetze teilen, Netze und Bereiche zusammenfassen und prüfen, ob eine Adresse in einem Netz liegt.',
  'tool.subnet.keywords':
    'subnetz subnet rechner cidr ipv4 ipv6 netzmaske wildcard broadcast präfix netz bereich host teilen zusammenfassen supernetz aggregieren enthalten mapped',

  'tool.mac.name': 'MAC-Adresse',
  'tool.mac.description':
    'Eine MAC-Adresse in jeder Schreibweise lesen und in den anderen ausgeben, sehen ob sie Unicast oder Multicast und universell oder lokal verwaltet ist, und ihr OUI-Präfix erhalten. Herstellernamen kommen nur aus IEEE-Listen, die du selbst lädst.',
  'tool.mac.keywords':
    'mac adresse ethernet oui hersteller vendor lookup eui-48 eui-64 multicast unicast lokal verwaltet universell format doppelpunkt bindestrich cisco ieee',

  'tool.image-background.name': 'Bildhintergrund entfernen',
  'tool.image-background.description':
    'Den Hintergrund eines Bildes ausschneiden und das Motiv als transparentes PNG speichern. Ein kleines KI-Modell arbeitet in deinem Browser; der erste Schnitt lädt es einmal herunter, und dein Bild wird nie hochgeladen.',
  'tool.image-background.keywords':
    'hintergrund entfernen freistellen freisteller transparent png motiv ki modell u2net onnx foto ausschneiden isolieren',

  'tool.image-pixelate.name': 'Pixelart-Filter',
  'tool.image-pixelate.description':
    'Ein Bild in Pixelart verwandeln: Wähle, aus wie vielen Blöcken es besteht, begrenze die Farben, nimm auf Wunsch Dithering dazu und speichere das Ergebnis als PNG. Dasselbe Bild mit denselben Einstellungen gibt immer dasselbe Ergebnis.',
  'tool.image-pixelate.keywords':
    'pixelart pixel art pixelieren retro 8-bit sprite dithering palette farben begrenzen blöcke mosaik niedrige auflösung png floyd steinberg bayer',
};
