import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as tokens } from './tokens.ts';

/** English texts of the own sessions (`src/account/sessions`, #512): the source of the keys. */
export const en = {
  'sessions.title': 'Where you are signed in',
  'sessions.about':
    'Every browser in which you are signed in has a session. This server stores neither the browser nor the address, so go by the time and the way of the sign-in.',
  'sessions.checking': 'Loading your sessions',
  'sessions.list': 'Your sessions',
  'sessions.began': 'Signed in {date}',
  'sessions.used': 'Last used {date}, to the minute',
  'sessions.password': 'With the password',
  'sessions.passkey': 'With a passkey',
  'sessions.provider': 'Through the sign-in provider',
  'sessions.current': 'This session',
  'sessions.end': 'End',
  'sessions.endOne': 'End the session from {date}',
  'sessions.ask': 'End the session from {date}?',
  'sessions.askWhat':
    'That browser is signed out at once, also in the middle of an upload. Whoever used it needs your password, a passkey or the sign-in provider to get in again.',
  'sessions.ended': 'The session has ended.',
  'sessions.gone': 'That session had ended already.',
  'sessions.notEnded': 'The server did not answer, and the session is still there. Try again.',
  'sessions.everywhere': 'Somebody else is signed in?',
  'sessions.copied':
    'Whoever copied the cookie of this browser has no entry of their own: they use “This session” together with you. Signing out everywhere ends that too.',
  'sessions.everywhereWhat':
    'This ends every session of your account at once, this one too, without asking for your password. API tokens and edit links stay.',
  'sessions.back': 'Back to your account',
} as const satisfies Readonly<Record<string, Message>>;

export const de: Readonly<Record<keyof typeof en, Message>> = {
  'sessions.title': 'Wo du angemeldet bist',
  'sessions.about':
    'Jeder Browser, in dem du angemeldet bist, hat eine Sitzung. Dieser Server speichert weder den Browser noch die Adresse. Richte dich also nach der Zeit und der Art der Anmeldung.',
  'sessions.checking': 'Deine Sitzungen werden geladen',
  'sessions.list': 'Deine Sitzungen',
  'sessions.began': 'Angemeldet {date}',
  'sessions.used': 'Zuletzt benutzt {date}, auf die Minute genau',
  'sessions.password': 'Mit dem Passwort',
  'sessions.passkey': 'Mit einem Passkey',
  'sessions.provider': 'Über den Anmeldedienst',
  'sessions.current': 'Diese Sitzung',
  'sessions.end': 'Beenden',
  'sessions.endOne': 'Sitzung vom {date} beenden',
  'sessions.ask': 'Sitzung vom {date} beenden?',
  'sessions.askWhat':
    'Dieser Browser ist sofort abgemeldet, auch mitten in einem Upload. Wer ihn benutzt hat, braucht dein Passwort, einen Passkey oder den Anmeldedienst, um wieder hineinzukommen.',
  'sessions.ended': 'Die Sitzung ist beendet.',
  'sessions.gone': 'Diese Sitzung war schon beendet.',
  'sessions.notEnded':
    'Der Server hat nicht geantwortet, und die Sitzung ist noch da. Versuch es noch einmal.',
  'sessions.everywhere': 'Ist jemand anderes angemeldet?',
  'sessions.copied':
    'Wer das Cookie dieses Browsers kopiert hat, hat keinen eigenen Eintrag: Er benutzt „Diese Sitzung“ gemeinsam mit dir. Auch das beendet das Abmelden überall.',
  'sessions.everywhereWhat':
    'Das beendet sofort alle Sitzungen deines Kontos, auch diese, ohne nach deinem Passwort zu fragen. API-Tokens und Bearbeitungslinks bleiben.',
  'sessions.back': 'Zurück zu deinem Konto',
};

export const messages = defineMessages(en, de, [tokens]);
export type SessionsKey = ScopeKey<typeof messages>;
export const t = messages.t;
