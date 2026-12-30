import { defineMessages } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as tokens } from './tokens.ts';

/**
 * English texts of the copy of an account and of its deletion (`src/account/data`, #41): the source of the keys.
 * The admin area loads them too, because the question before a deletion is the same.
 */
export const en = {
  'data.title': 'Your data',
  'data.about':
    'Here you get a copy of everything that is stored about your account, and here you can delete the account.',
  'data.copy.title': 'A copy of your data',
  'data.copy.what':
    'The copy is a ZIP file. In it are the files of your sites, and in account.json:',
  'data.copy.profile':
    'Your account: login name, e-mail address, role, and when the password was set and last used',
  'data.copy.factors':
    'Your passkeys, whether an authenticator app is set up, and how many recovery codes are left',
  'data.copy.access':
    'Your sessions, API tokens, pending invitations and the accounts at login providers that are linked',
  'data.copy.sites':
    'Your sites, the names of deleted sites that are kept for you, and the zones that name you as somebody who may host there',
  'data.copy.log': 'The log: what you did, and what was done to your account',
  'data.copy.not':
    'Not in it: your password, codes and other secrets, and what is about somebody else, such as whom an invitation is for. What you open in the tools never leaves your browser, so there is nothing of it to copy.',
  'data.copy.care': 'Keep the file where nobody else can read it.',
  'data.copy.get': 'Download the copy',
  'data.copy.working': 'Making the copy',
  'data.copy.done':
    'The copy is complete. Your browser saves it as {name}. This page keeps nothing of it.',
  'data.copy.broken':
    'The copy broke off on the way, so nothing was saved. Check the connection and try again. It also breaks off when your session ends, for example because you did not use this server for a long time.',
  'data.copy.incomplete':
    'Files of your sites are missing in the copy {name}. account.json in it says at which sites.',
  'data.copy.hostingOff': 'Hosting is switched off on this server. Ask its operator for the files.',
  'data.copy.storage': 'The storage of the files cannot be used at the moment. Try again later.',
  'data.copy.lost':
    'Some files are not in the storage any more. Ask the operator of this server about them.',
  'data.copy.tooMany':
    'There are more files than fit into a copy. Ask the operator of this server for them.',
  'data.copy.unreadable':
    'Some files could not be read. Try again later, and if that does not help, tell the operator of this server.',
  'data.copy.busy': 'Too many copies were made at the same time. Try again later.',
  'data.copy.notSaved':
    'Your browser did not save the copy. Allow downloads for this page and try again.',
  'data.copy.wait': 'You have asked for several copies lately, or one is still being made. {wait}',
  'data.delete.title': 'Delete the account',
  'data.delete.what':
    'The account and everything stored about it is deleted at once. Before that you see exactly what goes and what stays.',
  'data.delete.copyFirst': 'If you want to keep your data, download a copy first.',
  'data.delete.start': 'Delete the account',
  'data.delete.ask': 'Delete the account {login} for good?',
  'data.delete.final': 'This cannot be undone.',
  'data.delete.goes': 'This is deleted',
  'data.delete.stays': 'This stays',
  'data.delete.nameFree':
    'After that the login name {login} is free at once: somebody else can take it.',
  'data.delete.mail': 'A last e-mail to {email} confirms it.',
  'data.delete.type': 'To confirm, enter the login name {login}',
  'data.delete.wrong': 'This is not the login name. Enter {login}.',
  'data.delete.now': 'Delete the account for good',
  'data.delete.changed':
    'Nothing was deleted: the account has changed since you were asked. Look at the list again before you confirm.',
  'data.delete.still': 'The server did not answer, and the account is still there. Try again.',
  'data.goes.account': 'The account {login}, with its role and settings',
  'data.goes.email': 'The e-mail address {email}',
  'data.goes.password': 'The password',
  'data.goes.app': 'The authenticator app as a second factor',
  'data.goes.recoveryCodes': { one: '{count} recovery code', other: '{count} recovery codes' },
  'data.goes.passkeys': { one: '{count} passkey', other: '{count} passkeys' },
  'data.goes.identities': {
    one: 'The link to {count} account at a login provider',
    other: 'The links to {count} accounts at login providers',
  },
  'data.goes.sessions': {
    one: '{count} session: the account is signed out everywhere',
    other: '{count} sessions: the account is signed out everywhere',
  },
  'data.goes.tokens': {
    one: '{count} API token: programs that use it lose their access',
    other:
      '{count} API tokens, also those that were made with one of them: programs that use them lose their access',
  },
  'data.goes.invitations': {
    one: '{count} pending invitation: its link stops working',
    other: '{count} pending invitations: their links stop working',
  },
  'data.goes.resetLinks': {
    one: '{count} link for a new password',
    other: '{count} links for a new password',
  },
  'data.goes.signInChanges': {
    one: '{count} note about a change to the ways to sign in',
    other: '{count} notes about changes to the ways to sign in',
  },
  'data.goes.sites': { one: '{count} site', other: '{count} sites' },
  'data.goes.invited': 'Invitations to this e-mail address, if there are any',
  'data.goes.tokenTable': 'These API tokens stop working',
  'data.stays.audit':
    'Entries in the log of the server, until they are old enough to be removed. They name the account only by a number that leads to nobody then.',
  'data.stays.backups':
    'Backups of the operator: the account stays in them until the operator deletes them.',
  'data.stays.file':
    'Remains in the free space of the database file. The server overwrites them, usually after about 10 minutes, sometimes after a good hour.',
  'data.stays.siteNames':
    'Names that were chosen for sites that first went online at least a day before their deletion, also for sites that are deleted already, and the names of blocked sites: nobody can take them for up to 90 days. They lead to nobody then.',
  'data.stays.services':
    'These service accounts and their API tokens, even if this account made them: {logins}',
  'data.last.title': 'Not possible yet: you are the last admin',
  'data.last.why':
    'Nothing was deleted. You are the only admin who can sign in with a password, and without one nobody could manage this server.',
  'data.last.way':
    'This is how it works: make another person with a password an admin. After that you can delete your account here.',
  'data.last.people': 'To the people',
  'data.last.back': 'Back',
  'data.files.title': 'Not possible yet: hosting is switched off',
  'data.files.why':
    'Nothing was deleted. Files of your sites are still on this server, and nobody would delete them while hosting is switched off.',
  'data.files.way':
    'Ask the operator of this server to switch hosting on again. After that you can delete your account here. Deleting your sites first does not help: their files stay too.',
  'data.end.deleted': 'Your account is deleted',
  'data.end.what':
    'The account {login} and everything that was stored about it is deleted. You are signed out everywhere.',
  'data.end.sites':
    'The server could not take every site off the web yet, so one of yours may still be up. It keeps trying by itself. If a site stays, tell the operator of this server.',
  'data.end.mail':
    'A last e-mail to {email} should confirm it in a few minutes. If none comes, the account is deleted all the same.',
  'data.end.tools': 'You can go on using the tools without an account.',
  'data.end.home': 'To the start page',
  'data.end.likely': 'Your account is probably deleted',
  'data.end.likelyWhy':
    'The answer of the server did not arrive, and you are signed out now. A deletion does that. To be sure, try to sign in as {login}: if that does not work any more, the account is deleted.',
  'data.end.signIn': 'To the sign-in',
  'data.end.unknown': 'It is not certain whether your account is deleted',
  'data.end.unknownWhy':
    'The server does not answer. Look again when the connection is back: this page then says what became of it.',
  'data.end.look': 'Look again',
  'data.end.left':
    'You left the page before the server answered. Open your account to see whether it is deleted.',
} as const satisfies Record<string, Message>;

