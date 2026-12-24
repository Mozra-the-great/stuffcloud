import { screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import { errorsOf } from '../src/admin/compare.ts';
import {
  outdated,
  placeText,
  readSecrets,
  reasonText,
  rewrapSecrets,
  storedSecret,
} from '../src/admin/secrets.ts';
import { smtp, SECURITIES, type SmtpDraft, type SmtpState } from '../src/admin/smtp.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  group,
  json,
  ORIGIN,
  PASSWORD,
  problem,
  profile,
  signedIn,
  signedOut,
  TOKENS,
  wrongFields,
  written,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';

const TYPED = 'typed-in '.repeat(3).trim();
const SET = '2026-12-18T10:00:00Z';
const AVAILABLE = { state: 'available', set_at: SET, key_id: 'k1' };
const REF = 'STUFFCLOUD_SECRET_SMTP';
const BODY = {
  host: 'smtp.example.com',
  port: 587,
  security: 'starttls',
  username: 'stuffcloud',
  password: { stored: true },
  from: 'noreply@example.com',
  from_name: 'Stuff',
} as const;
const STATE: SmtpState = { ...BODY, secret: undefined };
const draft = (more: Partial<SmtpDraft> = {}): SmtpDraft => ({ ...smtp.toDraft(STATE), ...more });

function meta(secret: object | undefined, etag = '"v1"'): object {
  return {
    id: 1,
    etag,
    created_at: SET,
    updated_at: SET,
    ...(secret === undefined ? {} : { secrets: { password: secret } }),
  };
}
const answer = (more: object = {}, secret: object | undefined = AVAILABLE): Response =>
  json({ ...BODY, ...more, meta: meta(secret) });
const saved = (more: object = {}): Response =>
  json({
    result: 'updated',
    dry_run: false,
    diff: [],
    resource: { ...BODY, ...more, meta: meta(AVAILABLE, '"v2"') },
  });

const keys = (more: object = {}): Response =>
  json({
    writable: true,
    active_key: 'k1',
    keys: [{ id: 'k1', configured: true, secrets: 1 }],
    unavailable: [],
    ...more,
  });

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  i18n.setLocale('en');
});

