import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as account } from './account.ts';

/** English texts of the page of the second factor (`src/account/second-factor`): the source of the keys. */
export const en = {
  'factor.title': 'Second factor',
  'factor.checking': 'Checking the second factor',
  'factor.working': 'One moment',
  'factor.cancel': 'Cancel',
  'factor.isOff': 'The second factor is off',
  'factor.isPending': 'The set-up is not finished',
  'factor.isOn': 'The second factor is on',
  'factor.offWhat':
    'With it, a sign-in needs a code from an authenticator app on your phone besides the password.',
  'factor.pendingWhat':
    'A set-up was started, and its secret is shown only once. Start again: the earlier secret stops working then. A sign-in still needs only the password.',
  'factor.onEffect':
    'When you turn it on, your sessions in other browsers and on other devices end. API tokens stay valid.',
  'factor.setUp': 'Set up',
  'factor.startAgain': 'Start the set-up again',
  'factor.since': 'On since {date}.',
  'factor.codesLeft': {
    one: '{count} recovery code is left.',
    other: '{count} recovery codes are left.',
  },
  'factor.fewCodes': 'Make new ones soon: without your phone, a recovery code is the only way in.',
  'factor.failed': {
    one: '{count} wrong code since the last right one. If that was not you, change your password.',
    other:
      '{count} wrong codes since the last right one. If that was not you, change your password.',
  },
  'factor.newCodes': 'New recovery codes',
  'factor.turnOff': 'Turn off',
  'factor.askCodes': 'Make new recovery codes?',
  'factor.askCodesWhat':
    'You get ten new codes. Every earlier code stops working at once. Your sessions and API tokens stay as they are.',
  'factor.makeCodes': 'Make new codes',
  'factor.askOff': 'Turn the second factor off?',
  'factor.askOffWhat':
    'A sign-in then needs only your password. The authenticator app and the recovery codes stop working, and your sessions in other browsers and on other devices end. API tokens stay valid.',
  'factor.offDone': 'The second factor is off. Your other sessions have ended.',
  'factor.onDone': 'The second factor is on. Your other sessions have ended.',
  'factor.confirmTitle': 'Enter your password again',
  'factor.confirmWhy': 'This change needs a confirmation that is less than five minutes old.',
  'factor.enrolTitle': 'Connect your authenticator app',
  'factor.scan': 'Scan this code with the app.',
  'factor.qr':
    'QR code with the secret for the authenticator app. The same secret follows as text.',
  'factor.typeIt': 'Or type this secret into the app. The account is listed there under {issuer}.',
  'factor.copySecret': 'Copy the secret',
  'factor.theSecret': 'the secret',
  'factor.enterCode': 'Then enter the code the app shows. You have 15 minutes.',
  'factor.turnOn': 'Turn on',
  'factor.codeWrong':
    'This code does not work. Check the clock of your phone and enter the current code. If you started the set-up again somewhere else, cancel here and start again.',
  'factor.cancelNote':
    'Until you enter a code, nothing changes. A set-up that is not finished ends by itself.',
  'factor.check': 'Check now',
  'factor.codesTitle': 'Save your recovery codes',
  'factor.codesOnce':
    'Each code works once in place of the app or a passkey, for example when your phone is lost. They are shown only now: when you leave this page, they are gone. Keep them where you find them without your phone.',
  'factor.copyCodes': 'Copy the recovery codes',
  'factor.theCodes': 'the recovery codes',
  'factor.downloadCodes': 'Download the recovery codes',
  'factor.fileTitle': 'Recovery codes of {login} at {host}, each works once',
  'factor.codesSaved': 'I have saved them',
  'factor.codesNotSeen':
    'The second factor is on, but its recovery codes were not shown. Make new ones now.',
  'factor.lastFactor':
    'Nothing was changed: this is the last second factor that works at this address, and you have no recovery code left. Make new recovery codes first, or remove the passkey that does not work any more.',
  'factor.changed':
    'This was changed in the meantime, in another tab or on another device. This is how it is now.',
  'factor.appUnavailable':
    'The server cannot set up authenticator apps at the moment. Nothing was changed. Try again later.',
  'factor.expired':
    'This set-up has ended: it waited too long, or it was started again somewhere else. Start again.',
  'factor.again':
    'Nothing was changed, because your session was renewed in another tab. Try again.',
  'factor.signedOut': 'Your session has ended. Sign in and look at the second factor again.',
  'factor.lostEnrol': 'The server did not answer, so the set-up did not start here. Try again.',
  'factor.lostCodes':
    'The server did not answer. Your earlier recovery codes may have stopped working. Make new ones again.',
  'factor.lostOff': 'The server did not answer, so look here whether the second factor is off.',
  'factor.lostConfirm':
    'The server did not answer, so it is not certain that the second factor is on. Check now, and do not remove the entry from your app.',
  'factor.lostConfirmLogin':
    'The second factor may be on, and its recovery codes were not shown. Sign in, with a code from your app if you are asked for one, and make new recovery codes.',
  'factor.notYet': 'The code did not arrive. Enter the current code of the app.',
  'factor.confirmProvider':
    'Or sign in at the sign-in provider once more. You leave this page and come back to it; then start the change again.',
  'factor.providerSilent':
    'The sign-in provider does not answer. Try again in a moment, or confirm in another way.',
  'factor.providerOff':
    'The sign-in provider cannot confirm this account any more. Confirm in another way.',
  'factor.noStorage':
    'This browser does not let the page keep anything in this tab, so it could not finish the confirmation when you come back from the sign-in provider. Confirm in another way, or allow this site to store data.',
  'factor.confirmOr': 'Or without the password:',
  'factor.appOff': 'The authenticator app is off',
  'factor.appOffWhat':
    'Your account has a passkey, so a sign-in needs more than the password already. An app is one more way to confirm.',
  'factor.appPendingWhat':
    'A set-up was started, and its secret is shown only once. Start again: the earlier secret stops working then.',
  'factor.appReplaces': 'You get new recovery codes then, and the ones you have stop working.',
  'factor.askAppOff': 'Turn the authenticator app off?',
  'factor.askAppOffWhat':
    'Your passkeys and the recovery codes keep working. Your sessions in other browsers and on other devices end. API tokens stay valid.',
  'factor.appOffDone': 'The authenticator app is off. Your other sessions have ended.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'factor.title': 'Zweiter Faktor',
  'factor.checking': 'Der zweite Faktor wird geprüft',
  'factor.working': 'Einen Moment',
  'factor.cancel': 'Abbrechen',
  'factor.isOff': 'Der zweite Faktor ist aus',
  'factor.isPending': 'Die Einrichtung ist nicht abgeschlossen',
  'factor.isOn': 'Der zweite Faktor ist an',
  'factor.offWhat':
    'Mit ihm braucht eine Anmeldung außer dem Passwort einen Code aus einer Authenticator-App auf deinem Handy.',
  'factor.pendingWhat':
    'Eine Einrichtung wurde begonnen, und ihr Geheimnis wird nur einmal gezeigt. Beginne von vorn: Das frühere Geheimnis gilt dann nicht mehr. Eine Anmeldung braucht weiterhin nur das Passwort.',
  'factor.onEffect':
    'Wenn du ihn einschaltest, enden deine Sitzungen in anderen Browsern und auf anderen Geräten. API-Tokens bleiben gültig.',
  'factor.setUp': 'Einrichten',
  'factor.startAgain': 'Einrichtung neu beginnen',
  'factor.since': 'An seit {date}.',
  'factor.codesLeft': {
    one: '{count} Wiederherstellungscode ist übrig.',
    other: '{count} Wiederherstellungscodes sind übrig.',
  },
  'factor.fewCodes':
    'Erstelle bald neue: Ohne dein Handy ist ein Wiederherstellungscode der einzige Weg hinein.',
  'factor.failed': {
    one: '{count} falscher Code seit dem letzten richtigen. Wenn du das nicht warst, ändere dein Passwort.',
    other:
      '{count} falsche Codes seit dem letzten richtigen. Wenn du das nicht warst, ändere dein Passwort.',
  },
  'factor.newCodes': 'Neue Wiederherstellungscodes',
  'factor.turnOff': 'Ausschalten',
  'factor.askCodes': 'Neue Wiederherstellungscodes erstellen?',
  'factor.askCodesWhat':
    'Du bekommst zehn neue Codes. Alle früheren gelten sofort nicht mehr. Deine Sitzungen und API-Tokens bleiben, wie sie sind.',
  'factor.makeCodes': 'Neue Codes erstellen',
  'factor.askOff': 'Den zweiten Faktor ausschalten?',
  'factor.askOffWhat':
    'Eine Anmeldung braucht dann nur noch dein Passwort. Die Authenticator-App und die Wiederherstellungscodes gelten nicht mehr, und deine Sitzungen in anderen Browsern und auf anderen Geräten enden. API-Tokens bleiben gültig.',
  'factor.offDone': 'Der zweite Faktor ist aus. Deine anderen Sitzungen sind beendet.',
  'factor.onDone': 'Der zweite Faktor ist an. Deine anderen Sitzungen sind beendet.',
  'factor.confirmTitle': 'Gib dein Passwort noch einmal ein',
  'factor.confirmWhy':
    'Diese Änderung braucht eine Bestätigung, die nicht älter als fünf Minuten ist.',
  'factor.enrolTitle': 'Verbinde deine Authenticator-App',
  'factor.scan': 'Scanne diesen Code mit der App.',
  'factor.qr':
    'QR-Code mit dem Geheimnis für die Authenticator-App. Dasselbe Geheimnis folgt als Text.',
  'factor.typeIt': 'Oder tippe dieses Geheimnis in die App. Das Konto steht dort unter {issuer}.',
  'factor.copySecret': 'Geheimnis kopieren',
  'factor.theSecret': 'Geheimnis',
  'factor.enterCode': 'Gib dann den Code ein, den die App zeigt. Du hast 15 Minuten.',
  'factor.turnOn': 'Einschalten',
  'factor.codeWrong':
    'Dieser Code gilt nicht. Prüfe die Uhr deines Handys und gib den aktuellen Code ein. Wenn du die Einrichtung anderswo neu begonnen hast, brich hier ab und beginne von vorn.',
  'factor.cancelNote':
    'Bis du einen Code eingibst, ändert sich nichts. Eine nicht abgeschlossene Einrichtung endet von selbst.',
  'factor.check': 'Jetzt prüfen',
  'factor.codesTitle': 'Sichere deine Wiederherstellungscodes',
  'factor.codesOnce':
    'Jeder Code gilt einmal anstelle der App oder eines Passkeys, zum Beispiel wenn dein Handy weg ist. Sie werden nur jetzt gezeigt: Wenn du diese Seite verlässt, sind sie weg. Bewahre sie so auf, dass du sie ohne dein Handy findest.',
  'factor.copyCodes': 'Wiederherstellungscodes kopieren',
  'factor.theCodes': 'Wiederherstellungscodes',
  'factor.downloadCodes': 'Wiederherstellungscodes herunterladen',
  'factor.fileTitle': 'Wiederherstellungscodes von {login} bei {host}, jeder gilt einmal',
  'factor.codesSaved': 'Ich habe sie gesichert',
  'factor.codesNotSeen':
    'Der zweite Faktor ist an, aber seine Wiederherstellungscodes wurden nicht gezeigt. Erstelle jetzt neue.',
  'factor.lastFactor':
    'Nichts wurde geändert: Das ist der letzte zweite Faktor, der unter dieser Adresse funktioniert, und du hast keinen Wiederherstellungscode mehr. Erstelle zuerst neue Wiederherstellungscodes, oder entferne den Passkey, der nicht mehr funktioniert.',
  'factor.changed':
    'Das wurde inzwischen in einem anderen Tab oder auf einem anderen Gerät geändert. So ist der Stand jetzt.',
  'factor.appUnavailable':
    'Der Server kann gerade keine Authenticator-App einrichten. Es wurde nichts geändert. Versuche es später noch einmal.',
  'factor.expired':
    'Diese Einrichtung ist beendet: Sie hat zu lange gewartet oder wurde anderswo neu begonnen. Beginne von vorn.',
  'factor.again':
    'Es wurde nichts geändert, weil deine Sitzung in einem anderen Tab erneuert wurde. Versuche es noch einmal.',
  'factor.signedOut':
    'Deine Sitzung ist beendet. Melde dich an und sieh dir den zweiten Faktor noch einmal an.',
  'factor.lostEnrol':
    'Der Server hat nicht geantwortet, die Einrichtung wurde hier deshalb nicht begonnen. Versuche es noch einmal.',
  'factor.lostCodes':
    'Der Server hat nicht geantwortet. Deine früheren Wiederherstellungscodes gelten vielleicht nicht mehr. Erstelle noch einmal neue.',
  'factor.lostOff':
    'Der Server hat nicht geantwortet. Sieh hier nach, ob der zweite Faktor aus ist.',
  'factor.lostConfirm':
    'Der Server hat nicht geantwortet, es ist also nicht sicher, dass der zweite Faktor an ist. Prüfe es jetzt und entferne den Eintrag nicht aus deiner App.',
  'factor.lostConfirmLogin':
    'Der zweite Faktor ist vielleicht an, und seine Wiederherstellungscodes wurden nicht gezeigt. Melde dich an, mit einem Code aus deiner App, wenn danach gefragt wird, und erstelle neue Wiederherstellungscodes.',
  'factor.notYet': 'Der Code ist nicht angekommen. Gib den aktuellen Code der App ein.',
  'factor.confirmProvider':
    'Oder melde dich beim Anmeldeanbieter noch einmal an. Du verlässt diese Seite und kommst hierher zurück; beginne die Änderung dann von vorn.',
  'factor.providerSilent':
    'Der Anmeldeanbieter antwortet nicht. Versuch es gleich noch einmal, oder bestätige auf andere Weise.',
  'factor.providerOff':
    'Der Anmeldeanbieter kann dieses Konto nicht mehr bestätigen. Bestätige auf andere Weise.',
  'factor.noStorage':
    'Dieser Browser lässt die Seite in diesem Tab nichts speichern. Deshalb könnte sie die Bestätigung nicht abschließen, wenn du vom Anmeldeanbieter zurückkommst. Bestätige auf andere Weise, oder erlaube dieser Website, Daten zu speichern.',
  'factor.confirmOr': 'Oder ohne das Passwort:',
  'factor.appOff': 'Die Authenticator-App ist aus',
  'factor.appOffWhat':
    'Dein Konto hat einen Passkey, eine Anmeldung braucht also schon mehr als das Passwort. Eine App ist ein weiterer Weg zum Bestätigen.',
  'factor.appPendingWhat':
    'Eine Einrichtung wurde begonnen, und ihr Geheimnis wird nur einmal gezeigt. Beginne von vorn: Das frühere Geheimnis gilt dann nicht mehr.',
  'factor.appReplaces':
    'Du bekommst dann neue Wiederherstellungscodes, und deine jetzigen gelten nicht mehr.',
  'factor.askAppOff': 'Die Authenticator-App ausschalten?',
  'factor.askAppOffWhat':
    'Deine Passkeys und die Wiederherstellungscodes gelten weiter. Deine Sitzungen in anderen Browsern und auf anderen Geräten enden. API-Tokens bleiben gültig.',
  'factor.appOffDone': 'Die Authenticator-App ist aus. Deine anderen Sitzungen sind beendet.',
};

export const messages = defineMessages(en, de, [account]);
export type FactorKey = ScopeKey<typeof messages>;
export const t = messages.t;
