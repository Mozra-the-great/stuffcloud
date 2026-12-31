import { Blob as NodeBlob } from 'node:buffer';
import { screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  createSite,
  KeyClient,
  readAnonymousHosting,
  type KeySite,
} from '../src/account/anonymous/key.ts';
import { KeyedSite } from '../src/account/anonymous/keyed-site.svelte.ts';
import { SessionStore } from '../src/account/session.ts';
import { TextDraft } from '../src/account/texts/draft.svelte.ts';
import { versionOf } from '../src/account/upload/site.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  json,
  later,
  ORIGIN,
  problem,
  signedIn,
  signedOut,
  TOKENS,
  wrongFields,
  type FakeServer,
} from './account-helpers.ts';
import { open } from './account-page.ts';

// Sites without an account (#54): what goes to the server with a key, and what becomes of an answer.

const KEY = 'ab'.repeat(32);
const SITE = 'GET /anonymous-site';
const START = 'POST /anonymous-site/versions';
const INDEX = 'PUT /anonymous-site/versions/v1/files/index.html';
const PUBLISH = 'POST /anonymous-site/versions/v1/publish';
const DROP = 'DELETE /anonymous-site/versions/v1';
const DOWN = 'POST /anonymous-site/take-down';
const DELETE = 'DELETE /anonymous-site';
const GET_TEXT = 'GET /anonymous-site/text';
const PUT_TEXT = 'PUT /anonymous-site/text';

const ENDS = '2027-01-30T10:00:00Z';
const VERSION = { id: 'v1', state: 'draft', usage: { bytes: 1, files: 2, folders: 3 } };
const document_ = (meta: object = {}): object => ({
  meta: { address: 'k.example.org', state: 'published', etag: '"1"', ...meta },
});
const written = (meta?: object): Response => json({ resource: document_(meta) });
const ONLINE: KeySite = {
  address: 'k.example.org',
  state: 'published',
  blocked: false,
  ends: undefined,
  text: false,
  version: undefined,
};
const TEXT = { title: 'Notes', files: [{ name: 'a.md', language: '', content: 'one' }] };
const textDocument = (content = 'one'): Response =>
  json({
    title: 'Notes',
    files: [{ name: 'a.md', language: null, content }],
    meta: { address: 'k.example.org', etag: '"t"' },
  });

interface Sent {
  readonly operation: string;
  readonly headers: Headers;
}

function client(prepare: (server: FakeServer) => void): {
  readonly key: KeyClient;
  readonly server: FakeServer;
  readonly session: SessionStore;
  readonly sent: Sent[];
} {
  const server = fakeServer();
  server.on('GET /auth/session', signedOut());
  prepare(server);
  const sent: Sent[] = [];
  const session = new SessionStore(ORIGIN, {
    fetch: (input, init) => {
      const request = new Request(input, init);
      const { pathname } = new URL(request.url);
      sent.push({
        operation: `${request.method} ${pathname.replace('/api/v1', '')}`,
        headers: request.headers,
      });
      return server.fetch(request);
    },
  });
  return { key: new KeyClient(session, KEY), server, session, sent };
}