describe('the group smtp', () => {
  const parse = (more: object): SmtpState | undefined => smtp.api.parse({ ...BODY, ...more });

  it('takes what the server answers', () => {
    expect(parse({ meta: meta(AVAILABLE) })).toEqual({
      ...BODY,
      secret: { setAt: new Date(SET), problem: undefined },
    });
    expect(parse({ username: null, password: null, from_name: null })).toEqual({
      ...BODY,
      username: null,
      password: null,
      from_name: null,
      secret: undefined,
    });
    expect(parse({ password: undefined })?.password).toBeNull();
    expect(parse({ password: { ref: REF } })?.password).toEqual({ ref: REF });
    for (const security of SECURITIES) {
      expect(parse({ security })?.security).toBe(security);
    }
  });

  it.each([
    { host: 1 },
    { port: '587' },
    { from: null },
    { security: 'ssl' },
    { password: 'x' },
    { password: {} },
    { password: { stored: false } },
    { password: { ref: 1 } },
  ])('refuses %j', (more) => {
    expect(parse(more)).toBeUndefined();
  });

  it('starts empty, with the usual port and encryption', () => {
    expect(smtp.defaults).toBeUndefined();
    expect(smtp.toDraft(undefined)).toEqual({
      host: '',
      port: '587',
      security: 'starttls',
      passwordFrom: 'none',
      username: '',
      ref: '',
      value: '',
      from: '',
      fromName: '',
      secret: undefined,
    });
  });

  it('puts the server into the form, and never a password', () => {
    expect(draft()).toEqual({
      host: BODY.host,
      port: '587',
      security: 'starttls',
      passwordFrom: 'stored',
      username: 'stuffcloud',
      ref: '',
      value: '',
      from: BODY.from,
      fromName: 'Stuff',
      secret: undefined,
    });
    expect(smtp.toDraft({ ...STATE, password: { ref: REF } })).toMatchObject({
      passwordFrom: 'ref',
      ref: REF,
    });
    expect(smtp.toDraft({ ...STATE, username: null, password: null })).toMatchObject({
      passwordFrom: 'none',
      username: '',
    });
    expect(smtp.toDraft({ ...STATE, password: { value: TYPED } })).toMatchObject({
      passwordFrom: 'value',
      value: '',
      ref: '',
    });
  });

  it('makes the body of the form', () => {
    expect(smtp.toValue(draft())).toEqual(STATE);
    expect(smtp.toValue(draft({ passwordFrom: 'none', fromName: ' ' }))).toMatchObject({
      username: null,
      password: null,
      from_name: null,
    });
    expect(
      smtp.toValue(
        draft({
          host: ' a ',
          port: ' 25 ',
          from: ' a@b.example ',
          fromName: ' B ',
          username: ' u ',
          passwordFrom: 'ref',
          ref: ` ${REF} `,
        }),
      ),
    ).toMatchObject({
      host: 'a',
      port: 25,
      from: 'a@b.example',
      from_name: 'B',
      username: 'u',
      password: { ref: REF },
    });
    // A password is taken as it was typed.
    expect(smtp.toValue(draft({ passwordFrom: 'value', value: ' x ' })).password).toEqual({
      value: ' x ',
    });
  });

  it.each<[string, Partial<SmtpDraft>, string[]]>([
    ['nothing wrong', {}, []],
    ['no host', { host: ' ' }, ['host']],
    ['port 0', { port: '0' }, ['port']],
    ['port 1', { port: '1' }, []],
    ['port 65535', { port: '65535' }, []],
    ['port 65536', { port: '65536' }, ['port']],
    ['no port', { port: '' }, ['port']],
    ['a password without encryption', { security: 'none' }, ['security']],
    ['no encryption, no password', { security: 'none', passwordFrom: 'none' }, []],
    ['no user name', { username: ' ' }, ['username']],
    ['no user name and no password', { username: '', passwordFrom: 'none' }, []],
    ['no variable', { passwordFrom: 'ref' }, ['password/ref']],
    ['another variable', { passwordFrom: 'ref', ref: `X_${REF}` }, ['password/ref']],
    ['a variable', { passwordFrom: 'ref', ref: ` ${REF}` }, []],
    ['no password', { passwordFrom: 'value' }, ['password/value']],
    ['a password', { passwordFrom: 'value', value: ' ' }, []],
    ['no sender', { from: 'noreply' }, ['from']],
    ['all at once', { host: '', port: 'x', from: '' }, ['host', 'port', 'from']],
  ])('%s', (_name, more, wrong) => {
    expect(Object.keys(smtp.check(draft(more)))).toEqual(wrong);
  });

  it('has a text for every field the server can name', () => {
    const texts = (field: string): string | undefined => {
      const errors = errorsOf(smtp, new Map([[field, 'invalid_value']]));
      const [name] = Object.keys(errors ?? {});
      return name === undefined ? undefined : `${name}: ${errors?.[name]?.() ?? ''}`;
    };
    expect(texts('host')).toBe('host: Enter a host name or an IP address, without a port.');
    expect(texts('port')).toBe('port: Enter a whole number from 1 to 65535.');
    expect(texts('security')).toMatch(/^security: A password is never sent without encryption\./);
    expect(texts('username')).toBe('username: Enter the user name of the mail server.');
    expect(texts('password')).toMatch(/^password: The server cannot take this password\./);
    expect(texts('password/stored')).toMatch(/^password: The server cannot take this password\./);
    expect(texts('password/ref')).toMatch(
      /^password\/ref: Enter a name that begins with STUFFCLOUD_SECRET_:/,
    );
    expect(texts('password/value')).toMatch(/^password\/value: Enter the password, at most 1024/);
    expect(texts('from')).toBe('from: Enter an e-mail address.');
    expect(texts('from_name')).toMatch(/^from_name: At most 64 characters/);
  });

  it('reads in words, without a password', () => {
    const text = (value: SmtpState | undefined): string[] =>
      smtp.describe(value).map((row) => `${row.label.replace('admin.smtp.', '')}: ${row.text}`);
    expect(text(undefined)).toEqual([]);
    expect(text(STATE)).toEqual([
      'host: smtp.example.com',
      'port: 587',
      'security: STARTTLS',
      'username: stuffcloud',
      'password: The stored password',
      'from: noreply@example.com',
      'fromName: Stuff',
    ]);
    expect(
      text({ ...STATE, security: 'none', username: null, password: null, from_name: null }),
    ).toEqual([
      'host: smtp.example.com',
      'port: 587',
      'security: No encryption',
      'from: noreply@example.com',
    ]);
    expect(text({ ...STATE, security: 'tls', password: { ref: REF } })).toEqual(
      expect.arrayContaining(['security: TLS', `password: From the variable ${REF}`]),
    );
    expect(text({ ...STATE, password: { value: TYPED } })).toContain('password: A new password');
  });
});

