import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the account pages (`src/account`): the source of the keys. They load with the pages. */
export const en = {
  'login.title': 'Sign in',
  'login.name': 'Login name or e-mail address',
  'login.nameMissing': 'Enter your login name or e-mail address.',
  'login.password': 'Password',
  'login.passwordMissing': 'Enter your password.',
  'login.submit': 'Sign in',
  'login.working': 'Signing in',
  'login.secondStep': 'Confirm it is you',
  'login.totp': 'Code from your authenticator app',
  'login.totpHint': 'Six digits.',
  'login.totpForm': 'The code has six digits.',
  'login.recovery': 'Recovery code',
  'login.recoveryHint': 'Each recovery code works once.',
  'login.recoveryForm': 'A recovery code has 16 letters and digits.',
  'login.confirm': 'Confirm',
  'login.useRecovery': 'Use a recovery code',
  'login.useTotp': 'Use the authenticator app',
  'login.restart': 'Start again',
  'login.invalid': 'The login name or the password is wrong.',
  'login.invalidCode':
    'This code does not work. Try a new one, or start again: a sign-in ends after five minutes or five wrong codes.',
  'login.wait': 'Too many attempts. Wait a moment, then try again.',
  'login.wait.seconds': {
    one: 'Too many attempts. Wait {count} second, then try again.',
    other: 'Too many attempts. Wait {count} seconds, then try again.',
  },
  'login.wait.minutes': {
    one: 'Too many attempts. Wait {count} minute, then try again.',
    other: 'Too many attempts. Wait {count} minutes, then try again.',
  },
  'login.wait.hours': {
    one: 'Too many attempts. Wait {count} hour, then try again.',
    other: 'Too many attempts. Wait {count} hours, then try again.',
  },
  'login.orRecovery': 'A recovery code may work before that.',
  'login.locked':
    'The authenticator app is locked after too many wrong codes. Use a recovery code.',
  'login.codesLeft': {
    one: 'You used a recovery code. {count} is left.',
    other: 'You used a recovery code. {count} are left.',
  },
  'login.refused': 'The server refused the request. Reload the page and try again.',
  'login.unreachable': 'The server does not answer. Check the connection and try again.',
  'account.title': 'Account',
  'account.checking': 'Checking who is signed in',
  'account.signedInAs': 'Signed in as',
  'account.since': 'Since',
  'account.signOut': 'Sign out',
  'account.signOutEverywhere': 'Sign out everywhere',
  'account.everywhereHint':
    'Ends the sessions of all your browsers and devices. API tokens stay valid.',
  'account.signingOut': 'Signing out',
  'account.signedOut': 'You are signed out.',
  'account.signedOutEverywhere': {
    one: 'You are signed out. {count} session was ended.',
    other: 'You are signed out. {count} sessions were ended.',
  },
  'account.noSession':
    'This browser was signed out already, so your other sessions were not ended. Sign in to end them.',
  'account.signOutUnreachable': 'The server does not answer. You may still be signed in.',
  'account.signOutRefused': 'The server refused the request. You are still signed in.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'login.title': 'Anmelden',
  'login.name': 'Anmeldename oder E-Mail-Adresse',
  'login.nameMissing': 'Gib deinen Anmeldenamen oder deine E-Mail-Adresse ein.',
  'login.password': 'Passwort',
  'login.passwordMissing': 'Gib dein Passwort ein.',
  'login.submit': 'Anmelden',
  'login.working': 'Anmeldung läuft',
  'login.secondStep': 'Bestätige, dass du es bist',
  'login.totp': 'Code aus deiner Authenticator-App',
  'login.totpHint': 'Sechs Ziffern.',
  'login.totpForm': 'Der Code hat sechs Ziffern.',
  'login.recovery': 'Wiederherstellungscode',
  'login.recoveryHint': 'Jeder Wiederherstellungscode gilt einmal.',
  'login.recoveryForm': 'Ein Wiederherstellungscode hat 16 Buchstaben und Ziffern.',
  'login.confirm': 'Bestätigen',
  'login.useRecovery': 'Wiederherstellungscode verwenden',
  'login.useTotp': 'Authenticator-App verwenden',
  'login.restart': 'Von vorn beginnen',
  'login.invalid': 'Der Anmeldename oder das Passwort ist falsch.',
  'login.invalidCode':
    'Dieser Code gilt nicht. Versuche einen neuen oder beginne von vorn: Eine Anmeldung endet nach fünf Minuten oder fünf falschen Codes.',
  'login.wait': 'Zu viele Versuche. Warte einen Moment und versuche es dann noch einmal.',
  'login.wait.seconds': {
    one: 'Zu viele Versuche. Warte {count} Sekunde und versuche es dann noch einmal.',
    other: 'Zu viele Versuche. Warte {count} Sekunden und versuche es dann noch einmal.',
  },
  'login.wait.minutes': {
    one: 'Zu viele Versuche. Warte {count} Minute und versuche es dann noch einmal.',
    other: 'Zu viele Versuche. Warte {count} Minuten und versuche es dann noch einmal.',
  },
  'login.wait.hours': {
    one: 'Zu viele Versuche. Warte {count} Stunde und versuche es dann noch einmal.',
    other: 'Zu viele Versuche. Warte {count} Stunden und versuche es dann noch einmal.',
  },
  'login.orRecovery': 'Ein Wiederherstellungscode geht eventuell schon vorher.',
  'login.locked':
    'Die Authenticator-App ist nach zu vielen falschen Codes gesperrt. Verwende einen Wiederherstellungscode.',
  'login.codesLeft': {
    one: 'Du hast einen Wiederherstellungscode verwendet. {count} ist noch übrig.',
    other: 'Du hast einen Wiederherstellungscode verwendet. {count} sind noch übrig.',
  },
  'login.refused':
    'Der Server hat die Anfrage abgelehnt. Lade die Seite neu und versuche es noch einmal.',
  'login.unreachable':
    'Der Server antwortet nicht. Prüfe die Verbindung und versuche es noch einmal.',
  'account.title': 'Konto',
  'account.checking': 'Anmeldung wird geprüft',
  'account.signedInAs': 'Angemeldet als',
  'account.since': 'Seit',
  'account.signOut': 'Abmelden',
  'account.signOutEverywhere': 'Überall abmelden',
  'account.everywhereHint':
    'Beendet die Sitzungen aller deiner Browser und Geräte. API-Tokens bleiben gültig.',
  'account.signingOut': 'Abmeldung läuft',
  'account.signedOut': 'Du bist abgemeldet.',
  'account.signedOutEverywhere': {
    one: 'Du bist abgemeldet. {count} Sitzung wurde beendet.',
    other: 'Du bist abgemeldet. {count} Sitzungen wurden beendet.',
  },
  'account.noSession':
    'Dieser Browser war schon abgemeldet, deine anderen Sitzungen wurden deshalb nicht beendet. Melde dich an, um sie zu beenden.',
  'account.signOutUnreachable': 'Der Server antwortet nicht. Du bist vielleicht noch angemeldet.',
  'account.signOutRefused': 'Der Server hat die Anfrage abgelehnt. Du bist noch angemeldet.',
};

export const messages = defineMessages(en, de);
export type AccountKey = ScopeKey<typeof messages>;
export const t = messages.t;