function keyed(
  prepare: (server: FakeServer) => void,
  site: KeySite = ONLINE,
): { readonly site: KeyedSite; readonly server: FakeServer; readonly writes: () => string[] } {
  const { key, server } = client(prepare);
  return {
    site: new KeyedSite({ client: key, site, maxDays: 30, fresh: false }),
    server,
    writes: () => server.operations().filter((name) => !name.startsWith('GET')),
  };
}
const FILES = [{ path: 'index.html', file: new NodeBlob(['x']) as unknown as Blob }];
const settle = (): Promise<void> =>
  new Promise((resolve) => {
    setTimeout(resolve, 20);
  });

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('what goes to the server with a key', () => {
  it.each<
    readonly [string, (key: KeyClient) => Promise<{ readonly kind: string }>, string, unknown]
  >([
    [SITE, (key) => key.read(), 'done', undefined],
    [START, (key) => key.start(), 'done', undefined],
    [DROP, (key) => key.drop('v1'), 'done', undefined],
    [PUBLISH, (key) => key.publish('v1', '1h'), 'done', { lifetime: '1h' }],
    [DOWN, (key) => key.takeDown(), 'done', undefined],
    ['POST /anonymous-site/put-up', (key) => key.putUp(), 'done', undefined],
    ['PUT /anonymous-site/lifetime', (key) => key.setEnd('7d'), 'done', { lifetime: '7d' }],
    [DELETE, (key) => key.remove(), 'deleted', undefined],
    [GET_TEXT, (key) => key.readText(), 'read', undefined],
    [
      PUT_TEXT,
      (key) => key.saveText(TEXT, '"t"', undefined),
      'saved',
      { title: 'Notes', files: [{ name: 'a.md', language: null, content: 'one' }] },
    ],
  ])('%s', async (operation, call, kind, body) => {
    const answer = operation === SITE ? json(document_()) : written();
    const { key, server } = client((fake) => {
      fake.on(operation, operation === GET_TEXT ? textDocument() : answer);
    });
    expect((await call(key)).kind).toBe(kind);
    const seen = server.seen.at(-1);
    expect(seen).toMatchObject({
      operation,
      authorization: `SiteKey ${KEY}`,
      token: operation.startsWith('GET') ? null : TOKENS.first,
    });
    expect(seen?.body === '' ? undefined : JSON.parse(String(seen?.body))).toEqual(body);
    // The first save of a text is based on nothing; every later one on what was read.
    expect(seen?.based).toBe(operation === PUT_TEXT ? '"t"' : undefined);
    expect(new URL(String(seen?.url)).search).toBe('');
  });

  it('is a file as it is, in its folders', async () => {
    const { key, server, sent } = client((fake) => {
      fake.on('PUT /anonymous-site/versions/v1/files/a%20b/%7Bpath%7D%24%26.txt', json({}));
    });
    const content = new TextEncoder().encode('Hello').buffer;
    const { signal } = new AbortController();
    expect(await key.put('v1', 'a b/{path}$&.txt', content, signal)).toEqual({ kind: 'stored' });
    expect(server.seen.at(-1)).toMatchObject({
      body: 'Hello',
      token: TOKENS.first,
      authorization: `SiteKey ${KEY}`,
    });
    expect(sent.at(-1)?.headers.get('content-type')).toBe('application/octet-stream');
    expect(await key.put('v1', 'a', content, AbortSignal.abort())).toEqual({ kind: 'unreachable' });
  });

  it('is no key for a new site, and the key is only for its client', async () => {
    const { session, server } = client((fake) => {
      fake.on('POST /anonymous-sites', json({ resource: document_(), key: KEY }));
    });
    const made = await createSite(session, 'example.org');
    expect(made).toMatchObject({ kind: 'made', site: ONLINE });
    expect(server.seen.at(-1)).toMatchObject({
      authorization: undefined,
      token: TOKENS.first,
      body: '{"zone":"example.org"}',
    });
    expect(JSON.stringify(made)).not.toContain(KEY);
  });
});

