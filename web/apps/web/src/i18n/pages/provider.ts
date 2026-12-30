import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as account } from './account.ts';

/** English texts of the way back from the provider (`src/account/provider`): the source of the keys. */
export const en = {
  'provider.title': 'Sign in',
  'provider.working': 'Finishing the sign-in',
  'provider.again': 'Try again',
  'provider.toLogin': 'Back to the sign-in',
  'provider.ask':
    'This address wants to finish a sign-in, but none was started in this tab. Go on only if you have just signed in at the sign-in provider yourself. If somebody sent you this address, leave the page. An account cannot be linked this way, and a session not confirmed: start that again on the page where you began.',
  'provider.goOn': 'Finish the sign-in',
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
  'provider.overdue':
    'The provider knows you, but the time for setting up a second factor here is over. The account is locked until an admin of this server releases it.',
  'provider.refused': 'The server refused the request. Start again.',
  'provider.lost':
    'The server does not answer, so it is not certain that you are signed in. Try again.',
  'provider.back': 'Back',
  'provider.confirmTitle': 'Confirm that it is you',
  'provider.confirmed': 'Confirmed. Start the change again within the next five minutes.',
  'provider.invalidHere':
    'The answer of the sign-in provider was not accepted. Nothing was changed. It may have taken more than ten minutes, been used already or belong to somebody else, the provider may not have asked for a new sign-in, or somebody else has signed in here in the meantime. Go back and start again.',
  'provider.offHere': 'This server does not use a sign-in provider now.',
  'provider.silentHere': 'The sign-in provider does not answer this server. Try again in a moment.',
  'provider.lostHere':
    'The server does not answer, so it is not certain that it worked. Go back and look.',
  'provider.reloaded':
    'This page was loaded again before the server had answered, so it is not certain that your session is confirmed. Go back and start the change again.',
  'provider.noLoginTime':
    'Nothing was changed. The sign-in provider does not say when you signed in there, so this server cannot link an account or confirm a session with it. Trying again does not help: tell the administrator of this server.',
  'provider.linkConflict':
    'Nothing was linked: that account of the sign-in provider belongs to another account here, or yours is linked already.',
  'provider.signedOut':
    'Your session here has ended, and nothing was changed. Sign in and start again.',
  'link.title': 'Sign-in provider',
  'link.checking': 'Loading your account',
  'link.about':
    'When your account is linked with one at the sign-in provider of this server, you can sign in through the provider. Your other ways to sign in stay.',
  'link.onlyWay':
    'An admin has restricted your account to the sign-in provider: you can sign in there only, and at least one linked account stays.',
  'link.list': 'Linked accounts',
  'link.none': 'Your account is not linked.',
  'link.usable': 'Signs you in.',
  'link.unusable':
    'Does not sign you in: this server does not use this provider now. When it does again, this link signs in again: unlink it if it is not yours.',
  'link.added': 'Linked {date},',
  'link.used': 'last used {date}.',
  'link.notUsed': 'not used yet.',
  'link.remove': 'Unlink',
  'link.removeOne': 'Unlink {issuer}',
  'link.addWhat':
    'The provider asks you to sign in again, even when somebody is signed in there already: use your own account. Then you come back here and see which account was linked, if the provider names it. Your sessions in other browsers and on other devices end. API tokens stay valid.',
  'link.add': 'Link with {name}',
  'link.doneUnnamed':
    'Your account is linked, but the sign-in provider does not say with which account there. If you are not sure that it is yours, unlink it now and link it again. Your other sessions have ended.',
  'link.doneAs':
    'Your account is linked with “{name}” at the sign-in provider. If that is not you, unlink it now. Your other sessions have ended.',
  'link.lost':
    'The server does not answer, so it is not certain that your account was linked, nor with which one. Go back and look. If it is linked and you are not sure with whom, unlink it and link it again.',
  'link.reloaded':
    'This page was loaded again before the server had answered, so it is not certain that your account was linked, nor with which one. Go back and look. If it is linked and you are not sure with whom, unlink it and link it again.',
  'link.noStorage':
    'This browser does not let the page keep anything in this tab, so it could not finish the link when you come back from the sign-in provider. Nothing was linked. Allow this site to store data, or use another browser.',
  'link.already': 'Your account is linked already. Unlink that first.',
  'link.ask': 'Unlink {issuer}?',
  'link.askWhat':
    'You cannot sign in through it any more, and your sessions in other browsers and on other devices end. API tokens stay valid. Your account at the provider stays as it is.',
  'link.removed': 'Unlinked. Your other sessions have ended.',
  'link.notRemoved': 'The server did not answer, and your account is still linked. Try again.',
  'link.lastOnlyWay':
    'Your account can be signed in to through the provider only, so its last link was not removed. An admin can lift the restriction.',
  'link.lastWay':
    'This is the only way to sign in to your account, so it was not unlinked. Add a passkey first, or ask the administrator for a link to set a password.',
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
  'provider.ask':
    'Diese Adresse will eine Anmeldung abschließen, aber in diesem Tab wurde keine begonnen. Mach nur weiter, wenn du dich gerade selbst beim Anmeldeanbieter angemeldet hast. Hat dir jemand diese Adresse geschickt, verlass die Seite. Ein Konto verknüpfen oder eine Sitzung bestätigen geht so nicht: Beginne das noch einmal auf der Seite, auf der du angefangen hast.',
  'provider.goOn': 'Anmeldung abschließen',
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
  'provider.overdue':
    'Der Anbieter kennt dich, aber die Zeit, hier einen zweiten Faktor einzurichten, ist abgelaufen. Das Konto ist gesperrt, bis ein Admin dieses Servers es freigibt.',
  'provider.refused': 'Der Server hat die Anfrage abgelehnt. Beginne von vorn.',
  'provider.lost':
    'Der Server antwortet nicht, es ist also nicht sicher, ob du angemeldet bist. Versuch es noch einmal.',
  'provider.back': 'Zurück',
  'provider.confirmTitle': 'Bestätige, dass du es bist',
  'provider.confirmed': 'Bestätigt. Beginne die Änderung in den nächsten fünf Minuten noch einmal.',
  'provider.invalidHere':
    'Die Antwort des Anmeldeanbieters wurde nicht angenommen. Es wurde nichts geändert. Vielleicht hat es länger als zehn Minuten gedauert, sie wurde schon benutzt, sie gehört zu jemand anderem, der Anbieter hat keine neue Anmeldung verlangt, oder hier hat sich inzwischen jemand anderes angemeldet. Geh zurück und beginne von vorn.',
  'provider.offHere': 'Dieser Server benutzt zurzeit keinen Anmeldeanbieter.',
  'provider.silentHere':
    'Der Anmeldeanbieter antwortet diesem Server nicht. Versuch es gleich noch einmal.',
  'provider.lostHere':
    'Der Server antwortet nicht, es ist also nicht sicher, ob es geklappt hat. Geh zurück und sieh nach.',
  'provider.reloaded':
    'Diese Seite wurde neu geladen, bevor der Server geantwortet hatte. Es ist also nicht sicher, ob deine Sitzung bestätigt ist. Geh zurück und beginne die Änderung noch einmal.',
  'provider.noLoginTime':
    'Es wurde nichts geändert. Der Anmeldeanbieter sagt nicht, wann du dich dort angemeldet hast. Deshalb kann dieser Server damit kein Konto verknüpfen und keine Sitzung bestätigen. Noch ein Versuch hilft nicht: Sag der Administration dieses Servers Bescheid.',
  'provider.linkConflict':
    'Es wurde nichts verknüpft: Dieses Konto des Anmeldeanbieters gehört hier zu einem anderen Konto, oder deines ist schon verknüpft.',
  'provider.signedOut':
    'Deine Sitzung hier ist beendet, und es wurde nichts geändert. Melde dich an und beginne von vorn.',
  'link.title': 'Anmeldeanbieter',
  'link.checking': 'Dein Konto wird geladen',
  'link.about':
    'Ist dein Konto mit einem beim Anmeldeanbieter dieses Servers verknüpft, kannst du dich über den Anbieter anmelden. Deine anderen Wege, dich anzumelden, bleiben.',
  'link.onlyWay':
    'Ein Admin hat dein Konto auf den Anmeldeanbieter beschränkt: Du kannst dich nur dort anmelden, und mindestens ein verknüpftes Konto bleibt.',
  'link.list': 'Verknüpfte Konten',
  'link.none': 'Dein Konto ist nicht verknüpft.',
  'link.usable': 'Meldet dich an.',
  'link.unusable':
    'Meldet dich nicht an: Dieser Server benutzt diesen Anbieter zurzeit nicht. Tut er es wieder, gilt diese Verknüpfung wieder: Löse sie, wenn sie nicht deine ist.',
  'link.added': 'Verknüpft am {date},',
  'link.used': 'zuletzt benutzt am {date}.',
  'link.notUsed': 'noch nicht benutzt.',
  'link.remove': 'Verknüpfung lösen',
  'link.removeOne': 'Verknüpfung mit {issuer} lösen',
  'link.addWhat':
    'Der Anbieter verlangt eine neue Anmeldung, auch wenn dort schon jemand angemeldet ist: Nimm dein eigenes Konto. Danach kommst du hierher zurück und siehst, welches Konto verknüpft wurde, falls der Anbieter es nennt. Deine Sitzungen in anderen Browsern und auf anderen Geräten enden. API-Tokens bleiben gültig.',
  'link.add': 'Mit {name} verknüpfen',
  'link.doneUnnamed':
    'Dein Konto ist verknüpft, aber der Anmeldeanbieter sagt nicht, mit welchem Konto dort. Bist du nicht sicher, dass es deines ist, löse die Verknüpfung sofort und verknüpfe es neu. Deine anderen Sitzungen sind beendet.',
  'link.doneAs':
    'Dein Konto ist mit „{name}“ beim Anmeldeanbieter verknüpft. Bist du das nicht, löse die Verknüpfung sofort. Deine anderen Sitzungen sind beendet.',
  'link.lost':
    'Der Server antwortet nicht, es ist also nicht sicher, ob dein Konto verknüpft wurde und mit welchem. Geh zurück und sieh nach. Ist es verknüpft und du weißt nicht, mit wem, löse die Verknüpfung und verknüpfe es neu.',
  'link.reloaded':
    'Diese Seite wurde neu geladen, bevor der Server geantwortet hatte. Es ist also nicht sicher, ob dein Konto verknüpft wurde und mit welchem. Geh zurück und sieh nach. Ist es verknüpft und du weißt nicht, mit wem, löse die Verknüpfung und verknüpfe es neu.',
  'link.noStorage':
    'Dieser Browser lässt die Seite in diesem Tab nichts speichern. Deshalb könnte sie die Verknüpfung nicht abschließen, wenn du vom Anmeldeanbieter zurückkommst. Es wurde nichts verknüpft. Erlaube dieser Website, Daten zu speichern, oder nimm einen anderen Browser.',
  'link.already': 'Dein Konto ist schon verknüpft. Löse das zuerst.',
  'link.ask': 'Verknüpfung mit {issuer} lösen?',
  'link.askWhat':
    'Du kannst dich darüber nicht mehr anmelden, und deine Sitzungen in anderen Browsern und auf anderen Geräten enden. API-Tokens bleiben gültig. Dein Konto beim Anbieter bleibt, wie es ist.',
  'link.removed': 'Die Verknüpfung ist gelöst. Deine anderen Sitzungen sind beendet.',
  'link.notRemoved':
    'Der Server hat nicht geantwortet, und dein Konto ist noch verknüpft. Versuch es noch einmal.',
  'link.lastOnlyWay':
    'Bei deinem Konto kannst du dich nur über den Anbieter anmelden, deshalb wurde die letzte Verknüpfung nicht gelöst. Ein Admin kann die Beschränkung aufheben.',
  'link.lastWay':
    'Das ist der einzige Weg, dich bei deinem Konto anzumelden, deshalb wurde die Verknüpfung nicht gelöst. Füge zuerst einen Passkey hinzu, oder bitte die Administration um einen Link, mit dem du ein Passwort setzt.',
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
