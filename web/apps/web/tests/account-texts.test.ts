import { toast } from '@mozra-the-great/kern';
import { screen, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Stop } from '../src/account/desk/lists.ts';
import { SessionStore } from '../src/account/session.ts';
import { readAllSites } from '../src/account/sites.ts';
import {
  fieldTexts,
  firstField,
  notSavedText,
  readText,
  saveText,
  type Draft,
} from '../src/account/texts/linked.ts';
import { makeLink, readTexts, withdrawLink, type OwnText } from '../src/account/texts/texts.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  json,
  ORIGIN,
  problem,
  signedIn,
  signedOut,
  TOKENS,
  type FakeServer,
} from './account-helpers.ts';
import { alertText, open, press, type Opened } from './account-page.ts';

// The edit links of texts (#51, ADR 0069): the page of their owner, and the page of whoever has one.

const READ = 'GET /auth/session';
const SITES = 'GET /sites';
const LINK = '/sites/example.org/garden/text/edit-link';
const MAKE = `POST ${LINK}`;
const WITHDRAW = `DELETE ${LINK}`;
const GET = 'GET /edit-link/text';
const PUT = 'PUT /edit-link/text';

const SINCE = '2026-12-01T10:00:00Z';
const SECRET = 'ab'.repeat(32);
const OTHER = 'cd'.repeat(32);
const URL_ = `https://stuff.example/edit#text=${SECRET}`;

const site = (
  id: number,
  meta: object = {},
  text: unknown = { title: 'Notes', files: 1 },
): object => ({
  visibility: 'public',
  meta: {
    id,
    zone: 'example.org',
    name: 'garden',
    address: 'garden.example.org',
    state: 'published',
    etag: '"one"',
    text,
    ...meta,
  },
});
const linkedSite = (id = 1): object => site(id, {}, { title: 'Notes', edit_link_since: SINCE });
const sites = (list: readonly unknown[], more: object = {}): Response =>
  json({ sites: list, ...more });

const GARDEN: OwnText = {
  domain: 'example.org',
  name: 'garden',
  address: 'garden.example.org',
  title: 'Notes',
  state: 'published',
  blocked: false,
  since: undefined,
};

const text = (content = 'one', etag = '"t1"', more: object = {}): Response =>
  json({
    title: 'Notes',
    files: [{ name: 'notes.md', language: null, content }],
    meta: { address: 'garden.example.org', etag, pictures_shown: false },
    ...more,
  });
const DRAFT: Draft = {
  title: 'Notes',
  files: [{ name: 'notes.md', language: '', content: 'two' }],
};
const saved = (etag = '"t2"'): Response => json({ result: 'updated', dry_run: false, etag });
const wrong = (...fields: readonly (readonly [string, string])[]): Response =>
  json(
    {
      type: 'https://docs.example/problems.md#validation-failed',
      status: 422,
      errors: fields.map(([pointer, code]) => ({ pointer, code, detail: 'no' })),
    },
    422,
  );

function store(prepare: (server: FakeServer) => void): [SessionStore, FakeServer] {
  const server = fakeServer();
  server.on(READ, signedIn());
  prepare(server);
  return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  toast.clear();
  vi.restoreAllMocks();
  window.history.replaceState(null, '', '/');
});

describe('all own sites', () => {
  const read = (...answers: readonly (Response | 'lost')[]): [Promise<unknown>, FakeServer] => {
    const [session, server] = store((fake) => {
      fake.on(SITES, ...answers);
    });
    const idOf = ({ id }: Readonly<Record<string, unknown>>): number | undefined =>
      typeof id === 'number' ? id : undefined;
    return [readAllSites(session, idOf), server];
  };
  const asked = (server: FakeServer): string[] =>
    server.seen
      .filter(({ operation }) => operation === SITES)
      .map(({ url }) => new URL(url).search);

  it('come in pages', async () => {
    const [found, server] = read(
      sites([{ id: 1 }], { next: 1 }),
      sites([{ id: 2 }], { next: 2 }),
      sites([{ id: 3 }], { next: null }),
    );
    await expect(found).resolves.toEqual({ kind: 'read', items: [1, 2, 3] });
    expect(asked(server)).toEqual(['', '?after=1', '?after=2']);
  });

  it.each([[[1, 1]], [[2, 1]], [[0]], [['5']]])(
    'end where the list does not go on: %j',
    async (nexts) => {
      const [found, server] = read(...nexts.map((next) => sites([{ id: 7 }], { next })));
      await expect(found).resolves.toMatchObject({ kind: 'read' });
      expect(asked(server)).toHaveLength(nexts.length);
    },
  );

  it.each([
    ['no answer', 'lost' as const, 'unreachable'],
    ['no list', json({}), 'unreachable'],
    ['no object', json(null), 'unreachable'],
    ['a site that is not understood', sites([{ id: 1 }, {}]), 'unreachable'],
    ['no session', problem(401, 'unauthenticated'), 'signed-out'],
  ])('are not half a list: %s', async (_name, answer, kind) => {
    const [found] = read(answer);
    await expect(found).resolves.toEqual({ kind });
  });
});

