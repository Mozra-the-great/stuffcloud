import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as factor } from './second-factor.ts';

/** English texts of the admin area (`src/admin`): the source of the keys. They load with its pages. */
export const en = {
  'admin.title': 'Admin area',
  'admin.checking': 'Checking your rights',
  'admin.loading': 'Loading the settings',
  'admin.retry': 'Load again',
  'admin.unknown': 'There is no such admin page',
  'admin.forbidden':
    'Only an admin of this server can use this area. Your account has another role. If you need something changed here, ask an admin.',
  'admin.back': 'Back to the admin area',
  'admin.settings': 'Setting',
  'admin.none': 'Nothing',
  'admin.field': 'Setting',
  'admin.never': 'Never changed: the default applies.',
  'admin.changed': 'Last changed on {date}.',
  'admin.save': 'Save',
  'admin.preview': 'Preview',
  'admin.previewNone': 'Saving would change nothing.',
  'admin.previewSome': {
    one: 'Saving would change {count} setting. Nothing is saved yet.',
    other: 'Saving would change {count} settings. Nothing is saved yet.',
  },
  'admin.previewTable': 'What would change',
  'admin.now': 'Now',
  'admin.then': 'After saving',
  'admin.saved': 'Saved.',
  'admin.unchanged': 'It was already set like this, so nothing was changed.',
  'admin.notSaved': 'The change did not reach the server. Try again.',
  'admin.lost':
    'The server did not answer, so it is not certain that the change was saved. Check now.',
  'admin.toReset': 'Reset to the default',
  'admin.askReset': 'Reset this setting?',
  'admin.reset': 'Reset',
  'admin.resetDone': 'The default applies again.',
  'admin.conflict': 'This setting was changed in the meantime',
  'admin.conflictWhat':
    'Somebody else, another tab or a program has changed it since you opened this page. Nothing of yours was saved.',
  'admin.conflictTable': 'Both versions',
  'admin.theirs': 'On the server',
  'admin.yours': 'Yours',
  'admin.takeTheirs': 'Take the version of the server',
  'admin.keepYours': 'Go on with mine',
  'admin.saveAgain':
    'Nothing is saved yet. Your version replaces the one of the server when you save.',
  'admin.resetAgain': 'Nothing is reset yet. Reset again if you still want the default.',
  'admin.signup.title': 'Registration',
  'admin.signup.about': 'Who can create an account on this server.',
  'admin.signup.mode': 'Who can register',
  'admin.signup.invite': 'Only people with an invitation',
  'admin.signup.inviteHint': 'The default. An admin creates the invitations.',
  'admin.signup.open': 'Everybody',
  'admin.signup.openHint': 'Whoever can open this server can create an account with the role user.',
  'admin.signup.oidc': 'Nobody here, only through single sign-on',
  'admin.signup.oidcHint': 'No registration with a password, not even with an invitation.',
  'admin.signup.reset':
    'Then only people with an invitation can register. Accounts that exist stay.',
  'admin.names.title': 'Reserved names',
  'admin.names.about': 'Site names nobody can take, besides the ones stuffcloud reserves itself.',
  'admin.names.list': 'Reserved names',
  'admin.names.hint': 'One name per line: 3 to 63 small letters, digits and hyphens.',
  'admin.names.invalid':
    'Not possible: name number {places}. A name has 3 to 63 small letters, digits and hyphens, no hyphen at either end, appears once and is not one that stuffcloud reserves itself.',
  'admin.names.tooMany': 'These are too many names. At most 1000 are possible.',
  'admin.names.reset':
    'Then only the names stuffcloud reserves itself are taken. The list is deleted.',
  'admin.tokens.title': 'Limits of API tokens',
  'admin.tokens.about': 'How long an API token with admin rights can live.',
  'admin.tokens.days': 'Longest life in days',
  'admin.tokens.daysText': { one: '{count} day', other: '{count} days' },
  'admin.tokens.hint':
    '1 to {max}. It holds for tokens that are created or changed from now on; the others keep their date.',
  'admin.tokens.invalid': 'Enter a whole number from 1 to {max}.',
  'admin.tokens.reset': 'Then a token with admin rights lives at most 90 days.',
  'admin.season.title': 'Season decoration',
  'admin.season.about': 'How this server looks on special days, for everybody.',
  'admin.season.choice': 'Decoration',
  'admin.season.auto': 'By the calendar',
  'admin.season.off': 'None',
  'admin.season.hint':
    'A named one is shown all year. Visitors see a change when they load the page again, and everybody can hide the decoration for themselves.',
  'admin.season.reset': 'Then the calendar decides again.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'admin.title': 'Admin-Bereich',
  'admin.checking': 'Deine Rechte werden geprüft',
  'admin.loading': 'Einstellungen werden geladen',
  'admin.retry': 'Noch einmal laden',
  'admin.unknown': 'Diese Admin-Seite gibt es nicht',
  'admin.forbidden':
    'Diesen Bereich kann nur ein Admin dieses Servers benutzen. Dein Konto hat eine andere Rolle. Wenn hier etwas geändert werden soll, frag einen Admin.',
  'admin.back': 'Zurück zum Admin-Bereich',
  'admin.settings': 'Einstellung',
  'admin.none': 'Nichts',
  'admin.field': 'Einstellung',
  'admin.never': 'Nie geändert: Es gilt die Vorgabe.',
  'admin.changed': 'Zuletzt geändert am {date}.',
  'admin.save': 'Speichern',
  'admin.preview': 'Vorschau',
  'admin.previewNone': 'Speichern würde nichts ändern.',
  'admin.previewSome': {
    one: 'Speichern würde {count} Einstellung ändern. Noch ist nichts gespeichert.',
    other: 'Speichern würde {count} Einstellungen ändern. Noch ist nichts gespeichert.',
  },
  'admin.previewTable': 'Was sich ändern würde',
  'admin.now': 'Jetzt',
  'admin.then': 'Nach dem Speichern',
  'admin.saved': 'Gespeichert.',
  'admin.unchanged': 'Es war schon so eingestellt, deshalb wurde nichts geändert.',
  'admin.notSaved': 'Die Änderung kam nicht beim Server an. Versuche es noch einmal.',
  'admin.lost':
    'Der Server hat nicht geantwortet, es ist also nicht sicher, dass die Änderung gespeichert ist. Prüfe es jetzt.',
  'admin.toReset': 'Auf die Vorgabe zurücksetzen',
  'admin.askReset': 'Diese Einstellung zurücksetzen?',
  'admin.reset': 'Zurücksetzen',
  'admin.resetDone': 'Es gilt wieder die Vorgabe.',
  'admin.conflict': 'Diese Einstellung wurde inzwischen geändert',
  'admin.conflictWhat':
    'Jemand anders, ein anderer Tab oder ein Programm hat sie geändert, seit du diese Seite geöffnet hast. Von dir wurde nichts gespeichert.',
  'admin.conflictTable': 'Beide Fassungen',
  'admin.theirs': 'Auf dem Server',
  'admin.yours': 'Deine',
  'admin.takeTheirs': 'Fassung des Servers übernehmen',
  'admin.keepYours': 'Mit meiner weitermachen',
  'admin.saveAgain':
    'Noch ist nichts gespeichert. Deine Fassung ersetzt die des Servers, wenn du speicherst.',
  'admin.resetAgain':
    'Noch ist nichts zurückgesetzt. Setze noch einmal zurück, wenn du die Vorgabe weiterhin willst.',
  'admin.signup.title': 'Registrierung',
  'admin.signup.about': 'Wer auf diesem Server ein Konto anlegen kann.',
  'admin.signup.mode': 'Wer sich registrieren kann',
  'admin.signup.invite': 'Nur wer eine Einladung hat',
  'admin.signup.inviteHint': 'Die Vorgabe. Einladungen erstellt ein Admin.',
  'admin.signup.open': 'Alle',
  'admin.signup.openHint':
    'Wer diesen Server öffnen kann, kann ein Konto mit der Rolle Benutzer anlegen.',
  'admin.signup.oidc': 'Hier niemand, nur über Single Sign-on',
  'admin.signup.oidcHint': 'Keine Registrierung mit Passwort, auch nicht mit einer Einladung.',
  'admin.signup.reset':
    'Dann kann sich nur noch registrieren, wer eine Einladung hat. Bestehende Konten bleiben.',
  'admin.names.title': 'Reservierte Namen',
  'admin.names.about':
    'Seitennamen, die niemand nehmen kann, zusätzlich zu denen, die stuffcloud selbst reserviert.',
  'admin.names.list': 'Reservierte Namen',
  'admin.names.hint': 'Ein Name pro Zeile: 3 bis 63 Kleinbuchstaben, Ziffern und Bindestriche.',
  'admin.names.invalid':
    'Nicht möglich: Name Nummer {places}. Ein Name hat 3 bis 63 Kleinbuchstaben, Ziffern und Bindestriche, keinen Bindestrich am Anfang oder Ende, kommt einmal vor und ist keiner, den stuffcloud selbst reserviert.',
  'admin.names.tooMany': 'Das sind zu viele Namen. Höchstens 1000 sind möglich.',
  'admin.names.reset':
    'Dann sind nur noch die Namen vergeben, die stuffcloud selbst reserviert. Die Liste wird gelöscht.',
  'admin.tokens.title': 'Grenzen für API-Tokens',
  'admin.tokens.about': 'Wie lange ein API-Token mit Admin-Rechten leben kann.',
  'admin.tokens.days': 'Längste Lebensdauer in Tagen',
  'admin.tokens.daysText': { one: '{count} Tag', other: '{count} Tage' },
  'admin.tokens.hint':
    '1 bis {max}. Es gilt für Tokens, die ab jetzt erstellt oder geändert werden; die anderen behalten ihr Datum.',
  'admin.tokens.invalid': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'admin.tokens.reset': 'Dann lebt ein Token mit Admin-Rechten höchstens 90 Tage.',
  'admin.season.title': 'Saison-Dekoration',
  'admin.season.about': 'Wie dieser Server an besonderen Tagen aussieht, für alle.',
  'admin.season.choice': 'Dekoration',
  'admin.season.auto': 'Nach dem Kalender',
  'admin.season.off': 'Keine',
  'admin.season.hint':
    'Eine benannte wird das ganze Jahr gezeigt. Eine Änderung sehen Besucher, wenn sie die Seite neu laden, und jeder kann die Dekoration für sich ausblenden.',
  'admin.season.reset': 'Dann entscheidet wieder der Kalender.',
};

export const messages = defineMessages(en, de, [factor]);
export type AdminKey = ScopeKey<typeof messages>;
export const t = messages.t;
