import { defineMessages } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as tokens } from './tokens.ts';

/** English texts of the upload of a folder or an archive to an own site (`src/account/upload`, #52): the source of the keys. */
export const en = {
  'upload.title': 'Upload to a site',
  'upload.intro':
    'Choose a folder or a ZIP archive. It becomes a new version of your site. Visitors see it when you publish it, and what is online stays until then.',
  'upload.site': 'Site',
  'upload.noSites': 'You have no site to upload to.',
  'upload.back': 'Back to your account',

  'upload.choose': 'New version for {site}',
  'upload.drop': 'Drop a folder, files or a ZIP archive here',
  'upload.pickFiles': 'Choose files or a ZIP archive',
  'upload.pickFolder': 'Choose a folder',
  'upload.needs':
    'It needs an index.html at the top. Up to {size} and {files} files. A new version always has all files of the site.',
  'upload.again': 'Send again',

  'upload.underWay': 'Upload to {site}',
  'upload.walking': 'Reading the folder',
  'upload.packing': 'Packing the files',
  'upload.sending': 'Sending',
  'upload.checking': 'The server is checking and storing the files',
  'upload.reading': 'Looking at the site',
  'upload.cancel': 'Cancel',
  'upload.cancelled': 'Cancelled. Nothing of it was kept.',

  'upload.silent': 'The state of {site} is not known',
  'upload.look': 'Check again',

  'upload.waiting': 'New version of {site}, not published yet',
  'upload.stored': 'The new version is stored. Publish it to put it online.',
  'upload.content': { one: '{size}, {count} file', other: '{size}, {count} files' },
  'upload.receiving': 'The server is still working on this version. Check again in a moment.',
  'upload.leftOut': {
    one: 'Left out, because no visitor needs it: {names}',
    other: 'Left out {count} files that no visitor needs: {names}',
  },
  'upload.leftOutMore': 'Left out {count} files that no visitor needs, among them: {names}',
  'upload.publish': 'Publish',
  'upload.discard': 'Discard this version',
  'upload.working': 'Working',
  'upload.discarded': 'The version is discarded. What was online is still online.',
  'upload.notDiscarded': 'The version is still there. Try again.',
  'upload.published': 'Published: {site}',
  'upload.publishedText': 'The new version is online.',
  'upload.perhapsPublished':
    'The answer of the server did not arrive. The site is online and has no version that waits, so it was most likely published. Open it to make sure.',
  'upload.notPublished': 'The version is not published yet. Try again.',
  'upload.contentBlocked':
    'Not published: a moderator of this server has blocked something in this version. Ask the operator of the server about it.',
  'upload.open': 'Open the site',
  'upload.more': 'Upload another version',

  'upload.found':
    'The site has a new version that is not published. It can be the one you sent, or one from somewhere else. Compare the size and the number of files, then publish it or discard it.',
  'upload.lost':
    'The connection ended before the server had everything. Nothing of it was kept, so you can send it again.',
  'upload.changed': 'The site has changed meanwhile. This is how it is now.',
  'upload.gone': 'This site does not exist any more. Reload the page.',
  'upload.forbidden': 'Your account may not have sites in this domain any more.',
  'upload.hostingOff': 'This server hosts no sites at the moment.',
  'upload.unreadable':
    'The browser cannot read {path}. Check that it is still there and that you may open it.',
  'upload.notPacked': 'The browser could not pack the files. Try again, or choose a ZIP archive.',
  'upload.archiveTooLarge': 'This is more than fits into one upload (4 GB).',

  'upload.empty': 'There is no file for a site in it.',
  'upload.noIndex':
    'There is no index.html at the top. Choose the folder that has it, often dist, build or public.',
  'upload.hidden': {
    one: 'A site cannot have names that begin with a dot, and they often hold secrets. Take this one out: {names}',
    other:
      'A site cannot have names that begin with a dot, and they often hold secrets. Take these {count} out, among them: {names}',
  },
  'upload.tooMany': {
    one: 'There is {count} file. A site can have {most}.',
    other: 'There are {count} files. A site can have {most}.',
  },
  'upload.tooLarge': 'The files have {size}. A site can have {most}.',
  'upload.full':
    'There is no room for it. A site can have {size}, {files} files and {folders} folders, and all your sites share the storage of your account.',
  'upload.at': 'It is about: {entry}',

  'upload.fault.unreadable':
    'This is no ZIP archive that the server can read, or it is damaged. Make it again, without encryption, or choose the folder instead.',
  'upload.fault.ambiguous':
    'The archive could be read in two ways, so it is not taken. Another archive in it that is not compressed can be the reason: compress that one, or choose the folder instead.',
  'upload.fault.encrypted': 'The archive is encrypted. Make one without a password.',
  'upload.fault.link':
    'The archive has a link or something else that is no file. Put the file itself there.',
  'upload.fault.hidden-name':
    'A site cannot have names that begin with a dot, and they often hold secrets. Take them out.',
  'upload.fault.name':
    'A site cannot have a file with this name. Use a shorter one without special characters.',
  'upload.fault.duplicate':
    'Two files have the same name, or names that differ only in upper and lower case. Rename one of them.',
  'upload.fault.type': 'A site cannot have files of this type. Take it out.',
  'upload.fault.too-much': 'There is too much in the archive: too many files, or too much content.',
  'upload.fault.ratio':
    'Far more comes out of the archive than is in it. On this server it can be {ratio} times its size. Take out large files that hold nearly nothing, or ask an admin for a higher limit.',
  'upload.fault.other': 'The server does not take this archive.',
} as const satisfies Readonly<Record<string, Message>>;

