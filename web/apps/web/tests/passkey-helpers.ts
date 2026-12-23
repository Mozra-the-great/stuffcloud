/** The browser's half of a passkey ceremony, for the unit tests: jsdom has no WebAuthn. */
import { vi } from 'vitest';
import { json, TOKENS } from './account-helpers.ts';

/** Bytes whose base64url has both characters that base64 writes in another way, and needs padding. */
export const BYTES = [0xfb, 0xff, 0xbf, 0x01] as const;
export const TEXT = '-_-_AQ';

export const buffer = (bytes: readonly number[] = BYTES): ArrayBuffer =>
  Uint8Array.from(bytes).buffer;

/** An error as the browser makes it: only its name says what happened. */
export const named = (name: string): DOMException => new DOMException('from the browser', name);

type Prompt = (options: {
  readonly publicKey: Record<string, unknown>;
  readonly signal: AbortSignal;
}) => Promise<unknown>;

/** A prompt that stays open until the page closes it. */
export const openPrompt: Prompt = ({ signal }) =>
  new Promise((_resolve, reject) => {
    signal.addEventListener('abort', () => {
      reject(named('AbortError'));
    });
  });

export function fakeWebAuthn(): {
  readonly create: ReturnType<typeof vi.fn<Prompt>>;
  readonly get: ReturnType<typeof vi.fn<Prompt>>;
} {
  const create = vi.fn<Prompt>(() => Promise.resolve(made()));
  const get = vi.fn<Prompt>(() => Promise.resolve(signed()));
  vi.stubGlobal('isSecureContext', true);
  vi.stubGlobal('PublicKeyCredential', vi.fn());
  Object.defineProperty(navigator, 'credentials', { configurable: true, value: { create, get } });
  return { create, get };
}

export function signed(userHandle: ArrayBuffer | null = buffer([1, 2, 3])): object {
  return {
    id: 'cred-1',
    type: 'public-key',
    response: {
      clientDataJSON: buffer(),
      authenticatorData: buffer([1]),
      signature: buffer([2, 2]),
      userHandle,
    },
  };
}

/** What `signed()` is for the server. */
export const SIGNED = {
  id: 'cred-1',
  type: 'public-key',
  response: {
    clientDataJSON: TEXT,
    authenticatorData: 'AQ',
    signature: 'AgI',
    userHandle: 'AQID',
  },
} as const;

export function made(more: object = { getTransports: () => ['internal', 'hybrid'] }): object {
  return {
    id: 'cred-2',
    type: 'public-key',
    response: { clientDataJSON: buffer(), attestationObject: buffer([1]), ...more },
  };
}

export const MADE = {
  id: 'cred-2',
  type: 'public-key',
  response: {
    clientDataJSON: TEXT,
    attestationObject: 'AQ',
    transports: ['internal', 'hybrid'],
  },
} as const;

export const REQUEST_OPTIONS = {
  challenge: TEXT,
  timeout: 300_000,
  rpId: 'stuff.example',
  allowCredentials: [{ type: 'public-key', id: 'AQID', transports: ['usb'] }],
  userVerification: 'required',
} as const;

export const CREATION_OPTIONS = {
  rp: { id: 'stuff.example', name: 'stuff.example' },
  user: { id: 'AQID', name: 'alice', displayName: 'alice' },
  challenge: TEXT,
  pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
  timeout: 300_000,
  excludeCredentials: [{ type: 'public-key', id: 'AQ', transports: [] }],
  authenticatorSelection: { residentKey: 'required', userVerification: 'required' },
  attestation: 'none',
} as const;

export const startedSignature = (ceremony = 'ceremony-1'): Response =>
  json({ ceremony, expires_at: '2026-12-22T12:05:00Z', public_key: REQUEST_OPTIONS });
export const startedCreation = (ceremony = 'ceremony-1'): Response =>
  json({ ceremony, expires_at: '2026-12-22T12:05:00Z', public_key: CREATION_OPTIONS });

interface Shape {
  readonly id?: string;
  readonly name?: string;
  readonly meta?: Readonly<Record<string, unknown>>;
}

export function passkey({ id = 'p1', name = 'Laptop', meta = {} }: Shape = {}): object {
  return {
    name,
    meta: {
      id,
      etag: `"${id}-1"`,
      created_at: '2026-12-01T12:00:00Z',
      updated_at: '2026-12-01T12:00:00Z',
      last_used_at: null,
      synced: false,
      rp_id: 'stuff.example',
      usable: true,
      ...meta,
    },
  };
}

export const passkeys = (...list: readonly object[]): Response => json({ passkeys: list });

export const added = (codes?: readonly string[]): Response =>
  json(
    {
      passkey: passkey(),
      csrf_token: TOKENS.third,
      recovery_codes: codes === undefined ? null : { codes, generated_at: '2026-12-22T12:00:00Z' },
    },
    201,
  );
