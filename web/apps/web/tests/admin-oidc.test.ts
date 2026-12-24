import { screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { errorsOf } from '../src/admin/compare.ts';
import {
  mapsNoAdmin,
  oidc,
  PROVISIONINGS,
  ROLES,
  type OidcDraft,
  type OidcState,
} from '../src/admin/oidc.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  json,
  PASSWORD,
  problem,
  profile,
  signedIn,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';

// The settings of single sign-on (#36, ADR 0043): the group `oidc` and its page.

const TYPED = 'typed-in '.repeat(3).trim();
const REF = 'STUFFCLOUD_SECRET_OIDC';
const SET = '2026-12-18T10:00:00Z';
const AVAILABLE = { state: 'available', set_at: SET, key_id: 'k1' };
const BODY = {
  name: 'Example login',
  issuer: 'https://id.example.com/',
  client_id: 'stuffcloud',
  client_secret: { stored: true },
  scopes: ['profile', 'email'],
  provisioning: 'create',
  groups_claim: 'groups',
  roles: [
    { group: 'cloud admins', role: 'admin' },
    { group: 'ops, all', role: 'admin' },
    { group: 'helpers', role: 'moderator' },
  ],
} as const;
const STATE: OidcState = {
  ...BODY,
  scopes: [...BODY.scopes],
  roles: [...BODY.roles],
  secret: undefined,
};
const PLAIN: OidcState = { ...STATE, groups_claim: null, roles: [] };
const draft = (more: Partial<OidcDraft> = {}, state = STATE): OidcDraft => ({
  ...oidc.toDraft(state),
  ...more,
});
const NO_GROUPS = { admin: '', moderator: '', user: '' };

const meta = (secret?: object, etag = '"v1"'): object => ({
  id: 1,
  etag,
  created_at: SET,
  updated_at: SET,
  ...(secret === undefined ? {} : { secrets: { client_secret: secret } }),
});
const answer = (more: object = {}, secret: object = AVAILABLE): Response =>
  json({ ...BODY, ...more, meta: meta(secret) });
const saved = (more: object = {}): Response =>
  json({
    result: 'updated',
    dry_run: false,
    diff: [],
    resource: { ...BODY, ...more, meta: meta(AVAILABLE, '"v2"') },
  });

beforeEach(() => {
  i18n.setLocale('en');
});

describe('the group oidc', () => {
  const parse = (more: object): OidcState | undefined => oidc.api.parse({ ...BODY, ...more });

  it('takes what the server answers', () => {
    expect(parse({ meta: meta(AVAILABLE) })).toEqual({
      ...STATE,
      secret: { setAt: new Date(SET), problem: undefined },
    });
    expect(parse({ client_secret: null, groups_claim: null, roles: [] })).toEqual({
      ...PLAIN,
      client_secret: null,
    });
    expect(parse({ groups_claim: undefined })?.groups_claim).toBeNull();
    expect(parse({ client_secret: { ref: REF } })?.client_secret).toEqual({ ref: REF });
    for (const provisioning of PROVISIONINGS) {
      expect(parse({ provisioning })?.provisioning).toBe(provisioning);
    }
    for (const role of ROLES) {
      expect(parse({ roles: [{ group: 'g', role }] })?.roles).toEqual([{ group: 'g', role }]);
    }
  });

  it.each([
    { name: 1 },
    { issuer: null },
    { client_id: 1 },
    { client_secret: 'x' },
    { scopes: 'profile' },
    { provisioning: 'all' },
    { roles: 'x' },
    { roles: [{ group: 1, role: 'admin' }] },
    { roles: [{ group: 'g', role: 'root' }] },
  ])('refuses %j', (more) => {
    expect(parse(more)).toBeUndefined();
  });

  it('starts empty, closed to people without a linked account, and with a secret to enter', () => {
    expect(oidc.defaults).toBeUndefined();
    expect(oidc.toDraft(undefined)).toEqual({
      name: '',
      issuer: '',
      clientId: '',
      secretFrom: 'value',
      ref: '',
      value: '',
      scopes: 'profile email',
      provisioning: 'linked-only',
      claim: '',
      groups: NO_GROUPS,
      secret: undefined,
    });
  });

  it('puts the server into the form, and never a secret', () => {
    expect(draft()).toEqual({
      name: 'Example login',
      issuer: 'https://id.example.com/',
      clientId: 'stuffcloud',
      secretFrom: 'stored',
      ref: '',
      value: '',
      scopes: 'profile email',
      provisioning: 'create',
      claim: 'groups',
      groups: { admin: 'cloud admins\nops, all', moderator: 'helpers', user: '' },
      secret: undefined,
    });
    expect(draft({}, { ...PLAIN, client_secret: { ref: REF }, scopes: [] })).toMatchObject({
      secretFrom: 'ref',
      ref: REF,
      scopes: '',
      claim: '',
      groups: NO_GROUPS,
    });
    expect(draft({}, { ...STATE, client_secret: null }).secretFrom).toBe('none');
    expect(draft({}, { ...STATE, client_secret: { value: TYPED } })).toMatchObject({
      secretFrom: 'value',
      value: '',
    });
    expect(draft({}, { ...STATE, roles: [{ group: 'g', role: 'user' }] }).groups.user).toBe('g');
  });

  it('makes the body of the form', () => {
    expect(oidc.toValue(draft())).toEqual(STATE);
    expect(
      oidc.toValue(
        draft({
          name: ' N ',
          issuer: ' https://id.example.org ',
          clientId: ' c ',
          secretFrom: 'ref',
          ref: ` ${REF} `,
          scopes: '  profile \n groups ',
          provisioning: 'linked-only',
          claim: ' roles ',
          groups: { admin: ' a b \r\n\n', moderator: '', user: 'u\nv' },
        }),
      ),
    ).toEqual({
      name: 'N',
      issuer: 'https://id.example.org',
      client_id: 'c',
      client_secret: { ref: REF },
      scopes: ['profile', 'groups'],
      provisioning: 'linked-only',
      groups_claim: 'roles',
      roles: [
        { group: 'a b', role: 'admin' },
        { group: 'u', role: 'user' },
        { group: 'v', role: 'user' },
      ],
      secret: undefined,
    });
    expect(oidc.toValue(draft({ claim: ' ', secretFrom: 'none' }))).toMatchObject({
      groups_claim: null,
      client_secret: null,
    });
    // A secret is taken as it was typed.
    expect(oidc.toValue(draft({ secretFrom: 'value', value: ' x ' })).client_secret).toEqual({
      value: ' x ',
    });
  });

  it.each<[string, Partial<OidcDraft>, string[]]>([
    ['nothing wrong', {}, []],
    ['no name', { name: ' ' }, ['name']],
    ['no issuer', { issuer: '' }, ['issuer']],
    ['an issuer without a scheme', { issuer: 'id.example.com/https://' }, ['issuer']],
    ['an issuer on the own machine', { issuer: ' http://localhost:9000/' }, []],
    ['no client id', { clientId: ' ' }, ['client_id']],
    ['no variable', { secretFrom: 'ref' }, ['client_secret/ref']],
    ['a variable', { secretFrom: 'ref', ref: ` ${REF}` }, []],
    ['no secret typed', { secretFrom: 'value' }, ['client_secret/value']],
    ['a secret typed', { secretFrom: 'value', value: ' ' }, []],
    ['a public client', { secretFrom: 'none' }, []],
    ['groups without a claim', { claim: ' ' }, ['groups_claim']],
    ['a claim without groups', { groups: NO_GROUPS }, ['roles']],
    ['neither', { claim: '', groups: NO_GROUPS }, []],
    ['no scopes', { scopes: '' }, []],
  ])('%s', (_name, more, wrong) => {
    const errors = oidc.check(draft(more));
    expect(Object.keys(errors)).toEqual(wrong);
    for (const name of wrong) {
      expect(errors[name]?.()).not.toBe('');
    }
  });

  it('says what is missing with a claim and no group', () => {
    expect(oidc.check(draft({ groups: NO_GROUPS }))['roles']?.()).toMatch(
      /^Enter at least one group for a role/,
    );
  });

  it('knows when groups give roles and none gives the one of an admin', () => {
    expect(mapsNoAdmin(draft())).toBe(false);
    expect(mapsNoAdmin(draft({}, PLAIN))).toBe(false);
    expect(mapsNoAdmin(draft({ groups: { ...NO_GROUPS, admin: ' \n', moderator: 'x' } }))).toBe(
      true,
    );
    expect(mapsNoAdmin(draft({ groups: { ...NO_GROUPS, user: 'x' } }))).toBe(true);
  });

  it('has a text for every field the server can name', () => {
    const texts = (...fields: string[]): string | undefined => {
      const errors = errorsOf(oidc, new Map(fields.map((field) => [field, 'invalid_value'])));
      const [name] = Object.keys(errors ?? {});
      return name === undefined ? undefined : `${name}: ${errors?.[name]?.() ?? ''}`;
    };
    expect(texts('name')).toMatch(/^name: Enter 1 to 64 characters/);
    expect(texts('issuer')).toMatch(/^issuer: Enter an address that begins with https/);
    expect(texts('client_id')).toMatch(/^client_id: Enter the client ID/);
    expect(texts('client_secret')).toMatch(/^client_secret: The server cannot take this secret/);
    expect(texts('client_secret/ref')).toMatch(
      /^client_secret\/ref: Enter a name that begins with STUFFCLOUD_SECRET_:/,
    );
    expect(texts('client_secret/value')).toMatch(/^client_secret\/value: Enter the secret/);
    expect(texts('scopes/3')).toMatch(/^scopes: At most 16 different scopes/);
    expect(texts('provisioning')).toBe('provisioning: Choose one of the two.');
    expect(texts('groups_claim')).toMatch(/^groups_claim: Enter the name of the claim/);
    expect(texts('roles')).toMatch(/^roles: Enter at least one group for a role/);
    expect(texts('roles/0', 'roles/3/group')).toMatch(/^roles: .*three fields: 1, 4\. They are/);
  });

  it('reads in words, without a secret', () => {
    const text = (value: OidcState | undefined): string[] =>
      oidc.describe(value).map((row) => `${row.label.replace('admin.sso.', '')}: ${row.text}`);
    expect(text(undefined)).toEqual([]);
    expect(text({ ...STATE, roles: [...STATE.roles, { group: 'staff', role: 'user' }] })).toEqual([
      'name: Example login',
      'issuer: https://id.example.com/',
      'clientId: stuffcloud',
      'secret: The stored secret',
      'scopes: openid profile email',
      'provisioning: Everybody the provider lets in',
      'claim: groups',
      'admins: cloud admins, ops, all',
      'moderators: helpers',
      'users: staff',
    ]);
    expect(
      text({ ...PLAIN, client_secret: null, scopes: [], provisioning: 'linked-only' }),
    ).toEqual([
      'name: Example login',
      'issuer: https://id.example.com/',
      'clientId: stuffcloud',
      'secret: No secret',
      'scopes: openid',
      'provisioning: Only accounts that are linked',
    ]);
    expect(text({ ...STATE, client_secret: { ref: REF } })).toContain(
      `secret: From the variable ${REF}`,
    );
    expect(text({ ...STATE, client_secret: { value: TYPED } })).toContain('secret: A new secret');
  });

  it('knows its secret', () => {
    expect(oidc.secret?.field).toBe('client_secret');
  });
});

describe('the page of single sign-on', () => {
  const heading = (name: string | RegExp): Promise<HTMLElement> =>
    screen.findByRole('heading', { level: 2, name });
  const status = (): string =>
    document.querySelector('main form ~ .k-status-message[role="status"]')?.textContent.trim() ??
    '';
  const radio = (name: RegExp): HTMLInputElement => screen.getByRole('radio', { name });
  const box = (name: string): HTMLInputElement => screen.getByRole('textbox', { name });

  async function openPage(
    current: Response,
    prepare: (server: FakeServer) => void = () => undefined,
  ): Promise<Opened> {
    const opened = open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on('GET /settings/oidc', current);
        server.on(
          'GET /admin/secrets',
          json({ writable: true, active_key: 'k1', keys: [], unavailable: [] }),
        );
        server.on('POST /auth/step-up', json({ csrf_token: TOKENS.third }));
        prepare(server);
      },
      '',
      'single-sign-on',
    );
    await heading('Setting');
    return opened;
  }

  afterEach(() => {
    i18n.setLocale('en');
  });

  /** Pasted, not typed letter by letter: the same for the page, and much quicker. */
  async function paste({ user }: Opened, field: HTMLElement, text: string): Promise<void> {
    await user.click(field);
    await user.paste(text);
  }

  it('says which address the provider needs, and what is missing', async () => {
    const opened = await openPage(problem(404, 'not-found'));
    const { user } = opened;
    expect(screen.getByText(`${window.location.origin}/login/oidc`)).toBeTruthy();
    expect(radio(/^Enter a secret/).checked).toBe(true);
    expect(screen.queryByRole('radio', { name: /^Keep/ })).toBeNull();
    expect(screen.queryByText(/^This secret is sent to /)).toBeNull();
    await paste(opened, box('Claim with the groups'), 'groups');
    await press(user, 'Save');
    expect(document.activeElement).toBe(box('Text of the button'));
    expect(screen.getByText(/^Enter at least one group for a role/)).toBeTruthy();
    const admins = box('Groups of the admins');
    expect(admins.getAttribute('aria-invalid')).toBe('true');
    await paste(opened, admins, 'x');
    expect(admins.getAttribute('aria-invalid')).not.toBe('true');
  });

  it('sets everything up after the step-up, and forgets the secret', async () => {
    const opened = await openPage(problem(404, 'not-found'), (server) => {
      server.on('PUT /settings/oidc', problem(403, 'step-up-required'), saved());
    });
    const { user, server } = opened;
    await paste(opened, box('Text of the button'), BODY.name);
    await paste(opened, box('Issuer'), BODY.issuer);
    await paste(opened, box('Client ID'), BODY.client_id);
    const typed = screen.getByLabelText<HTMLInputElement>('New secret');
    expect([typed.type, typed.autocomplete]).toEqual(['password', 'new-password']);
    expect(screen.getByText(/^This secret is sent to https:\/\/id\.example\.com\/\./)).toBeTruthy();
    await paste(opened, typed, TYPED);
    await user.click(radio(/^Everybody the provider lets in/));
    await paste(opened, box('Claim with the groups'), 'groups');
    await paste(opened, box('Groups of the admins'), 'cloud admins\nops, all');
    await paste(opened, box('Groups of the moderators'), 'helpers');
    await press(user, 'Save');
    await heading('Enter your password again');
    await paste(opened, screen.getByLabelText('Current password'), PASSWORD);
    await user.keyboard('{Enter}');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(JSON.parse(server.seen.at(-1)?.body ?? '')).toEqual({
      ...BODY,
      client_secret: { value: TYPED },
    });
    expect(radio(/^Keep the stored secret/).checked).toBe(true);
    expect(document.documentElement.outerHTML).not.toContain(TYPED);
  });

  it('previews without showing the secret, and forgets it with another choice', async () => {
    const { user } = await openPage(answer(), (server) => {
      server.on('PUT /settings/oidc', saved());
    });
    expect(screen.getByText(/^Set on Dec 18, 2026/)).toBeTruthy();
    await user.click(radio(/^Enter a secret/));
    await user.click(screen.getByLabelText('New secret'));
    await user.paste(TYPED);
    await press(user, 'Preview');
    const table = await screen.findByRole('table', { name: 'What would change' });
    expect(within(table).getAllByRole('row').at(-1)?.textContent).toMatch(
      /Client secret.*The stored secret.*A new secret/,
    );
    expect(document.documentElement.outerHTML).not.toContain(TYPED);
    await user.click(radio(/^No secret/));
    expect(screen.getByText(/The stored secret is deleted when you save/)).toBeTruthy();
    await user.click(radio(/^Enter a secret/));
    expect(screen.getByLabelText<HTMLInputElement>('New secret').value).toBe('');
  });

  it('asks for the secret again when the issuer has changed', async () => {
    const { user, server } = await openPage(answer(), (fake) => {
      fake.on('PUT /settings/oidc', problem(409, 'secret-needs-reentry'));
    });
    await user.type(box('Issuer'), 'x');
    await press(user, 'Save');
    await screen.findByText(/^The stored secret belongs to the issuer it was entered for/);
    await waitFor(() => {
      expect(document.activeElement).toBe(radio(/^Keep the stored secret/));
    });
    await user.click(radio(/^From a variable/));
    const variable = box('Name of the variable');
    // A variable goes to the issuer that is there now, just like a typed secret (#479).
    expect(
      screen.getByText(
        /^It begins with STUFFCLOUD_SECRET_\. .* This secret is sent to https:\/\/id\.example\.com\/x\. Check first/,
      ).id,
    ).toBe(variable.getAttribute('aria-describedby'));
    await press(user, 'Save');
    expect(variable.getAttribute('aria-invalid')).toBe('true');
    await user.type(variable, REF);
    expect(variable.getAttribute('aria-invalid')).not.toBe('true');
    server.on('PUT /settings/oidc', saved({ client_secret: { ref: REF } }));
    await press(user, 'Save');
    await heading('Save another issuer?');
    await press(user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(server.seen.at(-1)?.body).toContain(`"client_secret":{"ref":"${REF}"}`);
  });

  it('says when no group makes anybody an admin', async () => {
    const opened = await openPage(answer());
    const hint = /^No group gives the role of an admin\. .* only the last usable admin keeps it\.$/;
    expect(screen.queryByText(hint)).toBeNull();
    await opened.user.clear(box('Groups of the admins'));
    expect(screen.getByText(hint).closest('[role="status"]')).toBeTruthy();
    await paste(opened, box('Groups of the admins'), 'x');
    expect(screen.queryByText(hint)).toBeNull();
  });

  describe('who loses the way in (#479)', () => {
    const RESET = 'DELETE /settings/oidc';
    const PUT = 'PUT /settings/oidc';
    const lost = (accounts: number, alone: number): object => ({
      lost_logins: { accounts, without_other_login: alone },
    });
    const moved = (more: object): Response =>
      json({
        result: 'updated',
        diff: [],
        resource: { ...BODY, issuer: `${BODY.issuer}x`, meta: meta(AVAILABLE, '"v2"') },
        ...more,
      });
    const gone = (more: object = {}): Response => json({ result: 'deleted', diff: [], ...more });
    const TWO =
      '2 accounts are linked with the issuer until now and lose the sign-in through the provider.';
    const ONE = '1 of them has neither a password nor a passkey and needs a password link.';

    it('is in the preview, in the question and after the save', async () => {
      const { user, server } = await openPage(answer(), (fake) => {
        fake.on(PUT, moved(lost(2, 1)), moved(lost(2, 0)), moved(lost(2, 1)), moved(lost(2, 1)));
      });
      await user.type(box('Issuer'), 'x');
      await press(user, 'Preview');
      await waitFor(() => {
        expect(status()).toBe(`Saving would change 1 setting. Nothing is saved yet. ${TWO} ${ONE}`);
      });
      await press(user, 'Preview');
      await waitFor(() => {
        expect(status()).toBe(`Saving would change 1 setting. Nothing is saved yet. ${TWO}`);
      });
      await press(user, 'Save');
      expect(document.activeElement).toBe(await heading('Save another issuer?'));
      expect(screen.getByText(`${TWO} ${ONE}`)).toBeTruthy();
      expect(screen.getByText(/^The links with the issuer until now no longer sign/)).toBeTruthy();
      expect(server.seen.at(-1)?.url).toMatch(/\?dry_run=true$/);
      await press(user, 'Save');
      await waitFor(() => {
        expect(status()).toBe(`Saved. ${TWO} ${ONE}`);
      });
      expect(server.seen.at(-1)?.url).not.toContain('dry_run');
    });

    // #493: the number is seen before anything is written.
    const writes = (server: FakeServer): number =>
      server.seen.filter(({ operation, url }) => operation === PUT && !url.includes('dry_run'))
        .length;

    it('keeps what was typed when the question is answered with no', async () => {
      const { user, server } = await openPage(answer(), (fake) => {
        fake.on(PUT, moved({}));
      });
      await user.type(box('Issuer'), 'x');
      await press(user, 'Save');
      await heading('Save another issuer?');
      expect(screen.queryByText(/lose the sign-in|loses the sign-in/)).toBeNull();
      await press(user, 'Cancel');
      expect(document.activeElement).toBe(await heading('Setting'));
      expect(box('Issuer').value).toBe(`${BODY.issuer}x`);
      expect(writes(server)).toBe(0);
    });

    it('is not asked for another change, nor for the first provider', async () => {
      const { user, server } = await openPage(answer(), (fake) => {
        fake.on(PUT, saved());
      });
      await user.type(box('Text of the button'), 'x');
      await press(user, 'Save');
      await waitFor(() => {
        expect(status()).toBe('Saved.');
      });
      expect([
        server.seen.filter(({ operation }) => operation === PUT).length,
        writes(server),
      ]).toEqual([1, 1]);
      expect(oidc.asksFirst?.when(STATE, { ...STATE, name: 'x' })).toBe(false);
      expect(oidc.asksFirst?.when(STATE, { ...STATE, issuer: 'x' })).toBe(true);
    });

    it.each([
      ['lost' as const, /does not answer.* Nothing was saved\.$/],
      [problem(403, 'x'), /refused.* Nothing was saved\.$/],
    ])('writes nothing when the server cannot be asked (%#)', async (step, text) => {
      const { user, server } = await openPage(answer(), (fake) => {
        fake.on(PUT, step);
      });
      await user.type(box('Issuer'), 'x');
      await press(user, 'Save');
      await waitFor(() => {
        expect(alertText()).toMatch(text);
      });
      expect(screen.queryByRole('heading', { name: 'Save another issuer?' })).toBeNull();
      expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Save' }));
      // Nothing was to change, so there is nothing to look for.
      expect(screen.queryByRole('button', { name: 'Check now' })).toBeNull();
      expect(writes(server)).toBe(0);
    });

    it.each(['before the question', 'after it'])(
      'writes nothing over a change of somebody else: %s',
      async (when) => {
        const changed = problem(412, 'precondition-failed');
        const { user, server } = await openPage(answer(), (fake) => {
          fake.on(PUT, ...(when === 'after it' ? [moved(lost(2, 1))] : []), changed);
        });
        await user.type(box('Issuer'), 'x');
        server.on(
          'GET /settings/oidc',
          json({ ...BODY, name: 'x', meta: meta(AVAILABLE, '"v3"') }),
        );
        await press(user, 'Save');
        if (when === 'after it') {
          await heading('Save another issuer?');
          await press(user, 'Save');
        }
        expect(document.activeElement).toBe(
          await heading('This setting was changed in the meantime'),
        );
        expect(writes(server)).toBe(when === 'after it' ? 1 : 0);
      },
    );

    it('is asked after the password, and a field that is refused then has the focus', async () => {
      const { user } = await openPage(answer(), (server) => {
        server.on(
          PUT,
          problem(403, 'step-up-required'),
          moved(lost(2, 1)),
          wrongFields({ issuer: 'invalid_value' }),
        );
      });
      await user.type(box('Issuer'), 'x');
      await press(user, 'Save');
      await heading('Enter your password again');
      await user.click(screen.getByLabelText('Current password'));
      await user.paste(PASSWORD);
      await user.keyboard('{Enter}');
      await heading('Save another issuer?');
      expect(screen.getByText(`${TWO} ${ONE}`)).toBeTruthy();
      await press(user, 'Save');
      await waitFor(() => {
        expect(document.activeElement).toBe(box('Issuer'));
      });
    });

    it('is asked of the server before the question of a reset', async () => {
      const { user, server } = await openPage(answer(), (fake) => {
        fake.on(
          RESET,
          problem(500, 'internal'),
          problem(403, 'step-up-required'),
          gone(lost(2, 1)),
          gone(),
          gone(lost(2, 1)),
        );
      });
      await press(user, 'Reset to the default');
      await waitFor(() => {
        expect(alertText()).not.toBe('');
      });
      await heading('Setting');
      await press(user, 'Reset to the default');
      await heading('Enter your password again');
      await user.click(screen.getByLabelText('Current password'));
      await user.paste(PASSWORD);
      await user.keyboard('{Enter}');
      expect(document.activeElement).toBe(await heading('Reset this setting?'));
      expect(screen.getByText(`${TWO} ${ONE}`)).toBeTruthy();
      expect(server.seen.at(-1)?.url).toMatch(/\?dry_run=true$/);
      await press(user, 'Cancel');
      await press(user, 'Reset to the default');
      await heading('Reset this setting?');
      expect(screen.queryByText(/^2 accounts/)).toBeNull();
      await press(user, 'Reset');
      await heading('Setting');
      expect(status()).toBe(`The default applies again. ${TWO} ${ONE}`);
      expect(server.seen.at(-1)?.url).not.toContain('dry_run');
    });

    it('goes back to the form when it cannot be asked after the password', async () => {
      const { user } = await openPage(answer(), (server) => {
        server.on(RESET, problem(403, 'step-up-required'), 'lost');
      });
      await press(user, 'Reset to the default');
      await heading('Enter your password again');
      await user.click(screen.getByLabelText('Current password'));
      await user.paste(PASSWORD);
      await user.keyboard('{Enter}');
      await heading('Setting');
      expect(alertText()).not.toBe('');
      // Nothing was to change, so there is nothing to look for.
      expect(screen.queryByRole('button', { name: 'Check now' })).toBeNull();
    });

    it('is a conflict when somebody else has changed the group', async () => {
      const { user, server } = await openPage(answer(), (fake) => {
        fake.on(RESET, problem(412, 'precondition-failed'));
      });
      server.on('GET /settings/oidc', json({ ...BODY, name: 'x', meta: meta(AVAILABLE, '"v3"') }));
      await press(user, 'Reset to the default');
      await heading('This setting was changed in the meantime');
    });
  });

  it('cannot take a secret without a key, and says why', async () => {
    const { user } = await openPage(problem(404, 'not-found'), (server) => {
      server.on(
        'GET /admin/secrets',
        json({ writable: false, reason: 'key_not_configured', keys: [], unavailable: [] }),
      );
    });
    await waitFor(() => {
      expect(radio(/^Enter a secret/).disabled).toBe(true);
    });
    expect(screen.getByText(/^This server has no key for secrets\./)).toBeTruthy();
    await user.click(radio(/^From a variable/));
    expect(box('Name of the variable')).toBeTruthy();
  });

  it('says when the stored secret cannot be used', async () => {
    const { user } = await openPage(
      answer({}, { state: 'unavailable', set_at: 'x', reason: 'key_missing' }),
      (server) => {
        server.on('GET /admin/secrets', 'lost');
        server.on('PUT /settings/oidc', problem(409, 'secrets-not-configured'));
      },
    );
    expect(
      screen.getByText(/^The stored secret cannot be used, so nobody can sign in through/),
    ).toBeTruthy();
    expect(screen.getByText('It is stored encrypted and never shown.')).toBeTruthy();
    await press(user, 'Save');
    await screen.findByText(/^This server has no key to encrypt a secret with/);
  });

  it('shows every field the server does not take', async () => {
    const { user } = await openPage(answer(), (server) => {
      server.on(
        'PUT /settings/oidc',
        wrongFields({
          name: 'x',
          issuer: 'x',
          client_id: 'x',
          'scopes/0': 'x',
          groups_claim: 'x',
          'roles/1': 'x',
          provisioning: 'x',
        }),
      );
    });
    await press(user, 'Save');
    await screen.findByText('Choose one of the two.');
    expect(screen.getByText(/counted from the top through all three fields: 2\./)).toBeTruthy();
    for (const name of [
      'Text of the button',
      'Issuer',
      'Client ID',
      'Scopes',
      'Claim with the groups',
    ]) {
      const field = box(name);
      expect(field.getAttribute('aria-invalid'), name).toBe('true');
      await user.type(field, '1');
      expect(field.getAttribute('aria-invalid'), name).not.toBe('true');
    }
    await user.click(radio(/^Only accounts that are linked/));
    expect(screen.queryByText('Choose one of the two.')).toBeNull();
    // The claim and the groups belong together: changing one clears both.
    expect(box('Groups of the admins').getAttribute('aria-invalid')).not.toBe('true');
    expect(alertText()).toBe('');
  });
});