describe('reading the own texts', () => {
  const read = async (...list: readonly unknown[]): Promise<unknown> => {
    const [session] = store((server) => {
      server.on(SITES, sites(list));
    });
    return readTexts(session);
  };

  it('leaves out what is no text', async () => {
    const found = await read(
      site(1, {}, null),
      site(2, { text: undefined }),
      site(3),
      linkedSite(4),
      site(5, { state: 'expired' }, { edit_link_since: null }),
    );
    expect(found).toEqual({
      kind: 'read',
      items: [
        GARDEN,
        { ...GARDEN, since: new Date(SINCE) },
        { ...GARDEN, title: '', state: 'expired' },
      ],
    });
  });

  it.each([
    ['no facts', { visibility: 'public' }],
    ['no domain', site(1, { zone: 1 })],
    ['no name', site(1, { name: undefined })],
    ['no address', site(1, { address: null })],
    ['an unknown state', site(1, { state: 'lost' })],
    ['a title that is none', site(1, {}, { title: 1 })],
    ['a time that is none', site(1, {}, { title: '', edit_link_since: 'yesterday' })],
  ])('does not take half a list: %s', async (_name, entry) => {
    await expect(read(entry)).resolves.toEqual({ kind: 'unreachable' });
  });

  it('says why there is none', async () => {
    const [session] = store((server) => {
      server.on(SITES, problem(403, 'forbidden'));
    });
    await expect(readTexts(session)).resolves.toEqual({ kind: 'forbidden' });
  });
});

describe('the link of a text', () => {
  // Whoever has the link changes the version at any time, and would keep the owner from ending it.
  it('is made and withdrawn whatever the version of the text is', async () => {
    const [session, server] = store((fake) => {
      fake.on(MAKE, json({ result: 'updated', link: URL_ }, 201));
      fake.on(WITHDRAW, json({ result: 'updated' }));
    });
    await expect(makeLink(session, GARDEN)).resolves.toEqual({ kind: 'done', link: URL_ });
    await expect(withdrawLink(session, GARDEN)).resolves.toEqual({
      kind: 'done',
      pending: false,
    });
    expect(
      server.seen.slice(1).map(({ operation, based, token }) => [operation, based, token]),
    ).toEqual([
      [MAKE, undefined, TOKENS.second],
      [WITHDRAW, undefined, TOKENS.second],
    ]);
  });

  it.each([
    [{ resource: { meta: { version: { state: 'publishing' } } } }, true],
    [{ resource: { meta: { version: { state: 'filling' } } } }, false],
    [{ resource: { meta: { version: null } } }, false],
    [{ resource: { meta: null } }, false],
    [{ resource: null }, false],
  ])('says whether a change still appears after the withdrawal: %j', async (answer, pending) => {
    const [session] = store((server) => {
      server.on(WITHDRAW, json({ result: 'updated', ...answer }));
    });
    await expect(withdrawLink(session, GARDEN)).resolves.toEqual({ kind: 'done', pending });
  });

  it.each([
    [problem(412, 'precondition-failed'), 'changed'],
    [problem(404, 'not-found'), 'gone'],
    [problem(401, 'unauthenticated'), 'signed-out'],
    ['lost' as const, 'unreachable'],
  ])('is not there after a refusal', async (answer, kind) => {
    const [session] = store((server) => {
      server.on(MAKE, answer);
      server.on(WITHDRAW, answer);
    });
    await expect(makeLink(session, GARDEN)).resolves.toEqual({ kind });
    await expect(withdrawLink(session, GARDEN)).resolves.toEqual({ kind });
  });

  it('is not made up', async () => {
    const [session] = store((server) => {
      server.on(MAKE, json({ result: 'updated' }, 201), json({ link: 1 }, 201));
    });
    await expect(makeLink(session, GARDEN)).resolves.toEqual({ kind: 'unreachable' });
    await expect(makeLink(session, GARDEN)).resolves.toEqual({ kind: 'unreachable' });
  });
});