describe('what is known about a secret', () => {
  it('reads when it was set and why it cannot be used', () => {
    expect(storedSecret({ meta: meta(AVAILABLE) }, 'password')).toEqual({
      setAt: new Date(SET),
      problem: undefined,
    });
    const lost = storedSecret(
      { meta: meta({ state: 'unavailable', set_at: 'soon', reason: 'key_missing' }) },
      'password',
    );
    expect(lost?.setAt).toBeUndefined();
    expect(lost?.problem?.()).toMatch(/^The key it was encrypted with is not in the key file/);
  });

  it.each([
    [{}],
    [{ meta: 1 }],
    [{ meta: meta(undefined) }],
    [{ meta: { secrets: 'x' } }],
    [{ meta: { secrets: { other: AVAILABLE } } }],
    [{ meta: { secrets: { password: 'x' } } }],
  ])('knows of none in %j', (data) => {
    expect(storedSecret(data, 'password')).toBeUndefined();
  });

  it('says each reason in words', () => {
    expect(
      ['key_not_configured', 'key_invalid', 'key_missing', 'cannot_decrypt', 'x', undefined].map(
        (reason) => reasonText(reason).split(/[.;]/)[0],
      ),
    ).toEqual([
      'This server has no key for secrets',
      'The key file of this server is not valid',
      'The key it was encrypted with is not in the key file any more',
      'It cannot be decrypted: its key or the settings it belongs to were changed, perhaps by a stranger',
      'The server does not say why in a way this page knows',
      'The server does not say why in a way this page knows',
    ]);
  });

  it('names the place of a secret', () => {
    const place = { kind: 'settings', key: 'smtp', field: 'password', reason: 'x' as never };
    expect(placeText(place)).toBe('Password of the mail server');
    expect(placeText({ ...place, key: 'oidc', field: 'client_secret' })).toBe(
      'Client secret of the sign-in provider',
    );
    expect(placeText({ ...place, kind: 'user' })).toBe('user / smtp / password');
    expect(placeText({ ...place, key: 'oidc' })).toBe('settings / oidc / password');
    expect(placeText({ ...place, field: 'token' })).toBe('settings / smtp / token');
  });

  it('counts what is under an older key that is still there', () => {
    const key = (id: string, configured: boolean, secrets: number): object => ({
      id,
      configured,
      secrets,
    });
    const count = (...list: object[]): number =>
      outdated({ writable: true, active_key: 'k2', keys: list, unavailable: [] } as never);
    expect(count(key('k2', true, 5))).toBe(0);
    expect(count(key('k2', true, 5), key('k1', true, 2), key('k0', true, 1))).toBe(3);
    expect(count(key('k1', false, 2))).toBe(0);
  });
});

