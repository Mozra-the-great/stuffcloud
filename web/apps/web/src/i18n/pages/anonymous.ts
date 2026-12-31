import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as texts } from './texts.ts';
import { messages as upload } from './upload.ts';

/** English texts of the page for sites without an account (`src/account/anonymous`, #54): the source of the keys. */
export const en = {
  'anon.title': 'Upload without an account',
  'anon.loading': 'Looking at what is possible here',
  'anon.about':
    'Put files or a text online for a while. You get an address with a drawn name, and a key with which you can change the site.',
  'anon.internal': 'Only people in the network of this server can open it, never the internet.',
  'anon.ends': {
    one: 'It is deleted after {count} day at the latest.',
    other: 'It is deleted after {count} days at the latest.',
  },
  'anon.size': {
    one: 'It can have {size} and {count} file.',
    other: 'It can have {size} and {count} files.',
  },
  'anon.noScripts':
    'Scripts do not run on it, and programs and other files that a visitor could run are refused.',
  'anon.unavailable':
    'You cannot upload anything here without an account. One of these is the reason:',
  'anon.whyOff': 'It is not switched on, or no domain of this server is set up for it.',
  'anon.whyOutside':
    'It works only from the network of the server, and your device is not in it as far as the server can tell. A VPN or a proxy can be the reason.',
  'anon.more':
    'Sites that stay longer, are larger, have a name of your choice or belong to you need an account.',
  'anon.login': 'Log in',

  'anon.new': 'New site',
  'anon.kind': 'What do you want to put online?',
  'anon.kindFiles': 'Files',
  'anon.kindText': 'Text',
  'anon.zone': 'Domain',
  'anon.lifetime': 'How long it is there',
  'anon.lifetimeHint': {
    one: 'Counted from now. At most {count} day from when it was first online.',
    other: 'Counted from now. At most {count} days from when it was first online.',
  },
  'anon.hour': '1 hour',
  'anon.day': '1 day',
  'anon.week': '7 days',
  'anon.month': '30 days',
  'anon.needs':
    'Choose a folder, files or a ZIP archive with an index.html at the top. A new version always has all files of the site. It is online as soon as everything has arrived.',
  'anon.publish': 'Publish',
  'anon.working': 'Working',
  'anon.reading': 'Reading what you chose',

  'anon.manage': 'You have a site already',
  'anon.manageWhat':
    'With its key you can upload a new version, change its end, take it offline or delete it.',
  'anon.key': 'Key',
  'anon.keyHint':
    '64 characters, shown once when the site was made. This page forgets it when you leave.',
  'anon.keyForm': 'This is no key. A key has 64 characters, 0 to 9 and a to f.',
  'anon.open': 'Open',

  'anon.keyTitle': 'Keep this key now: it is shown only this once',
  'anon.keyWhat':
    'Whoever has it can change and delete the site. There is no replacement: without it, you can only wait until the site ends.',
  'anon.copyKey': 'Copy the key',
  'anon.kept': 'I have kept it',

  'anon.site': 'Your site {address}',
  'anon.newVersion': 'Files for {address}',
  'anon.write': 'Text for {address}',
  'anon.changeEnd': 'Change the end of {address}',
  'anon.askDelete': 'Delete {address}?',
  'anon.underWay': 'Upload to {address}',

  'anon.state.draft':
    'Nothing of it is online yet. If it stays like this, it is deleted after a day.',
  'anon.state.published': 'It is online until {time}.',
  'anon.state.unpublished': 'It is offline. It is deleted soon after {time}.',
  'anon.state.expired':
    'Its time was over on {time}, and it is deleted soon. With another end it is online again.',
  'anon.state.blocked': 'A moderator took this site down. You can only delete it.',

  'anon.goOn': 'Go on with the upload',
  'anon.chooseFiles': 'Choose files',
  'anon.replaceFiles': 'Upload a new version',
  'anon.writeText': 'Write a text',
  'anon.editText': 'Change the text',
  'anon.setEnd': 'Change the end',
  'anon.takeDown': 'Take offline',
  'anon.putOnline': 'Put online',
  'anon.delete': 'Delete the site',
  'anon.deleteWhat': 'The site, its files and its key are gone then. This cannot be taken back.',
  'anon.close': 'Close and forget the key',
  'anon.back': 'Back',
  'anon.cancel': 'Cancel',

  'anon.sending': 'Sending the files',
  'anon.publishing': 'Putting it online',
  'anon.published': 'It is online.',
  'anon.savedOffline': 'The text is saved. The site is still offline.',
  'anon.cancelled': 'Cancelled. Nothing of it is online.',
  'anon.tookDown': 'The site is offline.',
  'anon.putUp': 'The site is online again.',
  'anon.endSet': 'The site has its new end.',
  'anon.deleted': 'The site is deleted.',

  'anon.archive':
    'This is no ZIP archive that this page can read, or it is damaged. Make it again, or choose the folder instead.',
  'anon.unreadable':
    'The browser cannot read {path}. Check that it is still there, and choose the files again.',
  'anon.refusedFile':
    'The server does not take {path}: a site without an account cannot have this name or this type of file. Take it out, and choose the files again.',
  'anon.noRoom':
    'There is no room for it: it is more than a site can have, or all sites without an account together have reached their limit. Try it with less, or later.',
  'anon.full':
    'There are as many sites without an account as this server takes. Try again later, or log in.',
  'anon.tooLong': {
    one: 'The site would last too long. It can be there for {count} day from when it was first online.',
    other:
      'The site would last too long. It can be there for {count} days from when it was first online.',
  },
  'anon.changed':
    'The site is not as this page thought. This is how it is now. Somebody else with the key may have changed it.',
  'anon.dead':
    'This key opens no site. The site has ended or was deleted, or the key is not complete.',
  'anon.forbidden':
    'The server does not allow this at the moment: hosting without an account was switched off, or your device is not in its network.',
  'anon.hostingOff': 'This server hosts no sites at the moment.',
} as const satisfies Readonly<Record<string, Message>>;

