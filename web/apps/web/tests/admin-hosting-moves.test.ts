import { beforeEach, describe, expect, it } from 'vitest';
import { hostingMovesOf, hostingMovesText } from '../src/admin/hosting-moves.ts';
import { i18n } from '../src/i18n/index.ts';

// What a change of a zone or a role says about sites whose owners may not host them any more, or may again (#525).

const FIRST = '2027-03-20T12:00:00Z';
const LAST = '2027-03-22T12:00:00Z';
const LOST = { sites: 3, accounts: 2, first_until: FIRST, last_until: LAST };

beforeEach(() => {
  i18n.setLocale('en');
});

describe('reading the answer', () => {
  it('has both directions, and nothing when there is nothing', () => {
    expect(hostingMovesOf({})).toEqual({ losing: undefined, returning: undefined });
    expect(
      hostingMovesOf({ hosting_lost: LOST, hosting_returned: { sites: 1, accounts: 1 } }),
    ).toEqual({
      losing: { sites: 3, accounts: 2, first: new Date(FIRST), last: new Date(LAST) },
      returning: { sites: 1, accounts: 1 },
    });
  });

  it.each([
    'x',
    null,
    { ...LOST, sites: '3' },
    { ...LOST, accounts: null },
    { ...LOST, first_until: undefined },
    { ...LOST, first_until: 'soon' },
    { ...LOST, last_until: 5 },
    { ...LOST, last_until: null },
  ])('does not guess what it cannot read (%#)', (lost) => {
    expect(hostingMovesOf({ hosting_lost: lost }).losing).toBeUndefined();
  });

  it.each(['x', { sites: 1 }, { accounts: 1 }])('nor what returns (%#)', (returned) => {
    expect(hostingMovesOf({ hosting_returned: returned }).returning).toBeUndefined();
  });
});

describe('in words', () => {
  it('says nothing about nothing', () => {
    expect(hostingMovesText(hostingMovesOf({}))).toEqual([]);
  });

  it('has the numbers and both ends', () => {
    const [what, when, ...rest] = hostingMovesText(hostingMovesOf({ hosting_lost: LOST }));
    expect(what).toMatch(/^3 published sites of 2 accounts may no longer be hosted/);
    expect(when).toMatch(/^Offline from: Mar 20, 2027, .+ the first, Mar 22, 2027, .+ the last\.$/);
    expect(rest).toEqual([]);
  });

  it('has one end when all of them have the same, and the sites that return', () => {
    const text = hostingMovesText(
      hostingMovesOf({
        hosting_lost: { sites: 1, accounts: 1, first_until: FIRST, last_until: FIRST },
        hosting_returned: { sites: 2, accounts: 1 },
      }),
    );
    expect(text).toHaveLength(3);
    expect(text[0]).toMatch(/^1 published site of 1 account may no longer be hosted/);
    expect(text[1]).toMatch(/^Offline from: Mar 20, 2027, [^,]+\.$/);
    expect(text[2]).toMatch(/^2 published sites of 1 account may be hosted again\./);
  });

  it('speaks German', () => {
    i18n.setLocale('de');
    const text = hostingMovesText(
      hostingMovesOf({ hosting_lost: LOST, hosting_returned: { sites: 1, accounts: 1 } }),
    );
    expect(text[0]).toMatch(/^3 veröffentlichte Seiten von 2 Konten dürfen/);
    expect(text[1]).toMatch(/^Offline ab: .+ die erste, .+ die letzte\.$/);
    expect(text[2]).toMatch(/^1 veröffentlichte Seite von 1 Konto darf wieder/);
  });
});
