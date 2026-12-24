import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as factor } from './second-factor.ts';

/**
 * English texts of the API tokens and of every page with a list (`src/account/tokens`, `src/account/desk`): the
 * source of the keys. The page of the own tokens loads them, and the admin area, which shows the same things.
 */
export const en = {
  'list.loading': 'Loading the list',
  'list.retry': 'Load again',
  'list.silent': 'The list is not there',
  'list.created': 'Created',
  'list.expires': 'Expires',
  'list.actions': 'Actions',
  'list.changed':
    'It was changed in the meantime, so nothing was done. The list is up to date again.',
  'list.gone': 'It is not there any more. The list is up to date again.',
  'list.notDone': 'The server did not answer, and nothing has changed so far. Try again.',
  'list.lost':
    'The server did not answer, so it is not certain that it was done. Load the list again to find out.',
  'list.stillServed':
    'The change is saved, but the server could not take every site it affects off the web yet. It keeps trying by itself. If this lasts, the log of the server says why.',
  'list.id': 'Number',
  'once.what': 'This is shown only now. Copy it before you go on.',
  'once.done': 'Done',
  'once.link': 'the link',
  'once.secret': 'the secret',
  'once.copyLink': 'Copy the link',
  'once.copySecret': 'Copy the secret',
  'once.left':
    'You left the page before the link or secret was shown, and it cannot be shown again. Create a new one, and remove the one nobody has.',
  'token.list': 'API tokens',
  'token.listOf': 'API tokens of {login}',
  'token.title': 'Your API tokens',
  'token.about':
    'With an API token a program can use your account without your password, for example to publish a site. It can do only what you choose here, and you can revoke it at any time.',
  'token.checking': 'Checking whether you are signed in',
  'token.mine': 'Your tokens',
  'token.unknown':
    'Is there one that you do not know? Somebody else may have made it: revoke it, change your password and sign out everywhere.',
  'token.of': '{name} of {login}',
  'token.none': 'There is no token.',
  'token.name': 'Name',
  'token.owner': 'Account',
  'token.prefix': 'Begins with',
  'token.scopes': 'What it may do',
  'token.used': 'Last used',
  'token.never': 'Never',
  'token.revoke': 'Revoke',
  'token.revokeOne': 'Revoke {token}',
  'token.rotate': 'New secret',
  'token.rotateOne': 'New secret for {name}',
  'token.askRevoke': 'Revoke {token}?',
  'token.askRotate': 'Make a new secret for {token}?',
  'token.revokeWhat': 'The token stops working at once. This cannot be undone.',
  'token.rotateWhat':
    'The old secret stops working at once. Name, rights and expiry stay the same.',
  'token.willGo': 'These tokens are revoked with it, because it made them',
  'token.gone': 'These tokens were revoked with it',
  'token.revoked': 'The token {name} is revoked.',
  'token.new': 'New token',
  'token.create': 'Create the token',
  'token.nameHint':
    'What it is for, such as backup. Small letters, digits, dots, hyphens and underscores.',
  'token.nameInvalid':
    'Enter a name: 1 to 64 small letters, digits, dots, hyphens and underscores, with a letter or digit at the beginning.',
  'token.taken': 'This account has a token with this name already.',
  'token.days': 'Valid for days',
  'token.daysHint':
    'Empty: it never expires. With admin or moderation rights it must expire, at the latest after the limit of this server.',
  'token.daysInvalid': 'Enter a whole number from 1 to 3650, or leave the field empty.',
  'token.daysRefused':
    'The server does not take this expiry. With admin or moderation rights a token must expire, at the latest after the limit of this server.',
  'token.scopesHint':
    'Give it only what the program needs. Changing includes reading. More than the role of the account is not possible.',
  'token.scopesMissing': 'Choose at least one right.',
  'token.scopeRefused': 'The role of the account does not allow this.',
  'token.noAccess': 'No access',
  'token.read': 'Read',
  'token.write': 'Read and change',
  'token.mayRead': '{area} (read)',
  'token.mayWrite': '{area} (read and change)',
  'token.hint.sites': 'The websites of the account and their files.',
  'token.hint.account':
    'Login name, e-mail address, role and the last changes to the sign-in. No token can change the password, the passkeys or the second factor.',
  'token.hint.tokens':
    'With "Read and change" it can make and revoke tokens itself. None of them can do more than it can.',
  'token.hint.users': 'People, service accounts, invitations and reset links.',
  'token.hint.settings': 'Everything an admin can set, the mail server too.',
  'token.hint.allTokens':
    'With "Read and change" it can revoke every token, and make some for service accounts.',
  'token.area.sites': 'Sites',
  'token.area.account': 'Own account',
  'token.area.tokens': 'Own API tokens',
  'token.area.zones': 'Admin: domains',
  'token.area.users': 'Admin: accounts',
  'token.area.settings': 'Admin: settings',
  'token.area.blocklist': 'Admin: blocklist',
  'token.area.allTokens': 'Admin: API tokens of all accounts',
  'token.area.audit': 'Admin: audit log',
  'token.area.moderation': 'Moderation',
  'token.limit': 'This account has as many tokens as it can have. Revoke one first.',
  'token.stale':
    'This token no longer meets the rules of this server, so it gets no new secret. Create a new token and revoke this one.',
  'token.lostNew':
    'The answer of the server did not arrive, but the token {name} is there. Nobody has its secret: make a new secret for it or revoke it.',
  'token.lostRotated':
    'The answer of the server did not arrive, but {name} has a new secret. Nobody has it: make another one.',
  'token.ready': 'The token {name} is ready',
  'token.readyWhat':
    'Put it where the program reads its secrets. The server keeps only its first characters.',
  'token.change': 'Change',
  'token.changeOne': 'Change {name}',
  'token.changeOf': 'Change {token}',
  'token.changeHint': 'Choose when it ends and what it may do. The secret stays the same.',
  'token.askChange': 'Change {token}?',
  'token.changeWhat': 'The secret stays the same. This applies at once:',
  'token.changed': 'The token {name} is changed.',
  'token.narrowed': 'These tokens are revoked, because they go beyond what is left',
  'token.expiry': 'When it ends',
  'token.keepExpiry': 'As before',
  'token.newExpiry': 'Count again from today',
  'token.same': 'This is what the token has already. Change a right or when it ends.',
  'token.unknownScopes': 'It keeps these rights too, which this page does not know: {scopes}.',
  'token.before': 'Now',
  'token.after': 'Then',
  'token.revokeAll': 'Revoke all tokens',
  'token.revokeAllOf': 'Revoke all tokens of an account',
  'token.askAllMine': 'Revoke all your tokens?',
  'token.continue': 'Continue',
  'token.field': 'Setting',
  'token.askAll': 'Revoke all tokens of {login}?',
  'token.allWhat':
    'They stop working at once, and so do the tokens they made, also for other accounts. This cannot be undone.',
  'token.allGo': 'These tokens are revoked',
  'token.allRevoked': {
    one: '{count} token is revoked.',
    other: '{count} tokens are revoked.',
  },
} as const satisfies Readonly<Record<string, Message>>;