describe('what the server says', () => {
  it('about a site', async () => {
    const read = async (document: unknown): Promise<unknown> =>
      client((fake) => {
        fake.on(SITE, json(document));
      }).key.read();
    expect(
      await read(
        document_({ blocked_since: ENDS, expires_at: ENDS, text: { title: '' }, version: VERSION }),
      ),
    ).toEqual({
      kind: 'done',
      site: {
        ...ONLINE,
        blocked: true,
        ends: new Date(ENDS),
        text: true,
        version: { id: 'v1', state: 'draft', files: { bytes: 1, files: 2, folders: 3 } },
      },
    });
    expect(await read(document_({ blocked_since: null, expires_at: null, text: null }))).toEqual({
      kind: 'done',
      site: ONLINE,
    });
    for (const wrong of [
      [],
      {},
      { meta: [] },
      document_({ address: 1 }),
      document_({ state: 'x' }),
    ]) {
      expect(await read(wrong), JSON.stringify(wrong)).toMatchObject({ kind: 'refused' });
    }
  });

  it('about a version', () => {
    expect(versionOf(undefined)).toBeUndefined();
    expect(versionOf(VERSION)).toBeDefined();
    for (const wrong of [{ id: 1 }, { state: 'x' }, { usage: null }]) {
      expect(versionOf({ ...VERSION, ...wrong })).toBeUndefined();
    }
  });

  it('about what is possible', async () => {
    const document = {
      available: true,
      zones: [{ domain: 'example.org' }],
      default_lifetime: '1d',
      max_days: 365,
      site_limits: { bytes: 1, files: 2, folders: 3 },
    };
    const read = (more: object): Promise<unknown> => {
      const { session } = client((fake) => {
        fake.on('GET /anonymous-hosting', json({ ...document, ...more }));
      });
      return readAnonymousHosting(session);
    };
    expect(await read({})).toEqual({
      available: true,
      zones: ['example.org'],
      lifetimes: ['1h', '1d', '7d', '30d'],
      defaultLifetime: '1d',
      maxDays: 365,
      most: { bytes: 1, files: 2, folders: 3 },
    });
    expect(await read({ max_days: 6, default_lifetime: '30d' })).toMatchObject({
      lifetimes: ['1h', '1d'],
      defaultLifetime: '1d',
    });
    for (const wrong of [
      { max_days: 0 },
      { max_days: '30' },
      { site_limits: null },
      { zones: [{ domain: 1 }] },
    ]) {
      expect(await read(wrong), JSON.stringify(wrong)).toBeUndefined();
    }
  });

  it('about a text whose answer was lost', async () => {
    const save = (now: Response | 'lost', etag?: string): Promise<unknown> =>
      client((fake) => {
        fake.on(PUT_TEXT, 'lost');
        fake.on(GET_TEXT, now);
      }).key.saveText(TEXT, etag, undefined);
    expect(await save(textDocument())).toEqual({ kind: 'saved' });
    expect(await save(textDocument('other'))).toEqual({ kind: 'changed' });
    expect(await save(textDocument('other'), '"t"')).toEqual({ kind: 'unreachable' });
    expect(await save('lost')).toEqual({ kind: 'unreachable' });
  });
});

