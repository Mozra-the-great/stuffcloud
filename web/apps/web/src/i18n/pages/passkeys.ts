import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as secondFactor } from './second-factor.ts';

/** English texts of the page of the passkeys (`src/account/passkeys`): the source of the keys. */
export const en = {
  'passkeys.title': 'Passkeys',
  'passkeys.checking': 'Loading your passkeys',
  'passkeys.what':
    'A passkey signs you in without a password: you confirm with the screen lock of your device or with a security key. It works only at this address, so nobody can lure it out of you elsewhere.',
  'passkeys.none': 'You have no passkey yet',
  'passkeys.yours': 'Your passkeys',
  'passkeys.added': 'Added {date}',
  'passkeys.used': 'last used {date}',
  'passkeys.notUsed': 'not used yet',
  'passkeys.synced': 'Synced between your devices.',
  'passkeys.notSynced': 'On one device only: it is lost with the device.',
  'passkeys.otherHost': 'Made for {host}, does not work at the address of this server now.',
  'passkeys.oldKey':
    'Does not work any more: this server cannot check its kind of key. Remove it and add the device again.',
  'passkeys.rename': 'Rename',
  'passkeys.renameOne': 'Rename {name}',
  'passkeys.remove': 'Remove',
  'passkeys.removeOne': 'Remove {name}',
  'passkeys.add': 'Add a passkey',
  'passkeys.addOffer': 'To add one here:',
  'passkeys.addWhat':
    'Your browser asks where to keep the passkey: on this device, on your phone or on a security key.',
  'passkeys.addFirst':
    'It is your first second factor: from then on, the password alone does not sign you in any more. You get recovery codes for the case that the passkey is lost.',
  'passkeys.addEffect':
    'Your sessions in other browsers and on other devices end. API tokens stay valid.',
  'passkeys.name': 'Name',
  'passkeys.nameHint': 'So that you recognise it here, for example “Phone”. Up to 64 characters.',
  'passkeys.nameMissing': 'Enter a name.',
  'passkeys.nameInvalid':
    'This name is not accepted. It is too long, or it has characters that cannot be seen.',
  'passkeys.orphan': 'Your device may show a passkey now that does not work here: delete it there.',
  'passkeys.create': 'Create the passkey',
  'passkeys.addDone': 'The passkey is added. Your other sessions have ended.',
  'passkeys.renameTitle': 'Rename the passkey',
  'passkeys.renameSubmit': 'Save the name',
  'passkeys.renameDone': 'The name is changed.',
  'passkeys.askRemove': 'Remove the passkey {name}?',
  'passkeys.askRemoveWhat':
    'It does not sign you in any more, and your sessions in other browsers and on other devices end. API tokens stay valid. Then delete it on the device too: the server cannot do that.',
  'passkeys.askRemoveLast':
    'It is your last second factor: a sign-in then needs only your password, and the recovery codes stop working.',
  'passkeys.removeDone':
    'The passkey is removed. Your other sessions have ended. Delete it on the device too.',
  'passkeys.lastWay':
    'This passkey is the only way to sign in to your account, so it was not removed. Add another passkey first, or ask the administrator for a link to set a password.',
  'passkeys.limit':
    'Your account has as many passkeys as it can have. Remove one that you do not need.',
  'passkeys.changed':
    'This was changed in the meantime, in another tab or on another device. This is how it is now.',
  'passkeys.signedOut': 'Your session has ended. Sign in and look at your passkeys again.',
  'passkeys.lostStart': 'The server did not answer, so nothing was changed. Try again.',
  'passkeys.lostAdd':
    'The server did not answer. Look here whether the passkey was added. If it is your first one, its recovery codes were not shown: make new ones on the page of the second factor. If it is not here, delete it on the device.',
  'passkeys.lostAddLogin':
    'The passkey may have been added. Sign in and look here. If it is your first one, its recovery codes were not shown: make new ones on the page of the second factor.',
  'passkeys.lostRename': 'The server did not answer, so look here which name the passkey has.',
  'passkeys.lostRemove': 'The server did not answer, so look here whether the passkey is gone.',
  'passkeys.codesNotSeen':
    'The passkey is added, but its recovery codes were not shown. Make new ones on the page of the second factor.',
  'passkeys.toFactor': 'Manage the second factor and the recovery codes',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'passkeys.title': 'Passkeys',
  'passkeys.checking': 'Deine Passkeys werden geladen',
  'passkeys.what':
    'Ein Passkey meldet dich ohne Passwort an: Du bestätigst mit der Bildschirmsperre deines Geräts oder mit einem Sicherheitsschlüssel. Er funktioniert nur unter dieser Adresse, niemand kann ihn dir anderswo entlocken.',
  'passkeys.none': 'Du hast noch keinen Passkey',
  'passkeys.yours': 'Deine Passkeys',
  'passkeys.added': 'Hinzugefügt am {date}',
  'passkeys.used': 'zuletzt verwendet am {date}',
  'passkeys.notUsed': 'noch nicht verwendet',
  'passkeys.synced': 'Zwischen deinen Geräten synchronisiert.',
  'passkeys.notSynced': 'Nur auf einem Gerät: Mit dem Gerät geht er verloren.',
  'passkeys.otherHost':
    'Für {host} erstellt, funktioniert unter der jetzigen Adresse dieses Servers nicht.',
  'passkeys.oldKey':
    'Funktioniert nicht mehr: Dieser Server kann seine Art von Schlüssel nicht prüfen. Entferne ihn und füge das Gerät neu hinzu.',
  'passkeys.rename': 'Umbenennen',
  'passkeys.renameOne': '{name} umbenennen',
  'passkeys.remove': 'Entfernen',
  'passkeys.removeOne': '{name} entfernen',
  'passkeys.add': 'Passkey hinzufügen',
  'passkeys.addOffer': 'Um hier einen hinzuzufügen:',
  'passkeys.addWhat':
    'Dein Browser fragt, wo der Passkey liegen soll: auf diesem Gerät, auf deinem Handy oder auf einem Sicherheitsschlüssel.',
  'passkeys.addFirst':
    'Er ist dein erster zweiter Faktor: Von da an meldet dich das Passwort allein nicht mehr an. Du bekommst Wiederherstellungscodes für den Fall, dass der Passkey verloren geht.',
  'passkeys.addEffect':
    'Deine Sitzungen in anderen Browsern und auf anderen Geräten enden. API-Tokens bleiben gültig.',
  'passkeys.name': 'Name',
  'passkeys.nameHint':
    'Damit du ihn hier wiedererkennst, zum Beispiel „Handy“. Höchstens 64 Zeichen.',
  'passkeys.nameMissing': 'Gib einen Namen ein.',
  'passkeys.nameInvalid':
    'Dieser Name wird nicht angenommen. Er ist zu lang oder enthält Zeichen, die man nicht sieht.',
  'passkeys.orphan':
    'Dein Gerät zeigt jetzt vielleicht einen Passkey, der hier nicht funktioniert: Lösche ihn dort.',
  'passkeys.create': 'Passkey erstellen',
  'passkeys.addDone': 'Der Passkey ist hinzugefügt. Deine anderen Sitzungen sind beendet.',
  'passkeys.renameTitle': 'Passkey umbenennen',
  'passkeys.renameSubmit': 'Namen speichern',
  'passkeys.renameDone': 'Der Name ist geändert.',
  'passkeys.askRemove': 'Den Passkey {name} entfernen?',
  'passkeys.askRemoveWhat':
    'Er meldet dich dann nicht mehr an, und deine Sitzungen in anderen Browsern und auf anderen Geräten enden. API-Tokens bleiben gültig. Lösche ihn danach auch auf dem Gerät: Das kann der Server nicht.',
  'passkeys.askRemoveLast':
    'Er ist dein letzter zweiter Faktor: Eine Anmeldung braucht dann nur noch dein Passwort, und die Wiederherstellungscodes gelten nicht mehr.',
  'passkeys.removeDone':
    'Der Passkey ist entfernt. Deine anderen Sitzungen sind beendet. Lösche ihn auch auf dem Gerät.',
  'passkeys.lastWay':
    'Dieser Passkey ist der einzige Weg, dich bei deinem Konto anzumelden, deshalb wurde er nicht entfernt. Füge zuerst einen anderen Passkey hinzu, oder bitte die Administration um einen Link zum Setzen eines Passworts.',
  'passkeys.limit':
    'Dein Konto hat so viele Passkeys, wie es haben kann. Entferne einen, den du nicht brauchst.',
  'passkeys.changed':
    'Das wurde inzwischen in einem anderen Tab oder auf einem anderen Gerät geändert. So ist der Stand jetzt.',
  'passkeys.signedOut':
    'Deine Sitzung ist beendet. Melde dich an und sieh dir deine Passkeys noch einmal an.',
  'passkeys.lostStart':
    'Der Server hat nicht geantwortet, es wurde also nichts geändert. Versuche es noch einmal.',
  'passkeys.lostAdd':
    'Der Server hat nicht geantwortet. Sieh hier nach, ob der Passkey hinzugefügt wurde. Wenn er dein erster ist, wurden seine Wiederherstellungscodes nicht gezeigt: Erstelle neue auf der Seite des zweiten Faktors. Wenn er hier fehlt, lösche ihn auf dem Gerät.',
  'passkeys.lostAddLogin':
    'Der Passkey wurde vielleicht hinzugefügt. Melde dich an und sieh hier nach. Wenn er dein erster ist, wurden seine Wiederherstellungscodes nicht gezeigt: Erstelle neue auf der Seite des zweiten Faktors.',
  'passkeys.lostRename':
    'Der Server hat nicht geantwortet. Sieh hier nach, wie der Passkey jetzt heißt.',
  'passkeys.lostRemove':
    'Der Server hat nicht geantwortet. Sieh hier nach, ob der Passkey weg ist.',
  'passkeys.codesNotSeen':
    'Der Passkey ist hinzugefügt, aber seine Wiederherstellungscodes wurden nicht gezeigt. Erstelle neue auf der Seite des zweiten Faktors.',
  'passkeys.toFactor': 'Zweiten Faktor und Wiederherstellungscodes verwalten',
};

export const messages = defineMessages(en, de, [secondFactor]);
export type PasskeysKey = ScopeKey<typeof messages>;
export const t = messages.t;
