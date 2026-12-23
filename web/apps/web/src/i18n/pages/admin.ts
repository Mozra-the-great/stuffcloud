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
  'admin.unsureWhat':
    'The server did not answer, and the setting is another one now. That can be your change or one of somebody else.',
  'admin.smtp.title': 'Mail server',
  'admin.smtp.about':
    'How this server sends mail, for example a link to reset a password. Without it, nothing is sent.',
  'admin.smtp.reset': 'Then this server sends no mail. A stored password is deleted.',
  'admin.smtp.host': 'Host',
  'admin.smtp.hostHint': 'A name such as smtp.example.com, or an IP address.',
  'admin.smtp.hostInvalid': 'Enter a host name or an IP address, without a port.',
  'admin.smtp.port': 'Port',
  'admin.smtp.portHint': 'Often 587 for STARTTLS and 465 for TLS. 1 to {max}.',
  'admin.smtp.portInvalid': 'Enter a whole number from 1 to {max}.',
  'admin.smtp.security': 'Encryption',
  'admin.smtp.securityHint':
    'Without encryption only for a mail server on the same machine or network, and without signing in.',
  'admin.smtp.securityInvalid':
    'A password is never sent without encryption. Choose STARTTLS or TLS, or no sign-in.',
  'admin.smtp.starttls': 'STARTTLS',
  'admin.smtp.tls': 'TLS',
  'admin.smtp.plain': 'No encryption',
  'admin.smtp.username': 'User name',
  'admin.smtp.usernameInvalid': 'Enter the user name of the mail server.',
  'admin.smtp.password': 'Password of the mail server',
  'admin.smtp.passwordInvalid':
    'The server cannot take this password. Choose again where it comes from.',
  'admin.smtp.noLogin': 'No sign-in',
  'admin.smtp.noLoginHint': 'A stored password is deleted when you save.',
  'admin.smtp.keep': 'Keep the stored password',
  'admin.smtp.keepHint': 'It is stored encrypted and never shown.',
  'admin.smtp.setAt': 'Set on {date}. It is never shown.',
  'admin.smtp.new': 'Enter a password',
  'admin.smtp.newHint': 'It is stored encrypted and never shown again.',
  'admin.smtp.value': 'New password',
  'admin.smtp.valueHint':
    'This password is sent to {host}, port {port}, encryption: {security}. Check first that this is your mail server.',
  'admin.smtp.valueInvalid': 'Enter the password, at most 1024 bytes and without line breaks.',
  'admin.smtp.ref': 'From a variable of the server',
  'admin.smtp.refHint': 'The password stays in the configuration of the deployment.',
  'admin.smtp.refName': 'Name of the variable',
  'admin.smtp.refNameHint': 'It begins with {prefix}. Only the name is stored, not the password.',
  'admin.smtp.refInvalid':
    'Enter a name that begins with {prefix}: capital letters, digits and underscores, at most 64 characters.',
  'admin.smtp.refText': 'From the variable {name}',
  'admin.smtp.storedText': 'The stored password',
  'admin.smtp.valueText': 'A new password',
  'admin.smtp.noKey':
    'This server has no key to encrypt a password with, so nothing was stored. Use a variable of the server, or have the operator set up a key.',
  'admin.smtp.reentry':
    'The stored password belongs to the host, port and encryption it was entered for and is not sent anywhere else. Enter it again, or use a variable.',
  'admin.smtp.unusable': 'The stored password cannot be used, so no mail is sent. {reason}',
  'admin.smtp.from': 'Sender address',
  'admin.smtp.fromHint': 'Such as noreply@example.com.',
  'admin.smtp.fromInvalid': 'Enter an e-mail address.',
  'admin.smtp.fromName': 'Sender name',
  'admin.smtp.fromNameHint': 'Shown next to the address. Can stay empty.',
  'admin.smtp.fromNameInvalid':
    'At most 64 characters, without quotation marks, angle brackets and backslashes.',
  'admin.secrets.title': 'Stored secrets',
  'admin.secrets.about':
    'Passwords this server keeps encrypted, and the keys it does that with. A secret itself is never shown.',
  'admin.secrets.loading': 'Loading the state of the secrets',
  'admin.secrets.on': 'Secrets can be stored',
  'admin.secrets.onWhat':
    'A secret that is entered in the admin area is encrypted with the active key.',
  'admin.secrets.off': 'Secrets cannot be stored',
  'admin.secrets.noKey':
    'This server has no key for secrets. The operator can set one up; a variable of the server works without it.',
  'admin.secrets.keyInvalid':
    'The key file of this server is not valid. The log of the server says which line is wrong.',
  'admin.secrets.keyMissing': 'The key it was encrypted with is not in the key file any more.',
  'admin.secrets.cannotDecrypt':
    'It cannot be decrypted: its key or the settings of the mail server were changed, perhaps by a stranger. First check host, port and encryption there. Enter the password again only when they are right.',
  'admin.secrets.unusable': 'The server does not say why in a way this page knows.',
  'admin.secrets.keys': 'Keys',
  'admin.secrets.key': 'Key',
  'admin.secrets.use': 'State',
  'admin.secrets.count': 'Secrets',
  'admin.secrets.active': 'Active',
  'admin.secrets.old': 'Only for reading',
  'admin.secrets.missing': 'Not in the key file',
  'admin.secrets.unavailable': 'Not usable',
  'admin.secrets.smtp': 'Password of the mail server',
  'admin.secrets.outdated': {
    one: '{count} secret is still encrypted with an older key.',
    other: '{count} secrets are still encrypted with an older key.',
  },
  'admin.secrets.rewrap': 'Encrypt with the active key',
  'admin.secrets.ask': {
    one: 'Encrypt {count} secret again?',
    other: 'Encrypt {count} secrets again?',
  },
  'admin.secrets.askWhat':
    'The secrets stay the same. Afterwards the older key is no longer needed for them, only for backups from before.',
  'admin.secrets.rewrapped': {
    one: '{count} secret is encrypted with the active key now.',
    other: '{count} secrets are encrypted with the active key now.',
  },
  'admin.secrets.failed': {
    one: '{count} secret could not be opened and is as it was.',
    other: '{count} secrets could not be opened and are as they were.',
  },
  'admin.secrets.gone': 'The server has no usable key any more, so nothing was changed.',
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
  'admin.unsureWhat':
    'Der Server hat nicht geantwortet, und die Einstellung ist jetzt eine andere. Das kann deine Änderung sein oder die von jemand anderem.',
  'admin.smtp.title': 'Mail-Server',
  'admin.smtp.about':
    'Wie dieser Server Mails verschickt, zum Beispiel einen Link zum Zurücksetzen des Passworts. Ohne ihn wird nichts verschickt.',
  'admin.smtp.reset':
    'Dann verschickt dieser Server keine Mails. Ein gespeichertes Passwort wird gelöscht.',
  'admin.smtp.host': 'Host',
  'admin.smtp.hostHint': 'Ein Name wie smtp.example.com oder eine IP-Adresse.',
  'admin.smtp.hostInvalid': 'Gib einen Hostnamen oder eine IP-Adresse ein, ohne Port.',
  'admin.smtp.port': 'Port',
  'admin.smtp.portHint': 'Oft 587 für STARTTLS und 465 für TLS. 1 bis {max}.',
  'admin.smtp.portInvalid': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'admin.smtp.security': 'Verschlüsselung',
  'admin.smtp.securityHint':
    'Ohne Verschlüsselung nur für einen Mail-Server auf demselben Rechner oder im selben Netz, und ohne Anmeldung.',
  'admin.smtp.securityInvalid':
    'Ein Passwort wird nie ohne Verschlüsselung verschickt. Wähle STARTTLS oder TLS, oder keine Anmeldung.',
  'admin.smtp.starttls': 'STARTTLS',
  'admin.smtp.tls': 'TLS',
  'admin.smtp.plain': 'Keine Verschlüsselung',
  'admin.smtp.username': 'Benutzername',
  'admin.smtp.usernameInvalid': 'Gib den Benutzernamen beim Mail-Server ein.',
  'admin.smtp.password': 'Passwort des Mail-Servers',
  'admin.smtp.passwordInvalid':
    'Der Server kann dieses Passwort nicht nehmen. Wähle noch einmal, woher es kommt.',
  'admin.smtp.noLogin': 'Keine Anmeldung',
  'admin.smtp.noLoginHint': 'Ein gespeichertes Passwort wird beim Speichern gelöscht.',
  'admin.smtp.keep': 'Gespeichertes Passwort behalten',
  'admin.smtp.keepHint': 'Es ist verschlüsselt gespeichert und wird nie angezeigt.',
  'admin.smtp.setAt': 'Gesetzt am {date}. Es wird nie angezeigt.',
  'admin.smtp.new': 'Passwort eingeben',
  'admin.smtp.newHint': 'Es wird verschlüsselt gespeichert und nie wieder angezeigt.',
  'admin.smtp.value': 'Neues Passwort',
  'admin.smtp.valueHint':
    'Dieses Passwort wird an {host}, Port {port}, geschickt, Verschlüsselung: {security}. Prüfe zuerst, ob das dein Mail-Server ist.',
  'admin.smtp.valueInvalid': 'Gib das Passwort ein, höchstens 1024 Bytes und ohne Zeilenumbrüche.',
  'admin.smtp.ref': 'Aus einer Variablen des Servers',
  'admin.smtp.refHint': 'Das Passwort bleibt in der Konfiguration des Deployments.',
  'admin.smtp.refName': 'Name der Variablen',
  'admin.smtp.refNameHint':
    'Er beginnt mit {prefix}. Gespeichert wird nur der Name, nicht das Passwort.',
  'admin.smtp.refInvalid':
    'Gib einen Namen ein, der mit {prefix} beginnt: Großbuchstaben, Ziffern und Unterstriche, höchstens 64 Zeichen.',
  'admin.smtp.refText': 'Aus der Variablen {name}',
  'admin.smtp.storedText': 'Das gespeicherte Passwort',
  'admin.smtp.valueText': 'Ein neues Passwort',
  'admin.smtp.noKey':
    'Dieser Server hat keinen Schlüssel, um ein Passwort zu verschlüsseln, deshalb wurde nichts gespeichert. Nimm eine Variable des Servers oder lass den Betreiber einen Schlüssel einrichten.',
  'admin.smtp.reentry':
    'Das gespeicherte Passwort gehört zu dem Host, dem Port und der Verschlüsselung, für die es eingegeben wurde, und wird nirgendwo anders hingeschickt. Gib es noch einmal ein oder nimm eine Variable.',
  'admin.smtp.unusable':
    'Das gespeicherte Passwort ist nicht benutzbar, deshalb werden keine Mails verschickt. {reason}',
  'admin.smtp.from': 'Absenderadresse',
  'admin.smtp.fromHint': 'Zum Beispiel noreply@example.com.',
  'admin.smtp.fromInvalid': 'Gib eine E-Mail-Adresse ein.',
  'admin.smtp.fromName': 'Absendername',
  'admin.smtp.fromNameHint': 'Steht neben der Adresse. Kann leer bleiben.',
  'admin.smtp.fromNameInvalid':
    'Höchstens 64 Zeichen, ohne Anführungszeichen, spitze Klammern und umgekehrte Schrägstriche.',
  'admin.secrets.title': 'Gespeicherte Geheimnisse',
  'admin.secrets.about':
    'Passwörter, die dieser Server verschlüsselt aufbewahrt, und die Schlüssel dafür. Ein Geheimnis selbst wird nie angezeigt.',
  'admin.secrets.loading': 'Stand der Geheimnisse wird geladen',
  'admin.secrets.on': 'Geheimnisse können gespeichert werden',
  'admin.secrets.onWhat':
    'Ein Geheimnis, das im Admin-Bereich eingegeben wird, wird mit dem aktiven Schlüssel verschlüsselt.',
  'admin.secrets.off': 'Geheimnisse können nicht gespeichert werden',
  'admin.secrets.noKey':
    'Dieser Server hat keinen Schlüssel für Geheimnisse. Der Betreiber kann einen einrichten; eine Variable des Servers geht auch ohne.',
  'admin.secrets.keyInvalid':
    'Die Schlüsseldatei dieses Servers ist ungültig. Im Log des Servers steht, welche Zeile falsch ist.',
  'admin.secrets.keyMissing':
    'Der Schlüssel, mit dem es verschlüsselt wurde, steht nicht mehr in der Schlüsseldatei.',
  'admin.secrets.cannotDecrypt':
    'Es lässt sich nicht entschlüsseln: Sein Schlüssel oder die Einstellungen des Mail-Servers wurden geändert, vielleicht von Fremden. Prüfe dort zuerst Host, Port und Verschlüsselung. Gib das Passwort erst dann noch einmal ein, wenn sie stimmen.',
  'admin.secrets.unusable': 'Der Server nennt keinen Grund, den diese Seite kennt.',
  'admin.secrets.keys': 'Schlüssel',
  'admin.secrets.key': 'Schlüssel',
  'admin.secrets.use': 'Stand',
  'admin.secrets.count': 'Geheimnisse',
  'admin.secrets.active': 'Aktiv',
  'admin.secrets.old': 'Nur zum Lesen',
  'admin.secrets.missing': 'Nicht in der Schlüsseldatei',
  'admin.secrets.unavailable': 'Nicht benutzbar',
  'admin.secrets.smtp': 'Passwort des Mail-Servers',
  'admin.secrets.outdated': {
    one: '{count} Geheimnis ist noch mit einem älteren Schlüssel verschlüsselt.',
    other: '{count} Geheimnisse sind noch mit einem älteren Schlüssel verschlüsselt.',
  },
  'admin.secrets.rewrap': 'Mit dem aktiven Schlüssel verschlüsseln',
  'admin.secrets.ask': {
    one: '{count} Geheimnis neu verschlüsseln?',
    other: '{count} Geheimnisse neu verschlüsseln?',
  },
  'admin.secrets.askWhat':
    'Die Geheimnisse bleiben gleich. Danach wird der ältere Schlüssel für sie nicht mehr gebraucht, nur noch für Backups von vorher.',
  'admin.secrets.rewrapped': {
    one: '{count} Geheimnis ist jetzt mit dem aktiven Schlüssel verschlüsselt.',
    other: '{count} Geheimnisse sind jetzt mit dem aktiven Schlüssel verschlüsselt.',
  },
  'admin.secrets.failed': {
    one: '{count} Geheimnis ließ sich nicht öffnen und ist unverändert.',
    other: '{count} Geheimnisse ließen sich nicht öffnen und sind unverändert.',
  },
  'admin.secrets.gone':
    'Der Server hat keinen benutzbaren Schlüssel mehr, deshalb wurde nichts geändert.',
};

export const messages = defineMessages(en, de, [factor]);
export type AdminKey = ScopeKey<typeof messages>;
export const t = messages.t;
