import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the subnet tool: the source of the keys. */
export const en = {
  'subnet.mode': 'What to calculate',
  'subnet.mode.info': 'Network details',
  'subnet.mode.split': 'Split into subnets',
  'subnet.mode.summary': 'Summarise networks and ranges',
  'subnet.mode.contains': 'Is it inside?',
  'subnet.network.info': 'IP address or network',
  'subnet.network.split': 'Network to split',
  'subnet.network.contains': 'Network',
  'subnet.networkHint':
    'For example 192.0.2.0/24, 192.0.2.0/255.255.255.0 or 2001:db8::/32. An address without a prefix is a single host.',
  'subnet.splitBy': 'Split by',
  'subnet.splitBy.count': 'Number of subnets',
  'subnet.splitBy.prefix': 'Prefix length of each subnet',
  'subnet.splitValue.count': 'Number of subnets',
  'subnet.splitValue.prefix': 'New prefix length',
  'subnet.splitHint.count': 'A power of two (1, 2, 4, 8 …); at most {max} subnets are listed.',
  'subnet.splitHint.prefix':
    'A whole number, not shorter than the network’s own prefix; at most {max} subnets are listed.',
  'subnet.other': 'Address or network to check',
  'subnet.otherHint':
    'For example 192.0.2.77 or 192.0.2.128/25. An IPv4-mapped address such as ::ffff:192.0.2.77 is compared with IPv4 networks.',
  'subnet.list': 'Networks, addresses and ranges',
  'subnet.listHint':
    'One entry per line, or separated by commas: a network (192.0.2.0/25), an address, or a range (198.51.100.1-198.51.100.99). Everything after # on a line is ignored.',
  'subnet.results': 'Result',
  'subnet.col.property': 'Property',
  'subnet.col.value': 'Value',
  'subnet.col.copy': 'Copy',
  'subnet.col.index': '#',
  'subnet.col.subnet': 'Subnet',
  'subnet.col.first': 'First usable',
  'subnet.col.last': 'Last usable',
  'subnet.copyRow': 'Copy {name}',
  'subnet.none': 'none',
  'subnet.info.caption': 'Details of the network',
  'subnet.row.address': 'Address',
  'subnet.row.network': 'Network address',
  'subnet.row.cidr': 'Network (CIDR)',
  'subnet.row.netmask': 'Netmask',
  'subnet.row.wildcard': 'Wildcard mask',
  'subnet.row.broadcast': 'Broadcast address',
  'subnet.row.lastAddress': 'Last address',
  'subnet.row.first': 'First usable address',
  'subnet.row.last': 'Last usable address',
  'subnet.row.addresses': 'Addresses',
  'subnet.row.usable': 'Usable addresses',
  'subnet.row.mapped': 'IPv4-mapped IPv6 form',
  'subnet.row.ipv4': 'IPv4 form',
  'subnet.row.expanded': 'Expanded form',
  'subnet.note.hostBits': 'The address has host bits set. The network starts at {network}.',
  'subnet.note.pointToPoint4':
    'A /31 is a point-to-point link (RFC 3021): both addresses can be used and there is no broadcast address.',
  'subnet.note.host4': 'A /32 is a single host.',
  'subnet.note.noBroadcast6':
    'IPv6 has no broadcast address: every address of the network can be used.',
  'subnet.note.pointToPoint6':
    'A /127 is a point-to-point link (RFC 6164): both addresses can be used.',
  'subnet.note.host6': 'A /128 is a single address.',
  'subnet.announce.info': '{network}: {first} to {last}, {usable} usable.',
  'subnet.split.caption': 'The subnets',
  'subnet.split.count': {
    one: '{count} subnet with prefix length /{prefix}.',
    other: '{count} subnets with prefix length /{prefix}.',
  },
  'subnet.split.copy': 'Copy list of subnets',
  'subnet.split.copiedValue': 'the list of subnets',
  'subnet.split.download': 'Download as .txt',
  'subnet.split.error.empty': 'Enter a value.',
  'subnet.split.error.number': 'Enter a whole number, without a sign or leading zeros.',
  'subnet.split.error.power': 'The number of subnets must be a power of two (1, 2, 4, 8 …).',
  'subnet.split.error.range': 'The prefix length must be from {min} to {max}.',
  'subnet.split.error.tooSmall': 'This network is too small to be split into that many subnets.',
  'subnet.split.error.tooMany':
    'That makes more than {max} subnets. Choose fewer subnets or a longer prefix.',
  'subnet.sum.ipv4': 'IPv4',
  'subnet.sum.ipv6': 'IPv6',
  'subnet.sum.caption': 'Summary of the {version} entries',
  'subnet.sum.entries': 'Entries read',
  'subnet.sum.networks': 'Networks needed',
  'subnet.sum.addresses': 'Addresses covered',
  'subnet.sum.supernet': 'Smallest single network that holds everything',
  'subnet.sum.list': 'The {version} networks',
  'subnet.sum.copy': 'Copy {version} networks',
  'subnet.sum.copiedValue': 'the {version} networks',
  'subnet.sum.download': 'Download {version} networks as .txt',
  'subnet.announce.summary': {
    one: 'Summarised to {count} network.',
    other: 'Summarised to {count} networks.',
  },
  'subnet.list.error.empty': 'Enter at least one network, address or range.',
  'subnet.list.error.tooLong': 'The list is longer than {max} characters.',
  'subnet.list.error.tooMany': 'The list has more than {max} entries.',
  'subnet.list.error.line': 'Line {line}: {problem}',
  'subnet.contains.in': '{address} is inside {network}.',
  'subnet.contains.out': '{address} is not inside {network}.',
  'subnet.contains.same': '{other} is the same network as {network}.',
  'subnet.contains.inside': '{other} is inside {network}.',
  'subnet.contains.around': '{other} contains {network}.',
  'subnet.contains.apart': '{other} and {network} do not overlap.',
  'subnet.contains.mapped':
    'One side is IPv4 and the other IPv6, so the IPv4 side was compared in its IPv4-mapped form (::ffff:a.b.c.d).',
  'subnet.error.empty': 'Enter an IP address or a network.',
  'subnet.error.tooLong': 'This is too long for an address.',
  'subnet.error.characters': 'This contains characters that do not belong in an IP address.',
  'subnet.error.ipv4Octets': 'An IPv4 address has four numbers separated by dots, like 192.0.2.1.',
  'subnet.error.ipv4Range': 'Each number of an IPv4 address is from 0 to 255.',
  'subnet.error.ipv4Zero':
    'Write the numbers of an IPv4 address without leading zeros: 010 could mean 8 or 10.',
  'subnet.error.ipv6Zone': 'Leave out the zone, the part after the % sign.',
  'subnet.error.ipv6Colons':
    'IPv6 groups are separated by single colons, and :: may appear only once.',
  'subnet.error.ipv6Groups':
    'An IPv6 address has eight groups; :: stands for the groups that are zero.',
  'subnet.error.ipv6Group': 'Each IPv6 group has one to four hexadecimal digits.',
  'subnet.error.ipv6Ipv4':
    'Only the last 32 bits can be written as an IPv4 address, like ::ffff:192.0.2.1.',
  'subnet.error.slash': 'Use one slash only: address/prefix.',
  'subnet.error.prefix':
    'The prefix length is a whole number from 0 to 32 (IPv4) or from 0 to 128 (IPv6).',
  'subnet.error.mask':
    'This is not a netmask: its one bits must all come first, like 255.255.255.0.',
  'subnet.error.rangeOrder': 'The start of a range must not be after its end.',
  'subnet.error.rangeVersion': 'Both ends of a range must be of the same kind, IPv4 or IPv6.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'subnet.mode': 'Was berechnet werden soll',
  'subnet.mode.info': 'Netz-Details',
  'subnet.mode.split': 'In Subnetze teilen',
  'subnet.mode.summary': 'Netze und Bereiche zusammenfassen',
  'subnet.mode.contains': 'Liegt es darin?',
  'subnet.network.info': 'IP-Adresse oder Netz',
  'subnet.network.split': 'Netz, das geteilt wird',
  'subnet.network.contains': 'Netz',
  'subnet.networkHint':
    'Zum Beispiel 192.0.2.0/24, 192.0.2.0/255.255.255.0 oder 2001:db8::/32. Eine Adresse ohne Präfix ist ein einzelner Host.',
  'subnet.splitBy': 'Teilen nach',
  'subnet.splitBy.count': 'Anzahl der Subnetze',
  'subnet.splitBy.prefix': 'Präfixlänge jedes Subnetzes',
  'subnet.splitValue.count': 'Anzahl der Subnetze',
  'subnet.splitValue.prefix': 'Neue Präfixlänge',
  'subnet.splitHint.count':
    'Eine Zweierpotenz (1, 2, 4, 8 …); höchstens {max} Subnetze werden aufgelistet.',
  'subnet.splitHint.prefix':
    'Eine ganze Zahl, nicht kürzer als das Präfix des Netzes; höchstens {max} Subnetze werden aufgelistet.',
  'subnet.other': 'Adresse oder Netz zum Prüfen',
  'subnet.otherHint':
    'Zum Beispiel 192.0.2.77 oder 192.0.2.128/25. Eine IPv4-gemappte Adresse wie ::ffff:192.0.2.77 wird mit IPv4-Netzen verglichen.',
  'subnet.list': 'Netze, Adressen und Bereiche',
  'subnet.listHint':
    'Ein Eintrag pro Zeile oder durch Kommas getrennt: ein Netz (192.0.2.0/25), eine Adresse oder ein Bereich (198.51.100.1-198.51.100.99). Alles hinter # in einer Zeile wird ignoriert.',
  'subnet.results': 'Ergebnis',
  'subnet.col.property': 'Eigenschaft',
  'subnet.col.value': 'Wert',
  'subnet.col.copy': 'Kopieren',
  'subnet.col.index': 'Nr.',
  'subnet.col.subnet': 'Subnetz',
  'subnet.col.first': 'Erste nutzbare',
  'subnet.col.last': 'Letzte nutzbare',
  'subnet.copyRow': '{name} kopieren',
  'subnet.none': 'keine',
  'subnet.info.caption': 'Details des Netzes',
  'subnet.row.address': 'Adresse',
  'subnet.row.network': 'Netzadresse',
  'subnet.row.cidr': 'Netz (CIDR)',
  'subnet.row.netmask': 'Netzmaske',
  'subnet.row.wildcard': 'Wildcard-Maske',
  'subnet.row.broadcast': 'Broadcast-Adresse',
  'subnet.row.lastAddress': 'Letzte Adresse',
  'subnet.row.first': 'Erste nutzbare Adresse',
  'subnet.row.last': 'Letzte nutzbare Adresse',
  'subnet.row.addresses': 'Adressen',
  'subnet.row.usable': 'Nutzbare Adressen',
  'subnet.row.mapped': 'IPv4-gemappte IPv6-Form',
  'subnet.row.ipv4': 'IPv4-Form',
  'subnet.row.expanded': 'Ausgeschriebene Form',
  'subnet.note.hostBits': 'Die Adresse hat gesetzte Host-Bits. Das Netz beginnt bei {network}.',
  'subnet.note.pointToPoint4':
    'Ein /31 ist eine Punkt-zu-Punkt-Verbindung (RFC 3021): beide Adressen sind nutzbar, und es gibt keine Broadcast-Adresse.',
  'subnet.note.host4': 'Ein /32 ist ein einzelner Host.',
  'subnet.note.noBroadcast6':
    'IPv6 hat keine Broadcast-Adresse: Jede Adresse des Netzes ist nutzbar.',
  'subnet.note.pointToPoint6':
    'Ein /127 ist eine Punkt-zu-Punkt-Verbindung (RFC 6164): beide Adressen sind nutzbar.',
  'subnet.note.host6': 'Ein /128 ist eine einzelne Adresse.',
  'subnet.announce.info': '{network}: {first} bis {last}, {usable} nutzbar.',
  'subnet.split.caption': 'Die Subnetze',
  'subnet.split.count': {
    one: '{count} Subnetz mit Präfixlänge /{prefix}.',
    other: '{count} Subnetze mit Präfixlänge /{prefix}.',
  },
  'subnet.split.copy': 'Liste der Subnetze kopieren',
  'subnet.split.copiedValue': 'die Liste der Subnetze',
  'subnet.split.download': 'Als .txt herunterladen',
  'subnet.split.error.empty': 'Gib einen Wert ein.',
  'subnet.split.error.number': 'Gib eine ganze Zahl ein, ohne Vorzeichen und ohne führende Nullen.',
  'subnet.split.error.power': 'Die Anzahl der Subnetze muss eine Zweierpotenz sein (1, 2, 4, 8 …).',
  'subnet.split.error.range': 'Die Präfixlänge muss zwischen {min} und {max} liegen.',
  'subnet.split.error.tooSmall':
    'Dieses Netz ist zu klein, um in so viele Subnetze geteilt zu werden.',
  'subnet.split.error.tooMany':
    'Das ergibt mehr als {max} Subnetze. Wähle weniger Subnetze oder ein längeres Präfix.',
  'subnet.sum.ipv4': 'IPv4',
  'subnet.sum.ipv6': 'IPv6',
  'subnet.sum.caption': 'Zusammenfassung der {version}-Einträge',
  'subnet.sum.entries': 'Gelesene Einträge',
  'subnet.sum.networks': 'Nötige Netze',
  'subnet.sum.addresses': 'Abgedeckte Adressen',
  'subnet.sum.supernet': 'Kleinstes einzelnes Netz, das alles enthält',
  'subnet.sum.list': 'Die {version}-Netze',
  'subnet.sum.copy': '{version}-Netze kopieren',
  'subnet.sum.copiedValue': 'die {version}-Netze',
  'subnet.sum.download': '{version}-Netze als .txt herunterladen',
  'subnet.announce.summary': {
    one: 'Zu {count} Netz zusammengefasst.',
    other: 'Zu {count} Netzen zusammengefasst.',
  },
  'subnet.list.error.empty': 'Gib mindestens ein Netz, eine Adresse oder einen Bereich ein.',
  'subnet.list.error.tooLong': 'Die Liste ist länger als {max} Zeichen.',
  'subnet.list.error.tooMany': 'Die Liste hat mehr als {max} Einträge.',
  'subnet.list.error.line': 'Zeile {line}: {problem}',
  'subnet.contains.in': '{address} liegt in {network}.',
  'subnet.contains.out': '{address} liegt nicht in {network}.',
  'subnet.contains.same': '{other} ist dasselbe Netz wie {network}.',
  'subnet.contains.inside': '{other} liegt in {network}.',
  'subnet.contains.around': '{other} enthält {network}.',
  'subnet.contains.apart': '{other} und {network} überlappen sich nicht.',
  'subnet.contains.mapped':
    'Eine Seite ist IPv4, die andere IPv6; deshalb wurde die IPv4-Seite in ihrer IPv4-gemappten Form (::ffff:a.b.c.d) verglichen.',
  'subnet.error.empty': 'Gib eine IP-Adresse oder ein Netz ein.',
  'subnet.error.tooLong': 'Das ist zu lang für eine Adresse.',
  'subnet.error.characters': 'Das enthält Zeichen, die nicht in eine IP-Adresse gehören.',
  'subnet.error.ipv4Octets':
    'Eine IPv4-Adresse besteht aus vier Zahlen, durch Punkte getrennt, wie 192.0.2.1.',
  'subnet.error.ipv4Range': 'Jede Zahl einer IPv4-Adresse liegt zwischen 0 und 255.',
  'subnet.error.ipv4Zero':
    'Schreibe die Zahlen einer IPv4-Adresse ohne führende Nullen: 010 könnte 8 oder 10 heißen.',
  'subnet.error.ipv6Zone': 'Lass die Zone weg, also den Teil hinter dem %-Zeichen.',
  'subnet.error.ipv6Colons':
    'IPv6-Gruppen werden durch einzelne Doppelpunkte getrennt, und :: darf nur einmal vorkommen.',
  'subnet.error.ipv6Groups':
    'Eine IPv6-Adresse hat acht Gruppen; :: steht für die Gruppen, die null sind.',
  'subnet.error.ipv6Group': 'Jede IPv6-Gruppe hat ein bis vier hexadezimale Ziffern.',
  'subnet.error.ipv6Ipv4':
    'Nur die letzten 32 Bit dürfen als IPv4-Adresse geschrieben werden, wie ::ffff:192.0.2.1.',
  'subnet.error.slash': 'Nimm nur einen Schrägstrich: Adresse/Präfix.',
  'subnet.error.prefix':
    'Die Präfixlänge ist eine ganze Zahl von 0 bis 32 (IPv4) oder von 0 bis 128 (IPv6).',
  'subnet.error.mask':
    'Das ist keine Netzmaske: Ihre Einsen müssen alle vorn stehen, wie 255.255.255.0.',
  'subnet.error.rangeOrder': 'Der Anfang eines Bereichs darf nicht nach seinem Ende liegen.',
  'subnet.error.rangeVersion':
    'Beide Enden eines Bereichs müssen von derselben Art sein, IPv4 oder IPv6.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
