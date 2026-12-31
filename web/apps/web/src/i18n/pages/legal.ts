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
    'Cookies only for signing in, and for the password of a site if it asks for one. stuffcloud writes no IP address into its database or its log.',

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
  'privacy.signIn.deadline':
    'Time for a second factor, if this server asks you for one and you have none: how much of it is used up, and whether a mail reminded you. Kept until you have needed none, or had one, for as long as that time.',
  'privacy.signIn.links':
    'Links: a reset link as a hash for at most {reset}; an invitation as a hash for at most {invitation}, with the e-mail address it is for, if it is for one. The open step between password and second factor: at most {step}.',
  'privacy.signIn.tokens':
    'API tokens: the name, the first {count} characters, a hash, what the token may do, which token made it, and when it was made, changed and last used and when it ends. Kept until it ends or is revoked.',
  'privacy.signIn.changes':
    'Changes: the last {count} of each kind to how you sign in and to your API tokens, with the time, so that you notice when it was not you.',

  'privacy.signIn.cleanUp':
    'Sessions, links and API tokens that have ended are removed every {time}.',
  'privacy.signIn.counts':
    'So that nobody can guess in one of your sessions, the server counts for your account failed confirmations, codes that could not be checked and started set-ups of an authenticator app: only in its memory, for at most {time} after the last one.',

  'privacy.provider.title': 'Signing in through a provider',
  'privacy.provider.text':
    'If the operator has set up a sign-in provider (single sign-on), you can sign in there instead of with a password here. Your browser goes to the provider for that, and stuffcloud does not see what you enter there.',
  'privacy.provider.received':
    'The provider tells stuffcloud its identifier for you, your name there, your e-mail address, when you last proved there who you are and, if the operator gives roles by groups, your groups. The name and the address are used once, for the login name and the e-mail address of a new account, and the address only if the provider has checked it. When you link your account, the server shows you one of the two once, if the provider names one, so that you see which account it was, and does not store it. The groups set your role at every sign-in and are not stored.',
  'privacy.provider.stored':
    'Stored are the address of the provider, its identifier for you, when it was linked to your account and when you last signed in with it. Kept until the link is removed. The account itself keeps when you last proved at the provider who you are and, if an admin has restricted it to the provider, since when. If you still have to pick a login name, the identifier, the name, the address and the role wait only in the memory of the server, for at most {time}.',
  'privacy.provider.learns':
    'The provider learns of every sign-in through it, when and for this server, and gets your IP address, because your browser goes there. The same happens when you link your account or confirm there that it is you. What the provider stores, only the provider can say.',

  'privacy.sites.title': 'Sites on this server',
  'privacy.sites.text':
    'If your account has sites here, stored are for each its files, its address, that it belongs to your account, whether it is internal or public, whether you picked its name, when it was made, changed and first published, whether it is online, when it ends, how much space its files take, whether it has a password and a hash of it (not the password itself), when a new version of it was started and changed, if it is a text its title, the names and languages of its parts and, if you made an edit link for it, since when it has one and a hash of it (not the link itself), if you took the name back, until when it was held for you, and, if your account may no longer host it where it is, since when, what changed, when it goes offline for that and whether you got a mail about it. Kept until the site is deleted. Then its files are deleted too, normally within a few minutes, like those of a version that was replaced. While the operator has hosting switched off, they stay. The name stays until its files are gone. A copy of your data has the files too, also those of a version you have not published yet. If the operator lets only certain accounts have sites in a domain, it is stored that yours is one of them.',
  'privacy.sites.held':
    'A name you picked is held for {time} after its site was deleted, if the site was first published at least {after} before that, so that nobody else can take over the address. In that time only your account can use it again. An admin sees the name with the login name of your account and can release it earlier.',
  'privacy.sites.limit':
    'If an admin gives your account limits of its own for sites and their files, those numbers and when they were set are stored, until the admin takes them away or the account is deleted.',
  'privacy.sites.reports':
    'Every visitor can report a site. Stored are the address of the site, the reason, the time and the note, if there is one, and nothing about who sent it: the page asks for no name, and the IP address is only counted in memory for a few hours, so that nobody sends reports without end. Moderators and admins of this server see the report together with the login name of the account that the site belongs to. A report that somebody has dealt with is deleted after {time} at the latest, one that nobody has dealt with waits until then, and all of them go with the account that has the site.',
  'privacy.sites.blocked':
    'If a moderator takes your site down, it is stored since when, why, what the moderator writes to you, and your appeal if you send one. You see the time and the message in the list of your sites. Moderators and admins read the appeal. All of that is deleted when the site is released or deleted. So that nobody publishes the same content again, hashes of files of the site and the reason stay on a list of blocked content until the site is released or a moderator removes them, also after the site is deleted. If a moderator disables your account because of a report, the time and the reason are stored with the report. If a site is deleted while it is blocked, or while a report about it waits, its address is stored for {hold} without your account, and nobody can use it in that time, you neither. The notes of the moderators and the reports are not part of a copy of your data, because they are the words of others.',
  'privacy.sites.nobody':
    'If the operator allows it, people in the local network can make sites without an account. Stored are the files of the site, its address, when it was made, changed and first published, whether it is online, when it ends, how much space its files take, when a new version of it was started and changed, and a hash of its key (not the key itself). Nothing says who made it: the IP address is only counted in memory for some time, so that nobody fills the server. Whoever has the key can delete the site at any time. Otherwise it is deleted a day after its end, or a day after it was made if it was never published.',

  'privacy.audit.title': 'The audit log',
  'privacy.audit.text':
    'So that misuse can be looked into, the server notes sign-ins, refused attempts and changes: when, what, which account did it and what it was about. The log has internal numbers and no login names, e-mail addresses or IP addresses. If somebody changes a text with its edit link, the log has the number of the text and nothing about who it was. If an admin releases the held name of a deleted site, its address is in the log. An admin can look up which account a number belongs to. An entry is kept for {time}.',

  'privacy.deletion.title': 'When an account is deleted',
  'privacy.deletion.text':
    'What the database has stored about the account goes at once and for good, with its sites, sessions, passkeys, codes, links and API tokens. What is left of it in the free space of the database file is normally overwritten after about {time} while the server runs, or after up to about {longest} if another account was deleted shortly before. The files of its sites are deleted right after that, normally within a few minutes, or as soon as their storage can be used again. Until then the names of these sites stay, without a note whose they were, and after that they leave the database file in the same way. The last admin account that can sign in cannot be deleted. While the operator has hosting switched off, neither can an account with files of sites: nobody would delete them, so hosting has to be on again first.',
  'privacy.deletion.audit':
    'The entries of the audit log stay until their time is over. They have only the number of the account, and stuffcloud can no longer say whose it was. Whoever noted the number before, or has a backup, still can.',
  'privacy.deletion.names':
    'The names you picked for sites stay held until {time} after their site was deleted, if the site was first published at least {after} before that, without a note whose they were. Nobody can use them in that time, unless an admin releases them earlier.',
  'privacy.deletion.memory':
    'If there is a last mail, your address is only in the memory of the server until the mail has been delivered or given up, about {mail} at most. A hash of the address stays there for {hash}, so that nobody can have such mails sent to it again and again. How often a copy of the data was asked for is forgotten with the account, otherwise after {copy}.',
  'privacy.deletion.backups':
    'A deletion does not reach backups. There the account stays as it was until the operator deletes them.',

  'privacy.mail.title': 'Mails',
  'privacy.mail.text':
    'If the operator has set up a mail server, stuffcloud sends mails through it: a reset link when one was asked for, a notice when the way you sign in or your API tokens have changed or when too many wrong codes were entered for your account, one when your account may no longer host sites that are online, and a last one when your account has been deleted. That mail server gets your e-mail address and the mail with your login name and the address of this server. There are no other mails.',

  'privacy.others.title': 'Who gets the data',
  'privacy.others.text':
    'stuffcloud passes data on to nobody but that mail server. What a sign-in provider learns is said above. The operator can read the database and the backups they make of it. The periods on this page do not hold for backups: only the operator can say how long those are kept.',

  'privacy.cookies.title': 'Cookies',
  'privacy.cookies.text':
    'There are three cookies. They are set only on the pages for signing in, registering, your account and administration; the tools need none. Scripts cannot read them, and they go to no other server.',
  'privacy.cookies.session':
    'Keeps you signed in. It is set when you sign in, deleted when you sign out, and lasts at most {time}.',
  'privacy.cookies.csrf':
    'Makes sure that a form comes from this site and not from another one. It is set when you open one of those pages and lasts until you close the browser.',
  'privacy.cookies.provider':
    'Makes sure that a sign-in through a provider ends in the browser that began it. It is set when you begin one and deleted when you are signed in. It lasts at most {time}, and as long again if you have to pick a login name.',

  'privacy.cookies.site':
    'A site that somebody has here can ask its visitors for a password. It has an address of its own, and there is one cookie at that address:',
  'privacy.cookies.siteText':
    'Lets you in without asking for the password at every page. It is set when you have given the right password, and lasts {time} at most. In it are only the time it ends and a signature: not who you are, and not the password. Scripts of the site cannot read it. What else a site does in your browser is up to whoever made it.',

  'privacy.storage.title': 'What the app keeps in your browser',
  'privacy.storage.text':
    'These entries stay in your browser; the app does not send them to the server. Where nothing else is said, they stay until you delete the data of this site in the settings of your browser. The app works without them.',
  'privacy.storage.locale': 'The language you have picked. Only when you have picked one.',
  'privacy.storage.season':
    'Whether you want to see the season decoration. Only when you have used its switch.',
  'privacy.storage.tools':
    'Which tools the operator has switched off, so that the list is right at once. From the first visit on.',
  'privacy.storage.provider':
    'Why you go to the provider (to sign in, to link your account or to confirm that it is you) and the page to go on to afterwards. Only when you go there, and only in that tab: when you come back or go on in stuffcloud, only a mark stays that there was a way there (the word “over”), until you close the tab. While the server links your account or confirms that it is you, the mark also says which of the two it is and the page to go on to.',
  'privacy.storage.cache':
    'The files of the app itself, so that it starts quickly and works without a network. From the first visit on; a new version replaces them.',

  'privacy.banner.title': 'Why there is no cookie banner',
  'privacy.banner.text':
    'A banner asks for consent to something that is not needed for what you want to do. The cookies and entries listed above serve only what you have opened: signing in, the password of a site, your settings, a quick start. None of them follows you, and nobody else can read them. That is the reasoning of the project stuffcloud, not an assurance that no law asks for more.',

  'privacy.rights.title': 'Your data',
  'privacy.rights.text':
    'On the account page you see what is stored about you in the main, and change your password, your passkeys and your second factor. On the page "Your data" you get a copy of what is stored about your account with "Download the copy", and delete the account with "Delete the account". If you cannot sign in any more, ask the operator, who can do both. The copy leaves out passwords, keys and the like, and what is about others. Depending on the law that applies, you may have further rights, for example to complain to an authority.',
  'privacy.rights.link': 'Go to "Your data"',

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
    'Cookies nur für die Anmeldung und für das Passwort einer Seite, wenn sie nach einem fragt. stuffcloud schreibt keine IP-Adresse in seine Datenbank oder sein Protokoll.',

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
  'privacy.signIn.deadline':
    'Zeit für einen zweiten Faktor, wenn dieser Server einen von dir verlangt und du keinen hast: wie viel davon aufgebraucht ist und ob dich eine Mail erinnert hat. Bleibt, bis du so lange keinen gebraucht oder einen gehabt hast, wie diese Zeit dauert.',
  'privacy.signIn.links':
    'Links: ein Link zum Zurücksetzen als Hash für höchstens {reset}; eine Einladung als Hash für höchstens {invitation}, mit der E-Mail-Adresse, für die sie gilt, falls sie nur für eine gilt. Der offene Schritt zwischen Passwort und zweitem Faktor: höchstens {step}.',
  'privacy.signIn.tokens':
    'API-Token: der Name, die ersten {count} Zeichen, ein Hash, was das Token darf, welches Token es erzeugt hat, wann es erzeugt, geändert und zuletzt benutzt wurde und wann es endet. Bleibt, bis es endet oder widerrufen wird.',
  'privacy.signIn.changes':
    'Änderungen: die letzten {count} jeder Art an deiner Anmeldung und deinen API-Token, mit der Zeit, damit du merkst, wenn du es nicht warst.',

  'privacy.signIn.cleanUp':
    'Abgelaufene Sitzungen, Links und API-Token werden alle {time} entfernt.',
  'privacy.signIn.counts':
    'Damit niemand in einer deiner Sitzungen raten kann, zählt der Server für dein Konto fehlgeschlagene Bestätigungen, Codes, die sich nicht prüfen ließen, und begonnene Einrichtungen einer Authenticator-App: nur in seinem Arbeitsspeicher, nach der letzten für höchstens {time}.',

  'privacy.provider.title': 'Anmeldung über einen Anbieter',
  'privacy.provider.text':
    'Hat der Betreiber einen Anmelde-Anbieter eingerichtet (Single Sign-on), kannst du dich dort anmelden statt hier mit einem Passwort. Dein Browser geht dafür zu dem Anbieter, und stuffcloud sieht nicht, was du dort eingibst.',
  'privacy.provider.received':
    'Der Anbieter nennt stuffcloud seine Kennung für dich, deinen Namen dort, deine E-Mail-Adresse, wann du dort zuletzt nachgewiesen hast, wer du bist, und deine Gruppen, falls der Betreiber Rollen nach Gruppen vergibt. Name und Adresse werden einmal benutzt, für den Anmeldenamen und die E-Mail-Adresse eines neuen Kontos, und die Adresse nur, wenn der Anbieter sie geprüft hat. Verknüpfst du dein Konto, zeigt dir der Server eins von beiden einmal, falls der Anbieter eins nennt, damit du siehst, welches Konto es war, und speichert es nicht. Die Gruppen legen bei jeder Anmeldung deine Rolle fest und werden nicht gespeichert.',
  'privacy.provider.stored':
    'Gespeichert werden die Adresse des Anbieters, seine Kennung für dich, wann sie mit deinem Konto verknüpft wurde und wann du dich zuletzt damit angemeldet hast. Bleibt, bis die Verknüpfung entfernt wird. Beim Konto selbst steht, wann du zuletzt beim Anbieter bewiesen hast, wer du bist, und, falls ein Admin es auf den Anbieter beschränkt hat, seit wann. Musst du noch einen Anmeldenamen wählen, warten Kennung, Name, Adresse und Rolle nur im Arbeitsspeicher des Servers, für höchstens {time}.',
  'privacy.provider.learns':
    'Der Anbieter erfährt von jeder Anmeldung über ihn, wann sie war und dass sie für diesen Server ist, und bekommt deine IP-Adresse, weil dein Browser zu ihm geht. Dasselbe geschieht, wenn du dein Konto verknüpfst oder dort bestätigst, dass du es bist. Was der Anbieter speichert, kann nur er sagen.',

  'privacy.sites.title': 'Seiten auf diesem Server',
  'privacy.sites.text':
    'Hat dein Konto hier Seiten, wird zu jeder gespeichert: ihre Dateien, ihre Adresse, dass sie zu deinem Konto gehört, ob sie intern oder öffentlich ist, ob du ihren Namen gewählt hast, wann sie angelegt, geändert und zum ersten Mal veröffentlicht wurde, ob sie online ist, wann sie endet, wie viel Platz ihre Dateien brauchen, ob sie ein Passwort hat und davon ein Hash (nicht das Passwort selbst), wann eine neue Version von ihr begonnen und geändert wurde, wenn sie ein Text ist ihr Titel, die Namen und Sprachen seiner Teile und, wenn du einen Bearbeitungslink für ihn gemacht hast, seit wann es ihn gibt und ein Hash davon (nicht der Link selbst), wenn du den Namen zurückgenommen hast, bis wann er für dich reserviert war, und, wenn dein Konto sie dort, wo sie ist, nicht mehr hosten darf, seit wann, was sich geändert hat, wann sie deswegen offline geht und ob du eine Mail darüber bekommen hast. Bleibt, bis die Seite gelöscht wird. Dann werden auch ihre Dateien gelöscht, normalerweise innerhalb weniger Minuten, wie die einer ersetzten Version. Solange der Betreiber das Hosten ausgeschaltet hat, bleiben sie. Der Name bleibt, bis ihre Dateien weg sind. Eine Kopie deiner Daten enthält auch die Dateien, auch die einer Version, die du noch nicht veröffentlicht hast. Lässt der Betreiber in einer Domain nur bestimmte Konten Seiten haben, ist gespeichert, dass deines dazugehört.',
  'privacy.sites.held':
    'Ein Name, den du gewählt hast, bleibt nach dem Löschen der Seite für {time} reserviert, wenn sie mindestens {after} vorher zum ersten Mal veröffentlicht wurde, damit niemand anderes die Adresse übernimmt. In dieser Zeit kann nur dein Konto ihn wieder benutzen. Ein Admin sieht den Namen mit dem Anmeldenamen deines Kontos und kann ihn früher freigeben.',
  'privacy.sites.limit':
    'Gibt ein Admin deinem Konto eigene Grenzen für Seiten und ihre Dateien, wird gespeichert, welche Zahlen das sind und wann sie gesetzt wurden, bis der Admin sie wegnimmt oder das Konto gelöscht wird.',
  'privacy.sites.reports':
    'Jeder Besucher kann eine Seite melden. Gespeichert werden die Adresse der Seite, der Grund, die Zeit und die Notiz, falls es eine gibt, und nichts darüber, wer die Meldung gesendet hat: Das Formular fragt nach keinem Namen, und die IP-Adresse wird nur einige Stunden lang im Arbeitsspeicher gezählt, damit niemand endlos Meldungen sendet. Moderatoren und Admins dieses Servers sehen die Meldung zusammen mit dem Anmeldenamen des Kontos, dem die Seite gehört. Eine bearbeitete Meldung wird spätestens nach {time} gelöscht, eine unbearbeitete wartet bis zur Bearbeitung, und alle gehen mit dem Konto, dem die Seite gehört.',
  'privacy.sites.blocked':
    'Sperrt ein Moderator deine Seite, wird gespeichert, seit wann, warum, was er dir dazu schreibt, und dein Einspruch, wenn du einen sendest. Die Zeit und die Nachricht siehst du in der Liste deiner Seiten. Den Einspruch lesen Moderatoren und Admins. All das wird gelöscht, wenn die Seite freigegeben oder gelöscht wird. Damit niemand denselben Inhalt wieder veröffentlicht, bleiben Hashes von Dateien der Seite und der Grund auf einer Liste gesperrter Inhalte, bis die Seite freigegeben wird oder ein Moderator sie entfernt, auch nachdem die Seite gelöscht ist. Sperrt ein Moderator dein Konto wegen einer Meldung, werden die Zeit und der Grund bei der Meldung gespeichert. Wird eine Seite gelöscht, während sie gesperrt ist oder eine Meldung zu ihr wartet, wird ihre Adresse für {hold} ohne dein Konto gespeichert, und niemand kann sie in dieser Zeit benutzen, auch du nicht. Die Notizen der Moderatoren und die Meldungen sind nicht Teil einer Kopie deiner Daten, weil sie die Worte anderer sind.',
  'privacy.sites.nobody':
    'Wenn der Betreiber es erlaubt, kann man im lokalen Netz Seiten ohne Konto machen. Gespeichert werden die Dateien der Seite, ihre Adresse, wann sie angelegt, geändert und zum ersten Mal veröffentlicht wurde, ob sie online ist, wann sie endet, wie viel Platz ihre Dateien brauchen, wann eine neue Version von ihr begonnen und geändert wurde, und ein Hash ihres Schlüssels (nicht der Schlüssel selbst). Nichts sagt, wer sie gemacht hat: Die IP-Adresse wird nur eine Zeit lang im Arbeitsspeicher gezählt, damit niemand den Server füllt. Wer den Schlüssel hat, kann die Seite jederzeit löschen. Sonst wird sie einen Tag nach ihrem Ende gelöscht, oder einen Tag nach dem Anlegen, wenn sie nie veröffentlicht wurde.',

  'privacy.audit.title': 'Das Audit-Log',
  'privacy.audit.text':
    'Damit sich Missbrauch aufklären lässt, hält der Server Anmeldungen, abgelehnte Versuche und Änderungen fest: wann, was, welches Konto es war und worum es ging. Im Log stehen interne Nummern und keine Anmeldenamen, E-Mail-Adressen oder IP-Adressen. Ändert jemand einen Text mit dessen Bearbeitungslink, steht die Nummer des Textes im Log und nichts darüber, wer es war. Gibt ein Admin den reservierten Namen einer gelöschten Seite frei, steht deren Adresse im Log. Ein Admin kann nachsehen, zu welchem Konto eine Nummer gehört. Ein Eintrag bleibt für {time}.',

  'privacy.deletion.title': 'Wenn ein Konto gelöscht wird',
  'privacy.deletion.text':
    'Was die Datenbank zu dem Konto gespeichert hat, ist sofort und endgültig weg, mit seinen Seiten, Sitzungen, Passkeys, Codes, Links und API-Token. Was davon im freien Platz der Datenbankdatei übrig ist, wird normalerweise nach etwa {time} überschrieben, solange der Server läuft, oder nach bis zu etwa {longest}, wenn kurz vorher ein anderes Konto gelöscht wurde. Die Dateien seiner Seiten werden gleich danach gelöscht, normalerweise innerhalb weniger Minuten oder sobald ihr Speicher wieder benutzt werden kann. So lange bleiben die Namen dieser Seiten, ohne einen Vermerk, wem sie gehörten, und danach verschwinden sie auf dieselbe Weise aus der Datenbankdatei. Das letzte Admin-Konto, das sich anmelden kann, lässt sich nicht löschen. Solange der Betreiber das Hosten ausgeschaltet hat, gilt das auch für ein Konto mit Dateien von Seiten: Niemand würde sie löschen, also muss das Hosten zuerst wieder an sein.',
  'privacy.deletion.audit':
    'Die Einträge im Audit-Log bleiben, bis ihre Zeit um ist. Darin steht nur die Nummer des Kontos, und stuffcloud kann nicht mehr sagen, wem sie gehörte. Wer sich die Nummer vorher notiert oder eine Sicherung hat, kann es noch.',
  'privacy.deletion.names':
    'Die Namen, die du für Seiten gewählt hast, bleiben bis {time} nach dem Löschen ihrer Seite reserviert, wenn diese mindestens {after} vorher zum ersten Mal veröffentlicht wurde, ohne Vermerk, wem sie gehörten. In dieser Zeit kann niemand sie benutzen, außer ein Admin gibt sie früher frei.',
  'privacy.deletion.memory':
    'Gibt es eine letzte Mail, steht deine Adresse nur noch im Arbeitsspeicher des Servers, bis die Mail zugestellt oder aufgegeben ist, höchstens etwa {mail}. Ein Hash der Adresse bleibt dort für {hash}, damit niemand immer wieder solche Mails an sie auslösen kann. Wie oft eine Kopie der Daten verlangt wurde, wird mit dem Konto vergessen, sonst nach {copy}.',
  'privacy.deletion.backups':
    'Eine Löschung erreicht keine Sicherungen. Dort bleibt das Konto, wie es war, bis der Betreiber sie löscht.',

  'privacy.mail.title': 'Mails',
  'privacy.mail.text':
    'Hat der Betreiber einen Mailserver eingerichtet, verschickt stuffcloud darüber Mails: einen Link zum Zurücksetzen, wenn jemand danach gefragt hat, einen Hinweis, wenn sich deine Anmeldung oder deine API-Token geändert haben oder wenn für dein Konto zu viele falsche Codes eingegeben wurden, einen, wenn dein Konto Seiten, die online sind, nicht mehr hosten darf, und eine letzte, wenn dein Konto gelöscht wurde. Dieser Mailserver bekommt deine E-Mail-Adresse und die Mail mit deinem Anmeldenamen und der Adresse dieses Servers. Andere Mails gibt es nicht.',

  'privacy.others.title': 'Wer die Daten bekommt',
  'privacy.others.text':
    'stuffcloud gibt Daten an niemanden weiter außer an diesen Mailserver. Was ein Anmelde-Anbieter erfährt, steht oben. Der Betreiber kann die Datenbank lesen und die Sicherungen, die er davon macht. Die Fristen auf dieser Seite gelten nicht für Sicherungen: Wie lange die bleiben, kann nur der Betreiber sagen.',

  'privacy.cookies.title': 'Cookies',
  'privacy.cookies.text':
    'Es gibt drei Cookies. Sie werden nur auf den Seiten für Anmeldung, Registrierung, dein Konto und die Verwaltung gesetzt; die Tools brauchen keine. Skripte können sie nicht lesen, und sie gehen an keinen anderen Server.',
  'privacy.cookies.session':
    'Hält dich angemeldet. Wird bei der Anmeldung gesetzt, beim Abmelden gelöscht und gilt höchstens {time}.',
  'privacy.cookies.csrf':
    'Stellt sicher, dass ein Formular von dieser Seite kommt und nicht von einer fremden. Wird gesetzt, wenn du eine dieser Seiten öffnest, und gilt, bis du den Browser schließt.',
  'privacy.cookies.provider':
    'Stellt sicher, dass eine Anmeldung über einen Anbieter in dem Browser endet, in dem sie begann. Wird gesetzt, wenn du so eine beginnst, und gelöscht, wenn du angemeldet bist. Gilt höchstens {time}, und noch einmal so lange, wenn du einen Anmeldenamen wählen musst.',

  'privacy.cookies.site':
    'Eine Seite, die jemand hier hat, kann Besucher nach einem Passwort fragen. Sie hat eine eigene Adresse, und an dieser Adresse gibt es ein Cookie:',
  'privacy.cookies.siteText':
    'Lässt dich hinein, ohne auf jeder Seite nach dem Passwort zu fragen. Wird gesetzt, wenn du das richtige Passwort eingegeben hast, und gilt höchstens {time}. Darin stehen nur die Zeit, zu der es endet, und eine Signatur: nicht, wer du bist, und nicht das Passwort. Skripte der Seite können es nicht lesen. Was eine Seite sonst in deinem Browser tut, liegt bei dem, der sie gemacht hat.',

  'privacy.storage.title': 'Was die App in deinem Browser ablegt',
  'privacy.storage.text':
    'Diese Einträge bleiben in deinem Browser; die App schickt sie nicht an den Server. Wo nichts anderes steht, bleiben sie, bis du die Daten dieser Seite in den Einstellungen deines Browsers löschst. Die App funktioniert auch ohne sie.',
  'privacy.storage.locale': 'Die Sprache, die du gewählt hast. Nur, wenn du eine gewählt hast.',
  'privacy.storage.season':
    'Ob du die Saison-Dekoration sehen willst. Nur, wenn du ihren Schalter benutzt hast.',
  'privacy.storage.tools':
    'Welche Tools der Betreiber abgeschaltet hat, damit die Liste sofort stimmt. Ab dem ersten Besuch.',
  'privacy.storage.provider':
    'Warum du zum Anbieter gehst (um dich anzumelden, dein Konto zu verknüpfen oder zu bestätigen, dass du es bist) und die Seite, auf der es danach weitergeht. Nur wenn du dorthin gehst und nur in diesem Tab: Kommst du zurück oder machst du in stuffcloud weiter, bleibt nur ein Vermerk, dass es einen Weg dorthin gab (das Wort „over“), bis du den Tab schließt. Während der Server dein Konto verknüpft oder bestätigt, dass du es bist, steht in dem Vermerk auch, was von beidem es ist, und die Seite, auf der es danach weitergeht.',
  'privacy.storage.cache':
    'Die Dateien der App selbst, damit sie schnell startet und ohne Netz funktioniert. Ab dem ersten Besuch; eine neue Version ersetzt sie.',

  'privacy.banner.title': 'Warum es kein Cookie-Banner gibt',
  'privacy.banner.text':
    'Ein Banner fragt nach der Zustimmung zu etwas, das für dein Vorhaben nicht nötig ist. Die Cookies und Einträge oben dienen nur dem, was du geöffnet hast: Anmeldung, das Passwort einer Seite, deine Einstellungen, ein schneller Start. Nichts davon verfolgt dich, und niemand sonst kann es lesen. Das ist die Überlegung des Projekts stuffcloud und keine Zusage, dass kein Gesetz mehr verlangt.',

  'privacy.rights.title': 'Deine Daten',
  'privacy.rights.text':
    'Auf der Kontoseite siehst du das Wichtigste, was über dich gespeichert ist, und änderst dein Passwort, deine Passkeys und deinen zweiten Faktor. Auf der Seite „Deine Daten“ bekommst du mit „Kopie herunterladen“ eine Kopie dessen, was zu deinem Konto gespeichert ist, und löschst mit „Konto löschen“ das Konto. Kannst du dich nicht mehr anmelden, frage den Betreiber, er kann beides. In der Kopie fehlen Passwörter, Schlüssel und Ähnliches und was andere betrifft. Je nach geltendem Recht hast du vielleicht weitere Rechte, zum Beispiel dich bei einer Behörde zu beschweren.',
  'privacy.rights.link': 'Zu „Deine Daten“',

  'privacy.operator.title': 'Vom Betreiber dieses Servers',
};

export const messages = defineMessages(en, de);
export const t = messages.t;
export type LegalKey = ScopeKey<typeof messages>;