describe('the requests about secrets', () => {
  const STATUS = 'GET /admin/secrets';
  const REWRAP = 'POST /admin/secrets/rewrap';

  function store(operation: string, step: Response | 'lost'): [SessionStore, FakeServer] {
    const server = fakeServer();
    server.on('GET /auth/session', signedIn());
    server.on(operation, step);
    return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
  }

  it('reads the state', async () => {
    expect(await readSecrets(store(STATUS, keys())[0])).toMatchObject({
      kind: 'read',
      status: { writable: true, active_key: 'k1' },
    });
  });

  it.each([
    ['another role', problem(403, 'forbidden'), 'forbidden'],
    ['no session', problem(401, 'unauthenticated'), 'signed-out'],
    ['no answer', 'lost' as const, 'unreachable'],
    ['a text', json('x'), 'unreachable'],
    ['no answer to the question', keys({ writable: 1 }), 'unreachable'],
    ['no keys', keys({ keys: 1 }), 'unreachable'],
    ['no list of the unusable', keys({ unavailable: 1 }), 'unreachable'],
  ])('%s', async (_name, step, kind) => {
    expect((await readSecrets(store(STATUS, step)[0])).kind).toBe(kind);
  });

  it('counts first and then encrypts again', async () => {
    const [session, server] = store(REWRAP, json({ rewrapped: 2, failed: 1 }));
    expect(await rewrapSecrets(session, true)).toEqual({ kind: 'done', rewrapped: 2, failed: 1 });
    expect(server.seen.at(-1)).toMatchObject({
      url: `${ORIGIN}/api/v1/admin/secrets/rewrap?dry_run=true`,
      token: TOKENS.second,
    });
    await rewrapSecrets(session, false);
    expect(server.seen.at(-1)?.url).toBe(`${ORIGIN}/api/v1/admin/secrets/rewrap`);
  });

  it.each([
    ['no key', problem(409, 'secrets-not-configured'), 'no-key'],
    ['another role', problem(403, 'forbidden'), 'forbidden'],
    ['no session', problem(401, 'unauthenticated'), 'signed-out'],
    ['no answer', 'lost' as const, 'unreachable'],
    ['a text', json('x'), 'unreachable'],
    ['half an answer', json({ rewrapped: 1 }), 'unreachable'],
    ['the other half', json({ failed: 1 }), 'unreachable'],
  ])('%s', async (_name, step, kind) => {
    expect((await rewrapSecrets(store(REWRAP, step)[0], false)).kind).toBe(kind);
  });
});

const heading = (name: string | RegExp): Promise<HTMLElement> =>
  screen.findByRole('heading', { level: 2, name });
const status = (): string =>
  document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';
const radio = (name: RegExp): HTMLInputElement => screen.getByRole('radio', { name });
const pageText = (): string =>
  document.documentElement.outerHTML +
  JSON.stringify([...document.querySelectorAll('input')].map((input) => input.value));

async function mail(
  current: Response,
  prepare: (server: FakeServer) => void = () => undefined,
): Promise<Opened> {
  const opened = open(
    'admin',
    (server) => {
      server.on('GET /auth/session', signedIn());
      server.on('GET /account', profile({ role: 'admin' }));
      server.on('GET /settings/smtp', current);
      server.on('GET /admin/secrets', keys());
      server.on('POST /auth/step-up', json({ csrf_token: TOKENS.third }));
      prepare(server);
    },
    '',
    'mail',
  );
  await heading('Setting');
  return opened;
}

async function confirm({ user }: Opened): Promise<void> {
  await heading('Enter your password again');
  await user.type(screen.getByLabelText('Current password'), PASSWORD);
  await user.keyboard('{Enter}');
}

