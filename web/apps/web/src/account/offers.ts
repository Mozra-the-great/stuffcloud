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

export interface Features {
  /** Whether the instance sends mail, so that a reset link can be asked for. */
  readonly mail: boolean;
  /** The shortest new password it takes, when it says so. */
  readonly passwordMinLength: number | undefined;
  /** Whether passkeys work at its address. */
  readonly passkeys: boolean;
  /** What the operator has named the sign-in through a provider; `undefined` when there is none. */
  readonly provider: string | undefined;
}

/** What depends on how the instance is set up; `undefined` when the server gives no usable answer. */
export async function readFeatures(session: SessionStore): Promise<Features | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/features'));
  const data: unknown = reply?.data;
  if (!isRecord(data) || typeof data['mail'] !== 'boolean') {
    return undefined;
  }
  const shortest = data['password_min_length'];
  const provider = data['oidc'];
  return {
    mail: data['mail'],
    passwordMinLength: typeof shortest === 'number' ? shortest : undefined,
    passkeys: data['passkeys'] === true,
    provider: typeof provider === 'string' ? provider : undefined,
  };
}

/** Whether somebody can put something online from here without an account (#54); without an answer nobody is sent there. */
export async function hostsAnonymously(session: SessionStore): Promise<boolean> {
  const reply = await session.ask((client) => client.GET('/api/v1/anonymous-hosting'));
  return isRecord(reply?.data) && reply.data['available'] === true;
}

/** The account of the session. */
export async function readProfile(session: SessionStore): Promise<Profile | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/account'));
  const data = reply?.data;
  return isRecord(data) && typeof data['login'] === 'string' && typeof data['role'] === 'string'
    ? (data as unknown as Profile)
    : undefined;
}

/** How many sites the account of the session has, and how many it may have (SF53). */
export interface SiteLimit {
  /** With the names that are kept for it after it deleted a site. */
  readonly used: number;
  readonly most: number;
}

/** `undefined` when the server gives no usable answer. */
export async function readSiteLimit(session: SessionStore): Promise<SiteLimit | undefined> {
  const reply = await session.ask((client) => client.GET('/api/v1/account/limits'));
  const data: unknown = reply?.data;
  if (!isRecord(data) || !isRecord(data['in_effect']) || !isRecord(data['used'])) {
    return undefined;
  }
  const { sites: most } = data['in_effect'];
  const { sites: used } = data['used'];
  return typeof most === 'number' && typeof used === 'number' ? { used, most } : undefined;
}
