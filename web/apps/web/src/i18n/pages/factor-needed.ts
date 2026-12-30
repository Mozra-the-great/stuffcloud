import { defineMessages } from '../scope.ts';
import type { Message } from '../types.ts';

/**
 * English texts about a second factor that the server asks for (`src/account/factor-needed`, ADR 0077): the source of
 * the keys. Few accounts ever see them, so they are not in the catalogue that every page of the account loads.
 */
export const en = {
  'factor.needed':
    'This server asks for a second factor for your account. Set one up to go on; until then nothing else of your account works, and your API tokens wait too.',
  'factor.neededAfter':
    'This server asks for a second factor for your account. Without this one you can only set up a new one, and your API tokens do nothing until then.',
  'factor.until':
    'You have time until {date}. After that the account is locked until an admin of this server releases it.',
  'factor.untilAfter':
    'You then have time for a new one until {date}. After that the account is locked until an admin of this server releases it.',
  'factor.over': 'The time for it is over: set one up now.',
  'factor.overAfter':
    'The time for it was used up before: without this one the account is locked at once, until an admin of this server releases it. Add another one first.',
  'factor.lockedTitle': 'This account is locked',
  'factor.lockedWhat':
    'This server asks for a second factor for your account, and the time for setting one up is over. Ask an admin of this server to release the account; then you have time for it again. Until then you can only sign out.',
  'factor.lockedStays': 'Nothing was deleted, and your sites stay online.',
  'factor.orPasskey': 'Use a passkey instead',
  'factor.orLeave':
    'You do not want one? The account can be deleted without it; a copy of your data needs it.',
  'factor.toDeletion': 'Delete the account',
} as const satisfies Readonly<Record<string, Message>>;

/** The same texts in German. */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'factor.needed':
    'Dieser Server verlangt einen zweiten Faktor für dein Konto. Richte einen ein, um weiterzumachen; bis dahin geht sonst nichts mit deinem Konto, und deine API-Tokens warten auch.',
  'factor.neededAfter':
    'Dieser Server verlangt einen zweiten Faktor für dein Konto. Ohne diesen kannst du nur einen neuen einrichten, und deine API-Tokens tun bis dahin nichts.',
  'factor.until':
    'Du hast Zeit bis {date}. Danach ist das Konto gesperrt, bis ein Admin dieses Servers es freigibt.',
  'factor.untilAfter':
    'Dann hast du Zeit für einen neuen bis {date}. Danach ist das Konto gesperrt, bis ein Admin dieses Servers es freigibt.',
  'factor.over': 'Die Zeit dafür ist abgelaufen: Richte jetzt einen ein.',
  'factor.overAfter':
    'Die Zeit dafür war schon aufgebraucht: Ohne diesen ist das Konto sofort gesperrt, bis ein Admin dieses Servers es freigibt. Füge zuerst einen anderen hinzu.',
  'factor.lockedTitle': 'Dieses Konto ist gesperrt',
  'factor.lockedWhat':
    'Dieser Server verlangt einen zweiten Faktor für dein Konto, und die Zeit zum Einrichten ist abgelaufen. Bitte einen Admin dieses Servers, das Konto freizugeben; dann hast du wieder Zeit dafür. Bis dahin kannst du dich nur abmelden.',
  'factor.lockedStays': 'Es wurde nichts gelöscht, und deine Seiten bleiben online.',
  'factor.orPasskey': 'Stattdessen einen Passkey verwenden',
  'factor.orLeave':
    'Du möchtest keinen? Löschen kannst du das Konto auch ohne; eine Kopie deiner Daten braucht ihn.',
  'factor.toDeletion': 'Das Konto löschen',
};

export const messages = defineMessages(en, de);
export const t = messages.t;
