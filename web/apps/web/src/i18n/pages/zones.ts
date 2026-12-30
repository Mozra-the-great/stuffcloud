import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';
import { messages as admin } from './admin.ts';

/** English texts of the page of the zones (`src/admin/pages/Zones.svelte`): the source of the keys. They load with its page. */
export const en = {
  'zones.list': 'Zones',
  'zones.empty': 'There is no zone yet, so nobody can host a site.',
  'zones.domain': 'Domain',
  'zones.domainHint':
    'A domain you control, such as example.com, without https:// and without *. Write one with other letters in its xn-- form. It cannot be changed later.',
  'zones.domainInvalid':
    'Enter a domain such as example.com: at least two parts of small letters, digits and hyphens, and not an IP address.',
  'zones.domainTaken': 'There is already a zone with this domain. Change that one instead.',
  'zones.addresses': 'Addresses of sites',
  'zones.address': '{name}.{base}',
  'zones.sampleName': 'name',
  'zones.state': 'State',
  'zones.stateOn': 'Enabled',
  'zones.stateOff': 'Disabled',
  'zones.new': 'Add a zone',
  'zones.formWhat': 'Before anything is saved, you see what it does.',
  'zones.edit': 'Change',
  'zones.editOne': 'Change {domain}',
  'zones.enable': 'Enable',
  'zones.enableOne': 'Enable {domain}',
  'zones.disable': 'Disable',
  'zones.disableOne': 'Disable {domain}',
  'zones.delete': 'Delete',
  'zones.deleteOne': 'Delete {domain}',
  'zones.continue': 'Continue',
  'zones.subLevel': 'Sub-level',
  'zones.subLevelHint':
    'Optional: one part between the names of the sites and the domain. With web, sites are at name.web.example.com, and the rest of the domain stays as it is. It can change only while the zone has no sites.',
  'zones.subLevelInvalid':
    'Not possible: a sub-level is one part of a domain, with small letters, digits and hyphens and no hyphen at either end. Together with the domain it has at most 189 characters.',
  'zones.baseTaken':
    'Another zone already has its sites at the same addresses: {domain}. Choose another sub-level.',
  'zones.baseTakenUnknown':
    'Another zone already has its sites at the same addresses. Choose another sub-level.',
  'zones.enabled': 'Enabled',
  'zones.enabledHint':
    'A disabled zone shows none of its sites and takes no new ones. The sites and their names stay.',
  'zones.who': 'Who may host here',
  'zones.byRole': 'Accounts with one of these roles',
  'zones.byList': 'Only the accounts on a list',
  'zones.byListHint':
    'For trusted accounts only, whatever their role. Useful for a domain that other services with a login use too.',
  'zones.roles': 'Roles that may host',
  'zones.accounts': 'Accounts that may host',
  'zones.accountsHint': 'One login name per line. With an empty list nobody can host here.',
  'zones.accountsInvalid':
    'No account has this login name, or it is on the list twice: {names}. Check the spelling, or take it off the list.',
  'zones.accountsTooMany': 'These are too many accounts. At most 1000 are possible.',
  'zones.rolesDecide': 'No list: the roles decide',
  'zones.rolesUnused': '{roles} (not used, the list decides)',
  'zones.nobody': 'Nobody',
  'zones.anonymous': 'Hosting without an account',
  'zones.anonymousHint':
    'Whoever is in the local network may put a site here without signing in. Such a site is temporary, runs no scripts and is never public. When you switch this off, these sites are offline at once.',
  'zones.public': 'Public sites',
  'zones.publicHint':
    'Off: every site here can be opened only from your own network. On: the owner of a site can choose to make it public. Then anybody on the internet can open that site without signing in. This server itself, its sign-in and the internal sites do not become public.',
  'zones.publicOn':
    'After that, every account that may host in this zone can make its own sites public, so that anybody on the internet can open them without signing in. Sites that exist stay internal until their owner changes that. For the internet to reach them, the operator also has to set up the DNS records and the tunnel. This switch does not do that.',
  'zones.interstitial': 'Warning before public sites',
  'zones.interstitialHint':
    'Visitors of a public site first see a page that says that somebody else made it.',
  'zones.reserved': 'Reserved names',
  'zones.reservedHint':
    'Names nobody can take in this zone, for example because another service uses them. One per line. The names reserved on the whole server count too.',
  'zones.reservedInvalid':
    'Not possible: {names}. A name has 3 to 63 small letters, digits and hyphens, no hyphen at either end, appears once and is not one that stuffcloud reserves itself.',
  'zones.dns': 'DNS provider',
  'zones.dnsHint':
    'Optional. Only the name the operator gives the provider in the configuration of the server, such as example-dns. Never enter a key or a password here. Nothing uses the name yet: certificates for zones come in a later version.',
  'zones.dnsInvalid':
    'Enter only a name: at most 64 small letters, digits, hyphens and underscores, with a letter or digit first.',
  'zones.derived': 'Also reserved, because something else is there',
  'zones.derivedApp': '{name}: this server is at {address}',
  'zones.derivedFormerApp':
    '{name}: this server was at {address} until a short time ago. The name is free 90 days after that, or when you release it under Kept names.',
  'zones.derivedZone': '{name}: another zone has its sites below {address}',
  'zones.on': 'On',
  'zones.off': 'Off',
  'zones.none': 'None',
  'zones.askCreate': 'Add the zone {domain}?',
  'zones.askChange': 'Change the zone {domain}?',
  'zones.askDisable': 'Disable the zone {domain}?',
  'zones.askEnable': 'Enable the zone {domain}?',
  'zones.askDelete': 'Delete the zone {domain}?',
  'zones.whatWrite': 'Nothing is saved yet. Sites will be at {address}.',
  'zones.whatDisable':
    'None of its sites can be opened any more, and it takes no new ones. The sites and their names stay, and you can enable the zone again.',
  'zones.whatEnable': 'Its sites can be opened again, and it takes new ones.',
  'zones.publicAgain':
    'The public sites in it can then be reached from the internet again at once, without signing in.',
  'zones.heldBase':
    'There was a site at {address} until a short time ago, and its name is still kept for its last owner. Old links and bookmarks to that site will lead into this zone.',
  'zones.held': 'Kept names',
  'zones.heldOne': 'Kept names of {domain}',
  'zones.heldWhat':
    'When a site is deleted a day or more after it first went online, only its last owner can take its name again for 90 days, so that nobody else gets its visitors. An address this server had is kept just as long, for nobody. When a name is needed earlier, you can release it.',
  'zones.heldEmpty': 'No name is kept in this zone.',
  'zones.heldFor': 'Kept for',
  'zones.heldForNobody': 'Nobody: the account is deleted, or the site was blocked or reported',
  'zones.heldFormerApp': 'Nobody, this server was at {addresses}',
  'zones.heldUntil': 'Until',
  'zones.heldShowMore': 'Show more names',
  'zones.heldMore': { one: '{count} more name is shown.', other: '{count} more names are shown.' },
  'zones.release': 'Release',
  'zones.releaseOne': 'Release {address}',
  'zones.askRelease': 'Release {address}?',
  'zones.whatRelease':
    'Then everybody who may host in this zone can take the name at once. Whoever does gets the visitors who follow old links and bookmarks, and what the old site stored in their browsers. This cannot be undone.',
  'zones.askReleaseFormer': 'Release {address}, a former address of this server?',
  'zones.whatReleaseFormer':
    'This server was at {addresses} until a short time ago. Whoever takes the name gets everybody who still opens the old address, and browsers may fill in the passwords they saved for this server there. Release it only when all accounts know the new address and have deleted the old saved passwords. This cannot be undone.',
  'zones.releaseFormer': 'Release the former address',
  'zones.released': 'The name {address} was released.',
  'zones.releasedBefore': 'The name {address} was no longer kept.',
  'zones.releaseUnsure':
    'The server did not answer, so it is not certain that the name was released. Try again: that does no harm.',
  'zones.whatDelete':
    'It has no sites. Its settings are lost. The kept names of deleted sites stay kept for their last owners until their 90 days are over, also when you add the zone again.',
  'zones.settings': 'Settings of the zone',
  'zones.created': 'The zone {domain} was added.',
  'zones.changed': 'The zone {domain} was changed.',
  'zones.deleted': 'The zone {domain} was deleted.',
  'zones.blocked': 'Sites are in the way',
  'zones.blockedWhat': {
    one: 'This change to {domain} would cut off {count} site, so nothing was changed.',
    other: 'This change to {domain} would cut off {count} sites, so nothing was changed.',
  },
  'zones.accountBlocked': {
    one: '{login} still has {count} site, so it was not deleted.',
    other: '{login} still has {count} sites, so it was not deleted.',
  },
  'zones.blockedMore': { one: 'And {count} more.', other: 'And {count} more.' },
  'zones.blockedTable': 'Sites in the way',
  'zones.site': 'Address',
  'zones.visibility': 'Who can open it',
  'zones.internal': 'Only your own network',
  'zones.publicSite': 'The internet',
  'zones.why': 'Why',
  'zones.whatToDo': 'What you can do',
  'zones.why.subLevel': 'Its address would change',
  'zones.why.public': 'It is public',
  'zones.why.reserved': 'Its name would be reserved',
  'zones.why.nested': 'A zone would take its address',
  'zones.why.deleted': 'Its zone would be gone',
  'zones.why.app': 'This server has its address',
  'zones.why.account': 'Its account would be gone',
  'zones.way.subLevel':
    'Leave the sub-level as it is and add a second zone for the new addresses, or have the sites deleted first.',
  'zones.way.public':
    'Ask the owners to make their sites internal first, then switch public sites off.',
  'zones.way.reserved':
    'Leave the names of these sites off the list, or have the sites deleted first.',
  'zones.way.nested':
    'Choose another domain or sub-level, or have the site at this address deleted first.',
  'zones.way.deleted':
    'Have the sites deleted first. Or disable the zone: then none of its sites can be opened, and nothing is lost.',
  'zones.way.app': 'Have the site deleted, or give this server another address.',
  'zones.way.account':
    'Have the sites deleted first. Or keep the account and revoke all its tokens: then no program can use it any more, and the sites stay.',
  'zones.backToForm': 'Back to the form',
  'zones.backToList': 'Back to the list',
  'zones.disableInstead': 'Disable the zone instead',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'zones.list': 'Zonen',
  'zones.empty': 'Es gibt noch keine Zone, deshalb kann niemand eine Seite veröffentlichen.',
  'zones.domain': 'Domain',
  'zones.domainHint':
    'Eine Domain, über die du verfügst, zum Beispiel example.com, ohne https:// und ohne *. Eine mit Umlauten schreibst du in der Form mit xn--. Sie lässt sich später nicht ändern.',
  'zones.domainInvalid':
    'Gib eine Domain wie example.com ein: mindestens zwei Teile aus Kleinbuchstaben, Ziffern und Bindestrichen, keine IP-Adresse.',
  'zones.domainTaken': 'Eine Zone mit dieser Domain gibt es schon. Ändere stattdessen diese.',
  'zones.addresses': 'Adressen der Seiten',
  'zones.address': '{name}.{base}',
  'zones.sampleName': 'name',
  'zones.state': 'Zustand',
  'zones.stateOn': 'Eingeschaltet',
  'zones.stateOff': 'Ausgeschaltet',
  'zones.new': 'Zone hinzufügen',
  'zones.formWhat': 'Bevor etwas gespeichert wird, siehst du, was es bewirkt.',
  'zones.edit': 'Ändern',
  'zones.editOne': 'Ändern: {domain}',
  'zones.enable': 'Einschalten',
  'zones.enableOne': 'Einschalten: {domain}',
  'zones.disable': 'Ausschalten',
  'zones.disableOne': 'Ausschalten: {domain}',
  'zones.delete': 'Löschen',
  'zones.deleteOne': 'Löschen: {domain}',
  'zones.continue': 'Weiter',
  'zones.subLevel': 'Unterebene',
  'zones.subLevelHint':
    'Freiwillig: ein Teil zwischen den Namen der Seiten und der Domain. Mit web liegen Seiten unter name.web.example.com, und der Rest der Domain bleibt, wie er ist. Sie lässt sich nur ändern, solange die Zone keine Seiten hat.',
  'zones.subLevelInvalid':
    'Nicht möglich: Eine Unterebene ist ein einzelner Teil einer Domain aus Kleinbuchstaben, Ziffern und Bindestrichen, ohne Bindestrich am Rand. Zusammen mit der Domain hat sie höchstens 189 Zeichen.',
  'zones.baseTaken':
    'Eine andere Zone hat ihre Seiten schon unter denselben Adressen: {domain}. Wähle eine andere Unterebene.',
  'zones.baseTakenUnknown':
    'Eine andere Zone hat ihre Seiten schon unter denselben Adressen. Wähle eine andere Unterebene.',
  'zones.enabled': 'Eingeschaltet',
  'zones.enabledHint':
    'Eine ausgeschaltete Zone zeigt keine ihrer Seiten und nimmt keine neuen an. Die Seiten und ihre Namen bleiben.',
  'zones.who': 'Wer hier veröffentlichen darf',
  'zones.byRole': 'Konten mit einer dieser Rollen',
  'zones.byList': 'Nur die Konten auf einer Liste',
  'zones.byListHint':
    'Nur für Konten, denen du vertraust, egal welche Rolle sie haben. Nützlich bei einer Domain, die auch andere Dienste mit Anmeldung benutzen.',
  'zones.roles': 'Rollen, die veröffentlichen dürfen',
  'zones.accounts': 'Konten, die veröffentlichen dürfen',
  'zones.accountsHint':
    'Ein Anmeldename pro Zeile. Mit einer leeren Liste kann hier niemand veröffentlichen.',
  'zones.accountsInvalid':
    'Kein Konto hat diesen Anmeldenamen, oder er steht doppelt auf der Liste: {names}. Prüfe die Schreibweise, oder nimm ihn von der Liste.',
  'zones.accountsTooMany': 'Das sind zu viele Konten. Höchstens 1000 sind möglich.',
  'zones.rolesDecide': 'Keine Liste: Die Rollen entscheiden',
  'zones.rolesUnused': '{roles} (unbenutzt, die Liste entscheidet)',
  'zones.nobody': 'Niemand',
  'zones.anonymous': 'Veröffentlichen ohne Konto',
  'zones.anonymousHint':
    'Wer im lokalen Netz ist, darf hier ohne Anmeldung eine Seite ablegen. So eine Seite ist befristet, führt keine Skripte aus und ist nie öffentlich. Schaltest du das aus, sind diese Seiten sofort offline.',
  'zones.public': 'Öffentliche Seiten',
  'zones.publicHint':
    'Aus: Jede Seite hier lässt sich nur aus deinem eigenen Netz öffnen. Ein: Wem eine Seite gehört, der kann sie öffentlich machen. Dann kann jeder im Internet diese Seite ohne Anmeldung öffnen. Dieser Server selbst, seine Anmeldung und die internen Seiten werden nicht öffentlich.',
  'zones.publicOn':
    'Danach kann jedes Konto, das in dieser Zone veröffentlichen darf, seine eigenen Seiten öffentlich machen, sodass jeder im Internet sie ohne Anmeldung öffnen kann. Vorhandene Seiten bleiben intern, bis ihr Besitzer das ändert. Damit das Internet sie erreicht, muss der Betreiber außerdem die DNS-Einträge und den Tunnel einrichten. Dieser Schalter macht das nicht.',
  'zones.interstitial': 'Warnung vor öffentlichen Seiten',
  'zones.interstitialHint':
    'Wer eine öffentliche Seite besucht, sieht zuerst einen Hinweis, dass sie von jemand anderem stammt.',
  'zones.reserved': 'Reservierte Namen',
  'zones.reservedHint':
    'Namen, die in dieser Zone niemand nehmen kann, zum Beispiel weil ein anderer Dienst sie benutzt. Einer pro Zeile. Die auf dem ganzen Server reservierten Namen gelten auch.',
  'zones.reservedInvalid':
    'Nicht möglich: {names}. Ein Name hat 3 bis 63 Kleinbuchstaben, Ziffern und Bindestriche, keinen Bindestrich am Rand, kommt einmal vor und ist keiner, den stuffcloud selbst reserviert.',
  'zones.dns': 'DNS-Anbieter',
  'zones.dnsHint':
    'Freiwillig. Nur der Name, den der Betreiber dem Anbieter in der Konfiguration des Servers gibt, zum Beispiel example-dns. Gib hier nie einen Schlüssel oder ein Passwort ein. Noch benutzt nichts den Namen: Zertifikate für Zonen kommen in einer späteren Version.',
  'zones.dnsInvalid':
    'Gib nur einen Namen ein: höchstens 64 Kleinbuchstaben, Ziffern, Bindestriche und Unterstriche, vorne ein Buchstabe oder eine Ziffer.',
  'zones.derived': 'Ebenfalls reserviert, weil dort etwas anderes liegt',
  'zones.derivedApp': '{name}: Dieser Server liegt unter {address}',
  'zones.derivedFormerApp':
    '{name}: Dieser Server lag bis vor Kurzem unter {address}. 90 Tage danach ist der Name frei, oder sobald du ihn unter „Aufgehobene Namen“ freigibst.',
  'zones.derivedZone': '{name}: Eine andere Zone hat ihre Seiten unterhalb von {address}',
  'zones.on': 'Ein',
  'zones.off': 'Aus',
  'zones.none': 'Keine',
  'zones.askCreate': 'Die Zone {domain} hinzufügen?',
  'zones.askChange': 'Die Zone {domain} ändern?',
  'zones.askDisable': 'Die Zone {domain} ausschalten?',
  'zones.askEnable': 'Die Zone {domain} einschalten?',
  'zones.askDelete': 'Die Zone {domain} löschen?',
  'zones.whatWrite': 'Noch ist nichts gespeichert. Seiten liegen dann unter {address}.',
  'zones.whatDisable':
    'Keine ihrer Seiten lässt sich mehr öffnen, und sie nimmt keine neuen an. Die Seiten und ihre Namen bleiben, und du kannst die Zone wieder einschalten.',
  'zones.whatEnable': 'Ihre Seiten lassen sich wieder öffnen, und sie nimmt neue an.',
  'zones.publicAgain':
    'Die öffentlichen Seiten darin sind dann sofort wieder aus dem Internet erreichbar, ohne Anmeldung.',
  'zones.heldBase':
    'Unter {address} lag bis vor Kurzem eine Seite, und ihr Name ist noch für den letzten Besitzer aufgehoben. Alte Links und Lesezeichen zu dieser Seite führen dann in diese Zone.',
  'zones.held': 'Aufgehobene Namen',
  'zones.heldOne': 'Aufgehobene Namen: {domain}',
  'zones.heldWhat':
    'Wird eine Seite einen Tag oder später nach ihrer ersten Veröffentlichung gelöscht, kann 90 Tage lang nur ihr letzter Besitzer den Namen wieder nehmen, damit niemand anderes ihre Besucher bekommt. Eine Adresse, die dieser Server hatte, ist genauso lange aufgehoben, für niemanden. Wird ein Name früher gebraucht, kannst du ihn freigeben.',
  'zones.heldEmpty': 'In dieser Zone ist kein Name aufgehoben.',
  'zones.heldFor': 'Aufgehoben für',
  'zones.heldForNobody':
    'Niemanden: Das Konto ist gelöscht, oder die Seite war gesperrt oder gemeldet',
  'zones.heldFormerApp': 'Niemanden, dieser Server lag unter {addresses}',
  'zones.heldUntil': 'Bis',
  'zones.heldShowMore': 'Weitere Namen zeigen',
  'zones.heldMore': {
    one: '{count} weiterer Name wird angezeigt.',
    other: '{count} weitere Namen werden angezeigt.',
  },
  'zones.release': 'Freigeben',
  'zones.releaseOne': 'Freigeben: {address}',
  'zones.askRelease': '{address} freigeben?',
  'zones.whatRelease':
    'Dann kann jeder, der in dieser Zone veröffentlichen darf, den Namen sofort nehmen. Wer das tut, bekommt die Besucher, die alten Links und Lesezeichen folgen, und das, was die alte Seite in ihren Browsern gespeichert hat. Das lässt sich nicht rückgängig machen.',
  'zones.askReleaseFormer': '{address} freigeben, eine frühere Adresse dieses Servers?',
  'zones.whatReleaseFormer':
    'Dieser Server lag bis vor Kurzem unter {addresses}. Wer den Namen nimmt, bekommt alle, die noch die alte Adresse öffnen, und Browser füllen dort womöglich die Passwörter ein, die für diesen Server gespeichert sind. Gib sie erst frei, wenn alle Konten die neue Adresse kennen und die alten gespeicherten Passwörter gelöscht haben. Das lässt sich nicht rückgängig machen.',
  'zones.releaseFormer': 'Frühere Adresse freigeben',
  'zones.released': 'Der Name {address} ist freigegeben.',
  'zones.releasedBefore': 'Der Name {address} war nicht mehr aufgehoben.',
  'zones.releaseUnsure':
    'Der Server hat nicht geantwortet, deshalb ist nicht sicher, ob der Name freigegeben wurde. Versuch es noch einmal, das schadet nicht.',
  'zones.whatDelete':
    'Sie hat keine Seiten. Ihre Einstellungen gehen verloren. Die aufgehobenen Namen gelöschter Seiten bleiben für ihre letzten Besitzer aufgehoben, bis ihre 90 Tage um sind, auch wenn du die Zone neu hinzufügst.',
  'zones.settings': 'Einstellungen der Zone',
  'zones.created': 'Die Zone {domain} ist hinzugefügt.',
  'zones.changed': 'Die Zone {domain} ist geändert.',
  'zones.deleted': 'Die Zone {domain} ist gelöscht.',
  'zones.blocked': 'Seiten sind im Weg',
  'zones.blockedWhat': {
    one: 'Diese Änderung an {domain} würde {count} Seite abschneiden, deshalb wurde nichts geändert.',
    other:
      'Diese Änderung an {domain} würde {count} Seiten abschneiden, deshalb wurde nichts geändert.',
  },
  'zones.accountBlocked': {
    one: '{login} hat noch {count} Seite, deshalb wurde das Konto nicht gelöscht.',
    other: '{login} hat noch {count} Seiten, deshalb wurde das Konto nicht gelöscht.',
  },
  'zones.blockedMore': { one: 'Und {count} weitere.', other: 'Und {count} weitere.' },
  'zones.blockedTable': 'Seiten im Weg',
  'zones.site': 'Adresse',
  'zones.visibility': 'Wer sie öffnen kann',
  'zones.internal': 'Nur dein eigenes Netz',
  'zones.publicSite': 'Das Internet',
  'zones.why': 'Warum',
  'zones.whatToDo': 'Was du tun kannst',
  'zones.why.subLevel': 'Ihre Adresse würde sich ändern',
  'zones.why.public': 'Sie ist öffentlich',
  'zones.why.reserved': 'Ihr Name würde reserviert',
  'zones.why.nested': 'Eine Zone würde ihre Adresse übernehmen',
  'zones.why.deleted': 'Ihre Zone wäre weg',
  'zones.why.app': 'Dieser Server hat ihre Adresse',
  'zones.why.account': 'Ihr Konto wäre weg',
  'zones.way.subLevel':
    'Lass die Unterebene, wie sie ist, und füge für die neuen Adressen eine zweite Zone hinzu, oder lass die Seiten vorher löschen.',
  'zones.way.public':
    'Bitte die Besitzer, ihre Seiten zuerst intern zu machen, und schalte öffentliche Seiten danach aus.',
  'zones.way.reserved':
    'Lass die Namen dieser Seiten von der Liste weg, oder lass die Seiten vorher löschen.',
  'zones.way.nested':
    'Wähle eine andere Domain oder Unterebene, oder lass die Seite an dieser Adresse vorher löschen.',
  'zones.way.deleted':
    'Lass die Seiten vorher löschen. Oder schalte die Zone aus: Dann lässt sich keine ihrer Seiten öffnen, und nichts geht verloren.',
  'zones.way.app': 'Lass die Seite löschen, oder gib diesem Server eine andere Adresse.',
  'zones.way.account':
    'Lass die Seiten vorher löschen. Oder behalte das Konto und widerrufe alle seine Tokens: Dann kann kein Programm es mehr benutzen, und die Seiten bleiben.',
  'zones.backToForm': 'Zurück zum Formular',
  'zones.backToList': 'Zurück zur Liste',
  'zones.disableInstead': 'Zone stattdessen ausschalten',
};

export const messages = defineMessages(en, de, [admin]);
export type ZonesKey = ScopeKey<typeof messages>;
export const t = messages.t;
