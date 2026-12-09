import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as pdf } from '../shared/pdf.ts';

/** English texts of the pdf-protect tool: the source of the keys. */
export const en = {
  'pdfprot.engine.label': 'Loading the PDF engine',
  'pdfprot.engine.percent': '{percent} %',
  'pdfprot.engine.loading': 'Loading the PDF engine…',
  'pdfprot.engine.ready': 'The PDF engine is ready.',
  'pdfprot.reading': 'Reading {name}…',
  'pdfprot.opened.plain': '{name} has no password. You can protect it.',
  'pdfprot.opened.password': '{name} is protected by a password. Enter it to remove it.',
  'pdfprot.opened.restricted':
    '{name} opens without a password but has restrictions. You can remove them without typing anything.',
  'pdfprot.mode': 'What do you want to do?',
  'pdfprot.mode.add': 'Add a password',
  'pdfprot.mode.remove': 'Remove a password',
  'pdfprot.openPassword': 'Password to open the file',
  'pdfprot.openPasswordHint':
    'Everyone who opens the PDF has to type it. Leave it empty to only restrict printing, copying and editing.',
  'pdfprot.openRepeat': 'Repeat the password to open the file',
  'pdfprot.ownerPassword': 'Owner password (optional)',
  'pdfprot.ownerPasswordHint':
    'Needed to lift the restrictions below later. Without an owner password you cannot set restrictions.',
  'pdfprot.ownerRepeat': 'Repeat the owner password',
  'pdfprot.show': 'Show passwords',
  'pdfprot.rights': 'What others may do with the file',
  'pdfprot.rightsHint':
    'Viewers follow these rules, but they are not a lock: anyone who can open the file can remove them, for example with this tool. Only the password to open the file keeps the content private.',
  'pdfprot.rightsNeedOwner': 'Enter an owner password to set restrictions.',
  'pdfprot.print': 'Printing',
  'pdfprot.print.full': 'Allowed',
  'pdfprot.print.low': 'Low quality only',
  'pdfprot.print.none': 'Not allowed',
  'pdfprot.copy': 'Copy text and pictures',
  'pdfprot.edit': 'Edit the content',
  'pdfprot.annotate': 'Add comments and fill in forms',
  'pdfprot.assemble': 'Insert, delete and rotate pages',
  'pdfprot.noRecovery':
    'A lost password cannot be recovered: nobody, including this tool, can open the file without it. Write them down before you protect the file.',
  'pdfprot.password': 'Password',
  'pdfprot.passwordHint':
    'The password to open the file (the owner password works too). Removing the password removes the restrictions as well.',
  'pdfprot.noPasswordNeeded':
    'This file opens without a password, so none is needed. Removing the restrictions makes a copy that has none.',
  'pdfprot.start.add': 'Protect PDF',
  'pdfprot.start.remove': 'Remove password',
  'pdfprot.working.add': 'Protecting…',
  'pdfprot.working.remove': 'Removing the password…',
  'pdfprot.cancelled': 'Cancelled.',
  'pdfprot.done.add':
    'Protected: {name} ({size}). Keep the passwords safe, they cannot be recovered.',
  'pdfprot.done.remove': 'The password and the restrictions are removed: {name} ({size}).',
  'pdfprot.result': 'Result',
  'pdfprot.downloadFile': 'Download {name}',
  'pdfprot.problem.none': 'Enter a password to open the file, an owner password, or both.',
  'pdfprot.problem.invalid':
    'A password cannot contain control characters such as line breaks, and can be at most {max} bytes long (umlauts and symbols take more than one).',
  'pdfprot.problem.mismatch': 'The two entries do not match.',
  'pdfprot.problem.same': 'The owner password must differ from the password to open the file.',
  'pdfprot.problem.restrictions': 'Restrictions need an owner password.',
  'pdfprot.issue.alreadyProtected':
    '{name} already has a password or restrictions. Remove them first, then protect the file again.',
  'pdfprot.issue.notProtected': '{name} has no password and no restrictions.',
  'pdfprot.issue.wrongPassword': 'That password does not open {name}.',
  'pdfprot.issue.unverified':
    'The new file did not pass the check that it asks for the password, so it was not made available. Nothing was uploaded. Please try again.',
  'pdfprot.issue.engine':
    'The PDF engine could not be loaded or stopped working. Reload the page and try again. Nothing was uploaded.',
  'pdfprot.problem.repeat': 'Repeat the passwords to make sure they are right.',
  'pdfprot.problem.nothing':
    'Without a password to open the file, withhold at least one right, or the file is not protected.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'pdfprot.engine.label': 'PDF-Engine wird geladen',
  'pdfprot.engine.percent': '{percent} %',
  'pdfprot.engine.loading': 'PDF-Engine wird geladen…',
  'pdfprot.engine.ready': 'Die PDF-Engine ist bereit.',
  'pdfprot.reading': '{name} wird gelesen…',
  'pdfprot.opened.plain': '{name} hat kein Passwort. Du kannst es schützen.',
  'pdfprot.opened.password':
    '{name} ist mit einem Passwort geschützt. Gib es ein, um es zu entfernen.',
  'pdfprot.opened.restricted':
    '{name} lässt sich ohne Passwort öffnen, hat aber Einschränkungen. Du kannst sie entfernen, ohne etwas einzugeben.',
  'pdfprot.mode': 'Was möchtest du tun?',
  'pdfprot.mode.add': 'Passwort hinzufügen',
  'pdfprot.mode.remove': 'Passwort entfernen',
  'pdfprot.openPassword': 'Passwort zum Öffnen der Datei',
  'pdfprot.openPasswordHint':
    'Jeder, der das PDF öffnet, muss es eingeben. Leer lassen, um nur Drucken, Kopieren und Bearbeiten einzuschränken.',
  'pdfprot.openRepeat': 'Passwort zum Öffnen wiederholen',
  'pdfprot.ownerPassword': 'Besitzer-Passwort (optional)',
  'pdfprot.ownerPasswordHint':
    'Wird gebraucht, um die Einschränkungen unten später wieder aufzuheben. Ohne Besitzer-Passwort lassen sich keine Einschränkungen festlegen.',
  'pdfprot.ownerRepeat': 'Besitzer-Passwort wiederholen',
  'pdfprot.show': 'Passwörter anzeigen',
  'pdfprot.rights': 'Was andere mit der Datei tun dürfen',
  'pdfprot.rightsHint':
    'PDF-Programme halten sich an diese Regeln, sie sind aber kein Schloss: Wer die Datei öffnen kann, kann sie auch entfernen, zum Beispiel mit diesem Tool. Nur das Passwort zum Öffnen hält den Inhalt privat.',
  'pdfprot.rightsNeedOwner': 'Gib ein Besitzer-Passwort ein, um Einschränkungen festzulegen.',
  'pdfprot.print': 'Drucken',
  'pdfprot.print.full': 'Erlaubt',
  'pdfprot.print.low': 'Nur in niedriger Qualität',
  'pdfprot.print.none': 'Nicht erlaubt',
  'pdfprot.copy': 'Text und Bilder kopieren',
  'pdfprot.edit': 'Inhalt bearbeiten',
  'pdfprot.annotate': 'Kommentare hinzufügen und Formulare ausfüllen',
  'pdfprot.assemble': 'Seiten einfügen, löschen und drehen',
  'pdfprot.noRecovery':
    'Ein vergessenes Passwort lässt sich nicht wiederherstellen: Niemand, auch dieses Tool nicht, kann die Datei ohne es öffnen. Notiere sie dir, bevor du die Datei schützt.',
  'pdfprot.password': 'Passwort',
  'pdfprot.passwordHint':
    'Das Passwort zum Öffnen der Datei (das Besitzer-Passwort geht auch). Wer das Passwort entfernt, entfernt auch die Einschränkungen.',
  'pdfprot.noPasswordNeeded':
    'Diese Datei lässt sich ohne Passwort öffnen, deshalb ist keins nötig. Das Entfernen der Einschränkungen erstellt eine Kopie ohne sie.',
  'pdfprot.start.add': 'PDF schützen',
  'pdfprot.start.remove': 'Passwort entfernen',
  'pdfprot.working.add': 'Wird geschützt…',
  'pdfprot.working.remove': 'Passwort wird entfernt…',
  'pdfprot.cancelled': 'Abgebrochen.',
  'pdfprot.done.add':
    'Geschützt: {name} ({size}). Bewahre die Passwörter gut auf, sie lassen sich nicht wiederherstellen.',
  'pdfprot.done.remove': 'Das Passwort und die Einschränkungen sind entfernt: {name} ({size}).',
  'pdfprot.result': 'Ergebnis',
  'pdfprot.downloadFile': '{name} herunterladen',
  'pdfprot.problem.none': 'Gib ein Passwort zum Öffnen, ein Besitzer-Passwort oder beides ein.',
  'pdfprot.problem.invalid':
    'Ein Passwort darf keine Steuerzeichen wie Zeilenumbrüche enthalten und höchstens {max} Byte lang sein (Umlaute und Sonderzeichen brauchen mehr als eines).',
  'pdfprot.problem.mismatch': 'Die beiden Eingaben stimmen nicht überein.',
  'pdfprot.problem.same': 'Das Besitzer-Passwort muss sich vom Passwort zum Öffnen unterscheiden.',
  'pdfprot.problem.restrictions': 'Einschränkungen brauchen ein Besitzer-Passwort.',
  'pdfprot.issue.alreadyProtected':
    '{name} hat schon ein Passwort oder Einschränkungen. Entferne sie zuerst und schütze die Datei dann neu.',
  'pdfprot.issue.notProtected': '{name} hat weder ein Passwort noch Einschränkungen.',
  'pdfprot.issue.wrongPassword': 'Dieses Passwort öffnet {name} nicht.',
  'pdfprot.issue.unverified':
    'Die neue Datei hat die Prüfung nicht bestanden, ob sie nach dem Passwort fragt, und wurde deshalb nicht bereitgestellt. Es wurde nichts hochgeladen. Bitte versuche es noch einmal.',
  'pdfprot.issue.engine':
    'Die PDF-Engine konnte nicht geladen werden oder ist ausgefallen. Lade die Seite neu und versuche es noch einmal. Es wurde nichts hochgeladen.',
  'pdfprot.problem.repeat': 'Wiederhole die Passwörter, um sicherzugehen, dass sie stimmen.',
  'pdfprot.problem.nothing':
    'Ohne Passwort zum Öffnen musst du mindestens ein Recht einschränken, sonst ist die Datei nicht geschützt.',
};

export const messages = defineMessages(en, de, [pdf]);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
