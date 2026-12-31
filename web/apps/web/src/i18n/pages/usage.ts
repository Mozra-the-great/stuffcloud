import { defineMessages } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as tokens } from './tokens.ts';

/** English texts of what the own sites use (`src/account/usage`, #50): the source of the keys. */
export const en = {
  'usage.title': 'Your storage',
  'usage.storage': 'Storage',
  'usage.sites': 'Sites',
  'usage.of': '{used} of {most}',
  'usage.perSite': 'Each site',
  'usage.perSiteText': 'Up to {size}, {files} files and {folders} folders',
  'usage.over':
    'You have more than your limits allow. Nothing is deleted, but you cannot add anything until you have less.',
  'usage.counting':
    'Each file and each folder counts {bytes} bytes on top of its content. Versions that are not published yet count too, and so do the kept names of deleted sites for the number of sites.',
  'usage.list': 'Your sites',
  'usage.page': 'Your sites, page {page}',
  'usage.none': 'You have no sites.',
  'usage.address': 'Site',
  'usage.state': 'State',
  'usage.state.draft': 'Not published yet',
  'usage.state.published': 'Online',
  'usage.state.expired': 'Expired',
  'usage.state.unpublished': 'Taken offline',
  'usage.state.blocked': 'Blocked',
  'usage.view': 'Details',
  'usage.viewBlock': 'Details of the block of {address}',
  'usage.blockedOne': '{address} is blocked',
  'usage.blockedWhat':
    'A moderator of this server took the site down. It is offline until they release it, whatever you do. Its files are still there. If you delete it, its address stays blocked for a while.',
  'usage.message': 'What the moderator wrote',
  'usage.appeal': 'Say something against it',
  'usage.appealWhat':
    'The moderators and admins of this server read it. You can send one appeal for each block and cannot change it later. The answer is the release of the site, or a message here.',
  'usage.appealText': 'Why the block is wrong',
  'usage.appealHint': 'At most {max} characters, without passwords.',
  'usage.appealMissing': 'Enter why the block is wrong.',
  'usage.appealWrong': 'This is longer than {max} characters, or has characters that do not show.',
  'usage.appealSend': 'Send the appeal',
  'usage.appealSent': 'The moderators have your appeal about {address}.',
  'usage.appealed': 'You sent an appeal on {date}. A moderator can read it.',
  'usage.appealNotNow':
    'Nothing was sent: the site is not blocked any more, or there is an appeal already.',
  'usage.appealUnsure':
    'The server did not answer, so it is not certain that the appeal arrived. Go back to the list to see it.',
  'usage.toList': 'Back to your sites',
  'usage.blocked':
    'A moderator of this server took a site of yours down. It is offline until they release it. Nothing of it is deleted.',
  'usage.version': 'Published version',
  'usage.newVersion': 'New version',
  'usage.noVersion': 'None',
  'usage.counts': 'Storage used',
  'usage.files': { one: '{size}, {count} file', other: '{size}, {count} files' },
  'usage.unreadable': {
    one: 'The server cannot read {count} site on this page. Ask its operator about it.',
    other: 'The server cannot read {count} sites on this page. Ask its operator about them.',
  },
  'usage.previous': 'Previous page',
  'usage.next': 'Next page',
  'usage.back': 'Back to your account',
} as const satisfies Readonly<Record<string, Message>>;

export type UsageKey = keyof typeof en;

export const de: Readonly<Record<UsageKey, Message>> = {
  'usage.title': 'Dein Speicher',
  'usage.storage': 'Speicher',
  'usage.sites': 'Seiten',
  'usage.of': '{used} von {most}',
  'usage.perSite': 'Jede Seite',
  'usage.perSiteText': 'Bis zu {size}, {files} Dateien und {folders} Ordner',
  'usage.over':
    'Du hast mehr, als deine Grenzen erlauben. Nichts wird gelöscht, aber du kannst nichts hinzufügen, bis du weniger hast.',
  'usage.counting':
    'Jede Datei und jeder Ordner zählt {bytes} Byte zusätzlich zum Inhalt. Noch nicht veröffentlichte Versionen zählen mit, bei der Anzahl der Seiten auch die aufgehobenen Namen gelöschter Seiten.',
  'usage.list': 'Deine Seiten',
  'usage.page': 'Deine Seiten, Seite {page} der Liste',
  'usage.none': 'Du hast keine Seiten.',
  'usage.address': 'Seite',
  'usage.state': 'Zustand',
  'usage.state.draft': 'Noch nicht veröffentlicht',
  'usage.state.published': 'Online',
  'usage.state.expired': 'Abgelaufen',
  'usage.state.unpublished': 'Offline genommen',
  'usage.state.blocked': 'Gesperrt',
  'usage.view': 'Einzelheiten',
  'usage.viewBlock': 'Einzelheiten zur Sperre von {address}',
  'usage.blockedOne': '{address} ist gesperrt',
  'usage.blockedWhat':
    'Ein Moderator dieses Servers hat die Seite gesperrt. Sie ist offline, bis er sie freigibt, egal was du tust. Ihre Dateien sind noch da. Wenn du sie löschst, bleibt ihre Adresse eine Weile gesperrt.',
  'usage.message': 'Was der Moderator geschrieben hat',
  'usage.appeal': 'Einspruch einlegen',
  'usage.appealWhat':
    'Die Moderatoren und Admins dieses Servers lesen ihn. Für jede Sperre kannst du einen Einspruch senden und ihn danach nicht ändern. Die Antwort ist die Freigabe der Seite oder eine Nachricht hier.',
  'usage.appealText': 'Warum die Sperre falsch ist',
  'usage.appealHint': 'Höchstens {max} Zeichen, ohne Passwörter.',
  'usage.appealMissing': 'Schreib, warum die Sperre falsch ist.',
  'usage.appealWrong':
    'Das ist länger als {max} Zeichen, oder darin sind Zeichen, die man nicht sieht.',
  'usage.appealSend': 'Einspruch senden',
  'usage.appealSent': 'Die Moderatoren haben deinen Einspruch zu {address}.',
  'usage.appealed': 'Du hast am {date} Einspruch eingelegt. Ein Moderator kann ihn lesen.',
  'usage.appealNotNow':
    'Nichts wurde gesendet: Die Seite ist nicht mehr gesperrt, oder es gibt schon einen Einspruch.',
  'usage.appealUnsure':
    'Der Server hat nicht geantwortet, darum ist nicht sicher, ob der Einspruch angekommen ist. Geh zurück zur Liste, um es zu sehen.',
  'usage.toList': 'Zurück zu deinen Seiten',
  'usage.blocked':
    'Ein Moderator dieses Servers hat eine deiner Seiten gesperrt. Sie ist offline, bis er sie freigibt. Nichts davon ist gelöscht.',
  'usage.version': 'Veröffentlichte Version',
  'usage.newVersion': 'Neue Version',
  'usage.noVersion': 'Keine',
  'usage.counts': 'Belegter Speicher',
  'usage.files': { one: '{size}, {count} Datei', other: '{size}, {count} Dateien' },
  'usage.unreadable': {
    one: 'Der Server kann {count} Seite auf dieser Seite der Liste nicht lesen. Frag seinen Betreiber danach.',
    other:
      'Der Server kann {count} Seiten auf dieser Seite der Liste nicht lesen. Frag seinen Betreiber danach.',
  },
  'usage.previous': 'Vorherige Seite',
  'usage.next': 'Nächste Seite',
  'usage.back': 'Zurück zu deinem Konto',
};

export const messages = defineMessages(en, de, [tokens]);
export const t = messages.t;
