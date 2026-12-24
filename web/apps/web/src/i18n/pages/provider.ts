import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as account } from './account.ts';

/** English texts of the way back from the provider (`src/account/provider`): the source of the keys. */
export const en = {
  'provider.title': 'Sign in',
  'provider.working': 'Finishing the sign-in',
  'provider.again': 'Try again',
  'provider.toLogin': 'Back to the sign-in',
  'provider.nothing':
    'There is no sign-in to finish here: this page works once, right after you come back from the sign-in provider. Start again.',
  'provider.denied':
    'The sign-in provider did not let you in, or you cancelled there. Start again, or ask the administrator of this server whether you may sign in.',
  'provider.saysNo':
    'The sign-in provider reported an error. Start again; if it happens again, tell the administrator of this server.',
  'provider.invalid':
    'This sign-in was not accepted. It may have taken more than ten minutes, been used already or been started in another browser: start again. If it happens again, there may be no account for you here, or it is disabled: ask the administrator of this server.',
  'provider.off':
    'This server does not use a sign-in provider any more. Sign in with your password or a passkey.',
  'provider.silent':
    'The sign-in provider does not answer this server. Start again in a moment, or sign in with your password.',
  'provider.refused': 'The server refused the request. Start again.',
  'provider.lost':
    'The server does not answer, so it is not certain that you are signed in. Try again.',
  'provider.nameTitle': 'Choose a login name',
  'provider.nameTaken':
    'You are new here, and somebody has the login name “{name}” already. If that account is yours, do not create a second one: sign in to it as you did before.',
  'provider.nameImpossible':
    'You are new here, and your name at the sign-in provider cannot be a login name of this server.',
  'provider.nameUntil': 'You can try five names, until {time}.',
  'provider.nameTries': 'You can try five names within ten minutes.',
  'provider.nameLost':
    'The server does not answer, so it is not certain that the account was created. Send the form again.',
  'provider.nameOver':
    'This sign-in has ended: it lasts ten minutes and takes five names. Start again. If the account was created after all, that signs you in to it.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'provider.title': 'Anmelden',
  'provider.working': 'Die Anmeldung wird abgeschlossen',
  'provider.again': 'Noch einmal versuchen',
  'provider.toLogin': 'Zurück zur Anmeldung',
  'provider.nothing':
    'Hier ist keine Anmeldung abzuschließen: Diese Seite gilt einmal, direkt nach der Rückkehr vom Anmeldeanbieter. Beginne von vorn.',
  'provider.denied':
    'Der Anmeldeanbieter hat dich nicht hereingelassen, oder du hast dort abgebrochen. Beginne von vorn, oder frag die Administration dieses Servers, ob du dich anmelden darfst.',
  'provider.saysNo':
    'Der Anmeldeanbieter hat einen Fehler gemeldet. Beginne von vorn; passiert es wieder, sag der Administration dieses Servers Bescheid.',
  'provider.invalid':
    'Diese Anmeldung wurde nicht angenommen. Vielleicht hat sie länger als zehn Minuten gedauert, wurde schon benutzt oder in einem anderen Browser begonnen: Beginne von vorn. Passiert es wieder, gibt es hier vielleicht kein Konto für dich, oder es ist gesperrt: Frag die Administration dieses Servers.',
  'provider.off':
    'Dieser Server benutzt keinen Anmeldeanbieter mehr. Melde dich mit deinem Passwort oder einem Passkey an.',
  'provider.silent':
    'Der Anmeldeanbieter antwortet diesem Server nicht. Beginne gleich noch einmal, oder melde dich mit deinem Passwort an.',
  'provider.refused': 'Der Server hat die Anfrage abgelehnt. Beginne von vorn.',
  'provider.lost':
    'Der Server antwortet nicht, es ist also nicht sicher, ob du angemeldet bist. Versuch es noch einmal.',
  'provider.nameTitle': 'Wähle einen Anmeldenamen',
  'provider.nameTaken':
    'Du bist neu hier, und den Anmeldenamen „{name}“ hat schon jemand. Ist das dein Konto, dann erstelle kein zweites: Melde dich dort so an wie bisher.',
  'provider.nameImpossible':
    'Du bist neu hier, und dein Name beim Anmeldeanbieter kann auf diesem Server kein Anmeldename sein.',
  'provider.nameUntil': 'Du kannst fünf Namen versuchen, bis {time}.',
  'provider.nameTries': 'Du kannst innerhalb von zehn Minuten fünf Namen versuchen.',
  'provider.nameLost':
    'Der Server antwortet nicht, es ist also nicht sicher, ob das Konto erstellt wurde. Schick das Formular noch einmal ab.',
  'provider.nameOver':
    'Diese Anmeldung ist beendet: Sie gilt zehn Minuten und für fünf Namen. Beginne von vorn. Wurde das Konto doch erstellt, meldet dich das dort an.',
};

export const messages = defineMessages(en, de, [account]);
export type ProviderKey = ScopeKey<typeof messages>;
export const t = messages.t;
