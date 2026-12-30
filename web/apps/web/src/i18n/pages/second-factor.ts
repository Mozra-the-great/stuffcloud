import { defineMessages } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as account } from './account.ts';

/**
 * English texts of the second factor that several pages need (`src/account/second-factor`: the confirmation of a session,
 * the recovery codes): the source of the keys. Those of its page alone are in `factor-page.ts`.
 */
export const en = {
  'factor.working': 'One moment',
  'factor.cancel': 'Cancel',
  'factor.confirmTitle': 'Enter your password again',
  'factor.confirmWhy': 'This change needs a confirmation that is less than five minutes old.',
  'factor.check': 'Check now',
  'factor.codesTitle': 'Save your recovery codes',
  'factor.codesOnce':
    'Each code works once in place of the app or a passkey, for example when your phone is lost. They are shown only now: when you leave this page, they are gone. Keep them where you find them without your phone.',
  'factor.copyCodes': 'Copy the recovery codes',
  'factor.theCodes': 'the recovery codes',
  'factor.downloadCodes': 'Download the recovery codes',
  'factor.fileTitle': 'Recovery codes of {login} at {host}, each works once',
  'factor.codesSaved': 'I have saved them',
  'factor.providerOnly':
    'Nothing was changed: an admin has restricted your account to the sign-in provider. It cannot have a passkey or an authenticator app of its own here.',
  'factor.lastFactor':
    'Nothing was changed: this is the last second factor that works at this address, and you have no recovery code left. Make new recovery codes first, or remove the passkey that does not work any more.',
  'factor.again':
    'Nothing was changed, because your session was renewed in another tab. Try again.',
  'factor.confirmProvider':
    'Or sign in at the sign-in provider once more. You leave this page and come back to it; then start the change again.',
  'factor.providerSilent':
    'The sign-in provider does not answer. Try again in a moment, or confirm in another way.',
  'factor.providerOff':
    'The sign-in provider cannot confirm this account any more. Confirm in another way.',
  'factor.noStorage':
    'This browser does not let the page keep anything in this tab, so it could not finish the confirmation when you come back from the sign-in provider. Confirm in another way, or allow this site to store data.',
  'factor.confirmOr': 'Or without the password:',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'factor.working': 'Einen Moment',
  'factor.cancel': 'Abbrechen',
  'factor.confirmTitle': 'Gib dein Passwort noch einmal ein',
  'factor.confirmWhy':
    'Diese Änderung braucht eine Bestätigung, die nicht älter als fünf Minuten ist.',
  'factor.check': 'Jetzt prüfen',
  'factor.codesTitle': 'Sichere deine Wiederherstellungscodes',
  'factor.codesOnce':
    'Jeder Code gilt einmal anstelle der App oder eines Passkeys, zum Beispiel wenn dein Handy weg ist. Sie werden nur jetzt gezeigt: Wenn du diese Seite verlässt, sind sie weg. Bewahre sie so auf, dass du sie ohne dein Handy findest.',
  'factor.copyCodes': 'Wiederherstellungscodes kopieren',
  'factor.theCodes': 'Wiederherstellungscodes',
  'factor.downloadCodes': 'Wiederherstellungscodes herunterladen',
  'factor.fileTitle': 'Wiederherstellungscodes von {login} bei {host}, jeder gilt einmal',
  'factor.codesSaved': 'Ich habe sie gesichert',
  'factor.providerOnly':
    'Nichts wurde geändert: Ein Admin hat dein Konto auf den Anmeldeanbieter beschränkt. Einen eigenen Passkey oder eine Authenticator-App kann es hier nicht haben.',
  'factor.lastFactor':
    'Nichts wurde geändert: Das ist der letzte zweite Faktor, der unter dieser Adresse funktioniert, und du hast keinen Wiederherstellungscode mehr. Erstelle zuerst neue Wiederherstellungscodes, oder entferne den Passkey, der nicht mehr funktioniert.',
  'factor.again':
    'Es wurde nichts geändert, weil deine Sitzung in einem anderen Tab erneuert wurde. Versuche es noch einmal.',
  'factor.confirmProvider':
    'Oder melde dich beim Anmeldeanbieter noch einmal an. Du verlässt diese Seite und kommst hierher zurück; beginne die Änderung dann von vorn.',
  'factor.providerSilent':
    'Der Anmeldeanbieter antwortet nicht. Versuch es gleich noch einmal, oder bestätige auf andere Weise.',
  'factor.providerOff':
    'Der Anmeldeanbieter kann dieses Konto nicht mehr bestätigen. Bestätige auf andere Weise.',
  'factor.noStorage':
    'Dieser Browser lässt die Seite in diesem Tab nichts speichern. Deshalb könnte sie die Bestätigung nicht abschließen, wenn du vom Anmeldeanbieter zurückkommst. Bestätige auf andere Weise, oder erlaube dieser Website, Daten zu speichern.',
  'factor.confirmOr': 'Oder ohne das Passwort:',
};

export const messages = defineMessages(en, de, [account]);
export const t = messages.t;