export type UploadKey = keyof typeof en;

export const de: Readonly<Record<UploadKey, Message>> = {
  'upload.title': 'Auf eine Seite hochladen',
  'upload.intro':
    'Wähle einen Ordner oder ein ZIP-Archiv. Daraus wird eine neue Version deiner Seite. Besucher sehen sie, sobald du sie veröffentlichst, bis dahin bleibt online, was online ist.',
  'upload.site': 'Seite',
  'upload.noSites': 'Du hast keine Seite, auf die du hochladen kannst.',
  'upload.back': 'Zurück zu deinem Konto',

  'upload.choose': 'Neue Version für {site}',
  'upload.drop': 'Zieh einen Ordner, Dateien oder ein ZIP-Archiv hierher',
  'upload.pickFiles': 'Dateien oder ZIP-Archiv wählen',
  'upload.pickFolder': 'Ordner wählen',
  'upload.needs':
    'Ganz oben muss eine index.html liegen. Bis zu {size} und {files} Dateien. Eine neue Version hat immer alle Dateien der Seite.',
  'upload.again': 'Noch einmal senden',

  'upload.underWay': 'Hochladen auf {site}',
  'upload.walking': 'Der Ordner wird gelesen',
  'upload.packing': 'Die Dateien werden gepackt',
  'upload.sending': 'Wird gesendet',
  'upload.checking': 'Der Server prüft und speichert die Dateien',
  'upload.reading': 'Die Seite wird abgefragt',
  'upload.cancel': 'Abbrechen',
  'upload.cancelled': 'Abgebrochen. Nichts davon wurde behalten.',

  'upload.silent': 'Der Zustand von {site} ist nicht bekannt',
  'upload.look': 'Noch einmal prüfen',

  'upload.waiting': 'Neue Version von {site}, noch nicht veröffentlicht',
  'upload.stored': 'Die neue Version ist gespeichert. Veröffentliche sie, damit sie online geht.',
  'upload.content': { one: '{size}, {count} Datei', other: '{size}, {count} Dateien' },
  'upload.receiving': 'Der Server arbeitet noch an dieser Version. Prüfe es gleich noch einmal.',
  'upload.leftOut': {
    one: 'Weggelassen, weil kein Besucher sie braucht: {names}',
    other: '{count} Dateien weggelassen, die kein Besucher braucht: {names}',
  },
  'upload.leftOutMore': '{count} Dateien weggelassen, die kein Besucher braucht, darunter: {names}',
  'upload.publish': 'Veröffentlichen',
  'upload.discard': 'Diese Version verwerfen',
  'upload.working': 'Einen Moment',
  'upload.discarded': 'Die Version ist verworfen. Was online war, ist weiter online.',
  'upload.notDiscarded': 'Die Version ist noch da. Versuche es noch einmal.',
  'upload.published': 'Veröffentlicht: {site}',
  'upload.publishedText': 'Die neue Version ist online.',
  'upload.perhapsPublished':
    'Die Antwort des Servers kam nicht an. Die Seite ist online und hat keine wartende Version, also wurde sie höchstwahrscheinlich veröffentlicht. Öffne sie, um sicherzugehen.',
  'upload.notPublished': 'Die Version ist noch nicht veröffentlicht. Versuche es noch einmal.',
  'upload.contentBlocked':
    'Nicht veröffentlicht: Ein Moderator dieses Servers hat etwas in dieser Version gesperrt. Frag den Betreiber des Servers danach.',
  'upload.open': 'Seite öffnen',
  'upload.more': 'Weitere Version hochladen',

  'upload.found':
    'Die Seite hat eine neue Version, die nicht veröffentlicht ist. Das kann die sein, die du gesendet hast, oder eine von woanders. Vergleiche Größe und Anzahl der Dateien, dann veröffentliche oder verwirf sie.',
  'upload.lost':
    'Die Verbindung endete, bevor der Server alles hatte. Nichts davon wurde behalten, du kannst es also noch einmal senden.',
  'upload.changed': 'Die Seite hat sich inzwischen geändert. So ist sie jetzt.',
  'upload.gone': 'Diese Seite gibt es nicht mehr. Lade die Seite im Browser neu.',
  'upload.forbidden': 'Dein Konto darf in dieser Domain keine Seiten mehr haben.',
  'upload.hostingOff': 'Dieser Server hostet gerade keine Seiten.',
  'upload.unreadable':
    'Der Browser kann {path} nicht lesen. Prüfe, ob es noch da ist und ob du es öffnen darfst.',
  'upload.notPacked':
    'Der Browser konnte die Dateien nicht packen. Versuche es noch einmal oder wähle ein ZIP-Archiv.',
  'upload.archiveTooLarge': 'Das ist mehr, als in einen Upload passt (4 GB).',

  'upload.empty': 'Darin ist keine Datei für eine Seite.',
  'upload.noIndex':
    'Ganz oben liegt keine index.html. Wähle den Ordner, der sie enthält, oft dist, build oder public.',
  'upload.hidden': {
    one: 'Eine Seite kann keine Namen haben, die mit einem Punkt beginnen, und oft stehen Geheimnisse darin. Nimm diese Datei heraus: {names}',
    other:
      'Eine Seite kann keine Namen haben, die mit einem Punkt beginnen, und oft stehen Geheimnisse darin. Nimm diese {count} heraus, darunter: {names}',
  },
  'upload.tooMany': {
    one: 'Es ist {count} Datei. Eine Seite kann {most} haben.',
    other: 'Es sind {count} Dateien. Eine Seite kann {most} haben.',
  },
  'upload.tooLarge': 'Die Dateien haben {size}. Eine Seite kann {most} haben.',
  'upload.full':
    'Dafür ist kein Platz. Eine Seite kann {size}, {files} Dateien und {folders} Ordner haben, und alle deine Seiten teilen sich den Speicher deines Kontos.',
  'upload.at': 'Es geht um: {entry}',

  'upload.fault.unreadable':
    'Das ist kein ZIP-Archiv, das der Server lesen kann, oder es ist beschädigt. Erstelle es neu, ohne Verschlüsselung, oder wähle stattdessen den Ordner.',
  'upload.fault.ambiguous':
    'Das Archiv lässt sich auf zwei Arten lesen, darum wird es nicht angenommen. Der Grund kann ein anderes Archiv darin sein, das nicht komprimiert ist: Komprimiere es oder wähle stattdessen den Ordner.',
  'upload.fault.encrypted': 'Das Archiv ist verschlüsselt. Erstelle eines ohne Passwort.',
  'upload.fault.link':
    'Im Archiv ist eine Verknüpfung oder etwas anderes, das keine Datei ist. Leg die Datei selbst hinein.',
  'upload.fault.hidden-name':
    'Eine Seite kann keine Namen haben, die mit einem Punkt beginnen, und oft stehen Geheimnisse darin. Nimm sie heraus.',
  'upload.fault.name':
    'Eine Seite kann keine Datei mit diesem Namen haben. Nimm einen kürzeren ohne Sonderzeichen.',
  'upload.fault.duplicate':
    'Zwei Dateien haben denselben Namen, oder ihre Namen unterscheiden sich nur in Groß- und Kleinschreibung. Benenne eine um.',
  'upload.fault.type': 'Eine Seite kann keine Dateien dieses Typs haben. Nimm sie heraus.',
  'upload.fault.too-much': 'Im Archiv ist zu viel: zu viele Dateien oder zu viel Inhalt.',
  'upload.fault.ratio':
    'Aus dem Archiv kommt viel mehr heraus, als darin ist. Auf diesem Server kann es das {ratio}-Fache seiner Größe sein. Nimm große Dateien heraus, in denen fast nichts steht, oder bitte einen Admin um eine höhere Grenze.',
  'upload.fault.other': 'Der Server nimmt dieses Archiv nicht an.',
};

export const messages = defineMessages(en, de, [tokens]);
export const t = messages.t;