export const de: Readonly<Record<keyof typeof en, Message>> = {
  'anon.title': 'Hochladen ohne Konto',
  'anon.loading': 'Es wird geprüft, was hier möglich ist',
  'anon.about':
    'Stell Dateien oder einen Text für eine Weile online. Du bekommst eine Adresse mit einem ausgelosten Namen und einen Schlüssel, mit dem du die Seite ändern kannst.',
  'anon.internal': 'Nur wer im Netz dieses Servers ist, kann sie öffnen, nie das Internet.',
  'anon.ends': {
    one: 'Sie wird nach spätestens {count} Tag gelöscht.',
    other: 'Sie wird nach spätestens {count} Tagen gelöscht.',
  },
  'anon.size': {
    one: 'Sie kann {size} und {count} Datei haben.',
    other: 'Sie kann {size} und {count} Dateien haben.',
  },
  'anon.noScripts':
    'Skripte laufen darauf nicht, und Programme und andere Dateien, die Besucher ausführen könnten, werden abgelehnt.',
  'anon.unavailable': 'Ohne Konto kannst du hier nichts hochladen. Das liegt an einem davon:',
  'anon.whyOff':
    'Es ist nicht eingeschaltet, oder keine Domain dieses Servers ist dafür eingerichtet.',
  'anon.whyOutside':
    'Es geht nur aus dem Netz des Servers, und dein Gerät ist nicht darin, soweit der Server das sagen kann. Das kann an einem VPN oder einem Proxy liegen.',
  'anon.more':
    'Für Seiten, die länger bleiben, größer sind, einen Namen nach Wahl haben oder dir gehören, brauchst du ein Konto.',
  'anon.login': 'Anmelden',

  'anon.new': 'Neue Seite',
  'anon.kind': 'Was willst du online stellen?',
  'anon.kindFiles': 'Dateien',
  'anon.kindText': 'Text',
  'anon.zone': 'Domain',
  'anon.lifetime': 'Wie lange sie da ist',
  'anon.lifetimeHint': {
    one: 'Ab jetzt gezählt. Höchstens {count} Tag, nachdem sie zum ersten Mal online war.',
    other: 'Ab jetzt gezählt. Höchstens {count} Tage, nachdem sie zum ersten Mal online war.',
  },
  'anon.hour': '1 Stunde',
  'anon.day': '1 Tag',
  'anon.week': '7 Tage',
  'anon.month': '30 Tage',
  'anon.needs':
    'Wähle einen Ordner, Dateien oder ein ZIP-Archiv, ganz oben mit einer index.html. Eine neue Version hat immer alle Dateien der Seite. Sie ist online, sobald alles angekommen ist.',
  'anon.publish': 'Veröffentlichen',
  'anon.working': 'Moment',
  'anon.reading': 'Deine Auswahl wird gelesen',

  'anon.manage': 'Du hast schon eine Seite',
  'anon.manageWhat':
    'Mit ihrem Schlüssel kannst du eine neue Version hochladen, das Ende ändern, sie offline nehmen oder löschen.',
  'anon.key': 'Schlüssel',
  'anon.keyHint':
    '64 Zeichen, einmal gezeigt, als die Seite entstand. Diese Seite vergisst ihn, wenn du gehst.',
  'anon.keyForm': 'Das ist kein Schlüssel. Ein Schlüssel hat 64 Zeichen, 0 bis 9 und a bis f.',
  'anon.open': 'Öffnen',

  'anon.keyTitle': 'Bewahre diesen Schlüssel jetzt auf: Er wird nur dieses eine Mal gezeigt',
  'anon.keyWhat':
    'Wer ihn hat, kann die Seite ändern und löschen. Es gibt keinen Ersatz: Ohne ihn kannst du nur warten, bis die Seite endet.',
  'anon.copyKey': 'Kopieren: Schlüssel',
  'anon.kept': 'Ich habe ihn aufbewahrt',

  'anon.site': 'Deine Seite {address}',
  'anon.newVersion': 'Dateien für {address}',
  'anon.write': 'Text für {address}',
  'anon.changeEnd': 'Das Ende von {address} ändern',
  'anon.askDelete': '{address} löschen?',
  'anon.underWay': 'Hochladen auf {address}',

  'anon.state.draft':
    'Davon ist noch nichts online. Bleibt es so, wird die Seite nach einem Tag gelöscht.',
  'anon.state.published': 'Sie ist online bis {time}.',
  'anon.state.unpublished': 'Sie ist offline. Kurz nach {time} wird sie gelöscht.',
  'anon.state.expired':
    'Ihre Zeit war am {time} vorbei, und sie wird bald gelöscht. Mit einem anderen Ende ist sie wieder online.',
  'anon.state.blocked': 'Ein Moderator hat diese Seite gesperrt. Du kannst sie nur noch löschen.',

  'anon.goOn': 'Hochladen fortsetzen',
  'anon.chooseFiles': 'Dateien wählen',
  'anon.replaceFiles': 'Neue Version hochladen',
  'anon.writeText': 'Text schreiben',
  'anon.editText': 'Text ändern',
  'anon.setEnd': 'Ende ändern',
  'anon.takeDown': 'Offline nehmen',
  'anon.putOnline': 'Online stellen',
  'anon.delete': 'Seite löschen',
  'anon.deleteWhat':
    'Die Seite, ihre Dateien und ihr Schlüssel sind dann weg. Das lässt sich nicht rückgängig machen.',
  'anon.close': 'Schließen und Schlüssel vergessen',
  'anon.back': 'Zurück',
  'anon.cancel': 'Abbrechen',

  'anon.sending': 'Die Dateien werden gesendet',
  'anon.publishing': 'Sie wird online gestellt',
  'anon.published': 'Sie ist online.',
  'anon.savedOffline': 'Der Text ist gespeichert. Die Seite ist weiter offline.',
  'anon.cancelled': 'Abgebrochen. Nichts davon ist online.',
  'anon.tookDown': 'Die Seite ist offline.',
  'anon.putUp': 'Die Seite ist wieder online.',
  'anon.endSet': 'Die Seite hat ihr neues Ende.',
  'anon.deleted': 'Die Seite ist gelöscht.',

  'anon.archive':
    'Das ist kein ZIP-Archiv, das diese Seite lesen kann, oder es ist beschädigt. Erstelle es neu oder wähle stattdessen den Ordner.',
  'anon.unreadable':
    'Der Browser kann {path} nicht lesen. Prüfe, ob es noch da ist, und wähle die Dateien noch einmal.',
  'anon.refusedFile':
    'Der Server nimmt {path} nicht an: Eine Seite ohne Konto kann keine Datei mit diesem Namen oder dieses Typs haben. Nimm sie heraus und wähle die Dateien noch einmal.',
  'anon.noRoom':
    'Dafür ist kein Platz: Es ist mehr, als eine Seite haben kann, oder alle Seiten ohne Konto zusammen haben ihre Grenze erreicht. Versuch es mit weniger oder später.',
  'anon.full':
    'Es gibt so viele Seiten ohne Konto, wie dieser Server annimmt. Versuch es später noch einmal oder melde dich an.',
  'anon.tooLong': {
    one: 'Die Seite wäre zu lange da. Es geht höchstens {count} Tag, nachdem sie zum ersten Mal online war.',
    other:
      'Die Seite wäre zu lange da. Es gehen höchstens {count} Tage, nachdem sie zum ersten Mal online war.',
  },
  'anon.changed':
    'Die Seite ist nicht so, wie diese Ansicht dachte. So ist sie jetzt. Vielleicht hat jemand anders mit dem Schlüssel sie geändert.',
  'anon.dead':
    'Dieser Schlüssel öffnet keine Seite. Die Seite ist zu Ende oder gelöscht, oder der Schlüssel ist nicht vollständig.',
  'anon.forbidden':
    'Der Server erlaubt das gerade nicht: Hosting ohne Konto wurde ausgeschaltet, oder dein Gerät ist nicht in seinem Netz.',
  'anon.hostingOff': 'Dieser Server hostet gerade keine Seiten.',
};

export const messages = defineMessages(en, de, [upload, texts]);
export type AnonymousKey = ScopeKey<typeof messages>;
export const t = messages.t;
