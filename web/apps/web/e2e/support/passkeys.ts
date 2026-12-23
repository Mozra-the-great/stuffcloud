import type { Page } from '@playwright/test';
import type { components } from '@stuffcloud/api-client';

// Passkeys in the end-to-end tests (#34, ADR 0031). Chromium has virtual authenticators, so the real
// `navigator.credentials` answers there (`virtualAuthenticator`). Firefox has none: `stubPasskeys` stands in
// at the edge, in both browsers. The API is the mock in either case. It checks which ceremony an answer
// belongs to, its challenge, its origin and that the passkey is known; it does NOT check a signature, a
// signature counter or the flags of the authenticator. Those are the tests of `crates/passkey` and `crates/app`.

type Schemas = components['schemas'];

/** The time every ceremony gets. */
export const CEREMONY_MS = 300_000;

/** What the mock knows of a passkey besides its document. */
export interface KnownPasskey {
  readonly credential: string;
  readonly document: {
    readonly name: string;
    readonly meta: Schemas['PasskeyMeta'];
  };
}

export function knownPasskey(
  number: number,
  name: string,
  credential: string,
  meta: Partial<Schemas['PasskeyMeta']> = {},
): KnownPasskey {
  return {
    credential,
    document: {
      name,
      meta: {
        id: number.toString(16).padStart(32, '0'),
        etag: `"passkey-${String(number)}"`,
        created_at: '2026-12-01T12:00:00Z',
        updated_at: '2026-12-01T12:00:00Z',
        last_used_at: null,
        synced: false,
        rp_id: 'stuff.example',
        usable: true,
        ...meta,
      },
    },
  };
}

/** Whether the browser signed this challenge for this page and this purpose. */
export function answersCeremony(
  clientDataJSON: string,
  expected: { readonly type: string; readonly challenge: string; readonly origin: string },
): boolean {
  const data = JSON.parse(Buffer.from(clientDataJSON, 'base64url').toString()) as typeof expected;
  return (
    data.type === expected.type &&
    data.challenge === expected.challenge &&
    data.origin === expected.origin
  );
}

/** The id of the passkey that the stub makes and signs with. */
export const STUB_CREDENTIAL = Buffer.from('stub-passkey').toString('base64url');

/** `answer`, `wait` (the prompt stays open) or the name of the error the browser throws. */
type StubMode = 'answer' | 'wait' | 'NotAllowedError' | 'InvalidStateError';

interface StubState {
  mode: string;
  prompts: number;
  closed: number;
}

type StubbedWindow = Window & { passkeyStub: StubState };

/** Puts a stub in the place of `navigator.credentials`, for every document the page loads. */
export async function stubPasskeys(page: Page): Promise<void> {
  await page.addInitScript((credential) => {
    const state: StubState = { mode: 'answer', prompts: 0, closed: 0 };
    (window as unknown as StubbedWindow).passkeyStub = state;
    const buffer = (text: string): ArrayBuffer => new TextEncoder().encode(text).buffer;
    const base64url = (bytes: Uint8Array): string =>
      btoa(String.fromCharCode(...bytes))
        .replaceAll('+', '-')
        .replaceAll('/', '_')
        .replaceAll('=', '');
    const answer = async (
      type: string,
      options: { readonly publicKey?: { challenge: BufferSource }; readonly signal?: AbortSignal },
      more: object,
    ): Promise<unknown> => {
      state.prompts += 1;
      if (state.mode === 'wait') {
        await new Promise((_resolve, reject) => {
          options.signal?.addEventListener('abort', () => {
            state.closed += 1;
            reject(new DOMException('stub', 'AbortError'));
          });
        });
      }
      if (state.mode !== 'answer') {
        throw new DOMException('stub', state.mode);
      }
      const client = {
        type,
        challenge: base64url(options.publicKey?.challenge as Uint8Array),
        origin: window.location.origin,
      };
      return {
        id: credential,
        type: 'public-key',
        response: { clientDataJSON: buffer(JSON.stringify(client)), ...more },
      };
    };
    Object.defineProperty(navigator, 'credentials', {
      value: {
        create: (options: CredentialCreationOptions) =>
          answer('webauthn.create', options, {
            attestationObject: buffer('attestation'),
            getTransports: () => ['internal'],
          }),
        get: (options: CredentialRequestOptions) =>
          answer('webauthn.get', options, {
            authenticatorData: buffer('data'),
            signature: buffer('signature'),
            userHandle: null,
          }),
      },
    });
  }, STUB_CREDENTIAL);
}

/** How the stub answers from now on, until the page is loaded again. */
export async function setStub(page: Page, mode: StubMode): Promise<void> {
  await page.evaluate((next) => {
    (window as unknown as StubbedWindow).passkeyStub.mode = next;
  }, mode);
}

/** How many prompts the page has opened, and how many of them it closed itself. */
export function stubState(page: Page): Promise<StubState> {
  return page.evaluate(() => ({ ...(window as unknown as StubbedWindow).passkeyStub }));
}

/** Takes WebAuthn away: a browser that has none, or a page that was not loaded over a secure connection. */
export async function withoutPasskeys(page: Page, why: 'unsupported' | 'insecure'): Promise<void> {
  await page.addInitScript((reason) => {
    if (reason === 'insecure') {
      Object.defineProperty(window, 'isSecureContext', { value: false });
    } else {
      Reflect.deleteProperty(window, 'PublicKeyCredential');
    }
  }, why);
}

export interface VirtualAuthenticator {
  /** Whether the person confirms (PIN, fingerprint) at the next prompts. */
  readonly verify: (yes: boolean) => Promise<void>;
  /** How many passkeys are on the device. */
  readonly count: () => Promise<number>;
}

/** A platform authenticator of Chromium with a screen lock. Its passkeys are for `localhost`. */
export async function virtualAuthenticator(page: Page): Promise<VirtualAuthenticator> {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('WebAuthn.enable');
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      transport: 'internal',
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  return {
    verify: async (isUserVerified) => {
      await cdp.send('WebAuthn.setUserVerified', { authenticatorId, isUserVerified });
    },
    count: async () =>
      (await cdp.send('WebAuthn.getCredentials', { authenticatorId })).credentials.length,
  };
}
