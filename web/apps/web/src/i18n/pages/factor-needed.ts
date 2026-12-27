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
  'factor.orPasskey': 'Stattdessen einen Passkey verwenden',
  'factor.orLeave':
    'Du möchtest keinen? Löschen kannst du das Konto auch ohne; eine Kopie deiner Daten braucht ihn.',
  'factor.toDeletion': 'Das Konto löschen',
};

export const messages = defineMessages(en, de);
export const t = messages.t;
