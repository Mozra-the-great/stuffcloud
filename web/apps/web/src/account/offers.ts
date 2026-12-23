import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from './answers.ts';
import type { SessionStore } from './session.ts';

/** What the instance offers a visitor without a session, and the profile of one with a session. */

export type SignupMode = components['schemas']['SignupMode'];
export type Profile = components['schemas']['AccountProfile'];

const MODES: readonly unknown[] = ['open', 'invite-only', 'oidc-only'] satisfies SignupMode[];

/** Who may register; `undefined` when the server gives no usable answer. */
export async function signupMode(session: SessionStore): Promise<SignupMode | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/settings/signup'));
  // A group that was never written has its default (docs/api/problems.md, not-found).
  if (isProblem(reply?.error, 'not-found')) {
    return 'invite-only';
  }
  const mode = isRecord(reply?.data) ? reply.data['mode'] : undefined;
  return MODES.includes(mode) ? (mode as SignupMode) : undefined;
}

/** Whether the instance sends mail, so that a reset link can be asked for. */
export async function sendsMail(session: SessionStore): Promise<boolean | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/features'));
  const mail = isRecord(reply?.data) ? reply.data['mail'] : undefined;
  return typeof mail === 'boolean' ? mail : undefined;
}

/** The account of the session. */
export async function readProfile(session: SessionStore): Promise<Profile | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/account'));
  const data = reply?.data;
  return isRecord(data) && typeof data['login'] === 'string' && typeof data['role'] === 'string'
    ? (data as unknown as Profile)
    : undefined;
}
