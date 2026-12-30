import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as admin } from './admin.ts';

/** English texts of the reports about sites (`src/admin/pages/Reports.svelte`, #55): the source of the keys. They load with its page. */
export const en = {
  'reports.views': 'What to show',
  'reports.open': 'Open reports',
  'reports.handled': 'Handled reports',
  'reports.blocked': 'Blocked sites',
  'reports.page': '{list}, page {page}',
  'reports.openWhat':
    'One line for each reported site, the one that waits longest first. A report is a hint and no proof: anybody can send one, and a script of the site itself can too.',
  'reports.handledWhat':
    'The latest first. They are deleted at the latest six months after somebody has dealt with them.',
  'reports.off':
    'Nobody can report a site at the moment: the operator has not set up a directory for the reports (STUFFCLOUD_EDGE_REPORTS_DIR).',
  'reports.failing':
    'New reports do not arrive at the moment: the server cannot read them. Its log says why.',
  'reports.openEmpty': 'No report waits.',
  'reports.handledEmpty': 'There are no handled reports.',
  'reports.site': 'Site',
  'reports.reasons': 'Reasons',
  'reports.count': 'Reports',
  'reports.first': 'First report',
  'reports.outcome': 'Result',
  'reports.takenDown': 'Site taken down',
  'reports.nothingDone': 'Closed, site left as it was',
  'reports.reason.phishing': 'Phishing or fraud',
  'reports.reason.malware': 'Malware',
  'reports.reason.illegal': 'Illegal content',
  'reports.reason.rights': 'Violation of rights',
  'reports.reason.other': 'Something else',
  'reports.reasonCount': '{reason} ({count})',
  'reports.view': 'View',
  'reports.viewOne': 'View the reports about {address}',
  'reports.one': 'Reports about {address}',
  'reports.goneSite': 'The site is deleted.',
  'reports.moved': 'Address now',
  'reports.owner': 'Owner',
  'reports.nobody': 'Nobody',
  'reports.visibility': 'Who can open it',
  'reports.public': 'Everybody on the internet',
  'reports.internal': 'Only the own network',
  'reports.withPassword': '{who}, with the password',
  'reports.state': 'State',
  'reports.state.draft': 'Not published yet',
  'reports.state.published': 'Online',
  'reports.state.expired': 'Expired',
  'reports.state.unpublished': 'Taken offline by its owner or an admin',
  'reports.state.blocked': 'Blocked since {date}',
  'reports.careful':
    'If you want to look at the site, open it in a private window, and enter and download nothing there.',
  'reports.list': 'What was reported',
  'reports.entry': '{reason}, {date}',
  'reports.noNote': 'Without a note',
  'reports.notKept': {
    one: '{count} more report was only counted.',
    other: '{count} more reports were only counted.',
  },
  'reports.allReasons': 'All reasons: {reasons}.',
  'reports.note': 'Note',
  'reports.noteHint':
    'For the other moderators, at most {max} characters. The owner of the site does not see it.',
  'reports.noteLong': 'This is too long: at most {max} characters.',
  'reports.noteWrong': 'This has characters that do not show. Remove them.',
  'reports.takeDown': 'Take the site down',
  'reports.close': 'Close without a measure',
  'reports.askTakeDown': 'Take {address} down?',
  'reports.whatTakeDown':
    'It goes offline and stays offline, whatever its owner does, until a moderator releases it. If it is deleted, nobody can take its address for 90 days, its owner neither; an admin can free it earlier. Nothing is deleted now. The reports are closed.',
  'reports.handledAt': '{result} on {date}.',
  'reports.itsNote': 'Note: {note}',
  'reports.back': 'Back to the list',
  'reports.doneTakenDown': '{address} is taken down.',
  'reports.doneClosed': 'The reports about {address} are closed.',
  'reports.newer': 'There are new reports about this site. Nothing was closed: look at them first.',
  'reports.conflict':
    'Nothing was changed: somebody has dealt with these reports meanwhile, or the site is deleted.',
  'reports.unsure':
    'The server did not answer, so it is not certain that this was done. Go back to the list to see it.',
  'reports.blockedWhat':
    'A moderator took these sites down. They stay offline, whatever their owners do, until they are released here.',
  'reports.blockedEmpty': 'No site is blocked.',
  'reports.blockedSince': 'Blocked since',
  'reports.unreadable': {
    one: 'The server cannot read {count} more site of this page.',
    other: 'The server cannot read {count} more sites of this page.',
  },
  'reports.release': 'Release',
  'reports.releaseOne': 'Release {address}',
  'reports.askRelease': 'Release {address}?',
  'reports.whatRelease':
    'The owner decides again whether it is online. If it was online when it was taken down, it is again at once.',
  'reports.released': '{address} is released.',
} as const satisfies Readonly<Record<string, Message>>;