/** The German texts; same keys as the English ones, checked when the module loads. */
export const de: Record<keyof typeof en, Message> = {
  'data.title': 'Deine Daten',
  'data.about':
    'Hier bekommst du eine Kopie von allem, was zu deinem Konto gespeichert ist, und hier kannst du das Konto löschen.',
  'data.copy.title': 'Eine Kopie deiner Daten',
  'data.copy.what':
    'Die Kopie ist eine ZIP-Datei. Darin sind die Dateien deiner Seiten, und in account.json:',
  'data.copy.profile':
    'Dein Konto: Anmeldename, E-Mail-Adresse, Rolle, und wann das Passwort gesetzt und zuletzt benutzt wurde',
  'data.copy.factors':
    'Deine Passkeys, ob eine Authenticator-App eingerichtet ist und wie viele Wiederherstellungscodes übrig sind',
  'data.copy.access':
    'Deine Sitzungen, API-Tokens, offenen Einladungen und die verknüpften Konten bei Anmeldeanbietern',
  'data.copy.sites':
    'Deine gehosteten Seiten, die Namen gelöschter Seiten, die für dich freigehalten werden, und die Zonen, die dich als berechtigt zum Hosten nennen',
  'data.copy.log': 'Das Protokoll: was du getan hast und was mit deinem Konto getan wurde',
  'data.copy.not':
    'Nicht darin: dein Passwort, Codes und andere Geheimnisse, und was jemand anderen betrifft, zum Beispiel für wen eine Einladung ist. Was du in den Werkzeugen öffnest, verlässt deinen Browser nie, also gibt es davon nichts zu kopieren.',
  'data.copy.care': 'Bewahre die Datei dort auf, wo sie sonst niemand lesen kann.',
  'data.copy.get': 'Kopie herunterladen',
  'data.copy.working': 'Kopie wird erstellt',
  'data.copy.done':
    'Die Kopie ist vollständig. Dein Browser speichert sie als {name}. Diese Seite behält nichts davon.',
  'data.copy.broken':
    'Die Kopie ist unterwegs abgebrochen, deshalb wurde nichts gespeichert. Prüfe die Verbindung und versuche es noch einmal. Sie bricht auch ab, wenn deine Sitzung endet, zum Beispiel weil du diesen Server lange nicht benutzt hast.',
  'data.copy.incomplete':
    'In der Kopie {name} fehlen Dateien deiner Seiten. account.json darin sagt, bei welchen Seiten.',
  'data.copy.hostingOff':
    'Das Hosten ist auf diesem Server ausgeschaltet. Frag seinen Betreiber nach den Dateien.',
  'data.copy.storage':
    'Der Speicher der Dateien ist gerade nicht benutzbar. Versuche es später noch einmal.',
  'data.copy.lost':
    'Manche Dateien sind nicht mehr im Speicher. Frag den Betreiber dieses Servers danach.',
  'data.copy.tooMany':
    'Es sind mehr Dateien, als in eine Kopie passen. Frag den Betreiber dieses Servers danach.',
  'data.copy.unreadable':
    'Manche Dateien ließen sich nicht lesen. Versuche es später noch einmal, und wenn das nicht hilft, sag dem Betreiber dieses Servers Bescheid.',
  'data.copy.busy':
    'Es wurden zu viele Kopien gleichzeitig erstellt. Versuche es später noch einmal.',
  'data.copy.notSaved':
    'Dein Browser hat die Kopie nicht gespeichert. Erlaube Downloads für diese Seite und versuche es noch einmal.',
  'data.copy.wait':
    'Du hast in letzter Zeit mehrere Kopien angefordert, oder eine wird noch erstellt. {wait}',
  'data.delete.title': 'Konto löschen',
  'data.delete.what':
    'Das Konto und alles, was dazu gespeichert ist, wird sofort gelöscht. Vorher siehst du genau, was gelöscht wird und was bleibt.',
  'data.delete.copyFirst': 'Wenn du deine Daten behalten willst, lade zuerst eine Kopie herunter.',
  'data.delete.start': 'Konto löschen',
  'data.delete.ask': 'Das Konto {login} endgültig löschen?',
  'data.delete.final': 'Das lässt sich nicht rückgängig machen.',
  'data.delete.goes': 'Das wird gelöscht',
  'data.delete.stays': 'Das bleibt',
  'data.delete.nameFree':
    'Danach ist der Anmeldename {login} sofort frei: Jemand anderes kann ihn nehmen.',
  'data.delete.mail': 'Eine letzte E-Mail an {email} bestätigt das Löschen.',
  'data.delete.type': 'Gib zur Bestätigung den Anmeldenamen {login} ein',
  'data.delete.wrong': 'Das ist nicht der Anmeldename. Gib {login} ein.',
  'data.delete.now': 'Konto endgültig löschen',
  'data.delete.changed':
    'Es wurde nichts gelöscht: Das Konto hat sich geändert, seit du gefragt wurdest. Sieh dir die Liste noch einmal an, bevor du bestätigst.',
  'data.delete.still':
    'Der Server hat nicht geantwortet, und das Konto ist noch da. Versuche es noch einmal.',
  'data.goes.account': 'Das Konto {login} mit Rolle und Einstellungen',
  'data.goes.email': 'Die E-Mail-Adresse {email}',
  'data.goes.password': 'Das Passwort',
  'data.goes.app': 'Die Authenticator-App als zweiter Faktor',
  'data.goes.recoveryCodes': {
    one: '{count} Wiederherstellungscode',
    other: '{count} Wiederherstellungscodes',
  },
  'data.goes.passkeys': { one: '{count} Passkey', other: '{count} Passkeys' },
  'data.goes.identities': {
    one: 'Die Verknüpfung mit {count} Konto bei einem Anmeldeanbieter',
    other: 'Die Verknüpfungen mit {count} Konten bei Anmeldeanbietern',
  },
  'data.goes.sessions': {
    one: '{count} Sitzung: Das Konto wird überall abgemeldet',
    other: '{count} Sitzungen: Das Konto wird überall abgemeldet',
  },
  'data.goes.tokens': {
    one: '{count} API-Token: Programme, die es benutzen, verlieren den Zugang',
    other:
      '{count} API-Tokens, auch solche, die mit einem davon erstellt wurden: Programme, die sie benutzen, verlieren den Zugang',
  },
  'data.goes.invitations': {
    one: '{count} offene Einladung: Ihr Link funktioniert nicht mehr',
    other: '{count} offene Einladungen: Ihre Links funktionieren nicht mehr',
  },
  'data.goes.resetLinks': {
    one: '{count} Link für ein neues Passwort',
    other: '{count} Links für ein neues Passwort',
  },
  'data.goes.signInChanges': {
    one: '{count} Notiz über eine Änderung an der Anmeldung',
    other: '{count} Notizen über Änderungen an der Anmeldung',
  },
  'data.goes.sites': { one: '{count} gehostete Seite', other: '{count} gehostete Seiten' },
  'data.goes.invited': 'Einladungen an diese E-Mail-Adresse, falls es welche gibt',
  'data.goes.tokenTable': 'Diese API-Tokens funktionieren dann nicht mehr',
  'data.stays.audit':
    'Einträge im Protokoll des Servers, bis sie alt genug sind und entfernt werden. Sie nennen das Konto nur mit einer Nummer, die dann zu niemandem mehr führt.',
  'data.stays.backups':
    'Sicherungskopien des Betreibers: Darin bleibt das Konto, bis der Betreiber sie löscht.',
  'data.stays.file':
    'Reste im freien Platz der Datenbankdatei. Der Server überschreibt sie, meist nach etwa 10 Minuten, manchmal erst nach gut einer Stunde.',
  'data.stays.siteNames':
    'Selbst gewählte Namen von Seiten, die mindestens einen Tag vor dem Löschen zum ersten Mal online gingen, auch von schon gelöschten, und die Namen gesperrter Seiten: Bis zu 90 Tage lang kann sie niemand nehmen. Sie führen dann zu niemandem mehr.',
  'data.stays.services':
    'Diese Dienstkonten und ihre API-Tokens, auch wenn dieses Konto sie erstellt hat: {logins}',
  'data.last.title': 'Das geht noch nicht: Du bist der letzte Admin',
  'data.last.why':
    'Es wurde nichts gelöscht. Du bist der einzige Admin, der sich mit einem Passwort anmelden kann, und ohne einen könnte niemand diesen Server verwalten.',
  'data.last.way':
    'So geht es weiter: Mache eine andere Person, die ein Passwort hat, zum Admin. Danach kannst du dein Konto hier löschen.',
  'data.last.people': 'Zu den Personen',
  'data.last.back': 'Zurück',
  'data.files.title': 'Das geht noch nicht: Das Hosten ist ausgeschaltet',
  'data.files.why':
    'Es wurde nichts gelöscht. Dateien deiner Seiten liegen noch auf diesem Server, und niemand würde sie löschen, solange das Hosten ausgeschaltet ist.',
  'data.files.way':
    'Bitte den Betreiber dieses Servers, das Hosten wieder einzuschalten. Danach kannst du dein Konto hier löschen. Vorher die Seiten zu löschen hilft nicht: Auch ihre Dateien bleiben.',
  'data.end.deleted': 'Dein Konto ist gelöscht',
  'data.end.what':
    'Das Konto {login} und alles, was dazu gespeichert war, ist gelöscht. Du bist überall abgemeldet.',
  'data.end.sites':
    'Der Server konnte noch nicht jede Seite aus dem Netz nehmen, eine von deinen kann also noch erreichbar sein. Er versucht es von selbst weiter. Wenn eine Seite bleibt, sag dem Betreiber dieses Servers Bescheid.',
  'data.end.mail':
    'Eine letzte E-Mail an {email} sollte das in ein paar Minuten bestätigen. Kommt keine, ist das Konto trotzdem gelöscht.',
  'data.end.tools': 'Die Werkzeuge kannst du ohne Konto weiter benutzen.',
  'data.end.home': 'Zur Startseite',
  'data.end.likely': 'Dein Konto ist wahrscheinlich gelöscht',
  'data.end.likelyWhy':
    'Die Antwort des Servers kam nicht an, und du bist jetzt abgemeldet. Das passiert beim Löschen. Sicher weißt du es, wenn du versuchst, dich als {login} anzumelden: Geht das nicht mehr, ist das Konto gelöscht.',
  'data.end.signIn': 'Zur Anmeldung',
  'data.end.unknown': 'Es ist nicht sicher, ob dein Konto gelöscht ist',
  'data.end.unknownWhy':
    'Der Server antwortet nicht. Sieh noch einmal nach, wenn die Verbindung wieder da ist: Diese Seite sagt dir dann, was daraus geworden ist.',
  'data.end.look': 'Noch einmal nachsehen',
  'data.end.left':
    'Du hast die Seite verlassen, bevor der Server geantwortet hat. Öffne dein Konto, um zu sehen, ob es gelöscht ist.',
};

export const messages = defineMessages(en, de, [tokens]);
export const t = messages.t;
