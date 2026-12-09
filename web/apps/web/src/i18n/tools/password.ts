import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the password tool: the source of the keys. */
export const en = {
  'password.length': 'Length',
  'password.lengthHint': 'From {min} to {max} characters.',
  'password.lengthError': 'Enter a whole number from {min} to {max}.',
  'password.kinds': 'Characters to use',
  'password.lower': 'Lowercase letters (a to z)',
  'password.upper': 'Uppercase letters (A to Z)',
  'password.digits': 'Digits (0 to 9)',
  'password.symbols': 'Symbols (!#$%&…)',
  'password.ambiguous': 'Leave out look-alike characters (I l 1 | O 0 o)',
  'password.noSets': 'Choose at least one kind of character.',
  'password.generate': 'Generate a new password',
  'password.result': 'Your password',
  'password.copy': 'Copy password',
  'password.copiedValue': 'the password',
  'password.entropy': 'Entropy: {bits} bits · {strength} · {pool} possible characters',
  'password.strength.weak': 'weak',
  'password.strength.fair': 'fair',
  'password.strength.strong': 'strong',
  'password.strength.veryStrong': 'very strong',
  'password.announce': 'New password ready. Entropy {bits} bits, {strength}.',
  'password.note':
    'Made here, in your browser, from its secure random number generator. It is not stored or sent anywhere, and it is gone when you leave this page. The entropy counts every password the settings above can make.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'password.length': 'Länge',
  'password.lengthHint': 'Von {min} bis {max} Zeichen.',
  'password.lengthError': 'Gib eine ganze Zahl von {min} bis {max} ein.',
  'password.kinds': 'Zu verwendende Zeichen',
  'password.lower': 'Kleinbuchstaben (a bis z)',
  'password.upper': 'Großbuchstaben (A bis Z)',
  'password.digits': 'Ziffern (0 bis 9)',
  'password.symbols': 'Sonderzeichen (!#$%&…)',
  'password.ambiguous': 'Verwechselbare Zeichen weglassen (I l 1 | O 0 o)',
  'password.noSets': 'Wähle mindestens eine Zeichenart.',
  'password.generate': 'Neues Passwort erzeugen',
  'password.result': 'Dein Passwort',
  'password.copy': 'Passwort kopieren',
  'password.copiedValue': 'das Passwort',
  'password.entropy': 'Entropie: {bits} Bit · {strength} · {pool} mögliche Zeichen',
  'password.strength.weak': 'schwach',
  'password.strength.fair': 'mittel',
  'password.strength.strong': 'stark',
  'password.strength.veryStrong': 'sehr stark',
  'password.announce': 'Neues Passwort fertig. Entropie {bits} Bit, {strength}.',
  'password.note':
    'Hier im Browser mit dessen sicherem Zufallsgenerator erzeugt. Es wird nicht gespeichert oder irgendwohin gesendet und ist weg, sobald du die Seite verlässt. Die Entropie zählt alle Passwörter, die die Einstellungen oben erzeugen können.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
