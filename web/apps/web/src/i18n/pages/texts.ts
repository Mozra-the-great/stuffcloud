import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as tokens } from './tokens.ts';

/**
 * English texts of the own texts and their edit links, and of the page that such a link opens (`src/account/texts`, #51): the
 * source of the keys.
 */
export const en = {
  'texts.title': 'Who can change your texts',
  'texts.about':
    'Only you can change your texts. If somebody else should too, make an edit link for a text and give it to them: whoever has the link can read and change its title and files, without an account. You can withdraw it at any time.',
  'texts.list': 'Your texts',
  'texts.none': 'You have no texts.',
  'texts.address': 'Text',
  'texts.name': 'Title',
  'texts.untitled': 'Without a title',
  'texts.state': 'State',
  'texts.state.draft': 'Not published yet',
  'texts.state.published': 'Online',
  'texts.state.expired': 'Expired',
  'texts.state.unpublished': 'Taken offline',
  'texts.state.blocked': 'Blocked by a moderator',
  'texts.link': 'Edit link',
  'texts.noLink': 'None: only you',
  'texts.since': 'Since {time}',
  'texts.make': 'Make a link',
  'texts.makeOne': 'Make a link for {address}',
  'texts.replace': 'New link',
  'texts.replaceOne': 'New link for {address}',
  'texts.withdraw': 'Withdraw the link',
  'texts.withdrawOne': 'Withdraw the link of {address}',
  'texts.askReplace': 'Make a new edit link for {address}?',
  'texts.replaceWhat':
    'The link that there is now stops working at once. Everybody who should go on needs the new one. A change that was sent before may still appear.',
  'texts.askWithdraw': 'Withdraw the edit link of {address}?',
  'texts.withdrawWhat':
    'The link stops working at once, and only you can change the text. What others have changed already stays.',
  'texts.ready': 'The edit link of {address} is ready',
  'texts.readyWhat':
    'Whoever has the link can read and change the text, also when the site has a password or is for the internal network only, so give it only to people who should. If you allowed pictures in this text, they can add pictures from any server, which then learns the network address of every reader. The link works while the text is online.',
  'texts.withdrawn': 'The edit link of {address} is withdrawn.',
  'texts.withdrawnPending':
    'The edit link of {address} is withdrawn. A change that was sent before is just being published and still appears: look at the text in a moment.',
  'texts.lostLink':
    'The server did not answer in time, but it has made a new link, which nobody has seen. Make another one.',
  'edit.title': 'Edit a text',
  'edit.about':
    'You are changing the text at {address} with its edit link. Everybody who may open that address sees what you save.',
  'edit.loading': 'Loading the text',
  'edit.none':
    'Open the edit link that you were given. The page forgets it when it is loaded again, so you need it again then.',
  'edit.broken': 'This edit link is incomplete. Copy the whole link and open it again.',
  'edit.dead':
    'This edit link opens no text. It may have been withdrawn or replaced, or the text is not online. Ask whoever gave you the link.',
  'edit.deadNow':
    'The text was not saved: the edit link does not work any more, or the text is not online. Copy what you want to keep before you leave this page.',
  'edit.name': 'Title (optional)',
  'edit.nameHint': 'It is shown above the text.',
  'edit.titleWrong': 'This title is too long, or has characters that a title cannot have.',
  'edit.file': 'File {number}',
  'edit.fileName': 'File name',
  'edit.fileNameHint': 'Such as notes.md. The ending says how the file is shown.',
  'edit.nameMissing': 'Enter a file name.',
  'edit.nameTwice': 'Another file has this name.',
  'edit.nameWrong': 'A file cannot have this name. Try a short one without slashes.',
  'edit.language': 'Language (optional)',
  'edit.languageHint': 'Such as rust, markdown or text. Empty: the file name says it.',
  'edit.languageWrong': 'The server does not know this language. Leave the field empty.',
  'edit.content': 'Content',
  'edit.contentWrong': 'This file is too large, or has characters that a text cannot have.',
  'edit.filesWrong': 'There are too many files, or they are too large together.',
  'edit.add': 'Add a file',
  'edit.remove': 'Remove file {number}',
  'edit.save': 'Save',
  'edit.saving': 'Saving',
  'edit.saved': 'Saved. The text at {address} is up to date.',
  'edit.changed':
    'Not saved: somebody else has changed the text since you opened it. Copy what you want to keep, then load the current version.',
  'edit.reload': 'Load the current version',
  'edit.noRoom':
    'Not saved: there is no room for this much. Make it shorter, or ask whoever gave you the link.',
  'edit.notNow':
    'Not saved: the text cannot be changed at the moment. Ask whoever gave you the link.',
  'edit.busy': 'Not saved: the text is just being published. Try again in a moment.',
  'edit.contentBlocked':
    'Not saved: a moderator of this server has blocked something in this text.',
} as const satisfies Readonly<Record<string, Message>>;

