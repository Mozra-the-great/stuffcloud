import { defineMessages, type ScopeKey } from '../scope.ts';

/**
 * Texts of the public pages `/privacy` and `/imprint` (A-12, ADR 0044); they load with the pages.
 *
 * The privacy text says what the code does. Its numbers and names come from `src/legal/facts.json`, which tests
 * compare with the code; the sentences have to be read again when something new is stored
 * (docs/PRIVACY-AND-LEGAL.md). It claims nothing about any law.
 */
const en = {
  'legal.unanswered':
    'The server does not answer at the moment. The periods below are the defaults of stuffcloud, and what the operator adds may be missing.',
  'legal.retry': 'Ask again',
  'legal.loading': 'Loading what the operator says',

  'imprint.title': 'Imprint and contact',
  'imprint.unanswered':
    'The server does not answer at the moment, so what the operator says cannot be shown.',
  'imprint.none': 'The operator of this server has published nothing here.',
  'imprint.who': 'Who runs this server',
  'imprint.abuse': 'Report misuse',
  'imprint.abuseText':
    'If something on this server is being misused or breaks the law, write to this address:',

  'privacy.title': 'Privacy',
  'privacy.template':
    'This text comes with the software stuffcloud and describes what the software does. It is a template and no legal advice. The operator of this server is responsible for what applies here.',

  'privacy.short.title': 'In short',
  'privacy.short.tools':
    'What you open in a tool stays in your browser. No tool sends it anywhere.',
  'privacy.short.tracking':
    'No tracking, no advertising, no statistics about you, and nothing is loaded from other servers.',
  'privacy.short.cookies':
    'Cookies only for signing in. stuffcloud writes no IP address into its database or its log.',

  'privacy.who.title': 'Who is responsible',
  'privacy.who.text':
    'The operator of this server. What they say about themselves is on the page "Imprint and contact".',

  'privacy.tools.title': 'The tools',
  'privacy.tools.text':
    'Files and texts are worked on in your browser. They are not sent to this server, and the tools have forgotten them once you close the page.',

  'privacy.visit.title': 'When you open a page',
  'privacy.visit.log':
    'Your browser sends your IP address with every request, because the answer has to get back to you. stuffcloud does not write it down. Its log has the time, the kind of request, the part of the app that was asked for (not what you typed), the result and how long it took.',
  'privacy.visit.throttle':
    'So that nobody can try out passwords without end, stuffcloud counts for each IP address (for IPv6: its first half) failed sign-ins and wrong API tokens, registrations and requests for reset links. It keeps such a count for at most {address} after the last one. The name typed at a failed sign-in is kept as a hash for at most {name}.',
  'privacy.visit.known':
    'After you have signed in, it remembers your IP address for your account for {time}, at most {count} addresses, so that strangers who try out your password do not hold you up.',
  'privacy.visit.memory':
    'These counts and addresses are only in the memory of the server. What has ended is removed every {time}, and a restart deletes everything.',
  'privacy.visit.others':
    'The operator may run other programs in front of stuffcloud, such as a web server, that keep a log of their own. stuffcloud knows nothing about them.',

  'privacy.account.title': 'If you have an account',
  'privacy.account.data':
    'Stored are your login name, your e-mail address, your role, when the account was made and last changed, when it was disabled and since when it is no longer an admin account. Your password is stored only as a hash (Argon2id).',
  'privacy.account.why':
    'This is needed so that you can sign in, the server knows what you may do, and mails about your account reach you. It is kept as long as the account exists.',

  'privacy.signIn.title': 'What is stored for signing in',
  'privacy.signIn.session':
    'Sessions: when you signed in, when the session was last used and when you last confirmed that it is you. The keys in your cookies are stored only as hashes. A session lasts at most {max}, and without use {idle}.',
  'privacy.signIn.passkey':
    'Passkeys: the public key, an identifier, the name you gave it, the address of the server it was made for, how the device can be reached, whether the passkey is backed up, a counter, and when it was added, changed and last used. Your fingerprint, your face and the private key stay with your device. Kept until you remove the passkey.',
  'privacy.signIn.app':
    'Authenticator app: the secret it shares with the server (encrypted if the operator has set up a key for that), when it was set up and last used, and wrong codes with their time, for {time}. The rest is kept until you turn it off.',
  'privacy.signIn.codes':
    'Recovery codes: as hashes, and which were used and when. Kept until you have new ones or turn the second factor off.',
  'privacy.signIn.links':
    'Links: a reset link as a hash for at most {reset}; an invitation as a hash for at most {invitation}, with the e-mail address it is for, if it is for one. The open step between password and second factor: at most {step}.',
  'privacy.signIn.tokens':
    'API tokens: the name, the first {count} characters, a hash, what the token may do, which token made it, and when it was made, changed and last used and when it ends. Kept until it ends or is revoked.',
  'privacy.signIn.changes':
    'Changes: the last {count} of each kind to how you sign in and to your API tokens, with the time, so that you notice when it was not you.',

  'privacy.signIn.cleanUp':
    'Sessions, links and API tokens that have ended are removed every {time}.',

  'privacy.audit.title': 'The audit log',
  'privacy.audit.text':
    'So that misuse can be looked into, the server notes sign-ins, refused attempts and changes: when, what, which account did it and what it was about. The log has internal numbers and no login names, e-mail addresses or IP addresses. An admin can look up which account a number belongs to. An entry is kept for {time}.',

  'privacy.deletion.title': 'When an account is deleted',
  'privacy.deletion.text':
    'What the database has stored about the account goes at once and for good, with its sessions, passkeys, codes, links and API tokens. What is left of it in the free space of the database file is normally overwritten within about {time}, while the server runs. The last admin account that can sign in cannot be deleted.',
  'privacy.deletion.audit':
    'The entries of the audit log stay until their time is over. They have only the number of the account, and stuffcloud can no longer say whose it was. Whoever noted the number before, or has a backup, still can.',
  'privacy.deletion.memory':
    'If there is a last mail, your address is only in the memory of the server until the mail has been delivered or given up, about {mail} at most. A hash of the address stays there for {hash}, so that nobody can have such mails sent to it again and again. How often a copy of the data was asked for is forgotten with the account, otherwise after {copy}.',
  'privacy.deletion.backups':
    'A deletion does not reach backups. There the account stays as it was until the operator deletes them.',

  'privacy.mail.title': 'Mails',
  'privacy.mail.text':
    'If the operator has set up a mail server, stuffcloud sends mails through it: a reset link when one was asked for, a notice when the way you sign in or your API tokens have changed or when too many wrong codes were entered for your account, and a last one when your account has been deleted. That mail server gets your e-mail address and the mail with your login name and the address of this server. There are no other mails.',

  'privacy.others.title': 'Who gets the data',
  'privacy.others.text':
    'stuffcloud passes data on to nobody but that mail server. The operator can read the database and the backups they make of it. The periods on this page do not hold for backups: only the operator can say how long those are kept.',

  'privacy.cookies.title': 'Cookies',
  'privacy.cookies.text':
    'There are two cookies. They are set only on the pages for signing in, registering, your account and administration; the tools need none. Scripts cannot read them, and they go to no other server.',
  'privacy.cookies.session':
    'Keeps you signed in. It is set when you sign in, deleted when you sign out, and lasts at most {time}.',
  'privacy.cookies.csrf':
    'Makes sure that a form comes from this site and not from another one. It is set when you open one of those pages and lasts until you close the browser.',

  'privacy.storage.title': 'What the app keeps in your browser',
  'privacy.storage.text':
    'These entries stay in your browser; the app does not send them to the server. They stay until you delete the data of this site in the settings of your browser. The app works without them.',
  'privacy.storage.locale': 'The language you have picked. Only when you have picked one.',
  'privacy.storage.season':
    'Whether you want to see the season decoration. Only when you have used its switch.',
  'privacy.storage.tools':
    'Which tools the operator has switched off, so that the list is right at once. From the first visit on.',
  'privacy.storage.cache':
    'The files of the app itself, so that it starts quickly and works without a network. From the first visit on; a new version replaces them.',

  'privacy.banner.title': 'Why there is no cookie banner',
  'privacy.banner.text':
    'A banner asks for consent to something that is not needed for what you want to do. The cookies and entries listed above serve only the app you have opened: signing in, your settings, a quick start. None of them follows you, and nobody else can read them. That is the reasoning of the project stuffcloud, not an assurance that no law asks for more.',

  'privacy.rights.title': 'Your data',
  'privacy.rights.text':
    'On the account page you see what is stored about you in the main, and change your password, your passkeys and your second factor. The server can make a copy of what is stored about your account and delete the account. There is no button for either in the app yet, only the interface for programs (API): ask the operator, who can do both. The copy leaves out passwords, keys and the like, and what is about others. Depending on the law that applies, you may have further rights, for example to complain to an authority.',

  'privacy.operator.title': 'From the operator of this server',
} as const;

