import { t, type AccountKey } from '../i18n/pages/account.ts';
import type { PasskeyTrouble } from './ceremony.ts';
import type { PromptProblem } from './webauthn.ts';

/** Where a passkey was asked for: it decides what the visitor can do instead. */
export type Place = 'login' | 'second-step' | 'confirm' | 'add';

const PROBLEMS: Readonly<Record<PromptProblem, AccountKey>> = {
  insecure: 'passkey.insecure',
  unsupported: 'passkey.unsupported',
  cancelled: 'passkey.cancelled',
  'timed-out': 'passkey.timedOut',
  exists: 'passkey.exists',
  'wrong-address': 'passkey.wrongAddress',
  unable: 'passkey.unable',
};

const TROUBLES: Readonly<Record<Exclude<PasskeyTrouble['kind'], 'prompt'>, AccountKey>> = {
  'passkey-refused': 'passkey.refused',
  'no-passkey': 'passkey.none',
  'passkeys-off': 'passkey.off',
};

/** What to do instead; trying again is worth it only when the same prompt can end differently. */
const INSTEAD: Readonly<Record<Place, readonly [again: AccountKey, other: AccountKey]>> = {
  login: ['passkey.againOrPassword', 'passkey.password'],
  'second-step': ['passkey.againOrOther', 'passkey.other'],
  confirm: ['passkey.againOrConfirm', 'passkey.confirm'],
  add: ['passkey.again', 'passkey.otherDevice'],
};

const REPEATABLE: ReadonlySet<PromptProblem> = new Set<PromptProblem>(['cancelled', 'timed-out']);

/** What went wrong with a passkey, and what the visitor can do now. */
export function passkeyText(trouble: PasskeyTrouble, place: Place): string {
  const [again, other] = INSTEAD[place];
  if (trouble.kind !== 'prompt') {
    return `${t(TROUBLES[trouble.kind])} ${t(trouble.kind === 'passkey-refused' ? again : other)}`;
  }
  return `${t(PROBLEMS[trouble.problem])} ${t(REPEATABLE.has(trouble.problem) ? again : other)}`;
}