export const de: Readonly<Record<keyof typeof en, Message>> = {
  'reports.views': 'Was gezeigt wird',
  'reports.open': 'Offene Meldungen',
  'reports.handled': 'Erledigte Meldungen',
  'reports.blocked': 'Gesperrte Seiten',
  'reports.page': '{list}, Seite {page}',
  'reports.openWhat':
    'Eine Zeile für jede gemeldete Seite, die am längsten wartende zuerst. Eine Meldung ist ein Hinweis und kein Beweis: Jeder kann eine senden, auch ein Skript der Seite selbst.',
  'reports.handledWhat':
    'Die neuesten zuerst. Sie werden spätestens sechs Monate nach der Bearbeitung gelöscht.',
  'reports.off':
    'Zurzeit kann niemand eine Seite melden: Der Betreiber hat kein Verzeichnis für die Meldungen eingerichtet (STUFFCLOUD_EDGE_REPORTS_DIR).',
  'reports.failing':
    'Neue Meldungen kommen zurzeit nicht an: Der Server kann sie nicht lesen. Der Grund steht in seinem Log.',
  'reports.openEmpty': 'Keine Meldung wartet.',
  'reports.handledEmpty': 'Es gibt keine erledigten Meldungen.',
  'reports.site': 'Seite',
  'reports.reasons': 'Gründe',
  'reports.count': 'Meldungen',
  'reports.first': 'Erste Meldung',
  'reports.outcome': 'Ergebnis',
  'reports.takenDown': 'Seite gesperrt',
  'reports.nothingDone': 'Geschlossen, Seite unverändert',
  'reports.reason.phishing': 'Phishing oder Betrug',
  'reports.reason.malware': 'Schadsoftware',
  'reports.reason.illegal': 'Illegale Inhalte',
  'reports.reason.rights': 'Verletzung von Rechten',
  'reports.reason.other': 'Etwas anderes',
  'reports.reasonCount': '{reason} ({count})',
  'reports.view': 'Ansehen',
  'reports.viewOne': 'Meldungen zu {address} ansehen',
  'reports.one': 'Meldungen zu {address}',
  'reports.goneSite': 'Die Seite ist gelöscht.',
  'reports.moved': 'Adresse jetzt',
  'reports.owner': 'Besitzer',
  'reports.nobody': 'Niemand',
  'reports.visibility': 'Wer sie öffnen kann',
  'reports.public': 'Alle im Internet',
  'reports.internal': 'Nur das eigene Netz',
  'reports.withPassword': '{who}, mit dem Passwort',
  'reports.state': 'Zustand',
  'reports.state.draft': 'Noch nicht veröffentlicht',
  'reports.state.published': 'Online',
  'reports.state.expired': 'Abgelaufen',
  'reports.state.unpublished': 'Vom Besitzer oder einem Admin offline genommen',
  'reports.state.blocked': 'Gesperrt seit {date}',
  'reports.careful':
    'Wenn du dir die Seite ansehen willst, öffne sie in einem privaten Fenster, gib dort nichts ein und lade nichts herunter.',
  'reports.list': 'Was gemeldet wurde',
  'reports.entry': '{reason}, {date}',
  'reports.noNote': 'Ohne Notiz',
  'reports.notKept': {
    one: '{count} weitere Meldung wurde nur gezählt.',
    other: '{count} weitere Meldungen wurden nur gezählt.',
  },
  'reports.allReasons': 'Alle Gründe: {reasons}.',
  'reports.note': 'Notiz',
  'reports.noteHint':
    'Für die anderen Moderatoren, höchstens {max} Zeichen. Der Besitzer der Seite sieht sie nicht.',
  'reports.noteLong': 'Das ist zu lang: höchstens {max} Zeichen.',
  'reports.noteWrong': 'Darin sind Zeichen, die man nicht sieht. Entferne sie.',
  'reports.takeDown': 'Seite sperren',
  'reports.close': 'Ohne Maßnahme schließen',
  'reports.askTakeDown': '{address} sperren?',
  'reports.whatTakeDown':
    'Sie geht offline und bleibt es, egal was ihr Besitzer tut, bis ein Moderator sie freigibt. Wird sie gelöscht, bekommt 90 Tage lang niemand ihre Adresse, auch ihr Besitzer nicht; ein Admin kann sie früher freigeben. Jetzt wird nichts gelöscht. Die Meldungen werden geschlossen.',
  'reports.handledAt': '{result} am {date}.',
  'reports.itsNote': 'Notiz: {note}',
  'reports.back': 'Zurück zur Liste',
  'reports.doneTakenDown': '{address} ist gesperrt.',
  'reports.doneClosed': 'Die Meldungen zu {address} sind geschlossen.',
  'reports.newer':
    'Es gibt neue Meldungen zu dieser Seite. Nichts wurde geschlossen: Sieh sie dir zuerst an.',
  'reports.conflict':
    'Nichts wurde geändert: Jemand hat diese Meldungen inzwischen bearbeitet, oder die Seite ist gelöscht.',
  'reports.unsure':
    'Der Server hat nicht geantwortet, darum ist nicht sicher, ob es geklappt hat. Geh zurück zur Liste, um es zu sehen.',
  'reports.blockedWhat':
    'Diese Seiten hat ein Moderator gesperrt. Sie bleiben offline, egal was ihre Besitzer tun, bis sie hier freigegeben werden.',
  'reports.blockedEmpty': 'Keine Seite ist gesperrt.',
  'reports.blockedSince': 'Gesperrt seit',
  'reports.unreadable': {
    one: 'Der Server kann {count} weitere Seite aus diesem Teil der Liste nicht lesen.',
    other: 'Der Server kann {count} weitere Seiten aus diesem Teil der Liste nicht lesen.',
  },
  'reports.release': 'Freigeben',
  'reports.releaseOne': '{address} freigeben',
  'reports.askRelease': '{address} freigeben?',
  'reports.whatRelease':
    'Der Besitzer entscheidet wieder, ob sie online ist. War sie bei der Sperre online, ist sie es sofort wieder.',
  'reports.released': '{address} ist freigegeben.',
};

export const messages = defineMessages(en, de, [admin]);
export type ReportsKey = ScopeKey<typeof messages>;
export const t = messages.t;
