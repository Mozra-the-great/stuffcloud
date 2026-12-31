import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the account pages (`src/account`): the source of the keys. They load with the pages. */
export const en = {
  'login.title': 'Sign in',
  'login.name': 'Login name or e-mail address',
  'login.nameMissing': 'Enter your login name or e-mail address.',
  'login.password': 'Password',
  'login.passwordMissing': 'Enter your password.',
  'login.submit': 'Sign in',
  'login.working': 'Signing in',
  'login.secondStep': 'Confirm it is you',
  'login.totp': 'Code from your authenticator app',
  'login.totpHint': 'Six digits.',
  'login.totpForm': 'The code has six digits.',
  'login.recovery': 'Recovery code',
  'login.recoveryHint': 'Each recovery code works once.',
  'login.recoveryForm': 'A recovery code has 16 letters and digits.',
  'login.confirm': 'Confirm',
  'login.useRecovery': 'Use a recovery code',
  'login.useTotp': 'Use the authenticator app',
  'login.restart': 'Start again',
  'login.invalid': 'The login name or the password is wrong.',
  'login.invalidCode':
    'This code does not work. Try a new one, or start again: a sign-in ends after five minutes or five wrong codes.',
  'login.wait': 'Too many attempts. Wait a moment, then try again.',
  'login.wait.seconds': {
    one: 'Too many attempts. Wait {count} second, then try again.',
    other: 'Too many attempts. Wait {count} seconds, then try again.',
  },
  'login.wait.minutes': {
    one: 'Too many attempts. Wait {count} minute, then try again.',
    other: 'Too many attempts. Wait {count} minutes, then try again.',
  },
  'login.wait.hours': {
    one: 'Too many attempts. Wait {count} hour, then try again.',
    other: 'Too many attempts. Wait {count} hours, then try again.',
  },
  'login.orRecovery': 'A recovery code may work before that.',
  'login.locked':
    'The authenticator app is locked after too many wrong codes. Use a recovery code.',
  'login.appUnavailable':
    'The server cannot check codes of the authenticator app at the moment. Your code was not the problem. Use a recovery code.',
  'login.codesLeft': {
    one: 'You used a recovery code. {count} is left.',
    other: 'You used a recovery code. {count} are left.',
  },
  'login.overdue':
    'The password is right, but the time for setting up a second factor is over. The account is locked until an admin of this server releases it.',
  'login.refused': 'The server refused the request. Reload the page and try again.',
  'login.unreachable': 'The server does not answer. Check the connection and try again.',
  'account.title': 'Account',
  'account.checking': 'Checking who is signed in',
  'account.signedInAs': 'Signed in as',
  'account.since': 'Since',
  'account.signOut': 'Sign out',
  'account.signOutEverywhere': 'Sign out everywhere',
  'account.everywhereHint':
    'Ends the sessions of all your browsers and devices. API tokens stay valid.',
  'account.linksToo': 'When I sign out everywhere, also end the edit links of my texts',
  'account.linksHint':
    'Whoever has such a link can change a text without an account. The links stay valid unless you tick this.',
  'account.signingOut': 'Signing out',
  'account.signedOut': 'You are signed out.',
  'account.signedOutEverywhere': {
    one: 'You are signed out. {count} session was ended.',
    other: 'You are signed out. {count} sessions were ended.',
  },
  'account.linksEnded': {
    one: '{count} edit link was ended.',
    other: '{count} edit links were ended.',
  },
  'account.linksNotEnded': 'The edit links of your texts were not ended.',
  'account.linksOpen':
    'Nor is it certain whether the edit links of your texts were ended. The page “Who can change your texts” shows it.',
  'account.noSession':
    'This browser was signed out already, so your other sessions were not ended. Sign in to end them.',
  'account.noSessionOpen':
    'This browser is signed out. The server did not answer before, so it is not certain whether your other sessions were ended. To be sure, sign in and sign out everywhere again.',
  'account.replaced':
    'Somebody signed in as {login} in another tab. This browser is signed in as {login} now, no longer as {before}.',
  'account.replacedNothing':
    'Nothing was changed: somebody signed in as {login} in another tab. This browser is signed in as {login} now, no longer as {before}.',
  'account.signOutUnreachable': 'The server does not answer. You may still be signed in.',
  'account.signOutRefused': 'The server refused the request. You are still signed in.',
  'login.forgot': 'Forgot your password?',
  'login.register': 'Create an account',
  'login.anonymous': 'Upload without an account',
  'register.title': 'Create an account',
  'register.checking': 'Checking whether you can register here',
  'register.inviteOnly':
    'You need an invitation to register here. Open the link you were sent, or ask the administrator of this server for one.',
  'register.closed':
    'This server does not take registrations here: accounts come from its identity provider.',
  'register.closedNow':
    'This server does not take this registration (any more). Ask its administrator.',
  'register.linkBroken':
    'This invitation link is incomplete. Open it again from the message you got.',
  'register.linkUsed':
    'This invitation does not work: it was used, has expired or was withdrawn. Ask for a new one.',
  'register.login': 'Login name',
  'register.loginHint':
    '3 to 32 characters: lowercase letters a to z, digits, and . _ - in between.',
  'register.loginMissing': 'Enter a login name.',
  'register.loginInvalid': 'This cannot be a login name.',
  'register.loginTaken': 'This login name is not available. Choose another one.',
  'register.email': 'E-mail address',
  'register.emailMissing': 'Enter your e-mail address.',
  'register.emailInvalid':
    'This e-mail address is not accepted. Check it for mistakes; an invitation can be for one address only.',
  'register.emailTaken': 'This e-mail address cannot be used for a new account.',
  'register.submit': 'Create account',
  'register.working': 'Creating the account',
  'register.unreachable':
    'The server does not answer, so it is not certain that the account was created. Try to sign in with it, or send the form again.',
  'register.haveAccount': 'Sign in with an account you have',
  'reset.title': 'Reset your password',
  'reset.checking': 'Checking how this server resets passwords',
  'reset.intro': 'Get a link by e-mail that lets you set a new password.',
  'reset.ask': 'Send the link',
  'reset.asking': 'Sending the request',
  'reset.askAdmin':
    'This server sends no e-mail. Ask its administrator for a link to reset your password.',
  'reset.accepted': 'Look into your mailbox',
  'reset.acceptedText':
    'If there is an account with this name or address and it can get a link by e-mail, the link is on its way. It works once and for 60 minutes.',
  'reset.noMail':
    'Nothing there? Look into the spam folder. A new link is sent after five minutes at the earliest; administrators get none by e-mail.',
  'reset.effect':
    'With the new password, every session and every API token of the account ends. Passkeys, the second factor and linked accounts of a sign-in provider stay: the new password alone does not lock out someone who added a passkey or linked an account of their own.',
  'reset.done':
    'The new password is set. Every session and every API token of the account has ended. Passkeys, the second factor and linked accounts of a sign-in provider stayed as they were: sign in, remove every passkey you do not know and unlink every account that is not yours on the page “Sign-in provider”, also while this server uses no provider: your account page links to it below the last changes. {links} If you cannot sign in, ask the administrator of this server.',
  'reset.linksStay':
    'Edit links of your texts still work too: withdraw those you do not know on the page “Who can change your texts”.',
  'reset.linksEnded': 'The edit links of your texts have ended.',
  'reset.linksToo': 'Also end the edit links of my texts',
  'reset.linkBroken': 'This link is incomplete. Open it again from the message you got.',
  'reset.linkUsed':
    'This link does not work: it was used, has expired or was replaced by a newer one. The password was not changed.',
  'reset.uncertain':
    'The server does not answer, so it is not certain that the password was changed. Send the form again, or try to sign in with the new password.',
  'reset.toLogin': 'Back to the sign-in',
  'password.title': 'Change your password',
  'password.effect':
    'Your sessions in other browsers and on other devices end. API tokens stay valid.',
  'password.current': 'Current password',
  'password.currentMissing': 'Enter your current password.',
  'password.currentWrong': 'This is not your current password.',
  'password.new': 'New password',
  'password.newHint': 'A long one is a good one.',
  'password.newMissing': 'Enter a new password.',
  'password.newInvalid':
    'This password is not accepted. It is too short or too long, it is the login name or the e-mail address, it repeats one character, it is easy to guess, or it is on a list of known passwords. What is easy to guess gets better with another word or two that have nothing to do with it.',
  'password.repeat': 'Repeat the new password',
  'password.repeatWrong': 'The two passwords are not the same.',
  'password.submit': 'Set the new password',
  'password.working': 'Setting the password',
  'password.codeWrong': 'This code does not work. Try a new one.',
  'password.done':
    'Your password is changed. Your other sessions have ended. API tokens stay valid.',
  'password.signedOut':
    'Your session had ended, so the password was not changed. Sign in and try again.',
  'password.uncertain':
    'The server does not answer, so it is not certain that the password was changed. Try again; if your current password no longer works, the new one does.',
  'password.back': 'Back to the account',
  'account.email': 'E-mail address',
  'account.noEmail': 'None',
  'account.role': 'Role',
  'account.role.user': 'User',
  'account.role.moderator': 'Moderator',
  'account.role.admin': 'Administrator',
  'account.created': 'Account created',
  'account.sites': 'Sites',
  'account.sitesText': '{used} of {most}',
  'account.profileMissing': 'The other details of the account could not be loaded.',
  'account.changePassword': 'Change password',
  'password.newMinimum': {
    one: 'At least {count} character.',
    other: 'At least {count} characters.',
  },
  'account.factor': 'Second factor',
  'account.factorOff': 'Off',
  'account.factorPending': 'Set-up not finished',
  'account.factorOn': {
    one: 'On, {count} recovery code left',
    other: 'On, {count} recovery codes left',
  },
  'account.manageFactor': 'Manage the second factor',
  'account.factorPasskey': {
    one: 'A passkey, {count} recovery code left',
    other: 'A passkey, {count} recovery codes left',
  },
  'account.passkeys': 'Passkeys',
  'account.signIn': 'Sign-in',
  'account.providerOnly': 'Through the sign-in provider only',
  'account.providerOnlyWhat':
    'An admin has set this. A password, passkeys and an authenticator app are not possible for this account.',
  'account.providerUntil':
    'Without a new sign-in at the provider, your sessions end on {date} and your API tokens stop until you sign in there again.',
  'account.managePasskeys': 'Manage passkeys',
  'account.manageProvider': 'Manage the sign-in provider',
  'account.manageTokens': 'Manage API tokens',
  'account.sessions': 'See where you are signed in',
  'account.upload': 'Upload files to a site',
  'account.texts': 'Let others change your texts',
  'account.usage': 'See what your sites use',
  'account.manageData': 'Copy your data or delete the account',
  'changes.title': 'Last changes to your sign-in and API tokens',
  'changes.none': 'None so far.',
  'changes.missing': 'The last changes could not be loaded.',
  'changes.hint':
    'If you do not recognise one, somebody else can use your account: remove every passkey you do not know, unlink every account of a sign-in provider that is not yours (on the page “Sign-in provider”, also while this server uses no provider: when it does again, the link signs in again), turn off an authenticator app that is not yours, renew the recovery codes, revoke every API token you do not know, change your password and sign out everywhere.',
  'changes.passkeyAdded': 'Passkey added',
  'changes.passkeyRemoved': 'Passkey removed',
  'changes.totpOn': 'Authenticator app set up',
  'changes.totpOff': 'Authenticator app turned off',
  'changes.codesRenewed': 'Recovery codes renewed',
  'changes.passwordChanged': 'Password changed',
  'changes.passwordReset': 'Password reset with a link',
  'changes.factorReset': 'Second factor and passkeys reset by the operator',
  'changes.tokenCreated': 'API token created',
  'changes.tokenChanged': 'API token: new secret, more rights or a longer life',
  'changes.serviceTokenCreated': 'API token of a service account created',
  'changes.serviceTokenChanged':
    'API token of a service account: new secret, more rights or a longer life',
  'changes.serviceHint':
    'A token of a service account is none of yours: nothing you do with your own account revokes it. If you do not recognise it, look at the service accounts in the admin area and revoke it there, or ask another admin.',
  'changes.providerLinked': 'Account of the sign-in provider linked',
  'changes.providerUnlinked': 'Account of the sign-in provider unlinked',
  'changes.providerOnlyOn': 'Account restricted to the sign-in provider',
  'changes.providerOnlyOff': 'Restriction to the sign-in provider lifted',
  'login.orPasskey': 'Or without a password:',
  'login.passkey': 'Sign in with a passkey',
  'login.orProvider': 'Or through the sign-in provider of this server:',
  'login.toProvider': 'Going to the sign-in provider',
  'login.providerOff':
    'This server does not use a sign-in provider any more. Sign in with your password.',
  'login.providerSilent':
    'The sign-in provider does not answer. Try again in a moment, or sign in with your password.',
  'login.usePasskey': 'Use a passkey',
  'login.passkeyHint':
    'Confirm with the passkey on this device, on your phone or on a security key.',
  'passkey.waiting': 'Waiting for your passkey',
  'passkey.insecure': 'Passkeys need a secure connection (https), and this one is not.',
  'passkey.unsupported': 'This browser cannot use passkeys.',
  'passkey.cancelled':
    'No passkey was used: the prompt was closed, or there is no passkey for this server on the device.',
  'passkey.timedOut': 'The prompt waited too long and was closed.',
  'passkey.exists': 'This device has a passkey for your account already.',
  'passkey.wrongAddress': 'Passkeys do not work at this address of the server.',
  'passkey.unable':
    'The device could not do it. It needs a screen lock: a PIN, a fingerprint or face recognition.',
  'passkey.refused':
    'The server did not accept the passkey. It may have been removed from the account, or the attempt took too long.',
  'passkey.none': 'Your account has no passkey that works here any more.',
  'passkey.off': 'Passkeys do not work on this server, because of its address.',
  'passkey.signInOver': 'This sign-in took too long or was used already. Start again.',
  'passkey.againOrPassword': 'Try again, or sign in with your password.',
  'passkey.password': 'Sign in with your password.',
  'passkey.againOrOther': 'Try again, or confirm another way.',
  'passkey.other': 'Confirm another way, for example with a recovery code.',
  'passkey.againOrConfirm': 'Try again, or enter your password.',
  'passkey.confirm': 'Enter your password.',
  'passkey.again': 'Try again.',
  'passkey.otherDevice': 'Use another device or browser.',
  'account.admin': 'Admin area',
  'account.factorNow':
    'Nothing was changed: this server now asks for a second factor. Set one up, then try again here.',
  'account.factorOver':
    'Nothing was changed: the time for setting up a second factor is over. The account is locked until an admin of this server releases it.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'login.title': 'Anmelden',
  'login.name': 'Anmeldename oder E-Mail-Adresse',
  'login.nameMissing': 'Gib deinen Anmeldenamen oder deine E-Mail-Adresse ein.',
  'login.password': 'Passwort',
  'login.passwordMissing': 'Gib dein Passwort ein.',
  'login.submit': 'Anmelden',
  'login.working': 'Anmeldung läuft',
  'login.secondStep': 'Bestätige, dass du es bist',
  'login.totp': 'Code aus deiner Authenticator-App',
  'login.totpHint': 'Sechs Ziffern.',
  'login.totpForm': 'Der Code hat sechs Ziffern.',
  'login.recovery': 'Wiederherstellungscode',
  'login.recoveryHint': 'Jeder Wiederherstellungscode gilt einmal.',
  'login.recoveryForm': 'Ein Wiederherstellungscode hat 16 Buchstaben und Ziffern.',
  'login.confirm': 'Bestätigen',
  'login.useRecovery': 'Wiederherstellungscode verwenden',
  'login.useTotp': 'Authenticator-App verwenden',
  'login.restart': 'Von vorn beginnen',
  'login.invalid': 'Der Anmeldename oder das Passwort ist falsch.',
  'login.invalidCode':
    'Dieser Code gilt nicht. Versuche einen neuen oder beginne von vorn: Eine Anmeldung endet nach fünf Minuten oder fünf falschen Codes.',
  'login.wait': 'Zu viele Versuche. Warte einen Moment und versuche es dann noch einmal.',
  'login.wait.seconds': {
    one: 'Zu viele Versuche. Warte {count} Sekunde und versuche es dann noch einmal.',
    other: 'Zu viele Versuche. Warte {count} Sekunden und versuche es dann noch einmal.',
  },
  'login.wait.minutes': {
    one: 'Zu viele Versuche. Warte {count} Minute und versuche es dann noch einmal.',
    other: 'Zu viele Versuche. Warte {count} Minuten und versuche es dann noch einmal.',
  },
  'login.wait.hours': {
    one: 'Zu viele Versuche. Warte {count} Stunde und versuche es dann noch einmal.',
    other: 'Zu viele Versuche. Warte {count} Stunden und versuche es dann noch einmal.',
  },
  'login.orRecovery': 'Ein Wiederherstellungscode geht eventuell schon vorher.',
  'login.locked':
    'Die Authenticator-App ist nach zu vielen falschen Codes gesperrt. Verwende einen Wiederherstellungscode.',
  'login.appUnavailable':
    'Der Server kann Codes der Authenticator-App gerade nicht prüfen. An deinem Code lag es nicht. Verwende einen Wiederherstellungscode.',
  'login.codesLeft': {
    one: 'Du hast einen Wiederherstellungscode verwendet. {count} ist noch übrig.',
    other: 'Du hast einen Wiederherstellungscode verwendet. {count} sind noch übrig.',
  },
  'login.overdue':
    'Das Passwort stimmt, aber die Zeit zum Einrichten eines zweiten Faktors ist abgelaufen. Das Konto ist gesperrt, bis ein Admin dieses Servers es freigibt.',
  'login.refused':
    'Der Server hat die Anfrage abgelehnt. Lade die Seite neu und versuche es noch einmal.',
  'login.unreachable':
    'Der Server antwortet nicht. Prüfe die Verbindung und versuche es noch einmal.',
  'account.title': 'Konto',
  'account.checking': 'Anmeldung wird geprüft',
  'account.signedInAs': 'Angemeldet als',
  'account.since': 'Seit',
  'account.signOut': 'Abmelden',
  'account.signOutEverywhere': 'Überall abmelden',
  'account.everywhereHint':
    'Beendet die Sitzungen aller deiner Browser und Geräte. API-Tokens bleiben gültig.',
  'account.linksToo': 'Beim Abmelden überall auch die Bearbeitungslinks meiner Texte beenden',
  'account.linksHint':
    'Wer so einen Link hat, kann einen Text ohne Konto ändern. Ohne Häkchen gelten die Links weiter.',
  'account.signingOut': 'Abmeldung läuft',
  'account.signedOut': 'Du bist abgemeldet.',
  'account.signedOutEverywhere': {
    one: 'Du bist abgemeldet. {count} Sitzung wurde beendet.',
    other: 'Du bist abgemeldet. {count} Sitzungen wurden beendet.',
  },
  'account.linksEnded': {
    one: '{count} Bearbeitungslink wurde beendet.',
    other: '{count} Bearbeitungslinks wurden beendet.',
  },
  'account.linksNotEnded': 'Die Bearbeitungslinks deiner Texte wurden nicht beendet.',
  'account.linksOpen':
    'Ob die Bearbeitungslinks deiner Texte beendet wurden, ist auch nicht sicher. Die Seite „Wer deine Texte ändern kann“ zeigt es.',
  'account.noSession':
    'Dieser Browser war schon abgemeldet, deine anderen Sitzungen wurden deshalb nicht beendet. Melde dich an, um sie zu beenden.',
  'account.noSessionOpen':
    'Dieser Browser ist abgemeldet. Der Server hat vorhin nicht geantwortet, deshalb ist nicht sicher, ob deine anderen Sitzungen beendet wurden. Um sicherzugehen, melde dich an und noch einmal überall ab.',
  'account.replaced':
    'In einem anderen Tab hat sich jemand als {login} angemeldet. Dieser Browser ist jetzt als {login} angemeldet, nicht mehr als {before}.',
  'account.replacedNothing':
    'Es wurde nichts geändert: In einem anderen Tab hat sich jemand als {login} angemeldet. Dieser Browser ist jetzt als {login} angemeldet, nicht mehr als {before}.',
  'account.signOutUnreachable': 'Der Server antwortet nicht. Du bist vielleicht noch angemeldet.',
  'account.signOutRefused': 'Der Server hat die Anfrage abgelehnt. Du bist noch angemeldet.',
  'login.forgot': 'Passwort vergessen?',
  'login.register': 'Konto anlegen',
  'login.anonymous': 'Hochladen ohne Konto',
  'register.title': 'Konto anlegen',
  'register.checking': 'Es wird geprüft, ob du dich hier registrieren kannst',
  'register.inviteOnly':
    'Für die Registrierung brauchst du hier eine Einladung. Öffne den Link, den du bekommen hast, oder frage die Administration dieses Servers danach.',
  'register.closed':
    'Dieser Server nimmt hier keine Registrierungen an: Konten kommen von seinem Identitätsanbieter.',
  'register.closedNow':
    'Dieser Server nimmt diese Registrierung nicht (mehr) an. Frage seine Administration.',
  'register.linkBroken':
    'Dieser Einladungslink ist unvollständig. Öffne ihn noch einmal aus der Nachricht, die du bekommen hast.',
  'register.linkUsed':
    'Diese Einladung gilt nicht: Sie wurde schon verwendet, ist abgelaufen oder zurückgezogen. Bitte um eine neue.',
  'register.login': 'Anmeldename',
  'register.loginHint': '3 bis 32 Zeichen: Kleinbuchstaben a bis z, Ziffern und dazwischen . _ -',
  'register.loginMissing': 'Gib einen Anmeldenamen ein.',
  'register.loginInvalid': 'Das kann kein Anmeldename sein.',
  'register.loginTaken': 'Dieser Anmeldename ist nicht verfügbar. Wähle einen anderen.',
  'register.email': 'E-Mail-Adresse',
  'register.emailMissing': 'Gib deine E-Mail-Adresse ein.',
  'register.emailInvalid':
    'Diese E-Mail-Adresse wird nicht angenommen. Prüfe sie auf Fehler; eine Einladung kann für eine bestimmte Adresse gelten.',
  'register.emailTaken': 'Diese E-Mail-Adresse kann nicht für ein neues Konto verwendet werden.',
  'register.submit': 'Konto anlegen',
  'register.working': 'Konto wird angelegt',
  'register.unreachable':
    'Der Server antwortet nicht, es ist also nicht sicher, dass das Konto angelegt wurde. Versuche, dich damit anzumelden, oder sende das Formular noch einmal.',
  'register.haveAccount': 'Mit einem vorhandenen Konto anmelden',
  'reset.title': 'Passwort zurücksetzen',
  'reset.checking': 'Es wird geprüft, wie dieser Server Passwörter zurücksetzt',
  'reset.intro': 'Lass dir per E-Mail einen Link schicken, mit dem du ein neues Passwort setzt.',
  'reset.ask': 'Link senden',
  'reset.asking': 'Anfrage wird gesendet',
  'reset.askAdmin':
    'Dieser Server verschickt keine E-Mails. Bitte seine Administration um einen Link zum Zurücksetzen.',
  'reset.accepted': 'Sieh in dein Postfach',
  'reset.acceptedText':
    'Wenn es ein Konto mit diesem Namen oder dieser Adresse gibt und es einen Link per E-Mail bekommen kann, ist der Link unterwegs. Er gilt einmal und 60 Minuten lang.',
  'reset.noMail':
    'Nichts da? Sieh im Spam-Ordner nach. Ein neuer Link wird frühestens nach fünf Minuten verschickt; Administratoren bekommen keinen per E-Mail.',
  'reset.effect':
    'Mit dem neuen Passwort enden alle Sitzungen und alle API-Tokens des Kontos. Passkeys, der zweite Faktor und verknüpfte Konten eines Anmeldeanbieters bleiben: Wer einen eigenen Passkey hinzugefügt oder ein eigenes Konto verknüpft hat, ist mit dem neuen Passwort allein nicht ausgesperrt.',
  'reset.done':
    'Das neue Passwort ist gesetzt. Alle Sitzungen und alle API-Tokens des Kontos sind beendet. Passkeys, der zweite Faktor und verknüpfte Konten eines Anmeldeanbieters sind geblieben: Melde dich an, entferne jeden Passkey, den du nicht kennst, und löse auf der Seite „Anmeldeanbieter“ jede Verknüpfung, die nicht deine ist, auch wenn dieser Server gerade keinen Anbieter benutzt: Der Link dorthin steht auf deiner Kontoseite unter den letzten Änderungen. {links} Kannst du dich nicht anmelden, frage die Administration dieses Servers.',
  'reset.linksStay':
    'Auch Bearbeitungslinks deiner Texte gelten weiter: Zieh auf der Seite „Wer deine Texte ändern kann“ die zurück, die du nicht kennst.',
  'reset.linksEnded': 'Die Bearbeitungslinks deiner Texte sind beendet.',
  'reset.linksToo': 'Auch die Bearbeitungslinks meiner Texte beenden',
  'reset.linkBroken':
    'Dieser Link ist unvollständig. Öffne ihn noch einmal aus der Nachricht, die du bekommen hast.',
  'reset.linkUsed':
    'Dieser Link gilt nicht: Er wurde schon verwendet, ist abgelaufen oder durch einen neueren ersetzt. Das Passwort wurde nicht geändert.',
  'reset.uncertain':
    'Der Server antwortet nicht, es ist also nicht sicher, dass das Passwort geändert wurde. Sende das Formular noch einmal oder versuche, dich mit dem neuen Passwort anzumelden.',
  'reset.toLogin': 'Zurück zur Anmeldung',
  'password.title': 'Passwort ändern',
  'password.effect':
    'Deine Sitzungen in anderen Browsern und auf anderen Geräten enden. API-Tokens bleiben gültig.',
  'password.current': 'Aktuelles Passwort',
  'password.currentMissing': 'Gib dein aktuelles Passwort ein.',
  'password.currentWrong': 'Das ist nicht dein aktuelles Passwort.',
  'password.new': 'Neues Passwort',
  'password.newHint': 'Ein langes ist ein gutes.',
  'password.newMissing': 'Gib ein neues Passwort ein.',
  'password.newInvalid':
    'Dieses Passwort wird nicht angenommen. Es ist zu kurz oder zu lang, es ist der Anmeldename oder die E-Mail-Adresse, es wiederholt ein einziges Zeichen, es ist leicht zu erraten, oder es steht auf einer Liste bekannter Passwörter. Was leicht zu erraten ist, wird mit ein oder zwei Wörtern besser, die nichts damit zu tun haben.',
  'password.repeat': 'Neues Passwort wiederholen',
  'password.repeatWrong': 'Die beiden Passwörter sind nicht gleich.',
  'password.submit': 'Neues Passwort setzen',
  'password.working': 'Passwort wird gesetzt',
  'password.codeWrong': 'Dieser Code gilt nicht. Versuche einen neuen.',
  'password.done':
    'Dein Passwort ist geändert. Deine anderen Sitzungen sind beendet. API-Tokens bleiben gültig.',
  'password.signedOut':
    'Deine Sitzung war beendet, das Passwort wurde deshalb nicht geändert. Melde dich an und versuche es noch einmal.',
  'password.uncertain':
    'Der Server antwortet nicht, es ist also nicht sicher, dass das Passwort geändert wurde. Versuche es noch einmal; wenn dein aktuelles Passwort nicht mehr gilt, gilt das neue.',
  'password.back': 'Zurück zum Konto',
  'account.email': 'E-Mail-Adresse',
  'account.noEmail': 'Keine',
  'account.role': 'Rolle',
  'account.role.user': 'Benutzer',
  'account.role.moderator': 'Moderator',
  'account.role.admin': 'Administrator',
  'account.created': 'Konto angelegt',
  'account.sites': 'Seiten',
  'account.sitesText': '{used} von {most}',
  'account.profileMissing': 'Die weiteren Angaben zum Konto konnten nicht geladen werden.',
  'account.changePassword': 'Passwort ändern',
  'password.newMinimum': {
    one: 'Mindestens {count} Zeichen.',
    other: 'Mindestens {count} Zeichen.',
  },
  'account.factor': 'Zweiter Faktor',
  'account.factorOff': 'Aus',
  'account.factorPending': 'Einrichtung nicht abgeschlossen',
  'account.factorOn': {
    one: 'An, {count} Wiederherstellungscode übrig',
    other: 'An, {count} Wiederherstellungscodes übrig',
  },
  'account.manageFactor': 'Zweiten Faktor verwalten',
  'account.factorPasskey': {
    one: 'Ein Passkey, {count} Wiederherstellungscode übrig',
    other: 'Ein Passkey, {count} Wiederherstellungscodes übrig',
  },
  'account.passkeys': 'Passkeys',
  'account.signIn': 'Anmeldung',
  'account.providerOnly': 'Nur über den Anmeldeanbieter',
  'account.providerOnlyWhat':
    'Das hat ein Admin festgelegt. Ein Passwort, Passkeys und eine Authenticator-App sind für dieses Konto nicht möglich.',
  'account.providerUntil':
    'Ohne eine neue Anmeldung beim Anbieter enden deine Sitzungen am {date}, und deine API-Tokens pausieren, bis du dich dort wieder anmeldest.',
  'account.managePasskeys': 'Passkeys verwalten',
  'account.manageProvider': 'Anmeldeanbieter verwalten',
  'account.manageTokens': 'API-Tokens verwalten',
  'account.upload': 'Dateien auf eine Seite hochladen',
  'account.texts': 'Andere deine Texte ändern lassen',
  'account.sessions': 'Ansehen, wo du angemeldet bist',
  'account.usage': 'Speicher deiner Seiten ansehen',
  'account.manageData': 'Daten kopieren oder Konto löschen',
  'changes.title': 'Letzte Änderungen an Anmeldung und API-Tokens',
  'changes.none': 'Bisher keine.',
  'changes.missing': 'Die letzten Änderungen konnten nicht geladen werden.',
  'changes.hint':
    'Erkennst du eine nicht wieder, kann jemand anderes dein Konto benutzen: Entferne jeden Passkey, den du nicht kennst, löse jede Verknüpfung mit einem Anmeldeanbieter, die nicht deine ist (auf der Seite „Anmeldeanbieter“, auch wenn dieser Server gerade keinen Anbieter benutzt: Tut er es wieder, gilt die Verknüpfung wieder), schalte eine Authenticator-App ab, die nicht deine ist, erneuere die Wiederherstellungscodes, widerrufe jeden API-Token, den du nicht kennst, ändere dein Passwort und melde dich überall ab.',
  'changes.passkeyAdded': 'Passkey hinzugefügt',
  'changes.passkeyRemoved': 'Passkey entfernt',
  'changes.totpOn': 'Authenticator-App eingerichtet',
  'changes.totpOff': 'Authenticator-App abgeschaltet',
  'changes.codesRenewed': 'Wiederherstellungscodes erneuert',
  'changes.passwordChanged': 'Passwort geändert',
  'changes.passwordReset': 'Passwort über einen Link zurückgesetzt',
  'changes.factorReset': 'Zweiter Faktor und Passkeys vom Betreiber zurückgesetzt',
  'changes.tokenCreated': 'API-Token erstellt',
  'changes.tokenChanged': 'API-Token: neues Geheimnis, mehr Rechte oder längere Laufzeit',
  'changes.serviceTokenCreated': 'API-Token eines Dienstkontos erstellt',
  'changes.serviceTokenChanged':
    'API-Token eines Dienstkontos: neues Geheimnis, mehr Rechte oder längere Laufzeit',
  'changes.serviceHint':
    'Die API-Tokens eines Dienstkontos sind keine von dir: Nichts, was du mit deinem eigenen Konto tust, widerruft sie. Erkennst du eine Änderung nicht wieder, sieh dir im Admin-Bereich die Dienstkonten an und widerrufe die Tokens dort, oder frage einen anderen Admin.',
  'changes.providerLinked': 'Konto des Anmeldeanbieters verknüpft',
  'changes.providerUnlinked': 'Verknüpfung mit dem Anmeldeanbieter entfernt',
  'changes.providerOnlyOn': 'Konto auf den Anmeldeanbieter beschränkt',
  'changes.providerOnlyOff': 'Beschränkung auf den Anmeldeanbieter aufgehoben',
  'login.orPasskey': 'Oder ohne Passwort:',
  'login.passkey': 'Mit einem Passkey anmelden',
  'login.orProvider': 'Oder über den Anmeldeanbieter dieses Servers:',
  'login.toProvider': 'Weiter zum Anmeldeanbieter',
  'login.providerOff':
    'Dieser Server benutzt keinen Anmeldeanbieter mehr. Melde dich mit deinem Passwort an.',
  'login.providerSilent':
    'Der Anmeldeanbieter antwortet nicht. Versuch es gleich noch einmal, oder melde dich mit deinem Passwort an.',
  'login.usePasskey': 'Einen Passkey verwenden',
  'login.passkeyHint':
    'Bestätige mit dem Passkey auf diesem Gerät, auf deinem Handy oder auf einem Sicherheitsschlüssel.',
  'passkey.waiting': 'Warte auf deinen Passkey',
  'passkey.insecure':
    'Passkeys brauchen eine sichere Verbindung (https), und diese hier ist keine.',
  'passkey.unsupported': 'Dieser Browser kann keine Passkeys verwenden.',
  'passkey.cancelled':
    'Es wurde kein Passkey verwendet: Die Abfrage wurde geschlossen, oder auf dem Gerät gibt es keinen Passkey für diesen Server.',
  'passkey.timedOut': 'Die Abfrage hat zu lange gewartet und wurde geschlossen.',
  'passkey.exists': 'Dieses Gerät hat schon einen Passkey für dein Konto.',
  'passkey.wrongAddress': 'Unter dieser Adresse des Servers funktionieren Passkeys nicht.',
  'passkey.unable':
    'Das Gerät konnte es nicht. Es braucht eine Bildschirmsperre: eine PIN, einen Fingerabdruck oder Gesichtserkennung.',
  'passkey.refused':
    'Der Server hat den Passkey nicht angenommen. Vielleicht wurde er aus dem Konto entfernt, oder der Versuch hat zu lange gedauert.',
  'passkey.none': 'Dein Konto hat keinen Passkey mehr, der hier funktioniert.',
  'passkey.off': 'Auf diesem Server funktionieren Passkeys wegen seiner Adresse nicht.',
  'passkey.signInOver':
    'Diese Anmeldung hat zu lange gedauert oder wurde schon verwendet. Beginne von vorn.',
  'passkey.againOrPassword': 'Versuche es noch einmal oder melde dich mit deinem Passwort an.',
  'passkey.password': 'Melde dich mit deinem Passwort an.',
  'passkey.againOrOther': 'Versuche es noch einmal oder bestätige auf einem anderen Weg.',
  'passkey.other':
    'Bestätige auf einem anderen Weg, zum Beispiel mit einem Wiederherstellungscode.',
  'passkey.againOrConfirm': 'Versuche es noch einmal oder gib dein Passwort ein.',
  'passkey.confirm': 'Gib dein Passwort ein.',
  'passkey.again': 'Versuche es noch einmal.',
  'passkey.otherDevice': 'Verwende ein anderes Gerät oder einen anderen Browser.',
  'account.admin': 'Admin-Bereich',
  'account.factorNow':
    'Es wurde nichts geändert: Dieser Server verlangt jetzt einen zweiten Faktor. Richte einen ein und versuch es hier noch einmal.',
  'account.factorOver':
    'Es wurde nichts geändert: Die Zeit zum Einrichten eines zweiten Faktors ist abgelaufen. Das Konto ist gesperrt, bis ein Admin dieses Servers es freigibt.',
};

export const messages = defineMessages(en, de);
export type AccountKey = ScopeKey<typeof messages>;
export const t = messages.t;
