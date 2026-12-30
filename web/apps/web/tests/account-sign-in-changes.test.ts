import { describe, expect, it } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import { readSignInChanges } from '../src/account/sign-in-changes.ts';
import { fakeServer, json, ORIGIN, problem, signedIn, TOKENS } from './account-helpers.ts';

const CHANGES = 'GET /account/sign-in-changes';
const AT = '2026-12-23T10:00:00Z';

async function read(step: Response | 'lost'): Promise<unknown> {
  const server = fakeServer();
  server.on('GET /auth/session', signedIn(TOKENS.first));
  server.on(CHANGES, step);
  return readSignInChanges(new SessionStore(ORIGIN, { fetch: server.fetch }));
}

describe('readSignInChanges', () => {
  it.each([
    ['passkey_added', 'changes.passkeyAdded'],
    ['passkey_removed', 'changes.passkeyRemoved'],
    ['totp_on', 'changes.totpOn'],
    ['totp_off', 'changes.totpOff'],
    ['recovery_codes_renewed', 'changes.codesRenewed'],
    ['password_changed', 'changes.passwordChanged'],
    ['password_reset', 'changes.passwordReset'],
    ['second_factor_reset', 'changes.factorReset'],
    ['provider_linked', 'changes.providerLinked'],
    ['provider_unlinked', 'changes.providerUnlinked'],
    ['provider_only_on', 'changes.providerOnlyOn'],
    ['provider_only_off', 'changes.providerOnlyOff'],
  ])('has words for %s', async (kind, text) => {
    await expect(read(json({ changes: [{ kind, at: AT }] }))).resolves.toEqual([
      { text, times: [new Date(AT)] },
    ]);
  });

  it('puts the times of a kind together, the kind that changed last first', async () => {
    const change = (kind: string, day: number): object => ({
      kind,
      at: `2026-12-0${String(day)}T00:00:00Z`,
    });
    const changes = [change('totp_on', 4), change('totp_off', 3), change('totp_on', 2)];
    const day = (n: number): Date => new Date(Date.UTC(2026, 11, n));
    await expect(read(json({ changes }))).resolves.toEqual([
      { text: 'changes.totpOn', times: [day(4), day(2)] },
      { text: 'changes.totpOff', times: [day(3)] },
    ]);
    await expect(read(json({ changes: [] }))).resolves.toEqual([]);
  });

  it.each<[string, Response | 'lost']>([
    ['no answer', 'lost'],
    ['a problem', problem(503, 'internal')],
    ['another document', json({ hello: 1 })],
    ['no document', json(null)],
    ['a list that is none', json({ changes: 'x' })],
    ['an entry that is none', json({ changes: [null] })],
    ['an unknown kind', json({ changes: [{ kind: 'toString', at: AT }] })],
    ['a kind that is no text', json({ changes: [{ kind: ['totp_on'], at: AT }] })],
    ['no time', json({ changes: [{ kind: 'totp_on' }] })],
  ])('gives nothing rather than a part of the list for %s', async (_name, step) => {
    await expect(read(step)).resolves.toBeUndefined();
  });
});