const de: Readonly<Record<keyof typeof en, string>> = {
  'legal.unanswered':
    'Der Server antwortet gerade nicht. Die Fristen unten sind die Vorgaben von stuffcloud, und was der Betreiber ergänzt, fehlt vielleicht.',
  'legal.retry': 'Noch einmal fragen',
  'legal.loading': 'Die Angaben des Betreibers werden geladen',

  'imprint.title': 'Impressum und Kontakt',
  'imprint.unanswered':
    'Der Server antwortet gerade nicht, deshalb fehlen hier die Angaben des Betreibers.',
  'imprint.none': 'Der Betreiber dieses Servers hat hier nichts veröffentlicht.',
  'imprint.who': 'Wer diesen Server betreibt',
  'imprint.abuse': 'Missbrauch melden',
  'imprint.abuseText':
    'Wird auf diesem Server etwas missbraucht oder verstößt etwas gegen das Gesetz, schreibe an diese Adresse:',

  'privacy.title': 'Datenschutz',
  'privacy.template':
    'Dieser Text gehört zur Software stuffcloud und beschreibt, was die Software tut. Er ist eine Vorlage und keine Rechtsberatung. Für das, was hier gilt, ist der Betreiber dieses Servers verantwortlich.',

  'privacy.short.title': 'Kurz gesagt',
  'privacy.short.tools':
    'Was du in einem Tool öffnest, bleibt in deinem Browser. Kein Tool schickt es irgendwohin.',
  'privacy.short.tracking':
    'Kein Tracking, keine Werbung, keine Statistik über dich, und nichts wird von anderen Servern geladen.',
  'privacy.short.cookies':
    'Cookies nur für die Anmeldung. stuffcloud schreibt keine IP-Adresse in seine Datenbank oder sein Protokoll.',

  'privacy.who.title': 'Wer verantwortlich ist',
  'privacy.who.text':
    'Der Betreiber dieses Servers. Was er über sich angibt, steht auf der Seite „Impressum und Kontakt“.',

  'privacy.tools.title': 'Die Tools',
  'privacy.tools.text':
    'Dateien und Texte werden in deinem Browser verarbeitet. Sie werden nicht an diesen Server geschickt, und die Tools haben sie vergessen, sobald du die Seite schließt.',

  'privacy.visit.title': 'Wenn du eine Seite öffnest',
  'privacy.visit.log':
    'Dein Browser schickt mit jeder Anfrage deine IP-Adresse mit, denn die Antwort muss zu dir zurückfinden. stuffcloud schreibt sie nicht auf. In seinem Protokoll stehen die Zeit, die Art der Anfrage, der gefragte Teil der App (nicht, was du eingegeben hast), das Ergebnis und die Dauer.',
  'privacy.visit.throttle':
    'Damit niemand endlos Passwörter ausprobieren kann, zählt stuffcloud für jede IP-Adresse (bei IPv6: ihre erste Hälfte) fehlgeschlagene Anmeldungen und falsche API-Token, Registrierungen und Anfragen nach Links zum Zurücksetzen. So eine Zählung bleibt nach der letzten Anfrage für höchstens {address}. Der Name, der bei einer fehlgeschlagenen Anmeldung eingegeben wurde, bleibt als Hash für höchstens {name}.',
  'privacy.visit.known':
    'Nach deiner Anmeldung merkt es sich deine IP-Adresse zu deinem Konto für {time}, höchstens {count} Adressen. So halten dich Fremde, die dein Passwort ausprobieren, nicht auf.',
  'privacy.visit.memory':
    'Diese Zählungen und Adressen stehen nur im Arbeitsspeicher des Servers. Was abgelaufen ist, wird alle {time} entfernt, und ein Neustart löscht alles.',
  'privacy.visit.others':
    'Vielleicht betreibt der Betreiber vor stuffcloud weitere Programme, etwa einen Webserver, die ein eigenes Protokoll führen. Davon weiß stuffcloud nichts.',

  'privacy.account.title': 'Wenn du ein Konto hast',
  'privacy.account.data':
    'Gespeichert werden dein Anmeldename, deine E-Mail-Adresse, deine Rolle, wann das Konto angelegt und zuletzt geändert wurde, wann es gesperrt wurde und seit wann es kein Admin-Konto mehr ist. Dein Passwort wird nur als Hash gespeichert (Argon2id).',
  'privacy.account.why':
    'Das wird gebraucht, damit du dich anmelden kannst, der Server weiß, was du darfst, und Mails zu deinem Konto dich erreichen. Es bleibt, solange das Konto besteht.',

  'privacy.signIn.title': 'Was für die Anmeldung gespeichert wird',
  'privacy.signIn.session':
    'Sitzungen: wann du dich angemeldet hast, wann die Sitzung zuletzt benutzt wurde und wann du zuletzt bestätigt hast, dass du es bist. Die Schlüssel in deinen Cookies werden nur als Hash gespeichert. Eine Sitzung gilt höchstens {max}, ohne Nutzung {idle}.',
  'privacy.signIn.passkey':
    'Passkeys: der öffentliche Schlüssel, eine Kennung, der Name, den du vergeben hast, die Adresse des Servers, für die er gemacht ist, wie das Gerät erreichbar ist, ob der Passkey gesichert ist, ein Zähler und wann er hinzugefügt, geändert und zuletzt benutzt wurde. Dein Fingerabdruck, dein Gesicht und der private Schlüssel bleiben bei deinem Gerät. Bleibt, bis du den Passkey entfernst.',
  'privacy.signIn.app':
    'Authenticator-App: das Geheimnis, das sie mit dem Server teilt (verschlüsselt, wenn der Betreiber einen Schlüssel dafür eingerichtet hat), wann sie eingerichtet und zuletzt benutzt wurde, und falsche Codes mit ihrer Zeit für {time}. Das Übrige bleibt, bis du sie abschaltest.',
  'privacy.signIn.codes':
    'Wiederherstellungscodes: als Hash, und welche wann benutzt wurden. Bleiben, bis du neue hast oder den zweiten Faktor abschaltest.',
  'privacy.signIn.links':
    'Links: ein Link zum Zurücksetzen als Hash für höchstens {reset}; eine Einladung als Hash für höchstens {invitation}, mit der E-Mail-Adresse, für die sie gilt, falls sie nur für eine gilt. Der offene Schritt zwischen Passwort und zweitem Faktor: höchstens {step}.',
  'privacy.signIn.tokens':
    'API-Token: der Name, die ersten {count} Zeichen, ein Hash, was das Token darf, welches Token es erzeugt hat, wann es erzeugt, geändert und zuletzt benutzt wurde und wann es endet. Bleibt, bis es endet oder widerrufen wird.',
  'privacy.signIn.changes':
    'Änderungen: die letzten {count} jeder Art an deiner Anmeldung und deinen API-Token, mit der Zeit, damit du merkst, wenn du es nicht warst.',

  'privacy.signIn.cleanUp':
    'Abgelaufene Sitzungen, Links und API-Token werden alle {time} entfernt.',

  'privacy.audit.title': 'Das Audit-Log',
  'privacy.audit.text':
    'Damit sich Missbrauch aufklären lässt, hält der Server Anmeldungen, abgelehnte Versuche und Änderungen fest: wann, was, welches Konto es war und worum es ging. Im Log stehen interne Nummern und keine Anmeldenamen, E-Mail-Adressen oder IP-Adressen. Ein Admin kann nachsehen, zu welchem Konto eine Nummer gehört. Ein Eintrag bleibt für {time}.',

  'privacy.deletion.title': 'Wenn ein Konto gelöscht wird',
  'privacy.deletion.text':
    'Was die Datenbank zu dem Konto gespeichert hat, ist sofort und endgültig weg, mit seinen Sitzungen, Passkeys, Codes, Links und API-Token. Was davon im freien Platz der Datenbankdatei übrig ist, wird normalerweise innerhalb von etwa {time} überschrieben, solange der Server läuft. Das letzte Admin-Konto, das sich anmelden kann, lässt sich nicht löschen.',
  'privacy.deletion.audit':
    'Die Einträge im Audit-Log bleiben, bis ihre Zeit um ist. Darin steht nur die Nummer des Kontos, und stuffcloud kann nicht mehr sagen, wem sie gehörte. Wer sich die Nummer vorher notiert oder eine Sicherung hat, kann es noch.',
  'privacy.deletion.memory':
    'Gibt es eine letzte Mail, steht deine Adresse nur noch im Arbeitsspeicher des Servers, bis die Mail zugestellt oder aufgegeben ist, höchstens etwa {mail}. Ein Hash der Adresse bleibt dort für {hash}, damit niemand immer wieder solche Mails an sie auslösen kann. Wie oft eine Kopie der Daten verlangt wurde, wird mit dem Konto vergessen, sonst nach {copy}.',
  'privacy.deletion.backups':
    'Eine Löschung erreicht keine Sicherungen. Dort bleibt das Konto, wie es war, bis der Betreiber sie löscht.',

  'privacy.mail.title': 'Mails',
  'privacy.mail.text':
    'Hat der Betreiber einen Mailserver eingerichtet, verschickt stuffcloud darüber Mails: einen Link zum Zurücksetzen, wenn jemand danach gefragt hat, einen Hinweis, wenn sich deine Anmeldung oder deine API-Token geändert haben oder wenn für dein Konto zu viele falsche Codes eingegeben wurden, und eine letzte, wenn dein Konto gelöscht wurde. Dieser Mailserver bekommt deine E-Mail-Adresse und die Mail mit deinem Anmeldenamen und der Adresse dieses Servers. Andere Mails gibt es nicht.',

  'privacy.others.title': 'Wer die Daten bekommt',
  'privacy.others.text':
    'stuffcloud gibt Daten an niemanden weiter außer an diesen Mailserver. Der Betreiber kann die Datenbank lesen und die Sicherungen, die er davon macht. Die Fristen auf dieser Seite gelten nicht für Sicherungen: Wie lange die bleiben, kann nur der Betreiber sagen.',

  'privacy.cookies.title': 'Cookies',
  'privacy.cookies.text':
    'Es gibt zwei Cookies. Sie werden nur auf den Seiten für Anmeldung, Registrierung, dein Konto und die Verwaltung gesetzt; die Tools brauchen keine. Skripte können sie nicht lesen, und sie gehen an keinen anderen Server.',
  'privacy.cookies.session':
    'Hält dich angemeldet. Wird bei der Anmeldung gesetzt, beim Abmelden gelöscht und gilt höchstens {time}.',
  'privacy.cookies.csrf':
    'Stellt sicher, dass ein Formular von dieser Seite kommt und nicht von einer fremden. Wird gesetzt, wenn du eine dieser Seiten öffnest, und gilt, bis du den Browser schließt.',

  'privacy.storage.title': 'Was die App in deinem Browser ablegt',
  'privacy.storage.text':
    'Diese Einträge bleiben in deinem Browser; die App schickt sie nicht an den Server. Sie bleiben, bis du die Daten dieser Seite in den Einstellungen deines Browsers löschst. Die App funktioniert auch ohne sie.',
  'privacy.storage.locale': 'Die Sprache, die du gewählt hast. Nur, wenn du eine gewählt hast.',
  'privacy.storage.season':
    'Ob du die Saison-Dekoration sehen willst. Nur, wenn du ihren Schalter benutzt hast.',
  'privacy.storage.tools':
    'Welche Tools der Betreiber abgeschaltet hat, damit die Liste sofort stimmt. Ab dem ersten Besuch.',
  'privacy.storage.cache':
    'Die Dateien der App selbst, damit sie schnell startet und ohne Netz funktioniert. Ab dem ersten Besuch; eine neue Version ersetzt sie.',

  'privacy.banner.title': 'Warum es kein Cookie-Banner gibt',
  'privacy.banner.text':
    'Ein Banner fragt nach der Zustimmung zu etwas, das für dein Vorhaben nicht nötig ist. Die Cookies und Einträge oben dienen nur der App, die du geöffnet hast: Anmeldung, deine Einstellungen, ein schneller Start. Nichts davon verfolgt dich, und niemand sonst kann es lesen. Das ist die Überlegung des Projekts stuffcloud und keine Zusage, dass kein Gesetz mehr verlangt.',

  'privacy.rights.title': 'Deine Daten',
  'privacy.rights.text':
    'Auf der Kontoseite siehst du das Wichtigste, was über dich gespeichert ist, und änderst dein Passwort, deine Passkeys und deinen zweiten Faktor. Der Server kann eine Kopie dessen erstellen, was zu deinem Konto gespeichert ist, und das Konto löschen. Einen Knopf dafür gibt es in der App noch nicht, nur die Schnittstelle für Programme (API): Frage den Betreiber, er kann beides. In der Kopie fehlen Passwörter, Schlüssel und Ähnliches und was andere betrifft. Je nach geltendem Recht hast du vielleicht weitere Rechte, zum Beispiel dich bei einer Behörde zu beschweren.',

  'privacy.operator.title': 'Vom Betreiber dieses Servers',
};

export const messages = defineMessages(en, de);
export const t = messages.t;
export type LegalKey = ScopeKey<typeof messages>;