describe('reading with a link', () => {
  const read = async (answer: Response | 'lost'): Promise<unknown> => {
    const [session] = store((server) => {
      server.on(GET, answer);
    });
    return readText(session, SECRET);
  };

  it('sends the secret in one header and nowhere else', async () => {
    const [session, server] = store((fake) => {
      fake.on(
        GET,
        text('one', '"t1"', {
          files: [
            { name: 'a', language: 'rust', content: '' },
            { name: 'b', content: 'x' },
          ],
        }),
      );
    });
    await expect(readText(session, SECRET)).resolves.toEqual({
      kind: 'read',
      text: {
        title: 'Notes',
        address: 'garden.example.org',
        etag: '"t1"',
        files: [
          { name: 'a', language: 'rust', content: '' },
          { name: 'b', language: '', content: 'x' },
        ],
      },
    });
    const [seen] = server.seen;
    expect(seen).toMatchObject({ authorization: `EditLink ${SECRET}`, body: '' });
    expect(seen?.url).toBe(`${ORIGIN}/api/v1/edit-link/text`);
  });

  it.each([
    [problem(401, 'unauthenticated'), { kind: 'dead' }],
    [problem(429, 'too-many-requests', { 'retry-after': '3' }), { kind: 'wait', seconds: 3 }],
    ['lost' as const, { kind: 'unreachable' }],
    [json(null), { kind: 'unreachable' }],
    [json({ title: '', files: [] }), { kind: 'unreachable' }],
    [text('', '"t1"', { title: 1 }), { kind: 'unreachable' }],
    [text('', '"t1"', { files: {} }), { kind: 'unreachable' }],
    [text('', '"t1"', { files: [{ name: 1, content: '' }] }), { kind: 'unreachable' }],
    [text('', '"t1"', { files: [{ name: 'a', content: 1 }] }), { kind: 'unreachable' }],
    [
      text('', '"t1"', { files: [{ name: 'a', content: '', language: 1 }] }),
      { kind: 'unreachable' },
    ],
    [text('', '"t1"', { meta: { etag: '"t1"' } }), { kind: 'unreachable' }],
    [text('', '"t1"', { meta: { address: 'a' } }), { kind: 'unreachable' }],
  ])('does not make a text up: case %#', async (answer, outcome) => {
    await expect(read(answer)).resolves.toEqual(outcome);
  });
});

