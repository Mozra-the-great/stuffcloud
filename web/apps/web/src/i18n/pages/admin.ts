import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as tokens } from './tokens.ts';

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
  'admin.filter': '{name}: {value}',
  'admin.filters': 'Filtered by {filters}',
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
  'admin.lostLogins': {
    one: '{count} account is linked with the issuer until now and loses the sign-in through the provider.',
    other:
      '{count} accounts are linked with the issuer until now and lose the sign-in through the provider.',
  },
  'admin.lostAlone': {
    one: '{count} of them has neither a password nor a passkey and needs a password link.',
    other: '{count} of them have neither a password nor a passkey and need a password link.',
  },
  'admin.previewTable': 'What would change',
  'admin.now': 'Now',
  'admin.then': 'After saving',
  'admin.saved': 'Saved.',
  'admin.unchanged': 'It was already set like this, so nothing was changed.',
  'admin.notSaved': 'The change did not reach the server. Try again.',
  'admin.nothingSaved': 'Nothing was saved.',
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
  'admin.factor.title': 'Second factor for everybody',
  'admin.factor.about': 'Who has to have an authenticator app or a passkey.',
  'admin.factor.who': 'Who needs a second factor',
  'admin.factor.nobody': 'Nobody',
  'admin.factor.nobodyHint': 'The default. Everybody can set one up on their own account page.',
  'admin.factor.admins': 'Admins',
  'admin.factor.adminsHint': 'Everybody with the role admin, not moderators.',
  'admin.factor.everybody': 'Everybody',
  'admin.factor.everybodyHint':
    'All people with an account. Service accounts have none; their API tokens go on working, so look through them.',
  'admin.factor.what':
    'Whoever needs one and has none can only set one up, sign out or delete the account, starting with the next request. Their API tokens do nothing until then. Sites stay online.',
  'admin.factor.days': 'Days to set one up',
  'admin.factor.daysHint':
    'A whole number from 1 to {max}. Whoever still has none after that is locked until an admin releases the account in the list of accounts. A longer time counts for everybody who still has some left; a shorter one only for those whose time begins later. The time runs only while the server runs.',
  'admin.factor.daysInvalid': 'Enter a whole number from 1 to {max}.',
  'admin.factor.daysText': { one: '{count} day', other: '{count} days' },
  'admin.factor.provider':
    'Accounts without a password here sign in through the sign-in provider. Ask for the second factor there: this server does not check how the provider let somebody in.',
  'admin.factor.own': 'You need a second factor yourself before you can ask others for one.',
  'admin.factor.toOwn': 'Your second factor',
  'admin.factor.ownMissing':
    'Nothing was saved: your own account has no second factor, so you would shut yourself out. Set one up first.',
  'admin.factor.ask': 'Ask for a second factor?',
  'admin.factor.askWhat': 'It counts at once, also for people who are signed in. Tell them before.',
  'admin.factor.reset': 'Then nobody needs a second factor any more. Those that exist stay on.',
  'admin.factor.toSetUp': {
    one: '{count} account has to set one up first.',
    other: '{count} accounts have to set one up first.',
  },
  'admin.factor.locked': {
    one: '{count} of them is locked at once, because its time was used up before. You can release it in the list of accounts.',
    other:
      '{count} of them are locked at once, because their time was used up before. You can release them in the list of accounts.',
  },
  'admin.factor.toProvider': {
    one: '{count} account without a password is left to the sign-in provider.',
    other: '{count} accounts without a password are left to the sign-in provider.',
  },
  'admin.provider.title': 'Sign-in through the provider only',
  'admin.provider.about': 'How long accounts that can sign in there only can be used after it.',
  'admin.provider.what':
    'An admin can restrict an account to the sign-in provider: then it has no password, passkey or authenticator app here, and is out here too some time after it is locked there. Which accounts those are is set in the list of accounts.',
  'admin.provider.toPeople': 'To the accounts',
  'admin.provider.service':
    'Service accounts are not concerned: nobody signs in to them. Whoever leaves may know their API tokens, so look through them. Whoever has to be out today is disabled in the list of accounts.',
  'admin.provider.days': 'Days after a sign-in at the provider',
  'admin.provider.daysHint':
    'A whole number from 1 to {max}. After that the sessions of such an account end, and its API tokens wait until the person signs in at the provider again. It counts at once for every such account; with more days, tokens that wait now can work again.',
  'admin.provider.fresh': 'Restrict new accounts of the provider from the start',
  'admin.provider.freshHint':
    'Accounts that a first sign-in through the provider creates. It changes no account that exists.',
  'admin.provider.reset':
    'Then restricted accounts can be used for 7 days after a sign-in at the provider, and new accounts are not restricted. Restricted accounts stay so.',
  'admin.names.title': 'Reserved names',
  'admin.names.about': 'Site names nobody can take, besides the ones stuffcloud reserves itself.',
  'admin.names.list': 'Reserved names',
  'admin.names.hint': 'One name per line: 3 to 63 small letters, digits and hyphens.',
  'admin.names.invalid':
    'Not possible: name number {places}. A name has 3 to 63 small letters, digits and hyphens, no hyphen at either end, appears once and is not one that stuffcloud reserves itself.',
  'admin.names.tooMany': 'These are too many names. At most 1000 are possible.',
  'admin.names.reset':
    'Then only the names stuffcloud reserves itself are taken. The list is deleted.',
  'admin.zones.title': 'Zones',
  'admin.zones.about':
    'The domains sites are hosted on: who may host there, and who can see the sites.',
  'admin.quotas.title': 'Limits for sites',
  'admin.quotas.about': 'How many sites an account can have, and how large they can be.',
  'admin.quotas.sites': 'Sites per account',
  'admin.quotas.sitesText': { one: '{count} site', other: '{count} sites' },
  'admin.quotas.hint':
    'From 1 to {max}. The kept names of deleted sites count too. It applies to every account without a limit of its own, also to admins. Nothing is deleted when an account is above the number.',
  'admin.quotas.storage': 'Storage per account in megabytes',
  'admin.quotas.storageHint':
    'From 1 to {max}. All sites of an account together, with the new versions that are not published yet. Every file and every folder counts 4,096 bytes on top of its content.',
  'admin.quotas.siteSize': 'Size of a site in megabytes',
  'admin.quotas.siteSizeHint':
    'From 1 to {max}. A megabyte is a million bytes. Sites that are published stay, whatever you enter here.',
  'admin.quotas.megabytes': { one: '{count} MB', other: '{count} MB' },
  'admin.quotas.files': 'Files per site',
  'admin.quotas.filesHint': 'From 1 to {max}.',
  'admin.quotas.filesText': { one: '{count} file', other: '{count} files' },
  'admin.quotas.folders': 'Folders per site',
  'admin.quotas.foldersHint': 'From 1 to {max}. Many folders fill a disk, too.',
  'admin.quotas.foldersText': { one: '{count} folder', other: '{count} folders' },
  'admin.quotas.invalid': 'Enter a whole number from 1 to {max}.',
  'admin.quotas.reset':
    'Then an account without a limit of its own can have 100 sites and 5,000 MB, and a site 200 MB, 5,000 files and 5,000 folders.',
  'admin.lifetimes.title': 'How long sites stay',
  'admin.lifetimes.about': 'When sites end, and how long they are kept after that.',
  'admin.lifetimes.first': 'Suggested time',
  'admin.lifetimes.firstHint':
    'It applies when nobody chooses a time while publishing. The other times can always be chosen, too.',
  'admin.lifetimes.hour': '1 hour',
  'admin.lifetimes.day': '1 day',
  'admin.lifetimes.week': '7 days',
  'admin.lifetimes.month': '30 days',
  'admin.lifetimes.permanent': 'Without an end',
  'admin.lifetimes.latest': 'Latest end in days',
  'admin.lifetimes.latestHint':
    'From {min} to {max}. How far away a date can be that somebody picks as the end. It changes no site that has an end already, and sites without an end stay possible.',
  'admin.lifetimes.grace': 'Days until a site that is over is deleted',
  'admin.lifetimes.graceHint':
    'From {min} to {max}. Until then the site is offline, and its owner can bring it back. A new number also counts for sites that are over already.',
  'admin.lifetimes.days': { one: '{count} day', other: '{count} days' },
  'admin.lifetimes.invalid': 'Enter a whole number from {min} to {max}.',
  'admin.lifetimes.reset':
    'Then 30 days are suggested, the latest end is 365 days away, and a site that is over is deleted after 7 days.',
  'admin.texts.title': 'Texts',
  'admin.texts.about':
    'How large a text can be that somebody shares, and whether it can show pictures.',
  'admin.texts.files': 'Files per text',
  'admin.texts.filesHint':
    'From 1 to {max}. The sizes count for new texts and new versions. What is there already stays.',
  'admin.texts.fileSize': 'Size of a file in kilobytes',
  'admin.texts.fileSizeHint': 'From 1 to {max}.',
  'admin.texts.textSize': 'Size of all files of a text in kilobytes',
  'admin.texts.textSizeHint':
    'From 1 to {max}. When it is smaller, it counts for a single file too. Above 2,000 KB the server needs more memory: up to 40 MB for each 1,000 KB more.',
  'admin.texts.kilobytes': '{count} KB',
  'admin.texts.pictures': 'Pictures from other servers',
  'admin.texts.picturesHint':
    'Whoever shares a text can then show its pictures. They are off at first for each text. A picture is loaded from the server it is on, and that server learns the network address of everybody who reads the text. Without this, a text has a link to each picture, also one that shows them now.',
  'admin.texts.allowed': 'Allowed',
  'admin.texts.forbidden': 'Not allowed',
  'admin.texts.invalid': 'Enter a whole number from 1 to {max}.',
  'admin.texts.reset':
    'Then a text can have 50 files with 1,000 KB each and 2,000 KB together, and it can show pictures from other servers.',
  'admin.archives.title': 'Archives',
  'admin.archives.about':
    'What the server may spend on ZIP archives that somebody uploads as a site. What a site can have is a matter of the limits per account.',
  'admin.archives.ratio': 'Largest content, in times of the size of the archive',
  'admin.archives.ratioHint':
    'From {min} to {max}. Counts after the first 16 MB. Ordinary pages stay below 20. A higher number lets somebody fill the storage of an account with less traffic.',
  'admin.archives.atOnce': 'Archives at once',
  'admin.archives.atOnceHint':
    'From {min} to {max}, for all accounts together, and not more than the server has processor cores: each can keep one busy for most of a minute.',
  'admin.archives.ownAtOnce': 'Archives at once per account',
  'admin.archives.ownAtOnceHint':
    'From {min} to {max}, and no more than for all accounts together. Whoever has more has to wait.',
  'admin.archives.times': '{count} times',
  'admin.archives.count': { one: '{count} archive', other: '{count} archives' },
  'admin.archives.invalid': 'Enter a whole number from {min} to {max}.',
  'admin.archives.invalidOwn':
    'Enter a whole number from {min} to {max}, and no more than for all accounts together.',
  'admin.archives.reset':
    'Then 100 times its size can come out of an archive, and the server unpacks 8 archives at once, 1 for each account.',
  'admin.anonymous.title': 'Sites without an account',
  'admin.anonymous.about':
    'How many sites people in the local network can have without an account, how large they are and how long they stay.',
  'admin.anonymous.days': 'Longest time in days',
  'admin.anonymous.daysHint':
    'From 1 to {max}, counted from the first time the site is published. No later than the latest end of other sites. A site that has an end keeps it.',
  'admin.anonymous.sites': 'Sites of all together',
  'admin.anonymous.sitesHint':
    'From 1 to {max}. Nobody knows who made which, so the number is for all people without an account together. A deleted one counts while its name is held or a report about it is open. Each zone has a switch that allows such sites or not.',
  'admin.anonymous.storage': 'Storage of all together in megabytes',
  'admin.anonymous.storageHint':
    'From 1 to {max}. Every file and every folder counts 4,096 bytes on top of its content. The sites of accounts do not count here.',
  'admin.anonymous.reset':
    'Then there can be 100 sites without an account with 1,000 MB together, each with 10 MB, 100 files and 100 folders, for 30 days at most.',
  'admin.blocklist.title': 'Limits of blocked content',
  'admin.blocklist.about':
    'How many entries the list of blocked content can have. Moderators see and change the list itself under Reports.',
  'admin.blocklist.hashes': 'Files',
  'admin.blocklist.hashesHint':
    'From 1 to {max}. A site that is taken down adds up to 200 of its files.',
  'admin.blocklist.paths': 'File names',
  'admin.blocklist.pathsHint':
    'From 1 to {max}. The server compares every file that is published with each of them.',
  'admin.blocklist.texts': 'Texts',
  'admin.blocklist.textsHint':
    'From 1 to {max}. The server searches every file that is published for each of them, so more texts make publishing slower.',
  'admin.blocklist.reset':
    'Then the list can have 10,000 files, 100 file names and 50 texts. An entry that is there stays, also when there are more.',
  'admin.blocklist.pathsText': { one: '{count} file name', other: '{count} file names' },
  'admin.blocklist.textsText': { one: '{count} text', other: '{count} texts' },
  'admin.limits.open': 'Limits',
  'admin.limits.of': 'Limits of {login}',
  'admin.limits.now': {
    one: 'The account uses {used} of {count} site. The kept names of deleted sites count too.',
    other: 'The account uses {used} of {count} sites. The kept names of deleted sites count too.',
  },
  'admin.limits.storageNow': 'Its sites take {used} of {most}.',
  'admin.limits.about':
    'Where a field is empty, the number under “Limits for sites” applies. With 0 the account cannot make new sites, or cannot send any more files. Nothing is deleted when the account has more.',
  'admin.limits.sites': 'Number of sites',
  'admin.limits.storage': 'Storage in megabytes',
  'admin.limits.hint': 'From {min} to {max}. Empty: as for every account.',
  'admin.limits.hintNow': 'From {min} to {max}. Empty: as for every account, now {now}.',
  'admin.limits.invalid': 'Enter a whole number from {min} to {max}, or nothing.',
  'admin.limits.save': 'Save limits',
  'admin.limits.done': 'The limits of {login} are saved.',
  'admin.usage.title': 'Storage',
  'admin.usage.about': 'What the sites of each account use, and the room on the disk.',
  'admin.usage.list': 'Accounts by storage',
  'admin.usage.page': 'Accounts by storage, page {page}',
  'admin.usage.order': 'The accounts of people and of programs, those with the most storage first.',
  'admin.usage.none': 'There are no accounts.',
  'admin.usage.storage': 'Storage',
  'admin.usage.of': '{used} of {most}',
  'admin.usage.own': 'Its own',
  'admin.usage.instance': 'As every account',
  'admin.usage.over': '{limits}, above a limit',
  'admin.usage.noHosting': 'This instance hosts no sites.',
  'admin.usage.diskUnknown': 'The server cannot say how much room the disk has.',
  'admin.usage.free': '{free} are free on the disk with the sites.',
  'admin.usage.reserve': 'Uploads leave {reserve} of it free.',
  'admin.usage.noReserve': 'Uploads can fill it, because no reserve is set.',
  'admin.usage.full':
    'That is too little: uploads are refused until the reserve of {reserve} is free again. Publishing and deleting still work.',
  'admin.tokens.title': 'Limits of API tokens',
  'admin.tokens.about': 'How long an API token with admin rights can live.',
  'admin.tokens.days': 'Longest life in days',
  'admin.tokens.daysText': { one: '{count} day', other: '{count} days' },
  'admin.tokens.hint':
    '1 to {max}. It holds for tokens that are created or changed from now on; the others keep their date.',
  'admin.tokens.invalid': 'Enter a whole number from 1 to {max}.',
  'admin.tokens.reset': 'Then a token with admin rights lives at most 90 days.',
  'admin.legal.title': 'Imprint and privacy',
  'admin.legal.about':
    'Who runs this server, where to report misuse, and your part of the privacy page.',
  'admin.legal.advice':
    'stuffcloud describes on the privacy page what the software does. That is a template and no legal advice: what your server has to say depends on you and on the law that applies to you.',
  'admin.legal.toImprint': 'Open the imprint',
  'admin.legal.toPrivacy': 'Open the privacy page',
  'admin.legal.missing': 'Still missing',
  'admin.legal.missingHint': 'Visitors do not see that. The page just has no such part.',
  'admin.legal.imprint': 'Who runs this server',
  'admin.legal.imprintHint':
    'Name, address, contact. Plain text, line breaks stay. Everybody can read it. At most {max} characters.',
  'admin.legal.abuse': 'Address for reports of misuse',
  'admin.legal.abuseHint': 'An e-mail address that somebody reads. Everybody can see it.',
  'admin.legal.abuseInvalid': 'Enter one e-mail address, or leave the field empty.',
  'admin.legal.additionsEn': 'Additions to the privacy page, English',
  'admin.legal.additionsDe': 'Additions to the privacy page, German',
  'admin.legal.additionsHint':
    'What stuffcloud cannot know: the log of your web server, backups, your mail provider, legal bases. Plain text, at most {max} characters. With only one language, everybody sees that one.',
  'admin.legal.textInvalid':
    'Not possible: at most {max} characters, and no tabs or invisible characters.',
  'admin.legal.notGiven': 'Not given',
  'admin.legal.reset': 'Then your texts are deleted, and visitors no longer find them.',
  'admin.reports.title': 'Reports',
  'admin.reports.about': 'What visitors reported about sites, and the sites that were taken down.',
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
    'The stored password belongs to the host, port and encryption it was entered for and is not sent in another way. Enter it again, or use a variable.',
  'admin.smtp.unusable': 'The stored password cannot be used, so no mail is sent. {reason}',
  'admin.smtp.from': 'Sender address',
  'admin.smtp.fromHint': 'Such as noreply@example.com.',
  'admin.smtp.fromInvalid': 'Enter an e-mail address.',
  'admin.smtp.fromName': 'Sender name',
  'admin.smtp.fromNameHint': 'Shown next to the address. Can stay empty.',
  'admin.smtp.fromNameInvalid':
    'At most 64 characters, without quotation marks, angle brackets and backslashes.',
  'admin.sso.title': 'Single sign-on',
  'admin.sso.about': 'Let people sign in through your own sign-in provider (OpenID Connect).',
  'admin.sso.reset':
    'Then nobody can sign in through the provider. A stored secret is deleted. The links of the accounts stay and work again with the same issuer. An account that the provider made has no password: whoever has no passkey either needs a password link from you to get in.',
  'admin.sso.askIssuer': 'Save another issuer?',
  'admin.sso.askIssuerWhat':
    'The links with the issuer until now no longer sign anybody in. They stay, and work again with that issuer.',
  'admin.sso.callback': 'Enter this address at the provider as the redirect URI, exactly:',
  'admin.sso.emergency':
    'The sign-in with a password always stays. Keep one admin account with a password for the case that the provider is down.',
  'admin.sso.name': 'Text of the button',
  'admin.sso.nameHint': 'On the login page, for everybody to read. At most 64 characters.',
  'admin.sso.nameInvalid':
    'Enter 1 to 64 characters, without quotation marks, angle brackets and backslashes.',
  'admin.sso.issuer': 'Issuer',
  'admin.sso.issuerHint':
    'Exactly as the provider writes it, with or without the slash at the end. When it changes, no link works any more. Whoever has a password or a passkey signs in with it and links the account again. An account that the provider made has neither at first: send its owner a password link, or they do not get in, or get a second, empty account.',
  'admin.sso.issuerInvalid':
    'Enter an address that begins with https://, without a query. Only localhost can do without encryption.',
  'admin.sso.clientId': 'Client ID',
  'admin.sso.clientIdHint': 'The provider gives it to this server.',
  'admin.sso.clientIdInvalid': 'Enter the client ID, without spaces, at most 256 characters.',
  'admin.sso.secret': 'Client secret',
  'admin.sso.secretInvalid':
    'The server cannot take this secret. Choose again where it comes from.',
  'admin.sso.keep': 'Keep the stored secret',
  'admin.sso.new': 'Enter a secret',
  'admin.sso.noSecret': 'No secret',
  'admin.sso.noSecretHint': 'For a public client at the provider.',
  'admin.sso.noSecretStored':
    'For a public client at the provider. The stored secret is deleted when you save.',
  'admin.sso.value': 'New secret',
  'admin.sso.valueHint': 'This secret is sent to {issuer}. Check first that this is your provider.',
  'admin.sso.valueInvalid': 'Enter the secret, at most 1024 bytes and without line breaks.',
  'admin.sso.refHint': 'The secret stays in the configuration of the deployment.',
  'admin.sso.refNameHint': 'It begins with {prefix}. Only the name is stored, not the secret.',
  'admin.sso.storedText': 'The stored secret',
  'admin.sso.valueText': 'A new secret',
  'admin.sso.noKey':
    'This server has no key to encrypt a secret with, so nothing was stored. Use a variable of the server, or have the operator set up a key.',
  'admin.sso.reentry':
    'The stored secret belongs to the issuer it was entered for and is not sent to another one. Enter it again, or use a variable.',
  'admin.sso.unusable':
    'The stored secret cannot be used, so nobody can sign in through the provider. {reason}',
  'admin.sso.scopes': 'Scopes',
  'admin.sso.scopesHint':
    'What this server asks the provider for, separated by spaces: “profile” for the login name, “email” for the address. “openid” is always asked for.',
  'admin.sso.scopesInvalid':
    'At most 16 different scopes, without quotation marks and backslashes, and without “openid”.',
  'admin.sso.provisioning': 'Who can sign in',
  'admin.sso.provisioningInvalid': 'Choose one of the two.',
  'admin.sso.linkedOnly': 'Only accounts that are linked',
  'admin.sso.linkedOnlyHint': 'People link their account on their account page first.',
  'admin.sso.create': 'Everybody the provider lets in',
  'admin.sso.createHint':
    'Whoever has no account here gets one at the first sign-in, whatever the setting for the registration says.',
  'admin.sso.rolesAbout':
    'The groups of the provider can set the roles here. Then every sign-in through the provider sets the role again, and what you changed by hand is lost. Leave the next fields empty to give the roles here.',
  'admin.sso.claim': 'Claim with the groups',
  'admin.sso.claimHint':
    'Often “groups”. Only take a claim that people cannot change themselves at the provider: it gives the roles here.',
  'admin.sso.claimInvalid':
    'Enter the name of the claim that lists the groups, without spaces, or remove the groups below.',
  'admin.sso.admins': 'Groups of the admins',
  'admin.sso.moderators': 'Groups of the moderators',
  'admin.sso.users': 'Groups of the users',
  'admin.sso.groupsHint': 'One per line, exactly as the provider names them.',
  'admin.sso.usersHint': 'Usually empty: whoever is in no group of these fields is a user.',
  'admin.sso.noAdmins':
    'No group gives the role of an admin. Then every admin who signs in through the provider loses this role; only the last usable admin keeps it.',
  'admin.sso.rolesMissing':
    'Enter at least one group for a role, at most 100 in all, or leave the claim empty.',
  'admin.sso.rolesInvalid':
    'The server does not take these groups, counted from the top through all three fields: {places}. They are too long, have characters that cannot be seen, or are there twice.',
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
    'It cannot be decrypted: its key or the settings it belongs to were changed, perhaps by a stranger. First check where it would be sent: host, port and encryption of the mail server, the issuer of the sign-in provider. Enter it again only when they are right.',
  'admin.secrets.unusable': 'The server does not say why in a way this page knows.',
  'admin.secrets.keys': 'Keys',
  'admin.secrets.key': 'Key',
  'admin.secrets.use': 'State',
  'admin.secrets.count': 'Secrets',
  'admin.secrets.active': 'Active',
  'admin.secrets.old': 'Only for reading',
  'admin.secrets.missing': 'Not in the key file',
  'admin.secrets.unavailable': 'Not usable',
  'admin.secrets.oidc': 'Client secret of the sign-in provider',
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
  'admin.invite.title': 'Invitations',
  'admin.invite.about': 'Links with which people create an account on this server.',
  'admin.invite.pending': 'Pending invitations',
  'admin.invite.none': 'No invitation is pending.',
  'admin.invite.number': 'Number',
  'admin.invite.whom': 'For',
  'admin.invite.everybody': 'Everybody who has the link',
  'admin.invite.withdraw': 'Withdraw',
  'admin.invite.withdrawOne': 'Withdraw invitation {id}',
  'admin.invite.ask': 'Withdraw invitation {id}?',
  'admin.invite.askWhat': 'Its link stops working. It is for: {whom}.',
  'admin.invite.withdrawn': 'The invitation is withdrawn.',
  'admin.invite.new': 'New invitation',
  'admin.invite.newWhat':
    'Whoever has the link can create one account with the role user. Where only single sign-on is allowed, invitations do not work.',
  'admin.invite.create': 'Create the invitation',
  'admin.invite.email': 'Only for this e-mail address',
  'admin.invite.emailHint': 'Can stay empty. Nothing is sent: you hand the link over yourself.',
  'admin.invite.emailInvalid': 'Enter an e-mail address, or leave the field empty.',
  'admin.invite.hours': 'Valid for hours',
  'admin.invite.hoursHint': '1 to {max}. 168 hours are a week.',
  'admin.invite.hoursInvalid': 'Enter a whole number from 1 to {max}.',
  'admin.invite.limit': 'Too many invitations are pending. Withdraw some first.',
  'admin.invite.lostNew':
    'The answer of the server did not arrive, and there is a new invitation in the list. If it is yours, nobody has its link: withdraw it and create another one.',
  'admin.invite.ready': 'The invitation is ready',
  'admin.invite.readyWhat':
    'The link works once, until {date}. Give it only to the person it is for.',
  'admin.resetLink.title': 'Reset link',
  'admin.resetLink.about':
    'A link with which somebody who has forgotten the password sets a new one.',
  'admin.resetLink.new': 'New reset link',
  'admin.resetLink.what':
    'The link works once, for an hour. An older one of the account stops working. When it is used, the account is signed out everywhere and its API tokens are revoked.',
  'admin.resetLink.login': 'Login name of the account',
  'admin.resetLink.hint': 'Not for admins, former admins and service accounts.',
  'admin.resetLink.create': 'Create the link',
  'admin.resetLink.invalid':
    'Enter a login name: 3 to 32 small letters, digits, dots, hyphens and underscores, with a letter or digit at both ends.',
  'admin.resetLink.unknown': 'No account has this login name.',
  'admin.resetLink.host':
    'The server makes no link for this account here. For somebody who is or was an admin, only the operator can, on the machine of the server: stuffcloud-app reset-link. A service account has no password.',
  'admin.resetLink.lost':
    'The server did not answer. If it made a link, nobody has it. Create one again: the older one stops working then.',
  'admin.resetLink.ready': 'The link for {login} is ready',
  'admin.resetLink.readyWhat':
    'It works once, until {date}. Whoever has it can take over the account: give it only to that person.',
  'admin.service.title': 'Service accounts',
  'admin.service.about': 'Accounts for programs. They have no password and work with API tokens.',
  'admin.service.list': 'Service accounts',
  'admin.service.none': 'There is no service account.',
  'admin.service.login': 'Login name',
  'admin.service.role': 'Role',
  'admin.service.tokens': 'Tokens',
  'admin.service.tokensOf': 'Tokens of {login}',
  'admin.service.changeRole': 'Change role',
  'admin.service.roleOf': 'Change role of {login}',
  'admin.service.delete': 'Delete',
  'admin.service.deleteOne': 'Delete {login}',
  'admin.service.new': 'New service account',
  'admin.service.create': 'Create the account',
  'admin.service.loginHint': '3 to 32 small letters, digits, dots, hyphens and underscores.',
  'admin.service.roleHint': 'Its tokens can never do more than this role.',
  'admin.service.invalid':
    'Not possible: 3 to 32 small letters, digits, dots, hyphens and underscores, with a letter or digit at both ends.',
  'admin.service.taken': 'There is a service account with this name already.',
  'admin.service.person': 'The account of a person has this name.',
  'admin.service.created': 'The account {login} is there. It still needs a token.',
  'admin.service.changed': 'The role of {login} is changed.',
  'admin.service.deleted': 'The account {login} is deleted.',
  'admin.service.roleWhat':
    'With a lower role, what its tokens can do shrinks at once. Tokens that they made and that go beyond the new role are revoked.',
  'admin.service.ask': 'Delete {login}?',
  'admin.service.askWhat':
    'All its tokens stop working at once, and so does every program that uses one. This cannot be undone.',
  'admin.service.woken': 'These tokens work again',
  'admin.service.back': 'Back to the service accounts',
  'admin.tools.title': 'Tools',
  'admin.tools.about': 'Which tools this server offers.',
  'admin.tools.hint':
    'A tool that is off is missing from the list and from the search, and its address is unknown. Visitors see a change when they load the page again; whoever has the tool open can finish. This hides a tool and does not lock it: everything a tool does happens in the browser.',
  'admin.tools.off': 'Switched off',
  'admin.tools.unknown':
    'The server does not know all of these tools. Load the page again, then switch them off once more.',
  'admin.tools.reset': 'Then every tool is on again.',
  'admin.people.title': 'People',
  'admin.people.about': 'The accounts of people: their role, and whether they can be used.',
  'admin.people.list': 'Accounts',
  'admin.people.page': 'Accounts, page {page}',
  'admin.people.find': 'Find accounts',
  'admin.people.text': 'Text',
  'admin.people.search': 'Login name or e-mail address contains',
  'admin.people.searchLong': 'This is too long to search for.',
  'admin.people.anyRole': 'Every role',
  'admin.people.anyState': 'Every state',
  'admin.people.state': 'State',
  'admin.people.show': 'Show',
  'admin.people.found': {
    one: '{count} account on this page.',
    other: '{count} accounts on this page.',
  },
  'admin.people.none': 'No account matches.',
  'admin.people.previous': 'Previous page',
  'admin.people.next': 'Next page',
  'admin.people.email': 'E-mail address',
  'admin.people.noEmail': 'None',
  'admin.people.factor': 'Second factor',
  'admin.people.yes': 'Yes',
  'admin.people.no': 'No',
  'admin.people.factorUntil': 'Missing, time until {date}',
  'admin.people.factorOver': 'Missing, its time is over',
  'admin.people.factorLocked': 'Missing, account locked',
  'admin.people.release': 'Give more time',
  'admin.people.releaseOne': 'Give more time to {login} for the second factor',
  'admin.people.askRelease': 'Give {login} the whole time again?',
  'admin.people.releaseWhat':
    'The account can then set up a second factor again, and is no longer locked for it. Sessions it had from before it was locked end. Until it has a factor, the password alone is enough to set one up. If somebody else may know the password, make a link for a new one first and wait until the new password is set: the old one works until then. For admins and former admins the operator makes that link on the server, with “stuffcloud-app reset-link”.',
  'admin.people.releaseDone': '{login} has the whole time again to set up a second factor.',
  'admin.people.releaseLost':
    'The server did not answer, so it is not certain whether {login} has more time. Do it again to be sure: it harms nothing.',
  'admin.people.signIn': 'Sign-in',
  'admin.people.everyWay': 'Every way',
  'admin.people.providerUntil': 'Provider only, access until {date}',
  'admin.people.providerAgain': 'Provider only, new sign-in there needed',
  'admin.people.restrict': 'Provider only',
  'admin.people.restrictOne': 'Let {login} sign in through the provider only',
  'admin.people.lift': 'Allow other ways',
  'admin.people.liftOne': 'Allow other ways to sign in for {login}',
  'admin.people.askRestrict': 'Let {login} sign in through the provider only?',
  'admin.people.askLift': 'Let {login} sign in in other ways again?',
  'admin.people.restrictWhat':
    'What the account can sign in with here is removed for good and cannot be set up again. Lifting the restriction gives none of it back. If the provider is gone one day, only an admin can help this person.',
  'admin.people.liftWhat':
    'Then the account can have a password, passkeys and an authenticator app again. Nothing that was removed comes back; until then the provider stays the only way in.',
  'admin.people.removes': 'This is removed: {what}.',
  'admin.people.removesNothing': 'The account has no other way to sign in, so nothing is removed.',
  'admin.people.itsPassword': 'the password',
  'admin.people.itsApp': 'the authenticator app',
  'admin.people.itsCodes': { one: '{count} recovery code', other: '{count} recovery codes' },
  'admin.people.itsPasskeys': { one: '{count} passkey', other: '{count} passkeys' },
  'admin.people.itsLink': 'the open password link',
  'admin.people.waiting': {
    one: '{count} API token waits until the person signs in at the provider.',
    other: '{count} API tokens wait until the person signs in at the provider.',
  },
  'admin.people.continuing': {
    one: '{count} API token goes on, and no longer needs a new sign-in at the provider. Revoke it if this person has left.',
    other:
      '{count} API tokens go on, and no longer need a new sign-in at the provider. Revoke them if this person has left.',
  },
  'admin.people.factorToProvider':
    'This server no longer asks a second factor of this account. Ask for it at the provider.',
  'admin.people.liftLink':
    'If {login} cannot sign in at the provider, create a reset link for a password afterwards.',
  'admin.people.liftHost':
    'If {login} cannot sign in at the provider, only the operator can help, on the machine of the server: stuffcloud-app reset-link {login}.',
  'admin.people.liftTokens':
    'API tokens that wait for a sign-in at the provider are revoked, with what they made: otherwise they would work again without one.',
  'admin.people.restrictDone': '{login} can sign in through the provider only.',
  'admin.people.liftDone': '{login} can set up other ways to sign in again.',
  'admin.people.notLinked':
    'Not possible: {login} is not linked with the sign-in provider of this server, so nobody could sign in to the account any more. The person links it on the own account page.',
  'admin.people.keepsAdmin':
    'Not possible: no other active admin has a password. Without one nobody could manage this server when the provider is down.',
  'admin.people.signInOwn':
    'Nobody can change how they sign in to their own account here. Another admin can.',
  'admin.people.active': 'Active',
  'admin.people.disabled': 'Disabled',
  'admin.people.formerRole': '{role}, was an admin',
  'admin.people.self': 'Your account. Another admin can change it.',
  'admin.people.disable': 'Disable',
  'admin.people.disableOne': 'Disable {login}',
  'admin.people.enable': 'Enable',
  'admin.people.enableOne': 'Enable {login}',
  'admin.people.newRole': 'New role',
  'admin.people.sameRole': 'This is the role the account has.',
  'admin.people.continue': 'Continue',
  'admin.people.askRole': 'Give {login} the role {role}?',
  'admin.people.askDisable': 'Disable {login}?',
  'admin.people.askEnable': 'Enable {login}?',
  'admin.people.roleWhat': 'A new role signs the account out everywhere.',
  'admin.people.adminWhat':
    'An admin can do everything here: read and change every setting, and change the role of everybody else. The account is signed out everywhere.',
  'admin.people.disableWhat':
    'Then nobody can sign in with this account. The account and what belongs to it stay, and an admin can enable it again. What ends now does not come back with that.',
  'admin.people.enableWhat':
    'Then the account can be used again, with the same password, authenticator app and passkeys as before. Sessions, API tokens, links and invitations that ended do not come back.',
  'admin.hosting.accounts': { one: '{count} account', other: '{count} accounts' },
  'admin.hosting.lost': {
    one: '{count} published site of {accounts} may no longer be hosted where it is. It stays online for the rest of its 7 days, and nothing is deleted. It comes back when its owner may host there again.',
    other:
      '{count} published sites of {accounts} may no longer be hosted where they are. They stay online for the rest of their 7 days, and nothing is deleted. They come back when their owners may host there again.',
  },
  'admin.hosting.until': 'Offline from: {first}.',
  'admin.hosting.between': 'Offline from: {first} the first, {last} the last.',
  'admin.hosting.returned': {
    one: '{count} published site of {accounts} may be hosted again. It stays online or comes back.',
    other:
      '{count} published sites of {accounts} may be hosted again. They stay online or come back.',
  },
  'admin.people.sitesOffline': {
    one: '{count} site of this account goes offline. It comes back when the account is enabled again.',
    other:
      '{count} sites of this account go offline. They come back when the account is enabled again.',
  },
  'admin.people.sitesOnline': {
    one: '{count} site of this account comes back online.',
    other: '{count} sites of this account come back online.',
  },
  'admin.people.sessions': { one: '{count} session', other: '{count} sessions' },
  'admin.people.tokens': { one: '{count} API token', other: '{count} API tokens' },
  'admin.people.invitations': {
    one: '{count} pending invitation',
    other: '{count} pending invitations',
  },
  'admin.people.resetLinks': { one: '{count} password link', other: '{count} password links' },
  'admin.people.ends': 'This ends: {what}.',
  'admin.people.endsNothing': 'No session, API token, invitation or password link ends with it.',
  'admin.people.ended': 'Ended: {what}.',
  'admin.people.tokensWhat':
    'API tokens that were made with one of its tokens count too, also those of other accounts.',
  'admin.people.hostOnly':
    'From then on, a link for a new password comes only from the operator, on the machine of the server: stuffcloud-app reset-link {login}. Neither this page nor a mail makes one, until the operator allows it again: stuffcloud-app user allow-reset-links {login}.',
  'admin.people.services':
    'These service accounts and their tokens stay, even if this person made them: {logins}. If somebody else may have got into the account, check them.',
  'admin.people.toServices': 'To the service accounts',
  'admin.people.roleDone': '{login} has the role {role} now.',
  'admin.people.signOut': 'Sign out',
  'admin.people.signOutOne': 'Sign out {login} everywhere',
  'admin.people.askSignOut': 'Sign out {login} everywhere?',
  'admin.people.signOutWhat':
    'Every session of this account ends at once. The account stays as it is, and the person can sign in again.',
  'admin.people.signOutTokens': 'Also revoke all API tokens of the account',
  'admin.people.signOutTokensHint': 'What these tokens made goes too, also tokens of others.',
  'admin.people.signOutLinks': 'Also end the edit links of the texts of the account',
  'admin.people.signOutLinksHint': 'Whoever has such a link cannot change the text any more.',
  'admin.people.signOutDone': {
    one: '{login} is signed out: {count} session has ended.',
    other: '{login} is signed out: {count} sessions have ended.',
  },
  'admin.people.signOutTokensDone': {
    one: '{count} API token is revoked.',
    other: '{count} API tokens are revoked.',
  },
  'admin.people.signOutLinksDone': {
    one: '{count} edit link has ended.',
    other: '{count} edit links have ended.',
  },
  'admin.people.signOutLost':
    'The server did not answer, so it is not certain whether {login} is signed out. Do it again to be sure: it harms nothing.',
  'admin.people.delete': 'Delete',
  'admin.people.deleteOne': 'Delete {login}',
  'admin.people.deleteWhat':
    'This cannot be undone. If nobody is to use the account for now, disable it instead: that can be undone.',
  'admin.people.deleteMail':
    'If this server sends mail, a last e-mail to {email} tells the person about it.',
  'admin.people.deleteDone': 'The account {login} is deleted.',
  'admin.people.deleteOwn': 'You delete your own account on the page “Your data” of your account.',
  'admin.people.disableDone': '{login} is disabled.',
  'admin.people.enableDone': '{login} is enabled.',
  'admin.people.lastAdmin':
    'Not possible: {login} is the last admin who can sign in with a password, and without one nobody could manage this server. Make somebody else an admin first.',
  'admin.people.filesRemain':
    '{login} was not deleted: files of its sites are still on this server, and while hosting is switched off nobody would delete them. The operator has to switch hosting on again first.',
  'admin.people.ownAccount':
    'Nobody can change the role or the state of their own account here. Another admin can, or the operator on the machine of the server: stuffcloud-app user put.',
  'admin.role.user': 'User',
  'admin.role.moderator': 'Moderator',
  'admin.role.admin': 'Admin',
  'admin.token.title': 'API tokens',
  'admin.token.about':
    'The tokens of all accounts, of people and of programs. Their secrets are never shown.',
  'admin.audit.title': 'Audit log',
  'admin.audit.about': 'Who changed what, and when: accounts, logins, settings and API tokens.',
  'admin.actor.account': 'Account {id}',
  'admin.actor.session': '{who}, in the browser',
  'admin.actor.provider': '{who}, by a login through the provider',
  'admin.actor.token': '{who}, with API token {token}',
  'admin.actor.editLink': 'Somebody with the edit link of site {site}',
  'admin.actor.siteKey': 'Somebody with the key of site {site}',
  'admin.actor.anonymous': 'Somebody without an account',
  'admin.actor.bootstrap': 'The first set-up of the server',
  'admin.managed.hint':
    'This setting is managed as code. You can change it here, but the next time the configuration is applied, it may overwrite your change.',
  'admin.managed.reset':
    'It also loses the mark "managed as code", until the configuration is applied again.',
  'admin.managed.set': 'It is managed as code from now on.',
  'admin.managed.cleared': 'It is no longer managed as code.',
  'admin.invite.madeBy': 'Made by',
  'admin.invite.operator': 'The operator, on the machine of the server',
  'admin.service.askRole': 'Give {login} the role {role}?',
  'admin.service.ownTokens':
    'Its own tokens stay, but can do no more than the new role allows. The server does not say which of them that touches.',
  'admin.people.willGo': 'These API tokens are revoked',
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
  'admin.filter': '{name}: {value}',
  'admin.filters': 'Gefiltert nach {filters}',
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
  'admin.lostLogins': {
    one: '{count} Konto ist mit dem bisherigen Aussteller verknüpft und verliert die Anmeldung über den Anbieter.',
    other:
      '{count} Konten sind mit dem bisherigen Aussteller verknüpft und verlieren die Anmeldung über den Anbieter.',
  },
  'admin.lostAlone': {
    one: '{count} davon hat weder Passwort noch Passkey und braucht einen Passwort-Link.',
    other: '{count} davon haben weder Passwort noch Passkey und brauchen einen Passwort-Link.',
  },
  'admin.previewTable': 'Was sich ändern würde',
  'admin.now': 'Jetzt',
  'admin.then': 'Nach dem Speichern',
  'admin.saved': 'Gespeichert.',
  'admin.unchanged': 'Es war schon so eingestellt, deshalb wurde nichts geändert.',
  'admin.notSaved': 'Die Änderung kam nicht beim Server an. Versuche es noch einmal.',
  'admin.nothingSaved': 'Es wurde nichts gespeichert.',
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
  'admin.factor.title': 'Zweiter Faktor für alle',
  'admin.factor.about': 'Wer eine Authenticator-App oder einen Passkey haben muss.',
  'admin.factor.who': 'Wer einen zweiten Faktor braucht',
  'admin.factor.nobody': 'Niemand',
  'admin.factor.nobodyHint': 'Die Vorgabe. Alle können ihn auf ihrer Kontoseite selbst einrichten.',
  'admin.factor.admins': 'Admins',
  'admin.factor.adminsHint': 'Alle mit der Rolle Admin, nicht die Moderatoren.',
  'admin.factor.everybody': 'Alle',
  'admin.factor.everybodyHint':
    'Alle Personen mit einem Konto. Dienstkonten haben keinen; ihre API-Tokens gelten weiter, also sieh sie durch.',
  'admin.factor.what':
    'Wer einen braucht und keinen hat, kann ab der nächsten Anfrage nur noch einen einrichten, sich abmelden oder das Konto löschen. Die eigenen API-Tokens tun bis dahin nichts. Seiten bleiben online.',
  'admin.factor.days': 'Tage zum Einrichten',
  'admin.factor.daysHint':
    'Eine ganze Zahl von 1 bis {max}. Wer danach noch keinen hat, ist gesperrt, bis ein Admin das Konto in der Liste der Konten freigibt. Eine längere Zeit gilt für alle, die noch welche übrig haben; eine kürzere nur für die, deren Zeit später beginnt. Die Zeit läuft nur, solange der Server läuft.',
  'admin.factor.daysInvalid': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'admin.factor.daysText': { one: '{count} Tag', other: '{count} Tage' },
  'admin.factor.provider':
    'Konten ohne Passwort hier melden sich über den Anmeldeanbieter an. Verlange den zweiten Faktor dort: Dieser Server prüft nicht, wie der Anbieter jemanden hereingelassen hat.',
  'admin.factor.own':
    'Du brauchst selbst einen zweiten Faktor, bevor du ihn von anderen verlangen kannst.',
  'admin.factor.toOwn': 'Dein zweiter Faktor',
  'admin.factor.ownMissing':
    'Es wurde nichts gespeichert: Dein eigenes Konto hat keinen zweiten Faktor, du würdest dich also aussperren. Richte zuerst einen ein.',
  'admin.factor.ask': 'Einen zweiten Faktor verlangen?',
  'admin.factor.askWhat':
    'Das gilt sofort, auch für alle, die gerade angemeldet sind. Sag ihnen vorher Bescheid.',
  'admin.factor.reset':
    'Dann braucht niemand mehr einen zweiten Faktor. Die eingerichteten bleiben an.',
  'admin.factor.toSetUp': {
    one: '{count} Konto muss erst einen einrichten.',
    other: '{count} Konten müssen erst einen einrichten.',
  },
  'admin.factor.locked': {
    one: '{count} davon ist sofort gesperrt, weil seine Zeit schon aufgebraucht war. Du kannst es in der Liste der Konten freigeben.',
    other:
      '{count} davon sind sofort gesperrt, weil ihre Zeit schon aufgebraucht war. Du kannst sie in der Liste der Konten freigeben.',
  },
  'admin.factor.toProvider': {
    one: '{count} Konto ohne Passwort bleibt dem Anmeldeanbieter überlassen.',
    other: '{count} Konten ohne Passwort bleiben dem Anmeldeanbieter überlassen.',
  },
  'admin.provider.title': 'Anmeldung nur über den Anbieter',
  'admin.provider.about':
    'Wie lange Konten, die sich nur dort anmelden können, danach benutzbar sind.',
  'admin.provider.what':
    'Ein Admin kann ein Konto auf den Anmeldeanbieter beschränken: Dann hat es hier kein Passwort, keinen Passkey und keine Authenticator-App, und wer dort gesperrt ist, ist es nach einiger Zeit auch hier. Welche Konten das sind, legst du in der Liste der Konten fest.',
  'admin.provider.toPeople': 'Zu den Konten',
  'admin.provider.service':
    'Dienstkonten betrifft das nicht: Niemand meldet sich dort an. Wer geht, kennt vielleicht ihre API-Tokens, also sieh sie durch. Wer noch heute draußen sein muss, wird in der Liste der Konten gesperrt.',
  'admin.provider.days': 'Tage nach einer Anmeldung beim Anbieter',
  'admin.provider.daysHint':
    'Eine ganze Zahl von 1 bis {max}. Danach enden die Sitzungen eines solchen Kontos, und seine API-Tokens warten, bis sich die Person wieder beim Anbieter anmeldet. Das gilt sofort für jedes solche Konto; mit mehr Tagen können Tokens, die gerade warten, wieder funktionieren.',
  'admin.provider.fresh': 'Neue Konten des Anbieters von Anfang an beschränken',
  'admin.provider.freshHint':
    'Konten, die bei der ersten Anmeldung über den Anbieter entstehen. Bestehende Konten ändert das nicht.',
  'admin.provider.reset':
    'Dann sind beschränkte Konten 7 Tage nach einer Anmeldung beim Anbieter benutzbar, und neue Konten sind nicht beschränkt. Beschränkte Konten bleiben es.',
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
  'admin.zones.title': 'Zonen',
  'admin.zones.about':
    'Die Domains, auf denen Seiten liegen: wer dort etwas veröffentlichen darf, und wer es sehen kann.',
  'admin.quotas.title': 'Grenzen für Seiten',
  'admin.quotas.about': 'Wie viele Seiten ein Konto haben kann, und wie groß sie sein können.',
  'admin.quotas.sites': 'Seiten je Konto',
  'admin.quotas.sitesText': { one: '{count} Seite', other: '{count} Seiten' },
  'admin.quotas.hint':
    'Von 1 bis {max}. Die aufgehobenen Namen gelöschter Seiten zählen mit. Es gilt für jedes Konto ohne eigene Grenze, auch für Admins. Liegt ein Konto über der Zahl, wird nichts gelöscht.',
  'admin.quotas.storage': 'Speicher je Konto in Megabyte',
  'admin.quotas.storageHint':
    'Von 1 bis {max}. Alle Seiten eines Kontos zusammen, mit den neuen Versionen, die noch nicht veröffentlicht sind. Jede Datei und jeder Ordner zählt 4.096 Byte zusätzlich zum Inhalt.',
  'admin.quotas.siteSize': 'Größe einer Seite in Megabyte',
  'admin.quotas.siteSizeHint':
    'Von 1 bis {max}. Ein Megabyte sind eine Million Byte. Veröffentlichte Seiten bleiben, was immer hier steht.',
  'admin.quotas.megabytes': { one: '{count} MB', other: '{count} MB' },
  'admin.quotas.files': 'Dateien je Seite',
  'admin.quotas.filesHint': 'Von 1 bis {max}.',
  'admin.quotas.filesText': { one: '{count} Datei', other: '{count} Dateien' },
  'admin.quotas.folders': 'Ordner je Seite',
  'admin.quotas.foldersHint': 'Von 1 bis {max}. Auch viele Ordner füllen eine Platte.',
  'admin.quotas.foldersText': { one: '{count} Ordner', other: '{count} Ordner' },
  'admin.quotas.invalid': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'admin.quotas.reset':
    'Dann kann ein Konto ohne eigene Grenze 100 Seiten und 5.000 MB haben, und eine Seite 200 MB, 5.000 Dateien und 5.000 Ordner.',
  'admin.lifetimes.title': 'Wie lange Seiten bleiben',
  'admin.lifetimes.about': 'Wann Seiten enden, und wie lange sie danach aufgehoben werden.',
  'admin.lifetimes.first': 'Vorgeschlagene Zeit',
  'admin.lifetimes.firstHint':
    'Sie gilt, wenn beim Veröffentlichen niemand eine Zeit wählt. Die anderen Zeiten lassen sich immer auch wählen.',
  'admin.lifetimes.hour': '1 Stunde',
  'admin.lifetimes.day': '1 Tag',
  'admin.lifetimes.week': '7 Tage',
  'admin.lifetimes.month': '30 Tage',
  'admin.lifetimes.permanent': 'Ohne Ende',
  'admin.lifetimes.latest': 'Spätestes Ende in Tagen',
  'admin.lifetimes.latestHint':
    'Von {min} bis {max}. Wie weit weg ein Datum sein kann, das jemand als Ende wählt. Seiten, die schon ein Ende haben, ändert das nicht, und Seiten ohne Ende bleiben möglich.',
  'admin.lifetimes.grace': 'Tage, bis eine abgelaufene Seite gelöscht wird',
  'admin.lifetimes.graceHint':
    'Von {min} bis {max}. Bis dahin ist die Seite offline, und wem sie gehört, kann sie zurückholen. Eine neue Zahl gilt auch für Seiten, die schon abgelaufen sind.',
  'admin.lifetimes.days': { one: '{count} Tag', other: '{count} Tage' },
  'admin.lifetimes.invalid': 'Gib eine ganze Zahl von {min} bis {max} ein.',
  'admin.lifetimes.reset':
    'Dann werden 30 Tage vorgeschlagen, das späteste Ende liegt 365 Tage entfernt, und eine abgelaufene Seite wird nach 7 Tagen gelöscht.',
  'admin.texts.title': 'Texte',
  'admin.texts.about':
    'Wie groß ein Text sein kann, den jemand teilt, und ob er Bilder zeigen kann.',
  'admin.texts.files': 'Dateien pro Text',
  'admin.texts.filesHint':
    'Von 1 bis {max}. Die Größen gelten für neue Texte und neue Fassungen. Was schon da ist, bleibt.',
  'admin.texts.fileSize': 'Größe einer Datei in Kilobyte',
  'admin.texts.fileSizeHint': 'Von 1 bis {max}.',
  'admin.texts.textSize': 'Größe aller Dateien eines Textes in Kilobyte',
  'admin.texts.textSizeHint':
    'Von 1 bis {max}. Ist sie kleiner, gilt sie auch für eine einzelne Datei. Über 2.000 KB braucht der Server mehr Arbeitsspeicher: bis zu 40 MB für jede weiteren 1.000 KB.',
  'admin.texts.kilobytes': '{count} KB',
  'admin.texts.pictures': 'Bilder von anderen Servern',
  'admin.texts.picturesHint':
    'Wer einen Text teilt, kann dann seine Bilder zeigen. Bei jedem Text ist das zuerst aus. Ein Bild kommt von dem Server, auf dem es liegt, und dieser erfährt die Netzwerkadresse von allen, die den Text lesen. Ohne das hat ein Text einen Link zu jedem Bild, auch einer, der sie jetzt zeigt.',
  'admin.texts.allowed': 'Erlaubt',
  'admin.texts.forbidden': 'Nicht erlaubt',
  'admin.texts.invalid': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'admin.texts.reset':
    'Dann kann ein Text 50 Dateien mit je 1.000 KB und zusammen 2.000 KB haben, und er kann Bilder von anderen Servern zeigen.',
  'admin.archives.title': 'Archive',
  'admin.archives.about':
    'Was der Server für ZIP-Archive aufwenden darf, die jemand als Seite hochlädt. Was eine Seite haben kann, steht bei den Grenzen pro Konto.',
  'admin.archives.ratio': 'Größter Inhalt, als Vielfaches der Größe des Archivs',
  'admin.archives.ratioHint':
    'Von {min} bis {max}. Zählt nach den ersten 16 MB. Gewöhnliche Seiten bleiben unter 20. Mit einer höheren Zahl kann jemand den Speicher eines Kontos mit weniger Datenverkehr füllen.',
  'admin.archives.atOnce': 'Archive gleichzeitig',
  'admin.archives.atOnceHint':
    'Von {min} bis {max}, für alle Konten zusammen, und nicht mehr, als der Server Prozessorkerne hat: Jedes kann einen davon fast eine Minute lang auslasten.',
  'admin.archives.ownAtOnce': 'Archive gleichzeitig pro Konto',
  'admin.archives.ownAtOnceHint':
    'Von {min} bis {max}, und nicht mehr als für alle Konten zusammen. Wer mehr hat, muss warten.',
  'admin.archives.times': '{count}-fach',
  'admin.archives.count': { one: '{count} Archiv', other: '{count} Archive' },
  'admin.archives.invalid': 'Gib eine ganze Zahl von {min} bis {max} ein.',
  'admin.archives.invalidOwn':
    'Gib eine ganze Zahl von {min} bis {max} ein, und nicht mehr als für alle Konten zusammen.',
  'admin.archives.reset':
    'Dann kann aus einem Archiv das 100-Fache seiner Größe kommen, und der Server entpackt 8 Archive gleichzeitig, für jedes Konto 1.',
  'admin.anonymous.title': 'Seiten ohne Konto',
  'admin.anonymous.about':
    'Wie viele Seiten Leute im lokalen Netz ohne Konto haben können, wie groß sie sind und wie lange sie bleiben.',
  'admin.anonymous.days': 'Längste Zeit in Tagen',
  'admin.anonymous.daysHint':
    'Von 1 bis {max}, gezählt ab dem ersten Veröffentlichen der Seite. Nie später als das späteste Ende anderer Seiten. Eine Seite, die schon ein Ende hat, behält es.',
  'admin.anonymous.sites': 'Seiten von allen zusammen',
  'admin.anonymous.sitesHint':
    'Von 1 bis {max}. Niemand weiß, wer welche gemacht hat, darum gilt die Zahl für alle Leute ohne Konto zusammen. Eine gelöschte zählt mit, solange ihr Name gehalten wird oder eine Meldung über sie offen ist. Jede Zone hat einen Schalter, der solche Seiten erlaubt oder nicht.',
  'admin.anonymous.storage': 'Speicher von allen zusammen in Megabyte',
  'admin.anonymous.storageHint':
    'Von 1 bis {max}. Jede Datei und jeder Ordner zählt 4.096 Byte zusätzlich zum Inhalt. Die Seiten von Konten zählen hier nicht mit.',
  'admin.anonymous.reset':
    'Dann kann es 100 Seiten ohne Konto mit zusammen 1.000 MB geben, jede mit 10 MB, 100 Dateien und 100 Ordnern, für höchstens 30 Tage.',
  'admin.blocklist.title': 'Grenzen der gesperrten Inhalte',
  'admin.blocklist.about':
    'Wie viele Einträge die Liste der gesperrten Inhalte haben kann. Die Liste selbst sehen und ändern Moderatoren unter Meldungen.',
  'admin.blocklist.hashes': 'Dateien',
  'admin.blocklist.hashesHint':
    'Von 1 bis {max}. Eine Seite, die gesperrt wird, bringt bis zu 200 ihrer Dateien mit.',
  'admin.blocklist.paths': 'Dateinamen',
  'admin.blocklist.pathsHint':
    'Von 1 bis {max}. Der Server vergleicht jede Datei, die veröffentlicht wird, mit jedem davon.',
  'admin.blocklist.texts': 'Texte',
  'admin.blocklist.textsHint':
    'Von 1 bis {max}. Der Server durchsucht jede Datei, die veröffentlicht wird, nach jedem davon. Mehr Texte machen das Veröffentlichen langsamer.',
  'admin.blocklist.reset':
    'Dann kann die Liste 10.000 Dateien, 100 Dateinamen und 50 Texte haben. Ein Eintrag, der da ist, bleibt, auch wenn es mehr sind.',
  'admin.blocklist.pathsText': { one: '{count} Dateiname', other: '{count} Dateinamen' },
  'admin.blocklist.textsText': { one: '{count} Text', other: '{count} Texte' },
  'admin.limits.open': 'Grenzen',
  'admin.limits.of': 'Grenzen von {login}',
  'admin.limits.now': {
    one: 'Das Konto belegt {used} von {count} Seite. Die aufgehobenen Namen gelöschter Seiten zählen mit.',
    other:
      'Das Konto belegt {used} von {count} Seiten. Die aufgehobenen Namen gelöschter Seiten zählen mit.',
  },
  'admin.limits.storageNow': 'Seine Seiten belegen {used} von {most}.',
  'admin.limits.about':
    'Ist ein Feld leer, gilt die Zahl unter „Grenzen für Seiten“. Mit 0 kann das Konto keine neuen Seiten anlegen oder keine Dateien mehr senden. Hat das Konto mehr, wird nichts gelöscht.',
  'admin.limits.sites': 'Anzahl der Seiten',
  'admin.limits.storage': 'Speicher in Megabyte',
  'admin.limits.hint': 'Von {min} bis {max}. Leer: wie bei jedem Konto.',
  'admin.limits.hintNow': 'Von {min} bis {max}. Leer: wie bei jedem Konto, derzeit {now}.',
  'admin.limits.invalid': 'Gib eine ganze Zahl von {min} bis {max} ein, oder nichts.',
  'admin.limits.save': 'Grenzen speichern',
  'admin.limits.done': 'Die Grenzen von {login} sind gespeichert.',
  'admin.usage.title': 'Speicher',
  'admin.usage.about':
    'Was die Seiten jedes Kontos belegen, und wie viel Platz auf der Festplatte ist.',
  'admin.usage.list': 'Konten nach Speicher',
  'admin.usage.page': 'Konten nach Speicher, Seite {page}',
  'admin.usage.order':
    'Die Konten von Personen und Programmen, die mit dem meisten Speicher zuerst.',
  'admin.usage.none': 'Es gibt keine Konten.',
  'admin.usage.storage': 'Speicher',
  'admin.usage.of': '{used} von {most}',
  'admin.usage.own': 'Eigene',
  'admin.usage.instance': 'Wie jedes Konto',
  'admin.usage.over': '{limits}, über einer Grenze',
  'admin.usage.noHosting': 'Diese Instanz hostet keine Seiten.',
  'admin.usage.diskUnknown': 'Der Server kann nicht sagen, wie viel Platz auf der Festplatte ist.',
  'admin.usage.free': '{free} sind auf der Festplatte mit den Seiten frei.',
  'admin.usage.reserve': 'Uploads lassen davon {reserve} frei.',
  'admin.usage.noReserve': 'Uploads können sie füllen, weil keine Reserve eingestellt ist.',
  'admin.usage.full':
    'Das ist zu wenig: Uploads werden abgelehnt, bis die Reserve von {reserve} wieder frei ist. Veröffentlichen und Löschen gehen weiter.',
  'admin.tokens.title': 'Grenzen für API-Tokens',
  'admin.tokens.about': 'Wie lange ein API-Token mit Admin-Rechten leben kann.',
  'admin.tokens.days': 'Längste Lebensdauer in Tagen',
  'admin.tokens.daysText': { one: '{count} Tag', other: '{count} Tage' },
  'admin.tokens.hint':
    '1 bis {max}. Es gilt für Tokens, die ab jetzt erstellt oder geändert werden; die anderen behalten ihr Datum.',
  'admin.tokens.invalid': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'admin.tokens.reset': 'Dann lebt ein Token mit Admin-Rechten höchstens 90 Tage.',
  'admin.legal.title': 'Impressum und Datenschutz',
  'admin.legal.about':
    'Wer diesen Server betreibt, wohin man Missbrauch meldet, und dein Teil der Datenschutzseite.',
  'admin.legal.advice':
    'Auf der Datenschutzseite beschreibt stuffcloud, was die Software tut. Das ist eine Vorlage und keine Rechtsberatung: Was dein Server sagen muss, hängt von dir und dem Recht ab, das für dich gilt.',
  'admin.legal.toImprint': 'Impressum öffnen',
  'admin.legal.toPrivacy': 'Datenschutzseite öffnen',
  'admin.legal.missing': 'Fehlt noch',
  'admin.legal.missingHint': 'Besucher sehen das nicht. Der Seite fehlt nur dieser Teil.',
  'admin.legal.imprint': 'Wer diesen Server betreibt',
  'admin.legal.imprintHint':
    'Name, Anschrift, Kontakt. Reiner Text, Zeilenumbrüche bleiben. Alle können ihn lesen. Höchstens {max} Zeichen.',
  'admin.legal.abuse': 'Adresse für Meldungen von Missbrauch',
  'admin.legal.abuseHint': 'Eine E-Mail-Adresse, die jemand liest. Alle können sie sehen.',
  'admin.legal.abuseInvalid': 'Gib eine E-Mail-Adresse ein oder lass das Feld leer.',
  'admin.legal.additionsEn': 'Ergänzungen zur Datenschutzseite, Englisch',
  'admin.legal.additionsDe': 'Ergänzungen zur Datenschutzseite, Deutsch',
  'admin.legal.additionsHint':
    'Was stuffcloud nicht wissen kann: das Protokoll deines Webservers, Sicherungen, dein Mail-Anbieter, Rechtsgrundlagen. Reiner Text, höchstens {max} Zeichen. Gibt es nur eine Sprache, sehen alle diese.',
  'admin.legal.textInvalid':
    'Nicht möglich: höchstens {max} Zeichen und keine Tabulatoren oder unsichtbaren Zeichen.',
  'admin.legal.notGiven': 'Nicht angegeben',
  'admin.legal.reset': 'Dann werden deine Texte gelöscht, und Besucher finden sie nicht mehr.',
  'admin.reports.title': 'Meldungen',
  'admin.reports.about': 'Was Besucher zu Seiten gemeldet haben, und die gesperrten Seiten.',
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
    'Das gespeicherte Passwort gehört zu Host, Port und Verschlüsselung, für die es eingegeben wurde, und wird nicht auf anderem Weg geschickt. Gib es noch einmal ein oder nimm eine Variable.',
  'admin.smtp.unusable':
    'Das gespeicherte Passwort ist nicht benutzbar, deshalb werden keine Mails verschickt. {reason}',
  'admin.smtp.from': 'Absenderadresse',
  'admin.smtp.fromHint': 'Zum Beispiel noreply@example.com.',
  'admin.smtp.fromInvalid': 'Gib eine E-Mail-Adresse ein.',
  'admin.smtp.fromName': 'Absendername',
  'admin.smtp.fromNameHint': 'Steht neben der Adresse. Kann leer bleiben.',
  'admin.smtp.fromNameInvalid':
    'Höchstens 64 Zeichen, ohne Anführungszeichen, spitze Klammern und umgekehrte Schrägstriche.',
  'admin.sso.title': 'Single Sign-on',
  'admin.sso.about':
    'Lass Leute sich über deinen eigenen Anmeldeanbieter anmelden (OpenID Connect).',
  'admin.sso.reset':
    'Dann kann sich niemand mehr über den Anbieter anmelden. Ein gespeichertes Geheimnis wird gelöscht. Die Verknüpfungen der Konten bleiben und gelten mit demselben Aussteller wieder. Ein Konto, das der Anbieter angelegt hat, hat kein Passwort: Wer auch keinen Passkey hat, braucht einen Passwort-Link von dir, um hereinzukommen.',
  'admin.sso.askIssuer': 'Anderen Aussteller speichern?',
  'admin.sso.askIssuerWhat':
    'Die Verknüpfungen mit dem bisherigen Aussteller melden dann niemanden mehr an. Sie bleiben und gelten mit diesem Aussteller wieder.',
  'admin.sso.callback': 'Trag diese Adresse beim Anbieter als Redirect-URI ein, genau so:',
  'admin.sso.emergency':
    'Die Anmeldung mit Passwort bleibt immer. Behalte ein Admin-Konto mit Passwort für den Fall, dass der Anbieter ausfällt.',
  'admin.sso.name': 'Text des Knopfs',
  'admin.sso.nameHint': 'Auf der Anmeldeseite, für alle lesbar. Höchstens 64 Zeichen.',
  'admin.sso.nameInvalid':
    'Gib 1 bis 64 Zeichen ein, ohne Anführungszeichen, spitze Klammern und Backslashes.',
  'admin.sso.issuer': 'Aussteller (Issuer)',
  'admin.sso.issuerHint':
    'Genau so, wie der Anbieter ihn schreibt, mit oder ohne Schrägstrich am Ende. Ändert er sich, gilt keine Verknüpfung mehr. Wer ein Passwort oder einen Passkey hat, meldet sich damit an und verknüpft das Konto neu. Ein Konto, das der Anbieter angelegt hat, hat anfangs beides nicht: Schick der Person einen Passwort-Link, sonst kommt sie nicht herein oder bekommt ein zweites, leeres Konto.',
  'admin.sso.issuerInvalid':
    'Gib eine Adresse ein, die mit https:// beginnt, ohne Abfrage. Nur localhost geht ohne Verschlüsselung.',
  'admin.sso.clientId': 'Client-ID',
  'admin.sso.clientIdHint': 'Der Anbieter gibt sie diesem Server.',
  'admin.sso.clientIdInvalid': 'Gib die Client-ID ein, ohne Leerzeichen, höchstens 256 Zeichen.',
  'admin.sso.secret': 'Client-Geheimnis',
  'admin.sso.secretInvalid':
    'Der Server kann dieses Geheimnis nicht annehmen. Wähle noch einmal, woher es kommt.',
  'admin.sso.keep': 'Das gespeicherte Geheimnis behalten',
  'admin.sso.new': 'Ein Geheimnis eingeben',
  'admin.sso.noSecret': 'Kein Geheimnis',
  'admin.sso.noSecretHint': 'Für einen öffentlichen Client beim Anbieter.',
  'admin.sso.noSecretStored':
    'Für einen öffentlichen Client beim Anbieter. Das gespeicherte Geheimnis wird beim Speichern gelöscht.',
  'admin.sso.value': 'Neues Geheimnis',
  'admin.sso.valueHint':
    'Dieses Geheimnis wird an {issuer} geschickt. Prüfe zuerst, ob das dein Anbieter ist.',
  'admin.sso.valueInvalid': 'Gib das Geheimnis ein, höchstens 1024 Bytes und ohne Zeilenumbrüche.',
  'admin.sso.refHint': 'Das Geheimnis bleibt in der Konfiguration der Installation.',
  'admin.sso.refNameHint':
    'Er beginnt mit {prefix}. Nur der Name wird gespeichert, nicht das Geheimnis.',
  'admin.sso.storedText': 'Das gespeicherte Geheimnis',
  'admin.sso.valueText': 'Ein neues Geheimnis',
  'admin.sso.noKey':
    'Dieser Server hat keinen Schlüssel, um ein Geheimnis zu verschlüsseln, deshalb wurde nichts gespeichert. Nimm eine Variable des Servers, oder lass einen Schlüssel einrichten.',
  'admin.sso.reentry':
    'Das gespeicherte Geheimnis gehört zu dem Aussteller, für den es eingegeben wurde, und wird keinem anderen geschickt. Gib es noch einmal ein, oder nimm eine Variable.',
  'admin.sso.unusable':
    'Das gespeicherte Geheimnis lässt sich nicht benutzen, deshalb kann sich niemand über den Anbieter anmelden. {reason}',
  'admin.sso.scopes': 'Scopes',
  'admin.sso.scopesHint':
    'Wonach dieser Server den Anbieter fragt, durch Leerzeichen getrennt: „profile“ für den Anmeldenamen, „email“ für die Adresse. Nach „openid“ fragt er immer.',
  'admin.sso.scopesInvalid':
    'Höchstens 16 verschiedene Scopes, ohne Anführungszeichen und Backslashes, und ohne „openid“.',
  'admin.sso.provisioning': 'Wer sich anmelden kann',
  'admin.sso.provisioningInvalid': 'Wähle eins von beiden.',
  'admin.sso.linkedOnly': 'Nur verknüpfte Konten',
  'admin.sso.linkedOnlyHint': 'Die Leute verknüpfen ihr Konto zuerst auf ihrer Kontoseite.',
  'admin.sso.create': 'Alle, die der Anbieter hereinlässt',
  'admin.sso.createHint':
    'Wer hier noch kein Konto hat, bekommt bei der ersten Anmeldung eines, egal wie die Registrierung eingestellt ist.',
  'admin.sso.rolesAbout':
    'Die Gruppen des Anbieters können hier die Rollen bestimmen. Dann setzt jede Anmeldung über den Anbieter die Rolle neu, und was du von Hand geändert hast, geht verloren. Lass die nächsten Felder leer, um die Rollen hier zu vergeben.',
  'admin.sso.claim': 'Claim mit den Gruppen',
  'admin.sso.claimHint':
    'Oft „groups“. Nimm nur einen Claim, den die Leute beim Anbieter nicht selbst ändern können: Er bestimmt die Rollen hier.',
  'admin.sso.claimInvalid':
    'Gib den Namen des Claims ein, der die Gruppen nennt, ohne Leerzeichen, oder entferne die Gruppen darunter.',
  'admin.sso.admins': 'Gruppen der Admins',
  'admin.sso.moderators': 'Gruppen der Moderatoren',
  'admin.sso.users': 'Gruppen der Benutzer',
  'admin.sso.groupsHint': 'Eine pro Zeile, genau so, wie der Anbieter sie nennt.',
  'admin.sso.usersHint': 'Meistens leer: Wer in keiner Gruppe dieser Felder ist, ist Benutzer.',
  'admin.sso.noAdmins':
    'Keine Gruppe gibt die Rolle Admin. Dann verliert jeder Admin, der sich über den Anbieter anmeldet, diese Rolle; nur der letzte benutzbare Admin behält sie.',
  'admin.sso.rolesMissing':
    'Gib mindestens eine Gruppe für eine Rolle ein, höchstens 100 insgesamt, oder lass den Claim leer.',
  'admin.sso.rolesInvalid':
    'Der Server nimmt diese Gruppen nicht an, von oben durch alle drei Felder gezählt: {places}. Sie sind zu lang, haben unsichtbare Zeichen oder stehen doppelt da.',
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
    'Es lässt sich nicht entschlüsseln: Sein Schlüssel oder die Einstellungen, zu denen es gehört, wurden geändert, vielleicht von Fremden. Prüfe zuerst, wohin es geschickt würde: Host, Port und Verschlüsselung des Mail-Servers, den Aussteller des Anmeldeanbieters. Gib es erst dann noch einmal ein, wenn sie stimmen.',
  'admin.secrets.unusable': 'Der Server nennt keinen Grund, den diese Seite kennt.',
  'admin.secrets.keys': 'Schlüssel',
  'admin.secrets.key': 'Schlüssel',
  'admin.secrets.use': 'Stand',
  'admin.secrets.count': 'Geheimnisse',
  'admin.secrets.active': 'Aktiv',
  'admin.secrets.old': 'Nur zum Lesen',
  'admin.secrets.missing': 'Nicht in der Schlüsseldatei',
  'admin.secrets.unavailable': 'Nicht benutzbar',
  'admin.secrets.oidc': 'Client-Geheimnis des Anmeldeanbieters',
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
  'admin.invite.title': 'Einladungen',
  'admin.invite.about': 'Links, mit denen Leute auf diesem Server ein Konto anlegen.',
  'admin.invite.pending': 'Offene Einladungen',
  'admin.invite.none': 'Keine Einladung ist offen.',
  'admin.invite.number': 'Nummer',
  'admin.invite.whom': 'Für',
  'admin.invite.everybody': 'Alle, die den Link haben',
  'admin.invite.withdraw': 'Zurückziehen',
  'admin.invite.withdrawOne': 'Zurückziehen: Einladung {id}',
  'admin.invite.ask': 'Einladung {id} zurückziehen?',
  'admin.invite.askWhat': 'Ihr Link funktioniert dann nicht mehr. Sie ist für: {whom}.',
  'admin.invite.withdrawn': 'Die Einladung ist zurückgezogen.',
  'admin.invite.new': 'Neue Einladung',
  'admin.invite.newWhat':
    'Wer den Link hat, kann ein Konto mit der Rolle Benutzer anlegen. Wo nur Single Sign-on erlaubt ist, funktionieren Einladungen nicht.',
  'admin.invite.create': 'Einladung erstellen',
  'admin.invite.email': 'Nur für diese E-Mail-Adresse',
  'admin.invite.emailHint':
    'Kann leer bleiben. Es wird nichts verschickt: Du gibst den Link selbst weiter.',
  'admin.invite.emailInvalid': 'Gib eine E-Mail-Adresse ein oder lass das Feld leer.',
  'admin.invite.hours': 'Gültig für Stunden',
  'admin.invite.hoursHint': '1 bis {max}. 168 Stunden sind eine Woche.',
  'admin.invite.hoursInvalid': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'admin.invite.limit': 'Es sind zu viele Einladungen offen. Zieh erst welche zurück.',
  'admin.invite.lostNew':
    'Die Antwort des Servers kam nicht an, und in der Liste steht eine neue Einladung. Wenn es deine ist, hat niemand ihren Link: Zieh sie zurück und erstelle eine andere.',
  'admin.invite.ready': 'Die Einladung ist fertig',
  'admin.invite.readyWhat':
    'Der Link funktioniert einmal, bis {date}. Gib ihn nur der Person, für die er ist.',
  'admin.resetLink.title': 'Link zum Zurücksetzen',
  'admin.resetLink.about':
    'Ein Link, mit dem jemand ein neues Passwort setzt, der das alte vergessen hat.',
  'admin.resetLink.new': 'Neuer Link',
  'admin.resetLink.what':
    'Der Link funktioniert einmal, eine Stunde lang. Ein älterer des Kontos funktioniert dann nicht mehr. Wird er benutzt, wird das Konto überall abgemeldet und seine API-Tokens werden widerrufen.',
  'admin.resetLink.login': 'Anmeldename des Kontos',
  'admin.resetLink.hint': 'Nicht für Admins, ehemalige Admins und Dienstkonten.',
  'admin.resetLink.create': 'Link erstellen',
  'admin.resetLink.invalid':
    'Gib einen Anmeldenamen ein: 3 bis 32 Kleinbuchstaben, Ziffern, Punkte, Bindestriche und Unterstriche, an beiden Enden ein Buchstabe oder eine Ziffer.',
  'admin.resetLink.unknown': 'Kein Konto hat diesen Anmeldenamen.',
  'admin.resetLink.host':
    'Für dieses Konto erstellt der Server hier keinen Link. Für jemanden, der Admin ist oder war, kann das nur der Betreiber, auf dem Rechner des Servers: stuffcloud-app reset-link. Ein Dienstkonto hat kein Passwort.',
  'admin.resetLink.lost':
    'Der Server hat nicht geantwortet. Falls er einen Link erstellt hat, hat ihn niemand. Erstelle noch einmal einen: Der ältere funktioniert dann nicht mehr.',
  'admin.resetLink.ready': 'Der Link für {login} ist fertig',
  'admin.resetLink.readyWhat':
    'Er funktioniert einmal, bis {date}. Wer ihn hat, kann das Konto übernehmen: Gib ihn nur dieser Person.',
  'admin.service.title': 'Dienstkonten',
  'admin.service.about':
    'Konten für Programme. Sie haben kein Passwort und arbeiten mit API-Tokens.',
  'admin.service.list': 'Dienstkonten',
  'admin.service.none': 'Es gibt kein Dienstkonto.',
  'admin.service.login': 'Anmeldename',
  'admin.service.role': 'Rolle',
  'admin.service.tokens': 'Tokens',
  'admin.service.tokensOf': 'Tokens von {login}',
  'admin.service.changeRole': 'Rolle ändern',
  'admin.service.roleOf': 'Rolle ändern: {login}',
  'admin.service.delete': 'Löschen',
  'admin.service.deleteOne': 'Löschen: {login}',
  'admin.service.new': 'Neues Dienstkonto',
  'admin.service.create': 'Konto erstellen',
  'admin.service.loginHint':
    '3 bis 32 Kleinbuchstaben, Ziffern, Punkte, Bindestriche und Unterstriche.',
  'admin.service.roleHint': 'Seine Tokens können nie mehr als diese Rolle.',
  'admin.service.invalid':
    'Nicht möglich: 3 bis 32 Kleinbuchstaben, Ziffern, Punkte, Bindestriche und Unterstriche, an beiden Enden ein Buchstabe oder eine Ziffer.',
  'admin.service.taken': 'Es gibt schon ein Dienstkonto mit diesem Namen.',
  'admin.service.person': 'Das Konto einer Person hat diesen Namen.',
  'admin.service.created': 'Das Konto {login} ist da. Es braucht noch ein Token.',
  'admin.service.changed': 'Die Rolle von {login} ist geändert.',
  'admin.service.deleted': 'Das Konto {login} ist gelöscht.',
  'admin.service.roleWhat':
    'Mit einer niedrigeren Rolle können seine Tokens sofort weniger. Tokens, die sie erstellt haben und die über die neue Rolle hinausgehen, werden widerrufen.',
  'admin.service.ask': '{login} löschen?',
  'admin.service.askWhat':
    'Alle seine Tokens funktionieren sofort nicht mehr, und damit auch kein Programm, das eines benutzt. Das lässt sich nicht rückgängig machen.',
  'admin.service.woken': 'Diese Tokens funktionieren wieder',
  'admin.service.back': 'Zurück zu den Dienstkonten',
  'admin.tools.title': 'Tools',
  'admin.tools.about': 'Welche Tools dieser Server anbietet.',
  'admin.tools.hint':
    'Ein ausgeschaltetes Tool fehlt in der Liste und in der Suche, und seine Adresse ist unbekannt. Eine Änderung sehen Besucher, wenn sie die Seite neu laden; wer das Tool offen hat, kann fertig werden. Das versteckt ein Tool und sperrt es nicht: Alles, was ein Tool tut, passiert im Browser.',
  'admin.tools.off': 'Ausgeschaltet',
  'admin.tools.unknown':
    'Der Server kennt nicht alle diese Tools. Lade die Seite neu und schalte sie dann noch einmal aus.',
  'admin.tools.reset': 'Dann sind wieder alle Tools eingeschaltet.',
  'admin.people.title': 'Personen',
  'admin.people.about': 'Die Konten von Personen: ihre Rolle und ob sie benutzt werden können.',
  'admin.people.list': 'Konten',
  'admin.people.page': 'Konten, Seite {page}',
  'admin.people.find': 'Konten finden',
  'admin.people.text': 'Text',
  'admin.people.search': 'Anmeldename oder E-Mail-Adresse enthält',
  'admin.people.searchLong': 'Das ist zu lang für eine Suche.',
  'admin.people.anyRole': 'Jede Rolle',
  'admin.people.anyState': 'Jeder Zustand',
  'admin.people.state': 'Zustand',
  'admin.people.show': 'Anzeigen',
  'admin.people.found': {
    one: '{count} Konto auf dieser Seite.',
    other: '{count} Konten auf dieser Seite.',
  },
  'admin.people.none': 'Kein Konto passt dazu.',
  'admin.people.previous': 'Vorige Seite',
  'admin.people.next': 'Nächste Seite',
  'admin.people.email': 'E-Mail-Adresse',
  'admin.people.noEmail': 'Keine',
  'admin.people.factor': 'Zweiter Faktor',
  'admin.people.yes': 'Ja',
  'admin.people.no': 'Nein',
  'admin.people.factorUntil': 'Fehlt, Zeit bis {date}',
  'admin.people.factorOver': 'Fehlt, die Zeit ist abgelaufen',
  'admin.people.factorLocked': 'Fehlt, Konto gesperrt',
  'admin.people.release': 'Mehr Zeit geben',
  'admin.people.releaseOne': 'Mehr Zeit geben für den zweiten Faktor von {login}',
  'admin.people.askRelease': '{login} noch einmal die ganze Zeit geben?',
  'admin.people.releaseWhat':
    'Dann kann das Konto wieder einen zweiten Faktor einrichten und ist nicht mehr deswegen gesperrt. Sitzungen von vor der Sperre enden. Bis es einen Faktor hat, reicht dafür das Passwort allein. Wenn jemand anders das Passwort kennen könnte, erstelle zuerst einen Link für ein neues und warte, bis es gesetzt ist: Bis dahin gilt das alte. Für Admins und frühere Admins erstellt der Betreiber den Link auf dem Server, mit „stuffcloud-app reset-link“.',
  'admin.people.releaseDone':
    '{login} hat wieder die ganze Zeit, um einen zweiten Faktor einzurichten.',
  'admin.people.releaseLost':
    'Der Server hat nicht geantwortet, es ist also nicht sicher, ob {login} mehr Zeit hat. Mach es zur Sicherheit noch einmal: Es schadet nicht.',
  'admin.people.signIn': 'Anmeldung',
  'admin.people.everyWay': 'Jeder Weg',
  'admin.people.providerUntil': 'Nur Anbieter, Zugang bis {date}',
  'admin.people.providerAgain': 'Nur Anbieter, neue Anmeldung dort nötig',
  'admin.people.restrict': 'Nur Anbieter',
  'admin.people.restrictOne': 'Nur Anbieter für die Anmeldung: {login}',
  'admin.people.lift': 'Andere Wege erlauben',
  'admin.people.liftOne': 'Andere Wege erlauben, sich anzumelden: {login}',
  'admin.people.askRestrict': '{login} nur noch über den Anbieter anmelden lassen?',
  'admin.people.askLift': '{login} wieder andere Wege zur Anmeldung erlauben?',
  'admin.people.restrictWhat':
    'Womit sich das Konto hier anmelden kann, wird endgültig entfernt und lässt sich nicht neu einrichten. Wird die Beschränkung aufgehoben, kommt nichts davon zurück. Fällt der Anbieter einmal weg, kann nur ein Admin dieser Person helfen.',
  'admin.people.liftWhat':
    'Dann sind für das Konto wieder ein Passwort, Passkeys und eine Authenticator-App möglich. Was entfernt wurde, kommt nicht zurück; bis dahin bleibt der Anbieter der einzige Weg.',
  'admin.people.removes': 'Entfernt wird: {what}.',
  'admin.people.removesNothing':
    'Das Konto hat keinen anderen Weg zur Anmeldung, es wird also nichts entfernt.',
  'admin.people.itsPassword': 'das Passwort',
  'admin.people.itsApp': 'die Authenticator-App',
  'admin.people.itsCodes': {
    one: '{count} Wiederherstellungscode',
    other: '{count} Wiederherstellungscodes',
  },
  'admin.people.itsPasskeys': { one: '{count} Passkey', other: '{count} Passkeys' },
  'admin.people.itsLink': 'der offene Passwort-Link',
  'admin.people.waiting': {
    one: '{count} API-Token wartet, bis sich die Person beim Anbieter anmeldet.',
    other: '{count} API-Tokens warten, bis sich die Person beim Anbieter anmeldet.',
  },
  'admin.people.continuing': {
    one: '{count} API-Token funktioniert weiter und braucht keine neue Anmeldung beim Anbieter mehr. Widerrufe es, wenn die Person nicht mehr dabei ist.',
    other:
      '{count} API-Tokens funktionieren weiter und brauchen keine neue Anmeldung beim Anbieter mehr. Widerrufe sie, wenn die Person nicht mehr dabei ist.',
  },
  'admin.people.factorToProvider':
    'Dieser Server verlangt von diesem Konto keinen zweiten Faktor mehr. Verlange ihn beim Anbieter.',
  'admin.people.liftLink':
    'Kann sich {login} nicht beim Anbieter anmelden, erstelle danach einen Link für ein Passwort.',
  'admin.people.liftHost':
    'Kann sich {login} nicht beim Anbieter anmelden, kann nur der Betreiber helfen, auf dem Rechner des Servers: stuffcloud-app reset-link {login}.',
  'admin.people.liftTokens':
    'API-Tokens, die auf eine Anmeldung beim Anbieter warten, werden widerrufen, mit allem, was sie erstellt haben: Sonst würden sie ohne eine wieder funktionieren.',
  'admin.people.restrictDone': '{login} kann sich nur noch über den Anbieter anmelden.',
  'admin.people.liftDone': '{login} kann wieder andere Wege zur Anmeldung einrichten.',
  'admin.people.notLinked':
    'Nicht möglich: {login} ist nicht mit dem Anmeldeanbieter dieses Servers verknüpft, niemand könnte sich also mehr anmelden. Die Person verknüpft das Konto auf der eigenen Kontoseite.',
  'admin.people.keepsAdmin':
    'Nicht möglich: Kein anderer aktiver Admin hat ein Passwort. Ohne einen könnte niemand diesen Server verwalten, wenn der Anbieter ausfällt.',
  'admin.people.signInOwn':
    'Niemand kann hier ändern, wie man sich beim eigenen Konto anmeldet. Ein anderer Admin kann es.',
  'admin.people.active': 'Aktiv',
  'admin.people.disabled': 'Gesperrt',
  'admin.people.formerRole': '{role}, war Admin',
  'admin.people.self': 'Dein Konto. Ein anderer Admin kann es ändern.',
  'admin.people.disable': 'Sperren',
  'admin.people.disableOne': 'Sperren: {login}',
  'admin.people.enable': 'Entsperren',
  'admin.people.enableOne': 'Entsperren: {login}',
  'admin.people.newRole': 'Neue Rolle',
  'admin.people.sameRole': 'Diese Rolle hat das Konto schon.',
  'admin.people.continue': 'Weiter',
  'admin.people.askRole': '{login} die Rolle {role} geben?',
  'admin.people.askDisable': '{login} sperren?',
  'admin.people.askEnable': '{login} entsperren?',
  'admin.people.roleWhat': 'Eine neue Rolle meldet das Konto überall ab.',
  'admin.people.adminWhat':
    'Ein Admin kann hier alles: jede Einstellung lesen und ändern und die Rolle aller anderen ändern. Das Konto wird überall abgemeldet.',
  'admin.people.disableWhat':
    'Dann kann sich niemand mehr mit diesem Konto anmelden. Das Konto und was dazu gehört bleiben, und ein Admin kann es wieder entsperren. Was jetzt endet, kommt damit nicht zurück.',
  'admin.people.enableWhat':
    'Dann kann das Konto wieder benutzt werden, mit demselben Passwort, derselben Authenticator-App und denselben Passkeys wie vorher. Beendete Sitzungen, API-Tokens, Links und Einladungen kommen nicht zurück.',
  'admin.hosting.accounts': { one: '{count} Konto', other: '{count} Konten' },
  'admin.hosting.lost': {
    one: '{count} veröffentlichte Seite von {accounts} darf dort, wo sie ist, nicht mehr gehostet werden. Sie bleibt für den Rest ihrer 7 Tage online, und gelöscht wird nichts. Darf ihr Konto dort wieder hosten, kommt sie zurück.',
    other:
      '{count} veröffentlichte Seiten von {accounts} dürfen dort, wo sie sind, nicht mehr gehostet werden. Sie bleiben für den Rest ihrer 7 Tage online, und gelöscht wird nichts. Dürfen ihre Konten dort wieder hosten, kommen sie zurück.',
  },
  'admin.hosting.until': 'Offline ab: {first}.',
  'admin.hosting.between': 'Offline ab: {first} die erste, {last} die letzte.',
  'admin.hosting.returned': {
    one: '{count} veröffentlichte Seite von {accounts} darf wieder gehostet werden. Sie bleibt online oder kommt zurück.',
    other:
      '{count} veröffentlichte Seiten von {accounts} dürfen wieder gehostet werden. Sie bleiben online oder kommen zurück.',
  },
  'admin.people.sitesOffline': {
    one: '{count} Seite dieses Kontos geht offline. Sie kommt zurück, wenn das Konto wieder entsperrt wird.',
    other:
      '{count} Seiten dieses Kontos gehen offline. Sie kommen zurück, wenn das Konto wieder entsperrt wird.',
  },
  'admin.people.sitesOnline': {
    one: '{count} Seite dieses Kontos ist wieder online.',
    other: '{count} Seiten dieses Kontos sind wieder online.',
  },
  'admin.people.sessions': { one: '{count} Sitzung', other: '{count} Sitzungen' },
  'admin.people.tokens': { one: '{count} API-Token', other: '{count} API-Tokens' },
  'admin.people.invitations': {
    one: '{count} offene Einladung',
    other: '{count} offene Einladungen',
  },
  'admin.people.resetLinks': { one: '{count} Passwort-Link', other: '{count} Passwort-Links' },
  'admin.people.ends': 'Damit endet: {what}.',
  'admin.people.endsNothing':
    'Keine Sitzung, kein API-Token, keine Einladung und kein Passwort-Link endet damit.',
  'admin.people.ended': 'Beendet: {what}.',
  'admin.people.tokensWhat':
    'API-Tokens, die mit einem seiner Tokens erstellt wurden, zählen mit, auch die anderer Konten.',
  'admin.people.hostOnly':
    'Einen Link für ein neues Passwort gibt es ab dann nur noch vom Betreiber, auf dem Rechner des Servers: stuffcloud-app reset-link {login}. Weder diese Seite noch eine Mail erstellt einen, bis der Betreiber es wieder erlaubt: stuffcloud-app user allow-reset-links {login}.',
  'admin.people.services':
    'Diese Dienstkonten und ihre Tokens bleiben, auch wenn diese Person sie erstellt hat: {logins}. Prüfe sie, wenn vielleicht jemand anderes in das Konto gekommen ist.',
  'admin.people.toServices': 'Zu den Dienstkonten',
  'admin.people.roleDone': '{login} hat jetzt die Rolle {role}.',
  'admin.people.signOut': 'Abmelden',
  'admin.people.signOutOne': 'Überall abmelden: {login}',
  'admin.people.askSignOut': '{login} überall abmelden?',
  'admin.people.signOutWhat':
    'Alle Sitzungen dieses Kontos enden sofort. Das Konto bleibt, wie es ist, und die Person kann sich wieder anmelden.',
  'admin.people.signOutTokens': 'Auch alle API-Tokens des Kontos widerrufen',
  'admin.people.signOutTokensHint':
    'Auch was diese Tokens angelegt haben, geht mit, selbst Tokens anderer.',
  'admin.people.signOutLinks': 'Auch die Bearbeitungslinks der Texte des Kontos beenden',
  'admin.people.signOutLinksHint': 'Wer so einen Link hat, kann den Text nicht mehr ändern.',
  'admin.people.signOutDone': {
    one: '{login} ist abgemeldet: {count} Sitzung ist beendet.',
    other: '{login} ist abgemeldet: {count} Sitzungen sind beendet.',
  },
  'admin.people.signOutTokensDone': {
    one: '{count} API-Token ist widerrufen.',
    other: '{count} API-Tokens sind widerrufen.',
  },
  'admin.people.signOutLinksDone': {
    one: '{count} Bearbeitungslink ist beendet.',
    other: '{count} Bearbeitungslinks sind beendet.',
  },
  'admin.people.signOutLost':
    'Der Server hat nicht geantwortet. Es ist also nicht sicher, ob {login} abgemeldet ist. Mach es zur Sicherheit noch einmal, das schadet nicht.',
  'admin.people.delete': 'Löschen',
  'admin.people.deleteOne': 'Löschen: {login}',
  'admin.people.deleteWhat':
    'Das lässt sich nicht rückgängig machen. Wenn das Konto nur vorerst niemand benutzen soll, sperre es stattdessen: Das lässt sich rückgängig machen.',
  'admin.people.deleteMail':
    'Wenn dieser Server Mails verschickt, erfährt die Person es durch eine letzte E-Mail an {email}.',
  'admin.people.deleteDone': 'Das Konto {login} ist gelöscht.',
  'admin.people.deleteOwn':
    'Dein eigenes Konto löschst du auf der Seite „Deine Daten“ deines Kontos.',
  'admin.people.disableDone': '{login} ist gesperrt.',
  'admin.people.enableDone': '{login} ist entsperrt.',
  'admin.people.lastAdmin':
    'Nicht möglich: {login} ist der letzte Admin, der sich mit einem Passwort anmelden kann, und ohne einen könnte niemand diesen Server verwalten. Mache zuerst jemand anderen zum Admin.',
  'admin.people.filesRemain':
    '{login} wurde nicht gelöscht: Dateien seiner Seiten liegen noch auf diesem Server, und solange das Hosten ausgeschaltet ist, würde sie niemand löschen. Zuerst muss der Betreiber das Hosten wieder einschalten.',
  'admin.people.ownAccount':
    'Niemand kann hier die Rolle oder den Zustand des eigenen Kontos ändern. Ein anderer Admin kann es, oder der Betreiber auf dem Rechner des Servers: stuffcloud-app user put.',
  'admin.role.user': 'Benutzer',
  'admin.role.moderator': 'Moderator',
  'admin.role.admin': 'Admin',
  'admin.token.title': 'API-Tokens',
  'admin.token.about':
    'Die Tokens aller Konten, von Personen und von Programmen. Ihre Geheimnisse werden nie angezeigt.',
  'admin.audit.title': 'Audit-Log',
  'admin.audit.about':
    'Wer wann was geändert hat: Konten, Anmeldungen, Einstellungen und API-Tokens.',
  'admin.actor.account': 'Konto {id}',
  'admin.actor.session': '{who}, im Browser',
  'admin.actor.provider': '{who}, durch eine Anmeldung über den Anbieter',
  'admin.actor.token': '{who}, mit API-Token {token}',
  'admin.actor.editLink': 'Jemand mit dem Bearbeitungslink von Seite {site}',
  'admin.actor.siteKey': 'Jemand mit dem Schlüssel von Seite {site}',
  'admin.actor.anonymous': 'Jemand ohne Konto',
  'admin.actor.bootstrap': 'Die erste Einrichtung des Servers',
  'admin.managed.hint':
    'Diese Einstellung wird als Code verwaltet. Du kannst sie hier ändern, aber wenn die Konfiguration das nächste Mal angewendet wird, überschreibt sie deine Änderung vielleicht.',
  'admin.managed.reset':
    'Sie verliert auch die Markierung „als Code verwaltet“, bis die Konfiguration wieder angewendet wird.',
  'admin.managed.set': 'Sie wird ab jetzt als Code verwaltet.',
  'admin.managed.cleared': 'Sie wird nicht mehr als Code verwaltet.',
  'admin.invite.madeBy': 'Erstellt von',
  'admin.invite.operator': 'Der Betreiber, auf dem Rechner des Servers',
  'admin.service.askRole': '{login} die Rolle {role} geben?',
  'admin.service.ownTokens':
    'Seine eigenen Tokens bleiben, können aber nicht mehr, als die neue Rolle erlaubt. Welche das betrifft, sagt der Server nicht.',
  'admin.people.willGo': 'Diese API-Tokens werden widerrufen',
};

export const messages = defineMessages(en, de, [tokens]);
export type AdminKey = ScopeKey<typeof messages>;
export const t = messages.t;