export const de: Readonly<Record<keyof typeof en, Message>> = {
  'texts.title': 'Wer deine Texte ändern kann',
  'texts.about':
    'Nur du kannst deine Texte ändern. Soll das noch jemand können, mach für einen Text einen Bearbeitungslink und gib ihn weiter: Wer den Link hat, kann Titel und Dateien lesen und ändern, ohne Konto. Du kannst ihn jederzeit zurückziehen.',
  'texts.list': 'Deine Texte',
  'texts.none': 'Du hast keine Texte.',
  'texts.address': 'Text',
  'texts.name': 'Titel',
  'texts.untitled': 'Ohne Titel',
  'texts.state': 'Zustand',
  'texts.state.draft': 'Noch nicht veröffentlicht',
  'texts.state.published': 'Online',
  'texts.state.expired': 'Abgelaufen',
  'texts.state.unpublished': 'Offline genommen',
  'texts.state.blocked': 'Von einem Moderator gesperrt',
  'texts.link': 'Bearbeitungslink',
  'texts.noLink': 'Keiner: nur du',
  'texts.since': 'Seit {time}',
  'texts.make': 'Link machen',
  'texts.makeOne': 'Link machen: {address}',
  'texts.replace': 'Neuer Link',
  'texts.replaceOne': 'Neuer Link für {address}',
  'texts.withdraw': 'Link zurückziehen',
  'texts.withdrawOne': 'Link zurückziehen: {address}',
  'texts.askReplace': 'Einen neuen Bearbeitungslink für {address} machen?',
  'texts.replaceWhat':
    'Der jetzige Link gilt sofort nicht mehr. Wer weitermachen soll, braucht den neuen. Eine Änderung, die vorher kam, kann noch erscheinen.',
  'texts.askWithdraw': 'Den Bearbeitungslink von {address} zurückziehen?',
  'texts.withdrawWhat':
    'Der Link gilt sofort nicht mehr, und nur du kannst den Text ändern. Was andere schon geändert haben, bleibt.',
  'texts.ready': 'Der Bearbeitungslink von {address} ist fertig',
  'texts.readyWhat':
    'Wer den Link hat, kann den Text lesen und ändern, auch wenn die Seite ein Passwort hat oder nur für das interne Netz ist. Gib ihn also nur Leuten, die das sollen. Hast du in diesem Text Bilder erlaubt, können sie Bilder von jedem Server einfügen, und der erfährt dann die Netzwerkadresse aller, die den Text lesen. Der Link funktioniert, solange der Text online ist.',
  'texts.withdrawn': 'Der Bearbeitungslink von {address} ist zurückgezogen.',
  'texts.withdrawnPending':
    'Der Bearbeitungslink von {address} ist zurückgezogen. Eine Änderung, die vorher kam, wird gerade veröffentlicht und erscheint noch: Sieh dir den Text gleich noch einmal an.',
  'texts.lostLink':
    'Der Server hat nicht rechtzeitig geantwortet, aber einen neuen Link gemacht, den niemand gesehen hat. Mach noch einen.',
  'edit.title': 'Text bearbeiten',
  'edit.about':
    'Du änderst den Text unter {address} mit seinem Bearbeitungslink. Alle, die diese Adresse öffnen dürfen, sehen, was du speicherst.',
  'edit.loading': 'Der Text wird geladen',
  'edit.none':
    'Öffne den Bearbeitungslink, den du bekommen hast. Beim Neuladen vergisst die Seite ihn, dann brauchst du ihn noch einmal.',
  'edit.broken':
    'Dieser Bearbeitungslink ist unvollständig. Kopiere den ganzen Link und öffne ihn noch einmal.',
  'edit.dead':
    'Dieser Bearbeitungslink öffnet keinen Text. Vielleicht wurde er zurückgezogen oder ersetzt, oder der Text ist nicht online. Frag, wer dir den Link gegeben hat.',
  'edit.deadNow':
    'Der Text wurde nicht gespeichert: Der Bearbeitungslink gilt nicht mehr, oder der Text ist nicht online. Kopiere, was du behalten willst, bevor du die Seite verlässt.',
  'edit.name': 'Titel (freiwillig)',
  'edit.nameHint': 'Er steht über dem Text.',
  'edit.titleWrong': 'Dieser Titel ist zu lang oder hat Zeichen, die ein Titel nicht haben kann.',
  'edit.file': 'Datei {number}',
  'edit.fileName': 'Dateiname',
  'edit.fileNameHint': 'Zum Beispiel notes.md. Die Endung sagt, wie die Datei gezeigt wird.',
  'edit.nameMissing': 'Gib einen Dateinamen ein.',
  'edit.nameTwice': 'So heißt schon eine andere Datei.',
  'edit.nameWrong': 'So kann eine Datei nicht heißen. Nimm einen kurzen Namen ohne Schrägstriche.',
  'edit.language': 'Sprache (freiwillig)',
  'edit.languageHint': 'Zum Beispiel rust, markdown oder text. Leer: Der Dateiname sagt es.',
  'edit.languageWrong': 'Diese Sprache kennt der Server nicht. Lass das Feld leer.',
  'edit.content': 'Inhalt',
  'edit.contentWrong': 'Diese Datei ist zu groß oder hat Zeichen, die ein Text nicht haben kann.',
  'edit.filesWrong': 'Es sind zu viele Dateien, oder sie sind zusammen zu groß.',
  'edit.add': 'Datei hinzufügen',
  'edit.remove': 'Datei {number} entfernen',
  'edit.save': 'Speichern',
  'edit.saving': 'Wird gespeichert',
  'edit.saved': 'Gespeichert. Der Text unter {address} ist aktuell.',
  'edit.changed':
    'Nicht gespeichert: Jemand anders hat den Text geändert, seit du ihn geöffnet hast. Kopiere, was du behalten willst, und lade dann die aktuelle Fassung.',
  'edit.reload': 'Aktuelle Fassung laden',
  'edit.noRoom':
    'Nicht gespeichert: Für so viel ist kein Platz. Kürze den Text, oder frag, wer dir den Link gegeben hat.',
  'edit.notNow':
    'Nicht gespeichert: Der Text lässt sich gerade nicht ändern. Frag, wer dir den Link gegeben hat.',
  'edit.busy':
    'Nicht gespeichert: Der Text wird gerade veröffentlicht. Versuch es gleich noch einmal.',
  'edit.contentBlocked':
    'Nicht gespeichert: Ein Moderator dieses Servers hat etwas in diesem Text gesperrt.',
};

export const messages = defineMessages(en, de, [tokens]);
export type TextsKey = ScopeKey<typeof messages>;
export const t = messages.t;