export const de: Readonly<Record<keyof typeof en, Message>> = {
  'list.loading': 'Liste wird geladen',
  'list.retry': 'Noch einmal laden',
  'list.silent': 'Die Liste fehlt',
  'list.created': 'Erstellt',
  'list.expires': 'Läuft ab',
  'list.actions': 'Aktionen',
  'list.changed':
    'Es wurde inzwischen geändert, deshalb ist nichts passiert. Die Liste ist wieder aktuell.',
  'list.gone': 'Das gibt es nicht mehr. Die Liste ist wieder aktuell.',
  'list.notDone':
    'Der Server hat nicht geantwortet, und bisher hat sich nichts geändert. Versuche es noch einmal.',
  'list.lost':
    'Der Server hat nicht geantwortet, es ist also nicht sicher, dass es geklappt hat. Lade die Liste neu, um es zu sehen.',
  'list.stillServed':
    'Die Änderung ist gespeichert, aber der Server konnte noch nicht jede betroffene Seite aus dem Netz nehmen. Er versucht es von selbst weiter. Wenn das so bleibt, steht der Grund im Log des Servers.',
  'list.id': 'Nummer',
  'once.what': 'Das wird nur jetzt angezeigt. Kopiere es, bevor du weitermachst.',
  'once.done': 'Fertig',
  'once.link': 'der Link',
  'once.secret': 'das Geheimnis',
  'once.copyLink': 'Link kopieren',
  'once.copySecret': 'Geheimnis kopieren',
  'once.left':
    'Du hast die Seite verlassen, bevor der Link oder das Geheimnis angezeigt wurde, und es lässt sich nicht noch einmal anzeigen. Erstelle etwas Neues und entferne das, was niemand hat.',
  'token.list': 'API-Tokens',
  'token.listOf': 'API-Tokens von {login}',
  'token.title': 'Deine API-Tokens',
  'token.about':
    'Mit einem API-Token kann ein Programm dein Konto ohne dein Passwort benutzen, zum Beispiel um eine Seite zu veröffentlichen. Es darf nur, was du hier auswählst, und du kannst es jederzeit widerrufen.',
  'token.checking': 'Es wird geprüft, ob du angemeldet bist',
  'token.mine': 'Deine Tokens',
  'token.unknown':
    'Ist eines dabei, das du nicht kennst? Dann hat es vielleicht jemand anderes erstellt: Widerrufe es, ändere dein Passwort und melde dich überall ab.',
  'token.of': '{name} von {login}',
  'token.none': 'Es gibt kein Token.',
  'token.name': 'Name',
  'token.owner': 'Konto',
  'token.prefix': 'Beginnt mit',
  'token.scopes': 'Was es darf',
  'token.used': 'Zuletzt benutzt',
  'token.never': 'Nie',
  'token.revoke': 'Widerrufen',
  'token.revokeOne': 'Widerrufen: {token}',
  'token.rotate': 'Neues Geheimnis',
  'token.rotateOne': 'Neues Geheimnis für {name}',
  'token.askRevoke': '{token} widerrufen?',
  'token.askRotate': 'Neues Geheimnis für {token} erstellen?',
  'token.revokeWhat':
    'Das Token funktioniert sofort nicht mehr. Das lässt sich nicht rückgängig machen.',
  'token.rotateWhat':
    'Das alte Geheimnis funktioniert sofort nicht mehr. Name, Rechte und Ablauf bleiben gleich.',
  'token.willGo': 'Diese Tokens werden mit widerrufen, weil es sie erstellt hat',
  'token.gone': 'Diese Tokens wurden mit widerrufen',
  'token.revoked': 'Das Token {name} ist widerrufen.',
  'token.new': 'Neues Token',
  'token.create': 'Token erstellen',
  'token.nameHint':
    'Wofür es ist, zum Beispiel backup. Kleinbuchstaben, Ziffern, Punkte, Bindestriche und Unterstriche.',
  'token.nameInvalid':
    'Gib einen Namen ein: 1 bis 64 Kleinbuchstaben, Ziffern, Punkte, Bindestriche und Unterstriche, am Anfang ein Buchstabe oder eine Ziffer.',
  'token.taken': 'Dieses Konto hat schon ein Token mit diesem Namen.',
  'token.days': 'Gültig für Tage',
  'token.daysHint':
    'Leer: Es läuft nie ab. Mit Admin- oder Moderationsrechten muss es ablaufen, spätestens nach der Grenze dieses Servers.',
  'token.daysInvalid': 'Gib eine ganze Zahl von 1 bis 3650 ein oder lass das Feld leer.',
  'token.daysRefused':
    'Der Server nimmt diesen Ablauf nicht an. Mit Admin- oder Moderationsrechten muss ein Token ablaufen, spätestens nach der Grenze dieses Servers.',
  'token.scopesHint':
    'Gib ihm nur, was das Programm braucht. Ändern schließt Lesen ein. Mehr als die Rolle des Kontos geht nicht.',
  'token.scopesMissing': 'Wähle mindestens ein Recht.',
  'token.scopeRefused': 'Die Rolle des Kontos erlaubt das nicht.',
  'token.noAccess': 'Kein Zugriff',
  'token.read': 'Lesen',
  'token.write': 'Lesen und ändern',
  'token.mayRead': '{area} (lesen)',
  'token.mayWrite': '{area} (lesen und ändern)',
  'token.hint.sites': 'Die Websites des Kontos und ihre Dateien.',
  'token.hint.account':
    'Anmeldename, E-Mail-Adresse, Rolle und die letzten Änderungen an der Anmeldung. Kein Token kann das Passwort, die Passkeys oder den zweiten Faktor ändern.',
  'token.hint.tokens':
    'Mit „Lesen und ändern“ kann es selbst Tokens erstellen und widerrufen. Keines davon darf mehr als es selbst.',
  'token.hint.users': 'Personen, Dienstkonten, Einladungen und Links zum Zurücksetzen.',
  'token.hint.settings': 'Alles, was ein Admin einstellen kann, auch der Mailserver.',
  'token.hint.allTokens':
    'Mit „Lesen und ändern“ kann es jedes Token widerrufen und welche für Dienstkonten erstellen.',
  'token.area.sites': 'Seiten',
  'token.area.account': 'Eigenes Konto',
  'token.area.tokens': 'Eigene API-Tokens',
  'token.area.zones': 'Admin: Domains',
  'token.area.users': 'Admin: Konten',
  'token.area.settings': 'Admin: Einstellungen',
  'token.area.blocklist': 'Admin: Sperrliste',
  'token.area.allTokens': 'Admin: API-Tokens aller Konten',
  'token.area.audit': 'Admin: Audit-Log',
  'token.area.moderation': 'Moderation',
  'token.limit': 'Dieses Konto hat so viele Tokens, wie es haben kann. Widerrufe erst eines.',
  'token.stale':
    'Dieses Token erfüllt die Regeln dieses Servers nicht mehr und bekommt deshalb kein neues Geheimnis. Erstelle ein neues Token und widerrufe dieses.',
  'token.lostNew':
    'Die Antwort des Servers kam nicht an, aber das Token {name} ist da. Niemand hat sein Geheimnis: Erstelle ein neues Geheimnis dafür oder widerrufe es.',
  'token.lostRotated':
    'Die Antwort des Servers kam nicht an, aber {name} hat ein neues Geheimnis. Niemand hat es: Erstelle noch eines.',
  'token.ready': 'Das Token {name} ist fertig',
  'token.readyWhat':
    'Leg es dort ab, wo das Programm seine Geheimnisse liest. Der Server behält nur die ersten Zeichen.',
  'token.change': 'Ändern',
  'token.changeOne': 'Ändern: {name}',
  'token.changeOf': '{token} ändern',
  'token.changeHint': 'Wähle, wann es endet und was es darf. Das Geheimnis bleibt gleich.',
  'token.askChange': '{token} ändern?',
  'token.changeWhat': 'Das Geheimnis bleibt gleich. Das gilt sofort:',
  'token.changed': 'Das Token {name} ist geändert.',
  'token.narrowed': 'Diese Tokens werden widerrufen, weil sie über das hinausgehen, was bleibt',
  'token.expiry': 'Wann es endet',
  'token.keepExpiry': 'Wie bisher',
  'token.newExpiry': 'Ab heute neu zählen',
  'token.same': 'Das hat das Token schon. Ändere ein Recht oder wann es endet.',
  'token.unknownScopes': 'Diese Rechte behält es auch, die diese Seite nicht kennt: {scopes}.',
  'token.before': 'Jetzt',
  'token.after': 'Danach',
  'token.revokeAll': 'Alle Tokens widerrufen',
  'token.revokeAllOf': 'Alle Tokens eines Kontos widerrufen',
  'token.askAllMine': 'Alle deine Tokens widerrufen?',
  'token.continue': 'Weiter',
  'token.field': 'Einstellung',
  'token.askAll': 'Alle Tokens von {login} widerrufen?',
  'token.allWhat':
    'Sie funktionieren sofort nicht mehr, und die Tokens, die sie erstellt haben, auch nicht, auch die anderer Konten. Das lässt sich nicht rückgängig machen.',
  'token.allGo': 'Diese Tokens werden widerrufen',
  'token.allRevoked': {
    one: '{count} Token ist widerrufen.',
    other: '{count} Tokens sind widerrufen.',
  },
};

export const messages = defineMessages(en, de, [factor]);
export type TokensKey = ScopeKey<typeof messages>;
export const t = messages.t;