describe('one site', () => {
  it('has one thing done at a time', async () => {
    const answer = later();
    const { site, writes } = keyed((fake) => {
      fake.on(DOWN, answer.answer);
    });
    const first = site.takeDown();
    expect(site.doing).toBe('working');
    expect(await site.takeDown()).toBe(false);
    expect(await site.saveText(TEXT, undefined, undefined)).toEqual({
      kind: 'not-saved',
      outdated: false,
    });
    answer.send(written({ state: 'unpublished' }));
    expect(await first).toBe(true);
    expect(site.doing).toBeUndefined();
    expect(writes()).toEqual([DOWN]);
    expect(site.site.state).toBe('unpublished');
  });

  it('goes on with nothing when there is nothing', async () => {
    const { site, server } = keyed(() => undefined);
    await site.goOn();
    expect(server.seen).toEqual([]);
    expect(site.result).toBeUndefined();
    expect(site.waits).toBe(false);
  });

  it('goes on with the files that are not there yet', async () => {
    const slow = later();
    const { site } = keyed((fake) => {
      fake.on(SITE, json(document_()));
      fake.on(START, written({ version: VERSION }));
      fake.on(INDEX, json({}));
      fake.on(
        'PUT /anonymous-site/versions/v1/files/b',
        problem(429, 'too-many-requests'),
        slow.answer,
      );
      fake.on(PUBLISH, written());
    });
    await site.send(
      [...FILES, ...['b', 'c', 'd'].map((path) => ({ path, file: FILES[0]?.file ?? new Blob() }))],
      undefined,
    );
    expect(site.waits).toBe(true);
    expect(site.share).toBe(0.25);
    site.share = 0;
    const going = site.goOn();
    expect(site.waits).toBe(false);
    await settle();
    expect(site.share).toBe(0.25);
    slow.send(problem(401, 'unauthenticated'));
    await going;
    // Nothing goes on with a key that opens nothing.
    expect(site.dead).toBe(true);
    expect(site.waits).toBe(false);
  });

  it.each([[SITE], [START]])('is over when its key opens nothing: %s', async (operation) => {
    const { site } = keyed((fake) => {
      fake.on(SITE, json(document_()));
      fake.on(operation, problem(401, 'unauthenticated'));
    });
    await site.send(FILES, undefined);
    expect(site.dead).toBe(true);
    expect(site.waits).toBe(false);
    expect(site.notice?.()).toMatch(/^This key opens no site/);
  });

  it('shows the site as it is after a version was begun', async () => {
    const { site } = keyed((fake) => {
      fake.on(SITE, json(document_()));
      fake.on(START, written({ state: 'unpublished', version: VERSION }));
      fake.on(INDEX, problem(429, 'too-many-requests'));
    });
    await site.send(FILES, undefined);
    expect(site.site).toMatchObject({ state: 'unpublished', version: { id: 'v1' } });
    expect(site.dead).toBe(false);
  });

  it.each<readonly [string, Response | 'lost', boolean]>([
    ['online', json(document_()), true],
    ['offline', json(document_({ state: 'unpublished' })), false],
    ['with its version', json(document_({ version: VERSION })), false],
    ['unknown', 'lost', false],
  ])('looks what became of a publish without an answer: %s', async (_what, now, done) => {
    const { site } = keyed((fake) => {
      fake.on(SITE, json(document_({ state: 'expired' })), now);
      fake.on(START, written({ state: 'expired', version: VERSION }));
      fake.on(INDEX, json({}));
      fake.on(PUBLISH, 'lost');
    });
    await site.send(FILES, undefined);
    expect(site.result?.()).toBe(done ? 'It is online.' : undefined);
    expect(site.notice === undefined).toBe(done);
    expect(site.waits).toBe(!done);
    expect(site.doing).toBeUndefined();
    if (now !== 'lost') {
      expect(site.site.state).not.toBe('expired');
    }
  });

  it('reads itself again only when it can be another one', async () => {
    const reads = async (...answers: readonly (Response | 'lost')[]): Promise<number> => {
      const { site, server } = keyed((fake) => {
        fake.on(DOWN, ...answers);
        fake.on(SITE, json(document_({ state: 'expired' })));
      });
      expect(await site.takeDown()).toBe(false);
      const count = server.operations().filter((name) => name === SITE).length;
      expect(site.site.state).toBe(count === 0 ? 'published' : 'expired');
      return count;
    };
    expect(await reads('lost')).toBe(1);
    expect(await reads(problem(409, 'conflict'))).toBe(1);
    expect(await reads(problem(403, 'forbidden'))).toBe(0);
  });

  it('says nothing about a deletion that worked, and shows what is still there', async () => {
    const gone = keyed((fake) => {
      fake.on(DELETE, json({ result: 'deleted' }));
    });
    expect(await gone.site.remove()).toBe(true);
    expect(gone.site.notice).toBeUndefined();
    const there = keyed((fake) => {
      fake.on(DELETE, 'lost');
      fake.on(SITE, json(document_({ state: 'expired' })));
    });
    expect(await there.site.remove()).toBe(false);
    expect(there.site.site.state).toBe('expired');
    expect(there.site.notice?.()).toMatch(/^The server does not answer/);
  });

  it('changes nothing more when the visitor has left', async () => {
    const slow = later();
    const { site, server, writes } = keyed((fake) => {
      fake.on(SITE, json(document_()));
      fake.on(START, written({ version: VERSION }));
      fake.on(INDEX, slow.answer);
      fake.on(DOWN, problem(409, 'conflict'));
    });
    const sending = site.send(FILES, undefined);
    await settle();
    site.close();
    slow.send(problem(503, 'storage-unavailable'));
    await sending;
    expect(writes()).toEqual([START, INDEX]);
    expect(site.result).toBeUndefined();
    expect(site.notice).toBeUndefined();
    await site.takeDown();
    expect(site.notice).toBeUndefined();
    expect(server.operations().at(-1)).toBe(DOWN);
  });

  it('is shown as it is after a cancelled upload', async () => {
    const slow = later();
    const { site, writes } = keyed((fake) => {
      fake.on(SITE, json(document_()));
      fake.on(START, written({ version: VERSION }));
      fake.on(INDEX, slow.answer);
      fake.on(DROP, written());
    });
    const sending = site.send(FILES, undefined);
    await settle();
    site.cancel();
    slow.send(problem(503, 'storage-unavailable'));
    await sending;
    expect(writes()).toEqual([START, INDEX, DROP]);
    expect(site.site.version).toBeUndefined();
    expect(site.notice).toBeUndefined();
    expect(site.waits).toBe(false);
  });

  it('says what became of a text', async () => {
    const { site } = keyed((fake) => {
      fake.on(
        PUT_TEXT,
        problem(412, 'precondition-failed'),
        problem(409, 'limit-reached'),
        wrongFields({ title: 'too_long' }),
        written(),
      );
      fake.on(SITE, json(document_({ state: 'unpublished' })));
    });
    expect(await site.saveText(TEXT, '"t"', undefined)).toEqual({
      kind: 'not-saved',
      outdated: true,
    });
    expect(await site.saveText(TEXT, '"t"', undefined)).toEqual({
      kind: 'not-saved',
      outdated: false,
    });
    expect(site.notice?.()).toMatch(/^There is no room for it/);
    expect(await site.saveText(TEXT, '"t"', undefined)).toEqual({
      kind: 'fields',
      fields: new Map([['title', 'too_long']]),
    });
    expect(site.notice).toBeUndefined();
    expect(site.result).toBeUndefined();
    expect(await site.saveText(TEXT, '"t"', undefined)).toEqual({ kind: 'saved' });
    expect(site.site.state).toBe('unpublished');
    expect(site.result?.()).toBe('The text is saved. The site is still offline.');
  });
});