describe('saving with a link', () => {
  const save = async (
    answer: Response | 'lost',
    now?: Response | 'lost',
    draft = DRAFT,
  ): Promise<unknown> => {
    const [session] = store((server) => {
      server.on(PUT, answer);
      if (now !== undefined) {
        server.on(GET, now);
      }
    });
    return saveText(session, SECRET, '"t1"', draft);
  };

  it('sends the text, the version it is based on and the secret', async () => {
    const [session, server] = store((fake) => {
      fake.on(PUT, saved());
    });
    const draft = {
      title: ' Plans ',
      files: [
        { name: 'a.md', language: ' ', content: ' x ' },
        { name: 'b', language: ' rust ', content: '' },
      ],
    };
    await expect(saveText(session, SECRET, '"t1"', draft)).resolves.toEqual({
      kind: 'saved',
      etag: '"t2"',
    });
    const seen = server.seen.at(-1);
    expect(seen).toMatchObject({
      operation: PUT,
      url: `${ORIGIN}/api/v1/edit-link/text`,
      authorization: `EditLink ${SECRET}`,
      based: '"t1"',
      token: TOKENS.second,
    });
    expect(JSON.parse(String(seen?.body))).toEqual({
      title: ' Plans ',
      files: [
        { name: 'a.md', language: null, content: ' x ' },
        { name: 'b', language: 'rust', content: '' },
      ],
    });
  });

  it.each([
    [problem(401, 'unauthenticated'), { kind: 'dead' }],
    [problem(412, 'precondition-failed'), { kind: 'changed' }],
    [problem(409, 'limit-reached'), { kind: 'limit' }],
    [problem(409, 'conflict'), { kind: 'conflict' }],
    [problem(403, 'forbidden'), { kind: 'forbidden' }],
    [
      wrong(['/title', 'invalid_value']),
      { kind: 'fields', fields: new Map([['title', 'invalid_value']]) },
    ],
  ])('says why it did not: case %#', async (answer, outcome) => {
    await expect(save(answer)).resolves.toEqual(outcome);
  });

  it.each([
    ['it is there', text('two', '"t9"'), { kind: 'saved', etag: '"t9"' }],
    ['nothing has changed', text('one', '"t1"'), { kind: 'unreachable' }],
    ['somebody else was there', text('three', '"t9"'), { kind: 'changed' }],
    ['the link is over', problem(401, 'unauthenticated'), { kind: 'unreachable' }],
    ['there is no answer to that either', 'lost' as const, { kind: 'unreachable' }],
  ])('looks what became of it without an answer: %s', async (_name, now, outcome) => {
    await expect(save('lost', now)).resolves.toEqual(outcome);
  });

  it('knows its own text again when the server has dropped the spaces around the title', async () => {
    const draft = { ...DRAFT, title: '  Notes ' };
    await expect(save(problem(500, 'internal'), text('two', '"t9"'), draft)).resolves.toEqual({
      kind: 'saved',
      etag: '"t9"',
    });
  });
});

describe('what the form says', () => {
  it('has a text for every field that the server can name', () => {
    const fields = new Map([
      ['title', 'invalid_value'],
      ['files', 'too_many'],
      ['files/0/name', 'duplicate'],
      ['files/10/name', 'invalid_value'],
      ['files/1/language', 'invalid_value'],
      ['files/1/content', 'invalid_value'],
      ['files/1/colour', 'unknown_field'],
      ['files/x/name', 'invalid_value'],
      ['files/1/name/x', 'invalid_value'],
      ['my/files/1/name', 'invalid_value'],
      ['pictures', 'unknown_field'],
    ]);
    expect(fieldTexts(fields)).toEqual({
      title: 'edit.titleWrong',
      files: 'edit.filesWrong',
      'files/0/name': 'edit.nameTwice',
      'files/10/name': 'edit.nameWrong',
      'files/1/language': 'edit.languageWrong',
      'files/1/content': 'edit.contentWrong',
    });
  });

  it('goes to the first one in the order of the form', () => {
    const file = { name: '', language: '', content: '' };
    const draft = { title: '', files: [file, file] };
    const first = (...names: readonly string[]): string | undefined =>
      firstField(Object.fromEntries(names.map((name) => [name, 'edit.nameWrong'])), draft);
    expect(first('files/1/name', 'files/0/content', 'files/0/language')).toBe('files/0/language');
    expect(first('files/1/content', 'files/1/name')).toBe('files/1/name');
    expect(first('files/1/content', 'title')).toBe('title');
    expect(first('files/1/content')).toBe('files/1/content');
    expect(first('files', 'files/2/name')).toBeUndefined();
    expect(first()).toBeUndefined();
  });

  it('has a text for every reason', () => {
    const texts: readonly (readonly [
      Exclude<Stop, { kind: 'fields' | 'signed-out' }> | { kind: 'dead' },
      RegExp,
    ])[] = [
      [{ kind: 'changed' }, /^Not saved: somebody else has changed the text/],
      [{ kind: 'dead' }, /^The text was not saved: the edit link does not work any more/],
      [{ kind: 'gone' }, /^The text was not saved: the edit link does not work any more/],
      [{ kind: 'limit' }, /^Not saved: there is no room/],
      [{ kind: 'forbidden' }, /^Not saved: the text cannot be changed at the moment/],
      [{ kind: 'conflict' }, /^Not saved: the text is just being published/],
      [{ kind: 'step-up-needed' }, /^The server refused the request/],
      [{ kind: 'content-blocked' }, /^Not saved: a moderator of this server has blocked/],
      [{ kind: 'refused' }, /^The server refused the request/],
      [{ kind: 'wait', seconds: 5 }, /5 seconds/],
      [{ kind: 'locked' }, /recovery code/],
      [{ kind: 'app-unavailable' }, /recovery code/],
      [{ kind: 'unreachable' }, /^The server does not answer/],
    ];
    for (const [reason, said] of texts) {
      expect(notSavedText(reason), reason.kind).toMatch(said);
    }
  });
});