describe('the page of the mail server', () => {
  it('shows since when a password is stored, and keeps it', async () => {
    const opened = await mail(answer(), (server) => {
      server.on('PUT /settings/smtp', saved({ from_name: 'Cloud' }));
    });
    expect(radio(/^Keep the stored password/).checked).toBe(true);
    expect(screen.getByText(/^Set on Dec 18, 2026/)).toBeTruthy();
    const name = screen.getByRole('textbox', { name: 'Sender name' });
    await opened.user.clear(name);
    await opened.user.type(name, 'Cloud');
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    const sent = JSON.parse(opened.server.seen.at(-1)?.body ?? '') as object;
    expect(sent).toEqual({ ...BODY, from_name: 'Cloud' });
  });

  it('takes a new password after the step-up, and forgets it', async () => {
    const opened = await mail(answer(), (server) => {
      server.on('PUT /settings/smtp', problem(403, 'step-up-required'), saved());
    });
    await opened.user.click(radio(/^Enter a password/));
    const typed = screen.getByLabelText<HTMLInputElement>('New password');
    expect([typed.type, typed.autocomplete]).toEqual(['password', 'new-password']);
    await press(opened.user, 'Save');
    await screen.findByText(/^Enter the password, at most 1024 bytes/);
    expect(document.activeElement).toBe(typed);
    await opened.user.type(typed, TYPED);
    await press(opened.user, 'Save');
    await confirm(opened);
    await heading('Setting');
    expect(status()).toBe('Saved.');
    expect(JSON.parse(opened.server.seen.at(-1)?.body ?? '')).toEqual({
      ...BODY,
      password: { value: TYPED },
    });
    expect(radio(/^Keep the stored password/).checked).toBe(true);
    expect(pageText()).not.toContain(TYPED);
    await opened.user.click(radio(/^Enter a password/));
    expect(screen.getByLabelText<HTMLInputElement>('New password').value).toBe('');
  });

  it('forgets what was typed when another choice is made, and previews it without showing it', async () => {
    const opened = await mail(answer(), (server) => {
      server.on('PUT /settings/smtp', saved());
    });
    await opened.user.click(radio(/^Enter a password/));
    await opened.user.type(screen.getByLabelText('New password'), TYPED);
    await press(opened.user, 'Preview');
    const table = await screen.findByRole('table', { name: 'What would change' });
    expect(within(table).getAllByRole('row').at(-1)?.textContent).toMatch(
      /Password of the mail server.*The stored password.*A new password/,
    );
    expect(document.documentElement.outerHTML).not.toContain(TYPED);
    await opened.user.click(radio(/^No sign-in/));
    expect(screen.queryByRole('textbox', { name: 'User name' })).toBeNull();
    await opened.user.click(radio(/^Enter a password/));
    expect(screen.getByLabelText<HTMLInputElement>('New password').value).toBe('');
  });

  it('asks for the password again when the host has changed', async () => {
    const opened = await mail(answer(), (server) => {
      server.on(
        'PUT /settings/smtp',
        problem(403, 'step-up-required'),
        problem(409, 'secret-needs-reentry'),
      );
    });
    const host = screen.getByRole('textbox', { name: 'Host' });
    await opened.user.clear(host);
    await opened.user.type(host, 'mail.example.com');
    await press(opened.user, 'Save');
    await confirm(opened);
    await screen.findByText(/^The stored password belongs to the host, port and encryption/);
    await waitFor(() => {
      expect(document.activeElement).toBe(radio(/^Keep the stored password/));
    });
    expect(screen.getByRole<HTMLInputElement>('textbox', { name: 'Host' }).value).toBe(
      'mail.example.com',
    );
    await opened.user.click(radio(/^From a variable/));
    expect(
      screen.queryByText(/^The stored password belongs to the host, port and encryption/),
    ).toBeNull();
    await opened.user.type(screen.getByRole('textbox', { name: 'Name of the variable' }), REF);
    expect(
      screen.getByText(
        /^It begins with STUFFCLOUD_SECRET_\. .* This password is sent to .*, port 587, encryption: /,
      ),
    ).toBeTruthy();
    opened.server.on('PUT /settings/smtp', saved({ password: { ref: REF } }));
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(status()).toBe('Saved.');
    });
    expect(opened.server.seen.at(-1)?.body).toContain(`"password":{"ref":"${REF}"}`);
  });

  it('cannot take a password without a key, and says why', async () => {
    const opened = await mail(problem(404, 'not-found'), (server) => {
      server.on('GET /admin/secrets', keys({ writable: false, reason: 'key_not_configured' }));
    });
    await waitFor(() => {
      expect(radio(/^Enter a password/).disabled).toBe(true);
    });
    expect(screen.getByText(/^This server has no key for secrets\./)).toBeTruthy();
    expect(screen.queryByRole('radio', { name: /^Keep/ })).toBeNull();
    expect(radio(/^No sign-in/).checked).toBe(true);
    opened.unmount();

    // The key went away, or the state could not be read: then the server says it.
    const second = await mail(answer(), (server) => {
      server.on('GET /admin/secrets', 'lost');
      server.on('PUT /settings/smtp', problem(409, 'secrets-not-configured'));
    });
    await second.user.click(radio(/^Enter a password/));
    await second.user.type(screen.getByLabelText('New password'), TYPED);
    await press(second.user, 'Save');
    await screen.findByText(/^This server has no key to encrypt a password with/);
  });

  it('says when the stored password cannot be used', async () => {
    await mail(answer({}, { state: 'unavailable', set_at: 'x', reason: 'key_missing' }));
    expect(
      screen.getByText(/^The stored password cannot be used, so no mail is sent\. The key it/),
    ).toBeTruthy();
    expect(screen.getByText('It is stored encrypted and never shown.')).toBeTruthy();
  });

  it('sends to check the server first when the password does not open', async () => {
    const moved = { state: 'unavailable', set_at: SET, reason: 'cannot_decrypt' };
    const opened = await mail(answer({ host: 'mail.attacker.test', security: 'none' }, moved));
    expect(pageText()).toMatch(
      /perhaps by a stranger\. First check where it would be sent: host, port and encryption/,
    );
    await opened.user.click(radio(/^Enter a password/));
    const receiver = (): string | undefined =>
      screen.getByText(/^This password is sent to /).textContent;
    expect(receiver()).toBe(
      'This password is sent to mail.attacker.test, port 587, encryption: No encryption. Check first that this is your mail server.',
    );
    const typed = screen.getByLabelText('New password');
    expect(typed.getAttribute('aria-describedby')).toContain(
      screen.getByText(/^This password is sent to /).id,
    );
    // It follows the fields, and names nobody without a host. An error does not hide it.
    const host = screen.getByRole('textbox', { name: 'Host' });
    await opened.user.clear(host);
    expect(screen.queryByText(/^This password is sent to /)).toBeNull();
    await opened.user.type(host, 'smtp.example.com');
    await press(opened.user, 'Save');
    await screen.findByText(/^Enter the password, at most 1024 bytes/);
    expect(receiver()).toMatch(/^This password is sent to smtp\.example\.com, port 587/);
  });

  it('leaves it open whose password it is after a lost answer', async () => {
    const opened = await mail(answer(), (server) => {
      server.on('PUT /settings/smtp', 'lost');
    });
    await opened.user.click(radio(/^Enter a password/));
    await opened.user.type(screen.getByLabelText('New password'), TYPED);
    await press(opened.user, 'Save');
    opened.server.on('GET /settings/smtp', json({ ...BODY, meta: meta(AVAILABLE, '"v2"') }));
    await opened.user.click(await screen.findByRole('button', { name: 'Check now' }));
    await heading('This setting was changed in the meantime');
    expect(screen.getByText(/^The server did not answer, and the setting is another/)).toBeTruthy();
    await press(opened.user, 'Take the version of the server');
    await heading('Setting');
    expect(pageText()).not.toContain(TYPED);
  });

  it('shows every field the server does not take', async () => {
    const opened = await mail(answer(), (server) => {
      server.on(
        'PUT /settings/smtp',
        wrongFields({
          host: 'x',
          port: 'x',
          security: 'x',
          username: 'x',
          from: 'x',
          from_name: 'x',
        }),
      );
    });
    await press(opened.user, 'Save');
    await screen.findByText('Enter a host name or an IP address, without a port.');
    for (const [role, name] of [
      ['textbox', 'Host'],
      ['textbox', 'Port'],
      ['combobox', 'Encryption'],
      ['textbox', 'User name'],
      ['textbox', 'Sender address'],
      ['textbox', 'Sender name'],
    ] as const) {
      const field = screen.getByRole(role, { name });
      expect(field.getAttribute('aria-invalid'), name).toBe('true');
      if (role === 'textbox') {
        await opened.user.type(field, '1');
      } else {
        await opened.user.selectOptions(field, 'TLS');
      }
      expect(field.getAttribute('aria-invalid'), name).not.toBe('true');
    }
    await opened.user.click(radio(/^From a variable/));
    const variable = screen.getByRole('textbox', { name: 'Name of the variable' });
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(variable.getAttribute('aria-invalid')).toBe('true');
    });
    await opened.user.type(variable, 'X');
    expect(variable.getAttribute('aria-invalid')).not.toBe('true');
  });
});

