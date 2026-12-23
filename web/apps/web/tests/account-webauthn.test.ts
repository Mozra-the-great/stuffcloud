import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  passkeyObstacle,
  promptNew,
  promptSignature,
  type PromptProblem,
} from '../src/account/webauthn.ts';
import {
  BYTES,
  CREATION_OPTIONS,
  fakeWebAuthn,
  MADE,
  made,
  named,
  openPrompt,
  REQUEST_OPTIONS,
  SIGNED,
  signed,
} from './passkey-helpers.ts';

type NewOptions = Parameters<typeof promptNew>[0];

const never = (): AbortSignal => new AbortController().signal;
const create = (wait = 60_000, leave = never()): ReturnType<typeof promptNew> =>
  promptNew(CREATION_OPTIONS as unknown as NewOptions, wait, leave);
const get = (wait = 60_000, leave = never()): ReturnType<typeof promptSignature> =>
  promptSignature(REQUEST_OPTIONS, wait, leave);
const bytes = (value: unknown): number[] => [...(value as Uint8Array)];

let browser: ReturnType<typeof fakeWebAuthn>;

beforeEach(() => {
  browser = fakeWebAuthn();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('passkeyObstacle', () => {
  it('names what is missing, the secure connection first', () => {
    expect(passkeyObstacle()).toBeUndefined();
    vi.stubGlobal('isSecureContext', false);
    expect(passkeyObstacle()).toBe('insecure');
    vi.unstubAllGlobals();
    expect(passkeyObstacle()).toBe('insecure');
    vi.stubGlobal('isSecureContext', true);
    expect(passkeyObstacle()).toBe('unsupported');
  });

  it.each([create, get])('keeps the browser from being asked', async (ask) => {
    vi.stubGlobal('isSecureContext', false);
    await expect(ask()).resolves.toEqual({ problem: 'insecure' });
    expect(browser.create).not.toHaveBeenCalled();
    expect(browser.get).not.toHaveBeenCalled();
  });
});

describe('promptSignature', () => {
  it('hands the options over as bytes and the answer back as text', async () => {
    await expect(get()).resolves.toEqual({ answer: SIGNED });
    const { publicKey, signal } = browser.get.mock.calls[0]?.[0] ?? {};
    expect(signal?.aborted).toBe(false);
    expect(publicKey).toMatchObject({
      rpId: 'stuff.example',
      timeout: 300_000,
      userVerification: 'required',
    });
    expect(bytes(publicKey?.['challenge'])).toEqual([...BYTES]);
    const [allowed] = publicKey?.['allowCredentials'] as Record<string, unknown>[];
    expect(allowed).toMatchObject({ type: 'public-key', transports: ['usb'] });
    expect(bytes(allowed?.['id'])).toEqual([1, 2, 3]);
  });

  it.each([
    ['no user handle', null],
    ['an empty one', new ArrayBuffer(0)],
  ])('sends none for %s', async (_name, handle) => {
    browser.get.mockResolvedValue(signed(handle));
    await expect(get()).resolves.toEqual({
      answer: { ...SIGNED, response: { ...SIGNED.response, userHandle: null } },
    });
  });

  it('takes no answer for a closed prompt', async () => {
    browser.get.mockResolvedValue(null);
    await expect(get()).resolves.toEqual({ problem: 'cancelled' });
  });
});

describe('promptNew', () => {
  it('hands the options over as bytes and the answer back as text', async () => {
    await expect(create()).resolves.toEqual({ answer: MADE });
    const { publicKey, signal } = browser.create.mock.calls[0]?.[0] ?? {};
    expect(signal?.aborted).toBe(false);
    expect(publicKey).toMatchObject({
      rp: CREATION_OPTIONS.rp,
      attestation: 'none',
      pubKeyCredParams: CREATION_OPTIONS.pubKeyCredParams,
      user: { name: 'alice', displayName: 'alice' },
    });
    expect(bytes(publicKey?.['challenge'])).toEqual([...BYTES]);
    expect(bytes((publicKey?.['user'] as Record<string, unknown>)['id'])).toEqual([1, 2, 3]);
    const [known] = publicKey?.['excludeCredentials'] as Record<string, unknown>[];
    expect(known).toMatchObject({ type: 'public-key', transports: [] });
    expect(bytes(known?.['id'])).toEqual([1]);
  });

  it('does without the transports where the browser does not know them', async () => {
    browser.create.mockResolvedValue(made({}));
    await expect(create()).resolves.toEqual({
      answer: { ...MADE, response: { ...MADE.response, transports: [] } },
    });
  });

  it('takes no answer for a closed prompt', async () => {
    browser.create.mockResolvedValue(null);
    await expect(create()).resolves.toEqual({ problem: 'cancelled' });
  });
});

describe('a prompt without an answer', () => {
  it.each<[string, PromptProblem]>([
    ['NotAllowedError', 'cancelled'],
    ['AbortError', 'cancelled'],
    ['InvalidStateError', 'exists'],
    ['SecurityError', 'wrong-address'],
    ['NotSupportedError', 'unable'],
    ['ConstraintError', 'unable'],
  ])('says for %s that it was %s', async (name, problem) => {
    browser.create.mockRejectedValue(named(name));
    await expect(create()).resolves.toEqual({ problem });
  });

  it.each([undefined, null, 'NotAllowedError'])('knows nothing about %s', async (thrown) => {
    browser.get.mockRejectedValue(thrown);
    await expect(get()).resolves.toEqual({ problem: 'unable' });
  });

  it('is closed after the time it has', async () => {
    vi.useFakeTimers();
    browser.get.mockImplementation(openPrompt);
    const ended = vi.fn();
    const result = get(1000).finally(ended);
    await vi.advanceTimersByTimeAsync(999);
    expect(ended).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    await expect(result).resolves.toEqual({ problem: 'timed-out' });
  });

  it('is closed when the page no longer waits', async () => {
    browser.get.mockImplementation(openPrompt);
    const leaving = new AbortController();
    const result = get(60_000, leaving.signal);
    leaving.abort();
    await expect(result).resolves.toEqual({ problem: 'cancelled' });
    // And is not opened at all when that was before.
    await expect(get(60_000, leaving.signal)).resolves.toEqual({ problem: 'cancelled' });
    expect(browser.get).toHaveBeenCalledTimes(1);
  });

  it('leaves neither a timer nor a listener behind', async () => {
    vi.useFakeTimers();
    const leaving = new AbortController();
    const [add, remove] = [
      vi.spyOn(leaving.signal, 'addEventListener'),
      vi.spyOn(leaving.signal, 'removeEventListener'),
    ];
    await get(60_000, leaving.signal);
    browser.get.mockRejectedValue(named('NotAllowedError'));
    await get(60_000, leaving.signal);
    expect(vi.getTimerCount()).toBe(0);
    expect(remove.mock.calls).toEqual(add.mock.calls);
    expect(remove).toHaveBeenCalledTimes(2);
  });
});