describe('the form of a text', () => {
  it('forgets what was wrong with another text', () => {
    const draft = new TextDraft({
      title: '',
      files: [
        { name: 'a', language: '', content: '' },
        { name: ' ', language: '', content: '' },
      ],
    });
    expect(draft.errorOf('files/1/name')).toBe('');
    expect(draft.check()).toBe('files/1/name');
    expect(draft.errorOf('files/0/name')).toBe('');
    expect(draft.errorOf('files/1/name')).toBe('Enter a file name.');
    draft.edited('files/0/name');
    expect(draft.errorOf('files/1/name')).toBe('Enter a file name.');
    draft.load(TEXT);
    expect(draft.errorOf('files/1/name')).toBe('');
    expect(draft.plain).toEqual(TEXT);
    expect(draft.check()).toBeUndefined();
  });

  it('knows where to go on, or what no field can say', () => {
    const draft = new TextDraft(TEXT);
    expect(
      draft.refuse(
        new Map([
          ['files', 'too_many'],
          ['files/0/content', 'x'],
        ]),
      ),
    ).toEqual({ field: 'files/0/content', text: undefined });
    expect(draft.refuse(new Map([['files', 'too_many']]))).toEqual({
      field: undefined,
      text: 'edit.filesWrong',
    });
    expect(draft.refuse(new Map([['x', 'y']]))).toEqual({ field: undefined, text: undefined });
  });
});

describe('the login', () => {
  const link = (): Element | null =>
    screen.queryByRole('link', { name: 'Upload without an account' });
  const login = (step: Response | 'lost'): void => {
    open('login', (server) => {
      server.on('GET /anonymous-hosting', step);
    });
  };

  it('leads to it where it works for the visitor', async () => {
    login(json({ available: true }));
    expect(
      (await screen.findByRole('link', { name: 'Upload without an account' })).getAttribute('href'),
    ).toBe('/upload');
  });

  it.each<Response | 'lost'>([
    json({ available: false }),
    json({ available: 1 }),
    json(null),
    problem(403, 'forbidden'),
    'lost',
  ])('says nothing of it otherwise: case %#', async (step) => {
    login(step);
    await settle();
    expect(link()).toBeNull();
  });

  it('is needed by nobody: a session changes nothing', async () => {
    const { key } = client((fake) => {
      fake.on('GET /auth/session', signedIn());
      fake.on(DOWN, written());
    });
    expect((await key.takeDown()).kind).toBe('done');
  });
});