describe('a group without a secret', () => {
  it('does not know what to do with an answer about one', async () => {
    const opened = open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        server.on('GET /settings/tokens', group({ admin_max_days: 3 }));
        server.on(
          'PUT /settings/tokens',
          problem(409, 'secrets-not-configured'),
          written('deleted'),
        );
      },
      '',
      'token-limits',
    );
    await heading('Setting');
    await press(opened.user, 'Save');
    await waitFor(() => {
      expect(alertText()).not.toBe('');
    });
  });
});

describe('the page of the stored secrets', () => {
  const OLD = {
    active_key: 'k2',
    keys: [
      { id: 'k2', configured: true, secrets: 0 },
      { id: 'k1', configured: true, secrets: 1 },
      { id: 'k0', configured: false, secrets: 2 },
    ],
    unavailable: [{ kind: 'settings', key: 'smtp', field: 'password', reason: 'key_missing' }],
  };
  const AGAIN = 'Encrypt with the active key';

  function secrets(prepare: (server: FakeServer) => void): Opened {
    return open(
      'admin',
      (server) => {
        server.on('GET /auth/session', signedIn());
        server.on('GET /account', profile({ role: 'admin' }));
        prepare(server);
      },
      '',
      'secrets',
    );
  }

  it('shows the keys and what is encrypted with them', async () => {
    secrets((server) => {
      server.on('GET /admin/secrets', keys());
    });
    await heading('Secrets can be stored');
    expect(screen.getAllByRole('row').at(-1)?.textContent).toMatch(/k1.*Active.*1/);
    expect(screen.queryByRole('button', { name: AGAIN })).toBeNull();
    expect(screen.queryByRole('heading', { name: 'Not usable' })).toBeNull();
  });

  it('says why nothing can be stored', async () => {
    secrets((server) => {
      server.on('GET /admin/secrets', keys({ writable: false, reason: 'key_invalid', keys: [] }));
    });
    await heading('Secrets cannot be stored');
    expect(screen.getByText(/^The key file of this server is not valid\./)).toBeTruthy();
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('encrypts again after a question', async () => {
    const opened = secrets((server) => {
      server.on('GET /admin/secrets', keys(OLD), keys());
      server.on(
        'POST /admin/secrets/rewrap',
        json({ rewrapped: 1, failed: 2 }),
        json({ rewrapped: 1, failed: 2 }),
        json({ rewrapped: 1, failed: 2 }),
      );
    });
    await heading('Secrets can be stored');
    expect(screen.getAllByRole('row').map((row) => row.textContent.replace(/\s+/g, ' '))).toEqual([
      expect.stringMatching(/Key.*State.*Secrets/),
      expect.stringMatching(/k2.*Active.*0/),
      expect.stringMatching(/k1.*Only for reading.*1/),
      expect.stringMatching(/k0.*Not in the key file.*2/),
    ]);
    expect(screen.getByRole('listitem').textContent).toMatch(
      /^Password of the mail server: The key it was encrypted with/,
    );
    await press(opened.user, AGAIN);
    const question = await heading('Encrypt 1 secret again?');
    expect(document.activeElement).toBe(question);
    await press(opened.user, 'Cancel');
    expect(document.activeElement).toBe(await heading('Secrets can be stored'));
    await press(opened.user, AGAIN);
    await heading('Encrypt 1 secret again?');
    await press(opened.user, AGAIN);
    await heading('Secrets can be stored');
    expect(status()).toBe('1 secret is encrypted with the active key now.');
    expect(alertText()).toBe('2 secrets could not be opened and are as they were.');
    expect(opened.server.seen.filter(({ url }) => url.endsWith('/rewrap'))).toHaveLength(1);
  });

  it('says that the key is gone, and what else fails', async () => {
    const opened = secrets((server) => {
      server.on('GET /admin/secrets', keys(OLD), keys({ writable: false, keys: [] }));
      server.on(
        'POST /admin/secrets/rewrap',
        'lost',
        wrongFields({ x: 'y' }),
        problem(409, 'secrets-not-configured'),
      );
    });
    await heading('Secrets can be stored');
    for (const text of [/./, /./]) {
      await press(opened.user, AGAIN);
      await waitFor(() => {
        expect(alertText()).toMatch(text);
      });
    }
    await press(opened.user, AGAIN);
    await heading('Secrets cannot be stored');
    expect(alertText()).toMatch(/^The server has no usable key any more/);
  });

  it('can be loaded again, and leads out without a session or the role', async () => {
    const opened = secrets((server) => {
      server.on('GET /admin/secrets', 'lost', keys(OLD));
      server.on('POST /admin/secrets/rewrap', problem(403, 'forbidden'));
    });
    await opened.user.click(await screen.findByRole('button', { name: 'Load again' }));
    await heading('Secrets can be stored');
    expect(alertText()).toBe('');
    await press(opened.user, AGAIN);
    await screen.findByText(/^Only an admin of this server/);
    opened.unmount();
    const { navigations } = secrets((server) => {
      server.on('GET /admin/secrets', problem(401, 'unauthenticated'));
      server.on('GET /auth/session', signedIn(), signedOut());
    });
    await waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Fadmin%2Fsecrets', { replace: true }]]);
    });
  });
});
