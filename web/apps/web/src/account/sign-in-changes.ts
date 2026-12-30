import type { components } from '@stuffcloud/api-client';
import type { AccountKey } from '../i18n/pages/account.ts';
import { isRecord } from './answers.ts';
import type { SessionStore } from './session.ts';

/** The last changes to the ways the account is signed in to and to its API tokens (ADR 0040, ADR 0042), as the account page shows them. */

type Kind = components['schemas']['SignInChange'];

const TEXTS: Readonly<Record<Kind, AccountKey>> = {
  passkey_added: 'changes.passkeyAdded',
  passkey_removed: 'changes.passkeyRemoved',
  totp_on: 'changes.totpOn',
  totp_off: 'changes.totpOff',
  recovery_codes_renewed: 'changes.codesRenewed',
  password_changed: 'changes.passwordChanged',
  password_reset: 'changes.passwordReset',
  second_factor_reset: 'changes.factorReset',
  api_token_created: 'changes.tokenCreated',
  api_token_changed: 'changes.tokenChanged',
  service_token_created: 'changes.serviceTokenCreated',
  service_token_changed: 'changes.serviceTokenChanged',
  provider_linked: 'changes.providerLinked',
  provider_unlinked: 'changes.providerUnlinked',
  provider_only_on: 'changes.providerOnlyOn',
  provider_only_off: 'changes.providerOnlyOff',
};

/** One kind of change with its times. */
export interface ChangeGroup {
  readonly text: AccountKey;
  /** Newest first, never empty. */
  readonly times: readonly Date[];
}

/**
 * The changes by kind, the kind that changed last first: one line each, so that repeating one change
 * pushes no other one out of sight. `undefined` when the server gives no usable answer.
 */
export async function readSignInChanges(
  session: SessionStore,
): Promise<readonly ChangeGroup[] | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/account/sign-in-changes'));
  const data: unknown = reply?.data;
  const changes = isRecord(data) ? data['changes'] : undefined;
  if (!Array.isArray(changes)) {
    return undefined;
  }
  const groups = new Map<AccountKey, Date[]>();
  for (const change of changes as readonly unknown[]) {
    const kind = isRecord(change) ? change['kind'] : undefined;
    const at = new Date(String(isRecord(change) ? change['at'] : undefined));
    if (typeof kind !== 'string' || !Object.hasOwn(TEXTS, kind) || Number.isNaN(at.getTime())) {
      // Part of a list would look like all of it.
      return undefined;
    }
    const text = TEXTS[kind as Kind];
    groups.set(text, [...(groups.get(text) ?? []), at]);
  }
  return [...groups].map(([text, times]) => ({ text, times }));
}
