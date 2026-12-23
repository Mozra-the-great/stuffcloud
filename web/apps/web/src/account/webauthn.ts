import type { components } from '@stuffcloud/api-client';
import { isRecord } from './answers.ts';

/**
 * The browser's half of a passkey ceremony (#34, ADR 0031): the options of the server as `navigator.credentials`
 * takes them, its answer as the server takes it, and why there was none. The conversions are written here and
 * not left to `toJSON()`: older browsers have none, and password managers that answer in place of the browser
 * often leave it out. Nothing is kept: a challenge and an answer pass through.
 */

type Schemas = components['schemas'];

/** Why the browser gave no passkey. */
export type PromptProblem =
  /** This page was not loaded over a secure connection. */
  | 'insecure'
  /** The browser has no WebAuthn. */
  | 'unsupported'
  /** The prompt was closed, or the device has no passkey for this server: the browser does not say which. */
  | 'cancelled'
  | 'timed-out'
  /** The device has a passkey of this account already. */
  | 'exists'
  /** The address of the page is not the one the server makes passkeys for. */
  | 'wrong-address'
  /** The device cannot do what is asked, for example it has no PIN, fingerprint or face. */
  | 'unable';

export type Prompted<Answer> =
  { readonly answer: Answer } | { readonly answer?: never; readonly problem: PromptProblem };

/** What keeps this browser from using passkeys here at all; `undefined` when nothing does. */
export function passkeyObstacle(): 'insecure' | 'unsupported' | undefined {
  // First: without a secure connection a browser hides WebAuthn, which is not its fault.
  if (!window.isSecureContext) {
    return 'insecure';
  }
  return 'PublicKeyCredential' in window ? undefined : 'unsupported';
}

function decode(text: string): Uint8Array<ArrayBuffer> {
  const binary = atob(text.replaceAll('-', '+').replaceAll('_', '/'));
  return Uint8Array.from(binary, (char) => char.charCodeAt(0));
}

function encode(bytes: ArrayBuffer): string {
  const binary = Array.from(new Uint8Array(bytes), (byte) => String.fromCharCode(byte)).join('');
  return btoa(binary).replaceAll('+', '-').replaceAll('/', '_').replaceAll('=', '');
}

function references(
  list: readonly Schemas['CredentialReference'][],
): PublicKeyCredentialDescriptor[] {
  return list.map((one) => ({
    type: 'public-key',
    id: decode(one.id),
    transports: one.transports as AuthenticatorTransport[],
  }));
}

const PROBLEMS: ReadonlyMap<unknown, PromptProblem> = new Map([
  ['NotAllowedError', 'cancelled'],
  ['AbortError', 'cancelled'],
  ['InvalidStateError', 'exists'],
  ['SecurityError', 'wrong-address'],
]);

/** Why the prompt was closed, when it was the time. */
const LATE = Symbol('late');

/**
 * Runs one prompt of the browser. It is closed after `wait` milliseconds, which has to be before the server
 * forgets the ceremony: a passkey made after that would be on the device and not in the account. `leave` closes
 * it when the page no longer waits.
 */
async function prompt<Answer>(
  run: (signal: AbortSignal) => Promise<Answer | undefined>,
  wait: number,
  leave: AbortSignal,
): Promise<Prompted<Answer>> {
  const obstacle = passkeyObstacle();
  if (obstacle !== undefined) {
    return { problem: obstacle };
  }
  const closing = new AbortController();
  const close = (): void => {
    closing.abort();
  };
  const timer = setTimeout(() => {
    closing.abort(LATE);
  }, wait);
  leave.addEventListener('abort', close);
  try {
    const answer = leave.aborted ? undefined : await run(closing.signal);
    return answer === undefined ? { problem: 'cancelled' } : { answer };
  } catch (error) {
    // The browser says "not allowed" for its own time limit too, so the clock is kept here.
    if (closing.signal.reason === LATE) {
      return { problem: 'timed-out' };
    }
    return { problem: PROBLEMS.get(isRecord(error) ? error['name'] : undefined) ?? 'unable' };
  } finally {
    clearTimeout(timer);
    leave.removeEventListener('abort', close);
  }
}

/** Has the device make a passkey (`navigator.credentials.create`). */
export function promptNew(
  options: Schemas['CreationOptions'],
  wait: number,
  leave: AbortSignal,
): Promise<Prompted<Schemas['NewCredential']>> {
  return prompt(
    async (signal) => {
      const made = (await navigator.credentials.create({
        signal,
        publicKey: {
          ...(options as unknown as PublicKeyCredentialCreationOptions),
          challenge: decode(options.challenge),
          user: { ...options.user, id: decode(options.user.id) },
          excludeCredentials: references(options.excludeCredentials),
        },
      })) as PublicKeyCredential | null;
      if (made === null) {
        return undefined;
      }
      const response = made.response as AuthenticatorAttestationResponse;
      return {
        id: made.id,
        type: made.type,
        response: {
          clientDataJSON: encode(response.clientDataJSON),
          attestationObject: encode(response.attestationObject),
          // Not in every browser; without it a later prompt offers every kind of device.
          transports: 'getTransports' in response ? response.getTransports() : [],
        },
      };
    },
    wait,
    leave,
  );
}

/** Has the device sign with a passkey (`navigator.credentials.get`). */
export function promptSignature(
  options: Schemas['RequestOptions'],
  wait: number,
  leave: AbortSignal,
): Promise<Prompted<Schemas['SignedCredential']>> {
  return prompt(
    async (signal) => {
      const signed = (await navigator.credentials.get({
        signal,
        publicKey: {
          ...(options as unknown as PublicKeyCredentialRequestOptions),
          challenge: decode(options.challenge),
          allowCredentials: references(options.allowCredentials),
        },
      })) as PublicKeyCredential | null;
      if (signed === null) {
        return undefined;
      }
      const response = signed.response as AuthenticatorAssertionResponse;
      const user = encode(response.userHandle ?? new ArrayBuffer(0));
      return {
        id: signed.id,
        type: signed.type,
        response: {
          clientDataJSON: encode(response.clientDataJSON),
          authenticatorData: encode(response.authenticatorData),
          signature: encode(response.signature),
          // Some devices send an empty handle for none.
          userHandle: user === '' ? null : user,
        },
      };
    },
    wait,
    leave,
  );
}
