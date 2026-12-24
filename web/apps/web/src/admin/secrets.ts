import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../account/answers.ts';
import type { SessionStore } from '../account/session.ts';
import { refusalOf, type Refusal } from '../account/desk/lists.ts';
import { t, type AdminKey } from '../i18n/pages/admin.ts';

/** Stored secrets (#152, ADR 0010): what the server says about them, which is never what they are. */

export type Unavailable = components['schemas']['Unavailable'];
export type SecretsStatus = components['schemas']['SecretsStatus'];

const REASONS: Readonly<Record<Unavailable, AdminKey>> = {
  key_not_configured: 'admin.secrets.noKey',
  key_invalid: 'admin.secrets.keyInvalid',
  key_missing: 'admin.secrets.keyMissing',
  cannot_decrypt: 'admin.secrets.cannotDecrypt',
};

/** Why secrets cannot be stored, or why one cannot be used; a reason this page does not know is still one. */
export function reasonText(reason: unknown): string {
  const known = Object.entries(REASONS).find(([name]) => name === reason);
  return t(known === undefined ? 'admin.secrets.unusable' : known[1]);
}

/** A secret the server keeps for a field. */
export interface StoredSecret {
  readonly setAt: Date | undefined;
  /** Why it cannot be used; `undefined` when it can. */
  readonly problem: (() => string) | undefined;
}

/** What `meta.secrets` of a resource says about `field`. */
export function storedSecret(
  data: Readonly<Record<string, unknown>>,
  field: string,
): StoredSecret | undefined {
  const meta = data['meta'];
  const secrets = isRecord(meta) ? meta['secrets'] : undefined;
  const secret = isRecord(secrets) ? secrets[field] : undefined;
  if (!isRecord(secret)) {
    return undefined;
  }
  const setAt = new Date(String(secret['set_at']));
  return {
    setAt: Number.isNaN(setAt.getTime()) ? undefined : setAt,
    problem: secret['state'] === 'available' ? undefined : () => reasonText(secret['reason']),
  };
}

function isStatus(data: unknown): data is SecretsStatus {
  return (
    isRecord(data) &&
    typeof data['writable'] === 'boolean' &&
    Array.isArray(data['keys']) &&
    Array.isArray(data['unavailable'])
  );
}

export type StatusResult = { readonly kind: 'read'; readonly status: SecretsStatus } | Refusal;

export async function readSecrets(session: SessionStore): Promise<StatusResult> {
  const reply = await session.ask((client) => client.GET('/api/v1/admin/secrets'));
  const data: unknown = reply?.data;
  return isStatus(data) ? { kind: 'read', status: data } : refusalOf(reply);
}

/** How many stored secrets are under a key that is there but not the active one. */
export function outdated({ active_key: active, keys }: SecretsStatus): number {
  return keys
    .filter(({ id, configured }) => configured && id !== active)
    .reduce((sum, { secrets }) => sum + secrets, 0);
}

export type RewrapResult =
  | { readonly kind: 'done'; readonly rewrapped: number; readonly failed: number }
  /** The key is gone since the page was opened. */
  | { readonly kind: 'no-key' }
  | Refusal;

/** Encrypts every stored secret again with the active key; `dryRun` only counts them. */
export async function rewrapSecrets(session: SessionStore, dryRun: boolean): Promise<RewrapResult> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/admin/secrets/rewrap', {
      params: dryRun ? { query: { dry_run: true } } : {},
    }),
  );
  if (isProblem(reply?.error, 'secrets-not-configured')) {
    return { kind: 'no-key' };
  }
  const data: unknown = reply?.data;
  return isRecord(data) &&
    typeof data['rewrapped'] === 'number' &&
    typeof data['failed'] === 'number'
    ? { kind: 'done', rewrapped: data['rewrapped'], failed: data['failed'] }
    : refusalOf(reply);
}

const PLACES: Readonly<Record<string, AdminKey>> = {
  'settings / smtp / password': 'admin.secrets.smtp',
  'settings / oidc / client_secret': 'admin.secrets.oidc',
};

/** The place of a stored secret in words. */
export function placeText({ kind, key, field }: SecretsStatus['unavailable'][number]): string {
  const place = [kind, key, field].join(' / ');
  const known = Object.entries(PLACES).find(([name]) => name === place);
  return known === undefined ? place : t(known[1]);
}