describe('the page of the owner', () => {
  function start(prepare: (server: FakeServer) => void): Opened {
    return open('texts', (server) => {
      server.on(READ, signedIn());
      prepare(server);
    });
  }
  const cells = (): (string | null)[] =>
    within(screen.getByRole('row', { name: /garden/ }))
      .getAllByRole('cell')
      .slice(0, 3)
      .map((cell) => cell.textContent.trim());

  it('makes the first link at once and shows it once', async () => {
    const { user, server } = start((fake) => {
      fake.on(SITES, sites([site(1)]), sites([linkedSite()]));
      fake.on(MAKE, json({ result: 'updated', link: URL_ }, 201));
    });
    await screen.findByText('garden.example.org');
    expect(cells()).toEqual(['Notes', 'Online', 'None: only you']);
    expect(screen.queryByRole('button', { name: /^Withdraw/ })).toBeNull();
    await press(user, 'Make a link for garden.example.org');
    const heading = await screen.findByRole('heading', {
      name: 'The edit link of garden.example.org is ready',
    });
    await vi.waitFor(() => {
      expect(document.activeElement).toBe(heading);
    });
    expect(screen.getByText(URL_)).toBeTruthy();
    await press(user, 'Done');
    await screen.findByText(/^Since /);
    expect(document.body.innerHTML).not.toContain(SECRET);
    expect(server.operations()).toEqual([READ, SITES, MAKE, READ, SITES]);
  });

  it('takes nothing on until it knows the list after a new link', async () => {
    let answer: (response: Response) => void = () => undefined;
    const { user, server } = start((fake) => {
      fake.on(
        SITES,
        sites([linkedSite()]),
        new Promise<Response>((resolve) => {
          answer = resolve;
        }),
        sites([site(1)]),
      );
      fake.on(MAKE, json({ result: 'updated', link: URL_ }, 201));
      fake.on(WITHDRAW, json({ result: 'updated' }));
    });
    await screen.findByText('garden.example.org');
    await press(user, 'New link for garden.example.org');
    await press(user, 'New link');
    await screen.findByText(URL_);
    await press(user, 'Done');
    // The secret goes at once, and so does the row, which does not know the new link yet.
    expect(document.body.innerHTML).not.toContain(SECRET);
    const name = 'Withdraw the link of garden.example.org';
    expect(screen.queryByRole('button', { name })).toBeNull();
    const now = { title: 'Notes', edit_link_since: SINCE };
    answer(sites([site(1, {}, now)]));
    await screen.findByRole('button', { name });
    expect(document.activeElement).toBe(screen.getByRole('heading', { name: 'Your texts' }));
    await press(user, 'Withdraw the link of garden.example.org');
    await press(user, 'Withdraw the link');
    await screen.findByText('The edit link of garden.example.org is withdrawn.');
    expect(server.operations()).toContain(WITHDRAW);
  });

  it('asks before it replaces one, and does nothing when the visitor does not want it', async () => {
    const { user, server } = start((fake) => {
      fake.on(SITES, sites([linkedSite()]));
      fake.on(MAKE, json({ result: 'updated', link: URL_ }, 201));
    });
    await screen.findByText('garden.example.org');
    await press(user, 'New link for garden.example.org');
    expect(screen.getByText(/^The link that there is now stops working/)).toBeTruthy();
    await press(user, 'Cancel');
    expect(server.operations()).not.toContain(MAKE);
    await press(user, 'New link for garden.example.org');
    await press(user, 'New link');
    await screen.findByText(URL_);
  });

  it('withdraws one', async () => {
    const { user } = start((fake) => {
      fake.on(SITES, sites([linkedSite()]), sites([site(1)]));
      fake.on(WITHDRAW, json({ result: 'updated' }));
    });
    await screen.findByText('garden.example.org');
    await press(user, 'Withdraw the link of garden.example.org');
    expect(screen.getByText(/What others have changed already stays/)).toBeTruthy();
    await press(user, 'Withdraw the link');
    await screen.findByText('The edit link of garden.example.org is withdrawn.');
    expect(cells()[2]).toBe('None: only you');
  });

  it('says that a change still appears after the withdrawal', async () => {
    const { user } = start((fake) => {
      fake.on(SITES, sites([linkedSite()]), sites([site(1)]));
      const resource = { meta: { version: { state: 'publishing' } } };
      fake.on(WITHDRAW, json({ result: 'updated', resource }));
    });
    await screen.findByText('garden.example.org');
    await press(user, 'Withdraw the link of garden.example.org');
    await press(user, 'Withdraw the link');
    await screen.findByText(/is withdrawn\. A change that was sent before is just being published/);
  });

  it.each([
    ['nothing came of it', site(1), /nothing has changed so far/],
    ['there is a link that nobody saw', linkedSite(), /has made a new link, which nobody has seen/],
  ])('says what became of a new link without an answer: %s', async (_name, now, said) => {
    const { user } = start((fake) => {
      fake.on(SITES, sites([site(1)]), sites([now]));
      fake.on(MAKE, 'lost');
    });
    await screen.findByText('garden.example.org');
    await press(user, 'Make a link for garden.example.org');
    await vi.waitFor(() => {
      expect(alertText()).toMatch(said);
    });
  });

  it.each([
    ['it is done', site(1), false],
    ['it is not', linkedSite(), true],
  ])('says what became of a withdrawal without an answer: %s', async (_name, now, failed) => {
    const { user } = start((fake) => {
      fake.on(SITES, sites([linkedSite()]), sites([now]));
      fake.on(WITHDRAW, 'lost');
    });
    await screen.findByText('garden.example.org');
    await press(user, 'Withdraw the link of garden.example.org');
    await press(user, 'Withdraw the link');
    await vi.waitFor(() => {
      expect(alertText()).toMatch(failed ? /nothing has changed so far/ : /is withdrawn/);
    });
    expect(screen.getByRole('heading', { name: 'Your texts' })).toBeTruthy();
  });

  it('goes back to the list when the server says that the text has changed', async () => {
    const { user } = start((fake) => {
      fake.on(SITES, sites([linkedSite()]));
      fake.on(MAKE, problem(412, 'precondition-failed'));
    });
    await screen.findByText('garden.example.org');
    await press(user, 'New link for garden.example.org');
    await press(user, 'New link');
    await vi.waitFor(() => {
      expect(alertText()).toMatch(/^It was changed in the meantime/);
    });
    expect(screen.getByRole('table')).toBeTruthy();
  });

  it('tells a visitor who has left that a link was made', async () => {
    const warn = vi.spyOn(toast, 'warn');
    let answer: (response: Response) => void = () => undefined;
    const { user, unmount } = start((fake) => {
      fake.on(SITES, sites([site(1)]));
      fake.on(
        MAKE,
        new Promise<Response>((resolve) => {
          answer = resolve;
        }),
      );
    });
    await screen.findByText('garden.example.org');
    await press(user, 'Make a link for garden.example.org');
    unmount();
    answer(json({ result: 'updated', link: URL_ }, 201));
    await vi.waitFor(() => {
      expect(warn).toHaveBeenCalledOnce();
    });
    expect(JSON.stringify(warn.mock.calls)).not.toContain(SECRET);
    expect(document.body.innerHTML).not.toContain(SECRET);
  });

  it('asks for a sign-in, and says when the account may not see it', async () => {
    const { navigations, unmount } = open('texts', (server) => {
      server.on(READ, signedOut());
    });
    await vi.waitFor(() => {
      expect(navigations).toEqual([['/login?next=%2Faccount%2Ftexts', { replace: true }]]);
    });
    unmount();
    start((server) => {
      server.on(SITES, problem(403, 'forbidden'));
    });
    await screen.findByText(/^The server refused the request\./);
  });

  it('has a title for a text without one, and can be tried again', async () => {
    const { user } = open('texts', (server) => {
      server.on(READ, 'lost', signedIn());
      server.on(SITES, sites([site(1, { state: 'unpublished' }, {})]));
    });
    await screen.findByRole('button', { name: 'Load again' });
    await press(user, 'Load again');
    await screen.findByText('garden.example.org');
    expect(cells()).toEqual(['Without a title', 'Taken offline', 'None: only you']);
  });

  it('says that a moderator took a text down', async () => {
    open('texts', (server) => {
      server.on(READ, signedIn());
      server.on(SITES, sites([site(1, { blocked_since: SINCE })]));
    });
    await screen.findByText('garden.example.org');
    expect(cells()).toEqual(['Notes', 'Blocked by a moderator', 'None: only you']);
  });
});

