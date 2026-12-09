import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the qr tool: the source of the keys. */
export const en = {
  'qr.content': 'Content',
  'qr.kind': 'What to encode',
  'qr.kind.text': 'Text or URL',
  'qr.kind.wifi': 'Wi-Fi',
  'qr.kind.contact': 'Contact',
  'qr.text': 'Text or URL',
  'qr.textHint': 'Anything up to a few hundred characters scans best.',
  'qr.ssid': 'Network name (SSID)',
  'qr.security': 'Security',
  'qr.security.wpa': 'WPA / WPA2 / WPA3',
  'qr.security.wep': 'WEP',
  'qr.security.none': 'No password',
  'qr.wifiPassword': 'Password',
  'qr.hidden': 'The network is hidden',
  'qr.firstName': 'First name',
  'qr.lastName': 'Last name',
  'qr.organisation': 'Organisation',
  'qr.phone': 'Phone',
  'qr.email': 'E-mail',
  'qr.website': 'Website',
  'qr.options': 'Look',
  'qr.style': 'Style',
  'qr.style.stuffcloud': 'stuffcloud',
  'qr.style.raw': 'Raw (black on white)',
  'qr.ecc': 'Error correction',
  'qr.ecc.H': 'High (H)',
  'qr.ecc.Q': 'Quartile (Q)',
  'qr.ecc.M': 'Medium (M)',
  'qr.ecc.L': 'Low (L)',
  'qr.eccFixed':
    'The stuffcloud style always uses level H: the mascot in the middle needs the room.',
  'qr.size': 'Size of the PNG',
  'qr.result': 'Your QR code',
  'qr.alt': 'QR code. Its content is written below.',
  'qr.scanPassed': 'Scan test passed: a QR reader reads exactly this content from the picture.',
  'qr.ready': 'QR code ready. The scan test passed.',
  'qr.fellBackScan': 'The stuffcloud style did not pass the scan test, so the raw style is shown.',
  'qr.fellBackCapacity':
    'The text is too long for the stuffcloud style (level H), so the raw style at your chosen level is shown.',
  'qr.scanFailed':
    'The code could not be verified by the scan test, so it is not offered. Shorten the content and try again.',
  'qr.tooLong': 'The content is too long for a QR code. Shorten it.',
  'qr.downloadPng': 'Download PNG',
  'qr.downloadSvg': 'Download SVG',
  'qr.savedPng': 'Saved qr-code.png, {size} pixels.',
  'qr.savedSvg': 'Saved qr-code.svg.',
  'qr.encoded': 'Encoded content',
  'qr.need.text': 'Type a text or a link to see the code.',
  'qr.need.ssid': 'Enter the network name to see the code.',
  'qr.need.password': 'Enter the password, or choose “No password”.',
  'qr.need.contact': 'Enter a first name, a last name or an organisation to see the code.',
  'qr.ssidLength': 'A network name has at most {max} bytes.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'qr.content': 'Inhalt',
  'qr.kind': 'Was kodiert werden soll',
  'qr.kind.text': 'Text oder URL',
  'qr.kind.wifi': 'WLAN',
  'qr.kind.contact': 'Kontakt',
  'qr.text': 'Text oder URL',
  'qr.textHint': 'Bis zu einigen hundert Zeichen lässt sich am besten scannen.',
  'qr.ssid': 'Netzwerkname (SSID)',
  'qr.security': 'Sicherheit',
  'qr.security.wpa': 'WPA / WPA2 / WPA3',
  'qr.security.wep': 'WEP',
  'qr.security.none': 'Kein Passwort',
  'qr.wifiPassword': 'Passwort',
  'qr.hidden': 'Das Netzwerk ist versteckt',
  'qr.firstName': 'Vorname',
  'qr.lastName': 'Nachname',
  'qr.organisation': 'Organisation',
  'qr.phone': 'Telefon',
  'qr.email': 'E-Mail',
  'qr.website': 'Website',
  'qr.options': 'Aussehen',
  'qr.style': 'Stil',
  'qr.style.stuffcloud': 'stuffcloud',
  'qr.style.raw': 'Schlicht (schwarz auf weiß)',
  'qr.ecc': 'Fehlerkorrektur',
  'qr.ecc.H': 'Hoch (H)',
  'qr.ecc.Q': 'Viertel (Q)',
  'qr.ecc.M': 'Mittel (M)',
  'qr.ecc.L': 'Niedrig (L)',
  'qr.eccFixed':
    'Der stuffcloud-Stil nutzt immer Stufe H: Das Maskottchen in der Mitte braucht den Platz.',
  'qr.size': 'Größe des PNG',
  'qr.result': 'Dein QR-Code',
  'qr.alt': 'QR-Code. Sein Inhalt steht darunter.',
  'qr.scanPassed': 'Scan-Test bestanden: Ein QR-Leser liest aus dem Bild genau diesen Inhalt.',
  'qr.ready': 'QR-Code fertig. Der Scan-Test wurde bestanden.',
  'qr.fellBackScan':
    'Der stuffcloud-Stil hat den Scan-Test nicht bestanden, deshalb wird der schlichte Stil gezeigt.',
  'qr.fellBackCapacity':
    'Der Text ist zu lang für den stuffcloud-Stil (Stufe H), deshalb wird der schlichte Stil in der gewählten Stufe gezeigt.',
  'qr.scanFailed':
    'Der Code hat den Scan-Test nicht bestanden und wird deshalb nicht angeboten. Kürze den Inhalt und versuche es erneut.',
  'qr.tooLong': 'Der Inhalt ist zu lang für einen QR-Code. Kürze ihn.',
  'qr.downloadPng': 'PNG herunterladen',
  'qr.downloadSvg': 'SVG herunterladen',
  'qr.savedPng': 'qr-code.png gespeichert, {size} Pixel.',
  'qr.savedSvg': 'qr-code.svg gespeichert.',
  'qr.encoded': 'Kodierter Inhalt',
  'qr.need.text': 'Gib einen Text oder Link ein, um den Code zu sehen.',
  'qr.need.ssid': 'Gib den Netzwerknamen ein, um den Code zu sehen.',
  'qr.need.password': 'Gib das Passwort ein oder wähle „Kein Passwort“.',
  'qr.need.contact':
    'Gib einen Vornamen, Nachnamen oder eine Organisation ein, um den Code zu sehen.',
  'qr.ssidLength': 'Ein Netzwerkname hat höchstens {max} Bytes.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