describe('the page of whoever has the link', () => {
  function start(hash: string, prepare: (server: FakeServer) => void): Opened {
    window.history.replaceState(null, '', `/edit${hash}`);
    return open('edit', prepare);
  }
  const field = (name: string, at = 0): HTMLInputElement => {
    const found = screen.getAllByLabelText<HTMLInputElement>(name)[at];
    if (found === undefined) {
      throw new Error(`no field ${name}`);
    }
    return found;
  };
  const status = (): string =>
    document.querySelector('main .k-status-message[role="status"]')?.textContent.trim() ?? '';

  it('takes the secret out of the address, and saves with it', async () => {
    const { user, server } = start(`#text=${SECRET}`, (fake) => {
      fake.on(GET, text());
      fake.on(PUT, saved('"t2"'), saved('"t3"'));
    });
    expect(window.location.href).not.toContain(SECRET);
    await screen.findByText(/^You are changing the text at garden\.example\.org/);
    expect(field('Title (optional)').value).toBe('Notes');
    expect(field('Content').value).toBe('one');
    await user.type(field('Content'), ' and two');
    await press(user, 'Save');
    await vi.waitFor(() => {
      expect(status()).toBe('Saved. The text at garden.example.org is up to date.');
    });
    // The next one is based on what was saved. Typing takes the message away.
    await user.type(field('Title (optional)'), '!');
    expect(status()).toBe('');
    await press(user, 'Save');
    await vi.waitFor(() => {
      expect(server.seen.filter(({ operation }) => operation === PUT)).toHaveLength(2);
    });
    const writes = server.seen.filter(({ operation }) => operation === PUT);
    expect(writes.map(({ based }) => based)).toEqual(['"t1"', '"t2"']);
    expect(writes.map(({ body }) => JSON.parse(body) as unknown)).toEqual([
      { title: 'Notes', files: [{ name: 'notes.md', language: null, content: 'one and two' }] },
      { title: 'Notes!', files: [{ name: 'notes.md', language: null, content: 'one and two' }] },
    ]);
    expect(document.documentElement.outerHTML).not.toContain(SECRET);
  });

  it.each([
    ['', /^Open the edit link that you were given/],
    ['#main', /^Open the edit link that you were given/],
    ['#text=short', /^This edit link is incomplete/],
  ])('asks nobody without a link: %j', async (hash, said) => {
    const { server } = start(hash, () => undefined);
    await screen.findByText(said);
    expect(server.seen).toEqual([]);
  });

  it('says when a link opens nothing, and takes the next one', async () => {
    const { server } = start(`#text=${SECRET}`, (fake) => {
      fake.on(GET, problem(401, 'unauthenticated'), text('other'));
    });
    await screen.findByText(/^This edit link opens no text/);
    window.history.replaceState(null, '', `/edit#text=${OTHER}`);
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await screen.findByText(/^You are changing the text/);
    expect(field('Content').value).toBe('other');
    expect(server.seen.map(({ authorization }) => authorization)).toEqual([
      `EditLink ${SECRET}`,
      `EditLink ${OTHER}`,
    ]);
    // A fragment that is no link changes nothing, and a cut one is no text.
    window.history.replaceState(null, '', '/edit#main');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    expect(field('Content').value).toBe('other');
    window.history.replaceState(null, '', '/edit#text=cut');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await screen.findByText(/^This edit link is incomplete/);
  });

  it('shows the text of the link that was opened last', async () => {
    let late: (response: Response) => void = () => undefined;
    start(`#text=${SECRET}`, (fake) => {
      fake.on(
        GET,
        new Promise<Response>((resolve) => {
          late = resolve;
        }),
        text('second'),
      );
    });
    window.history.replaceState(null, '', `/edit#text=${OTHER}`);
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await screen.findByText(/^You are changing the text/);
    late(text('first'));
    await new Promise((resolve) => {
      setTimeout(resolve, 0);
    });
    expect(field('Content').value).toBe('second');
  });

  it('can be tried again, and says how long to wait', async () => {
    const { user } = start(`#text=${SECRET}`, (fake) => {
      fake.on(GET, 'lost', problem(429, 'too-many-requests', { 'retry-after': '7' }));
    });
    await user.click(await screen.findByRole('button', { name: /again/i }));
    await screen.findByText(/7 seconds/);
  });

  it('keeps what was typed when nothing was saved', async () => {
    const { user } = start(`#text=${SECRET}`, (fake) => {
      fake.on(GET, text(), text('theirs', '"t5"'));
      fake.on(PUT, problem(412, 'precondition-failed'), saved('"t6"'));
    });
    await screen.findByText(/^You are changing the text/);
    await user.type(field('Content'), ' mine');
    await press(user, 'Save');
    await vi.waitFor(() => {
      expect(alertText()).toMatch(/^Not saved: somebody else has changed the text/);
    });
    expect(field('Content').value).toBe('one mine');
    await press(user, 'Load the current version');
    await vi.waitFor(() => {
      expect(field('Content').value).toBe('theirs');
    });
    expect(alertText()).toBe('');
    expect(screen.queryByRole('button', { name: 'Load the current version' })).toBeNull();
  });

  it('adds and removes files, and wants a name for each', async () => {
    const { user, server } = start(`#text=${SECRET}`, (fake) => {
      fake.on(GET, text());
      fake.on(PUT, wrong(['/files/1/name', 'duplicate']), saved());
    });
    await screen.findByText(/^You are changing the text/);
    expect(screen.queryByRole('button', { name: /^Remove/ })).toBeNull();
    await press(user, 'Add a file');
    expect(document.activeElement).toBe(field('File name', 1));
    await press(user, 'Save');
    expect(screen.getByText('Enter a file name.')).toBeTruthy();
    expect(document.activeElement).toBe(field('File name', 1));
    expect(server.operations()).not.toContain(PUT);
    await user.type(field('File name', 1), 'notes.md');
    expect(screen.queryByText('Enter a file name.')).toBeNull();
    await user.type(field('Language (optional)', 1), 'rust');
    await press(user, 'Save');
    await screen.findByText('Another file has this name.');
    await vi.waitFor(() => {
      expect(document.activeElement).toBe(field('File name', 1));
    });
    await press(user, 'Remove file 1');
    expect(screen.queryByText('Another file has this name.')).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Add a file' }));
    await press(user, 'Save');
    await vi.waitFor(() => {
      expect(status()).toMatch(/^Saved/);
    });
    expect(JSON.parse(String(server.seen.at(-1)?.body))).toEqual({
      title: 'Notes',
      files: [{ name: 'notes.md', language: 'rust', content: '' }],
    });
  });

  it.each([
    [wrong(['/files', 'too_many']), /^There are too many files/],
    [wrong(['/pictures', 'unknown_field']), /^The server refused the request/],
    [problem(401, 'unauthenticated'), /^The text was not saved: the edit link does not work/],
  ])('says what is no matter of one field: case %#', async (answer, said) => {
    const { user } = start(`#text=${SECRET}`, (fake) => {
      fake.on(GET, text());
      fake.on(PUT, answer);
    });
    await screen.findByText(/^You are changing the text/);
    await press(user, 'Save');
    await vi.waitFor(() => {
      expect(alertText()).toMatch(said);
    });
    expect(field('Content').value).toBe('one');
  });
});
