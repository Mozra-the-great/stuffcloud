import { Blob as NodeBlob, File as NodeFile } from 'node:buffer';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionStore } from '../src/account/session.ts';
import {
  LOOK_AGAIN_MS,
  LOOKS,
  SiteUpload,
  type Phase,
} from '../src/account/upload/site-upload.svelte.ts';
import { readHosting, readSite, readTargets } from '../src/account/upload/site.ts';
import { archiveText, mistakeText, namesText } from '../src/account/upload/texts.ts';
import type { BundleRunner } from '../src/account/upload/runner.ts';
import type { Bundle } from '../src/account/upload/bundle.ts';
import type { Selection } from '../src/account/upload/picked.ts';
import { i18n } from '../src/i18n/index.ts';
import {
  fakeServer,
  json,
  later,
  ORIGIN,
  problem,
  signedIn,
  TOKENS,
  type FakeServer,
} from './account-helpers.ts';
import { carryTo, MOST, site, stored, TARGET, version, written } from './upload-helpers.ts';

// The upload of a folder or an archive to an own site (#52, ADR 0065): what is asked, and what becomes of a lost answer.

const SESSION = 'GET /auth/session';
const SITE = 'GET /sites/example.org/garden';
const SEND = 'POST /sites/example.org/garden/archive';
const PUBLISH = 'POST /sites/example.org/garden/versions/v1/publish';
const DROP = 'DELETE /sites/example.org/garden/versions/v1';

// A request takes those of Node.js; they are the same for the code.
const ARCHIVE = new NodeFile(['archive'], 'site.zip') as unknown as File;
const PACKED = new NodeBlob(['packed!!']) as Blob;
const zip: Selection = { kind: 'archive', archive: ARCHIVE };
const folder: Selection = {
  kind: 'files',
  files: [{ path: 'index.html', file: new Blob(['x']) }],
};

interface Made {
  readonly server: FakeServer;
  readonly upload: SiteUpload;
  readonly run: ReturnType<typeof vi.fn<BundleRunner['run']>>;
  readonly onsignedout: ReturnType<typeof vi.fn<() => void>>;
  /** The writes that were sent. */
  readonly writes: () => string[];
}

let carried: ReturnType<typeof carryTo> = [];

function make(prepare: (server: FakeServer) => void = () => undefined): Made {
  const server = fakeServer();
  server.on(SESSION, signedIn());
  server.on(SITE, json(site()));
  prepare(server);
  carried = carryTo(() => server);
  const run = vi.fn<BundleRunner['run']>(() =>
    Promise.resolve<Bundle>({ kind: 'packed', archive: PACKED }),
  );
  const onsignedout = vi.fn<() => void>();
  const upload = new SiteUpload({
    session: new SessionStore(ORIGIN, { fetch: server.fetch }),
    target: TARGET,
    most: MOST,
    ratio: 100,
    runner: { run, terminate: () => undefined },
    onsignedout,
  });
  const writes = (): string[] =>
    server.seen.map(({ operation }) => operation).filter((name) => !name.startsWith('GET'));
  return { server, upload, run, onsignedout, writes };
}

const kind = ({ phase }: SiteUpload): Phase['kind'] => phase.kind;

beforeEach(() => {
  i18n.setLocale('en');
  vi.useFakeTimers({ toFake: ['setTimeout'] });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('the first look', () => {
  it('goes to the choice, or to the version that waits', async () => {
    const { upload } = make();
    expect(kind(upload)).toBe('reading');
    await upload.look();
    expect(kind(upload)).toBe('choosing');
    const other = make((server) => {
      server.on(SITE, json(site(version())));
    });
    await other.upload.look();
    expect(other.upload.phase).toEqual({
      kind: 'waiting',
      version: { id: 'v1', state: 'draft', files: { bytes: 2000, files: 3, folders: 1 } },
      etag: '"1"',
      leftOut: undefined,
    });
    expect(other.upload.notice).toBeUndefined();
  });

  it('waits for the server, but not for ever', async () => {
    const { upload, server } = make((fake) => {
      fake.on(
        SITE,
        json(site(version({ state: 'receiving' }))),
        json(site(version({ state: 'publishing' }))),
        json(site(null)),
      );
    });
    const looking = upload.look();
    await vi.advanceTimersByTimeAsync(LOOK_AGAIN_MS);
    expect([kind(upload), server.seen.length]).toEqual(['reading', 2]);
    await vi.advanceTimersByTimeAsync(LOOK_AGAIN_MS);
    await looking;
    expect(kind(upload)).toBe('choosing');
    const other = make((fake) => {
      fake.on(SITE, json(site(version({ state: 'receiving' }))));
    });
    const waiting = other.upload.look();
    await vi.advanceTimersByTimeAsync(LOOK_AGAIN_MS * LOOKS);
    await waiting;
    expect(other.server.seen).toHaveLength(LOOKS);
    expect(other.upload.phase).toMatchObject({ kind: 'waiting', version: { state: 'receiving' } });
  });

  it('says that the site does not answer, and looks again', async () => {
    const { upload } = make((server) => {
      server.on(SITE, 'lost', json(site()));
    });
    await upload.look();
    expect(kind(upload)).toBe('silent');
    expect(upload.notice?.()).toContain('does not answer');
    await upload.look();
    expect([kind(upload), upload.notice]).toEqual(['choosing', undefined]);
  });

  it('leaves everything as it is once the visitor has gone', async () => {
    const { upload, server } = make((fake) => {
      fake.on(SITE, json(site(version({ state: 'receiving' }))));
    });
    const looking = upload.look();
    upload.close();
    await looking;
    expect([kind(upload), server.seen.length]).toEqual(['reading', 1]);
  });
});

describe('sending', () => {
  it('sends an archive as it is, based on the site as it was read', async () => {
    const { upload, server, run, writes } = make((fake) => {
      fake.on(SEND, stored(2, ['.DS_Store', 'Thumbs.db']));
    });
    await upload.start(zip);
    expect(run).not.toHaveBeenCalled();
    expect(writes()).toEqual([SEND]);
    expect(server.seen.at(-1)).toMatchObject({ based: '"1"', token: TOKENS.second });
    expect(carried[0]?.body).toBe(ARCHIVE);
    expect(carried[0]?.headers.get('content-type')).toBe('application/zip');
    expect(upload.phase).toEqual({
      kind: 'waiting',
      version: { id: 'v1', state: 'draft', files: { bytes: 2000, files: 3, folders: 1 } },
      etag: '"2"',
      leftOut: { count: 2, names: ['.DS_Store', 'Thumbs.db'] },
    });
    expect(upload.result?.()).toContain('Publish it');
    expect([upload.archive, upload.notice]).toEqual([undefined, undefined]);
  });

  it('says how far the packing and the sending are', async () => {
    const answer = later();
    const { upload, run, server } = make((fake) => {
      fake.on(SEND, answer.answer);
    });
    carryTo(() => server, [0.5]);
    let done: (bundle: Bundle) => void = () => undefined;
    run.mockImplementation(
      () =>
        new Promise((resolve) => {
          done = resolve;
        }),
    );
    const sending = upload.start(folder);
    expect([kind(upload), upload.share, upload.underWay]).toEqual(['packing', 0, true]);
    run.mock.calls[0]?.[1]?.onProgress?.({ completed: 1, total: 4 });
    expect(upload.share).toBe(0.25);
    done({ kind: 'packed', archive: PACKED });
    await vi.waitFor(() => {
      expect([kind(upload), upload.share]).toEqual(['sending', 0.5]);
    });
    expect(upload.underWay).toBe(true);
    answer.send(stored());
    await sending;
    expect([kind(upload), upload.underWay]).toEqual(['waiting', false]);
  });

  it('says that the server is at work when everything has gone', async () => {
    const answer = later();
    const { upload } = make((server) => {
      server.on(SEND, answer.answer);
    });
    const sending = upload.start(zip);
    await vi.waitFor(() => {
      expect(kind(upload)).toBe('checking');
    });
    expect([upload.share, upload.underWay]).toEqual([undefined, true]);
    answer.send(stored());
    await sending;
  });

  it('replaces a token that is out of date, once', async () => {
    const { upload, server } = make((fake) => {
      fake.on(SESSION, signedIn(), signedIn(TOKENS.third));
      const refused = problem(403, 'csrf-rejected', {}, 'the CSRF token does not match');
      fake.on(SEND, refused, stored());
    });
    await upload.start(zip);
    expect(kind(upload)).toBe('waiting');
    expect(
      server.seen.filter(({ operation }) => operation === SEND).map((one) => one.token),
    ).toEqual([TOKENS.second, TOKENS.third]);
  });

  it('says what is wrong before it packs anything', async () => {
    const { upload, run, server } = make();
    await upload.look();
    await upload.start({ kind: 'files', files: [] });
    expect(upload.notice?.()).toBe('There is no file for a site in it.');
    await upload.start({ kind: 'unreadable', path: 'a/b' });
    expect(upload.notice?.()).toContain('cannot read a/b.');
    expect([kind(upload), run.mock.calls.length, server.seen.length]).toEqual(['choosing', 0, 1]);
    server.on(SEND, stored());
    await upload.start(zip);
    expect([kind(upload), upload.notice]).toEqual(['waiting', undefined]);
  });

  it.each([
    [{ kind: 'unreadable', path: 'a/b' } as const, 'cannot read a/b.'],
    [{ kind: 'too-large' } as const, '4 GB'],
    [undefined, 'could not pack'],
  ])('says why there is no archive: %o', async (made, text) => {
    const { upload, run, writes } = make();
    run.mockImplementation(() =>
      made === undefined ? Promise.reject(new Error('crash')) : Promise.resolve(made),
    );
    await upload.start(folder);
    expect([kind(upload), upload.result, writes()]).toEqual(['choosing', undefined, []]);
    expect(upload.notice?.()).toContain(text);
  });

  it('cancels the packing', async () => {
    const { upload, run, writes } = make();
    run.mockImplementation(
      (_files, options) =>
        new Promise((_resolve, reject) => {
          options?.signal?.addEventListener('abort', () => {
            reject(new Error('aborted'));
          });
        }),
    );
    const packing = upload.start(folder);
    upload.cancel();
    await packing;
    expect([kind(upload), upload.notice, writes()]).toEqual(['choosing', undefined, []]);
    expect(upload.result?.()).toBe('Cancelled. Nothing of it was kept.');
    // The next one starts anew.
    run.mockImplementation(() => Promise.resolve({ kind: 'packed', archive: PACKED }));
    await upload.start(folder);
    expect(writes()).toEqual([SEND]);
  });

  it('is over when the visitor leaves while it packs', async () => {
    const { upload, run, writes } = make();
    let done: (bundle: Bundle) => void = () => undefined;
    run.mockImplementation(
      () =>
        new Promise((resolve) => {
          done = resolve;
        }),
    );
    const packing = upload.start(folder);
    upload.close();
    expect(run.mock.calls[0]?.[1]?.signal?.aborted).toBe(true);
    done({ kind: 'packed', archive: PACKED });
    await packing;
    expect([kind(upload), writes()]).toEqual(['packing', []]);
  });

  it('does not begin after the visitor has left', async () => {
    const { upload, server } = make();
    upload.close();
    await upload.start(zip);
    await upload.start({ kind: 'unreadable', path: 'a' });
    expect([kind(upload), server.seen.length, upload.notice]).toEqual(['reading', 0, undefined]);
  });

  it('sends nothing while the site has a version that is not published', async () => {
    const { upload, writes } = make((server) => {
      server.on(SITE, json(site(version())));
    });
    await upload.start(zip);
    expect([kind(upload), writes()]).toEqual(['waiting', []]);
    expect(upload.notice?.()).toContain('publish it or discard it');
  });

  it('can be sent again when the site did not answer before', async () => {
    const { upload, writes } = make((server) => {
      server.on(SITE, 'lost', json(site()));
      server.on(SEND, stored());
    });
    await upload.start(zip);
    expect([kind(upload), upload.archive, writes()]).toEqual(['choosing', ARCHIVE, []]);
    expect(upload.notice?.()).toContain('does not answer');
    await upload.again();
    expect([kind(upload), upload.archive, writes()]).toEqual(['waiting', undefined, [SEND]]);
    await upload.again();
    expect(writes()).toEqual([SEND]);
  });

  it('says what the server found wrong, and with which entry', async () => {
    const { upload } = make((server) => {
      const refused = { type: 'x#archive-refused', status: 422, reason: 'type', entry: 'a/b.exe' };
      server.on(SEND, json(refused, 422));
    });
    await upload.start(zip);
    expect([kind(upload), upload.archive]).toEqual(['choosing', undefined]);
    expect(upload.notice?.()).toBe(
      'A site cannot have files of this type. Take it out. It is about: a/b.exe',
    );
  });

  it('says how much may come out of an archive on this server', async () => {
    const { upload } = make((server) => {
      server.on(SEND, json({ type: 'x#archive-refused', status: 422, reason: 'ratio' }, 422));
    });
    await upload.start(zip);
    expect(upload.notice?.()).toContain('it can be 100 times its size');
  });

  it('says that there is no room', async () => {
    const { upload } = make((server) => {
      server.on(SEND, json({ type: 'x#limit-reached', status: 409, entry: 7 }, 409));
    });
    await upload.start(zip);
    expect([kind(upload), upload.archive]).toEqual(['choosing', undefined]);
    expect(upload.notice?.()).toMatch(/^There is no room for it\..*account\.$/);
    const other = make((server) => {
      server.on(SEND, json({ type: 'x#limit-reached', status: 409, entry: 'a/b' }, 409));
    });
    await other.upload.start(zip);
    expect(other.upload.notice?.()).toMatch(/^There is no room for it\..* It is about: a\/b$/);
  });

  it.each([
    [problem(403, 'forbidden'), 'may not have sites in this domain'],
    [problem(409, 'hosting-not-configured'), 'hosts no sites'],
    [problem(404, 'not-found'), 'does not exist any more'],
    [problem(429, 'rate-limited', { 'retry-after': '5' }), '5 seconds'],
    [problem(415, 'unsupported-media-type'), 'refused the request'],
    [problem(403, 'step-up-required'), 'refused the request'],
  ])('keeps the archive for another try: %#', async (answer, text) => {
    const { upload } = make((server) => {
      server.on(SEND, answer);
    });
    await upload.start(zip);
    expect([kind(upload), upload.archive]).toEqual(['choosing', ARCHIVE]);
    expect(upload.notice?.()).toContain(text);
  });

  it('goes to the login when the session has ended', async () => {
    const { upload, onsignedout } = make((server) => {
      server.on(SEND, problem(401, 'unauthenticated'));
    });
    await upload.start(zip);
    expect(onsignedout).toHaveBeenCalledOnce();
    expect(upload.notice).toBeUndefined();
  });

  it('takes no answer that it does not understand for a success', async () => {
    const answers = [
      json({}),
      json({ archive: {}, resource: site(version()) }),
      stored(0, [], site()),
      stored(0, [], { meta: 1 }),
      stored('1' as unknown as number),
      stored(1, 'a' as unknown as string[]),
    ];
    for (const answer of answers) {
      const { upload } = make((server) => {
        server.on(SEND, answer);
      });
      await upload.start(zip);
      expect(kind(upload)).toBe('choosing');
      expect(upload.archive).toBe(ARCHIVE);
    }
  });
});

describe('an upload without an answer', () => {
  it('can be sent again when the site has nothing of it', async () => {
    const { upload, server, writes } = make((fake) => {
      fake.on(SITE, json(site()), json(site(version({ state: 'receiving' }))), json(site()));
      fake.on(SEND, 'lost', stored());
    });
    const sending = upload.start(zip);
    await vi.waitFor(() => {
      expect(server.seen.at(-1)?.operation).toBe(SITE);
      expect(kind(upload)).toBe('reading');
    });
    await vi.advanceTimersByTimeAsync(LOOK_AGAIN_MS);
    await sending;
    expect([kind(upload), upload.archive]).toEqual(['choosing', ARCHIVE]);
    expect(upload.notice?.()).toContain('you can send it again');
    expect(writes()).toEqual([SEND]);
    await upload.again();
    expect([kind(upload), upload.notice, writes()]).toEqual(['waiting', undefined, [SEND, SEND]]);
  });

  it('shows the version that is there, and sends nothing', async () => {
    const { upload, writes } = make((server) => {
      server.on(SITE, json(site()), json(site(version())));
      server.on(SEND, problem(503, 'storage-unavailable'));
    });
    await upload.start(zip);
    expect([kind(upload), upload.archive, writes()]).toEqual(['waiting', undefined, [SEND]]);
    expect(upload.notice?.()).toContain('It can be the one you sent');
  });

  it.each(['conflict', 'precondition-failed'])(
    'says that the site has changed: %s',
    async (name) => {
      const { upload } = make((server) => {
        server.on(SEND, problem(name === 'conflict' ? 409 : 412, name));
      });
      await upload.start(zip);
      expect([kind(upload), upload.archive]).toEqual(['choosing', ARCHIVE]);
      expect(upload.notice?.()).toContain('changed meanwhile');
      const other = make((server) => {
        server.on(SITE, json(site()), json(site(version())));
        server.on(SEND, problem(name === 'conflict' ? 409 : 412, name));
      });
      await other.upload.start(zip);
      expect([kind(other.upload), other.upload.archive]).toEqual(['waiting', undefined]);
    },
  );

  it('knows nothing when the site does not answer either', async () => {
    const { upload } = make((server) => {
      server.on(SITE, json(site()), 'lost');
      server.on(SEND, 'lost');
    });
    await upload.start(zip);
    expect([kind(upload), upload.archive]).toEqual(['silent', undefined]);
    expect(upload.notice?.()).toContain('does not answer');
  });

  it('says that nothing was kept after it was cancelled', async () => {
    const { upload } = make((server) => {
      server.on(SEND, later().answer);
    });
    const sending = upload.start(zip);
    await vi.waitFor(() => {
      expect(kind(upload)).toBe('checking');
    });
    upload.cancel();
    await sending;
    expect(carried[0]?.aborted()).toBe(true);
    expect([kind(upload), upload.notice, upload.archive]).toEqual([
      'choosing',
      undefined,
      undefined,
    ]);
    expect(upload.result?.()).toContain('Cancelled');
  });

  it('is not even sent when it was cancelled before', async () => {
    const read = later();
    const { upload, writes } = make((server) => {
      server.on(SITE, read.answer, json(site()));
    });
    const sending = upload.start(zip);
    upload.cancel();
    read.send(json(site()));
    await sending;
    expect([kind(upload), writes(), carried.length]).toEqual(['choosing', [], 0]);
    expect(upload.result?.()).toContain('Cancelled');
  });

  it('ends with the page', async () => {
    const { upload, server } = make((fake) => {
      fake.on(SEND, later().answer);
    });
    const sending = upload.start(zip);
    await vi.waitFor(() => {
      expect(kind(upload)).toBe('checking');
    });
    const asked = server.seen.length;
    upload.close();
    await sending;
    expect([carried[0]?.aborted(), server.seen.length, kind(upload)]).toEqual([
      true,
      asked,
      'checking',
    ]);
    const read = later();
    const other = make((fake) => {
      fake.on(SITE, read.answer);
    });
    const early = other.upload.start(zip);
    other.upload.close();
    read.send(json(site(version())));
    await early;
    expect([kind(other.upload), other.writes()]).toEqual(['sending', []]);
  });
});

describe('publishing', () => {
  const waiting = async (prepare: (server: FakeServer) => void): Promise<Made> => {
    const made = make((server) => {
      server.on(SITE, json(site(version())));
      prepare(server);
    });
    await made.upload.look();
    return made;
  };

  it('names the version and the state of the site, once', async () => {
    const answer = later();
    const { upload, server, writes } = await waiting((fake) => {
      fake.on(PUBLISH, answer.answer);
    });
    const publishing = upload.publish();
    expect(upload.working).toBe(true);
    await upload.publish();
    await upload.discard();
    answer.send(written());
    await publishing;
    expect([kind(upload), upload.working, writes()]).toEqual(['published', false, [PUBLISH]]);
    expect(server.seen.at(-1)).toMatchObject({ based: '"1"', body: '{}' });
    await upload.publish();
    expect(writes()).toEqual([PUBLISH]);
  });

  it('is asked for again only when the version still waits', async () => {
    const { upload } = await waiting((server) => {
      server.on(PUBLISH, 'lost');
    });
    await upload.publish();
    expect(kind(upload)).toBe('waiting');
    expect(upload.notice?.()).toBe('The version is not published yet. Try again.');
  });

  it.each([
    [site(), 'published', 'most likely published'],
    [site(undefined, { state: 'unpublished' }), 'choosing', 'changed meanwhile'],
    [site(version({ id: 'v2' })), 'waiting', 'changed meanwhile'],
  ] as const)('says what became of it without an answer: %#', async (now, phase, text) => {
    const { upload, server } = await waiting((fake) => {
      fake.on(PUBLISH, 'lost');
    });
    server.on(SITE, json(now));
    await upload.publish();
    expect(kind(upload)).toBe(phase);
    expect(upload.notice?.()).toContain(text);
  });

  it('knows nothing when the site does not answer either', async () => {
    const { upload, server } = await waiting((fake) => {
      fake.on(PUBLISH, 'lost');
    });
    server.on(SITE, 'lost');
    await upload.publish();
    expect(kind(upload)).toBe('silent');
    expect(upload.notice?.()).toContain('does not answer');
  });

  it.each([
    [412, 'precondition-failed'],
    [409, 'conflict'],
    [404, 'not-found'],
  ])('shows the site as it is after a refusal: %s', async (status, name) => {
    const { upload, server } = await waiting((fake) => {
      fake.on(PUBLISH, problem(status, name));
    });
    server.on(SITE, json(site()));
    await upload.publish();
    expect(kind(upload)).toBe('choosing');
    expect(upload.notice?.()).toContain('changed meanwhile');
    const other = await waiting((fake) => {
      fake.on(PUBLISH, problem(status, name));
    });
    other.server.on(SITE, problem(404, 'not-found'));
    await other.upload.publish();
    expect(kind(other.upload)).toBe('silent');
    expect(other.upload.notice?.()).toContain('does not exist any more');
  });

  it('stays where it is when the server does not let the account', async () => {
    const { upload } = await waiting((server) => {
      server.on(
        PUBLISH,
        problem(409, 'hosting-not-configured'),
        problem(403, 'forbidden'),
        problem(409, 'content-blocked'),
      );
    });
    await upload.publish();
    expect([kind(upload), upload.notice?.()]).toEqual([
      'waiting',
      'This server hosts no sites at the moment.',
    ]);
    await upload.publish();
    expect(upload.notice?.()).toContain('may not have sites');
    await upload.publish();
    expect(kind(upload)).toBe('waiting');
    expect(upload.notice?.()).toContain('has blocked something in this version');
  });

  it('says nothing to somebody who has left', async () => {
    for (const work of ['publish', 'discard'] as const) {
      const answer = later();
      const { upload } = await waiting((server) => {
        server.on(PUBLISH, answer.answer);
        server.on(DROP, answer.answer);
      });
      const doing = upload[work]();
      upload.close();
      answer.send(written());
      await doing;
      expect(kind(upload)).toBe('waiting');
    }
  });

  it('throws the version away', async () => {
    const { upload, writes, server } = await waiting((fake) => {
      fake.on(DROP, written());
    });
    await upload.discard();
    expect([kind(upload), writes(), upload.notice]).toEqual(['choosing', [DROP], undefined]);
    expect(server.seen.at(-1)?.token).toBe(TOKENS.second);
    expect(upload.result?.()).toContain('discarded');
  });

  it('says what became of that without an answer', async () => {
    const { upload, server } = await waiting((fake) => {
      fake.on(DROP, 'lost');
    });
    await upload.discard();
    expect([kind(upload), upload.notice?.()]).toEqual([
      'waiting',
      'The version is still there. Try again.',
    ]);
    server.on(SITE, json(site()));
    await upload.discard();
    expect([kind(upload), upload.notice]).toEqual(['choosing', undefined]);
    const other = await waiting((fake) => {
      fake.on(DROP, 'lost');
    });
    other.server.on(SITE, 'lost');
    await other.upload.discard();
    expect(kind(other.upload)).toBe('silent');
    expect(other.upload.notice?.()).toContain('does not answer');
  });

  it('shows the site as it is when there is no such version, or the server refuses', async () => {
    const { upload, server } = await waiting((fake) => {
      fake.on(DROP, problem(404, 'not-found'));
    });
    server.on(SITE, json(site()));
    await upload.discard();
    expect(kind(upload)).toBe('choosing');
    expect(upload.notice?.()).toContain('changed meanwhile');
    const other = await waiting((fake) => {
      fake.on(DROP, problem(409, 'hosting-not-configured'));
    });
    await other.upload.discard();
    expect(other.upload.notice?.()).toContain('hosts no sites');
  });
});

describe('what the API answers', () => {
  const store = (
    operation: string,
    ...answers: (Response | 'lost')[]
  ): [SessionStore, FakeServer] => {
    const server = fakeServer();
    server.on(operation, ...answers);
    return [new SessionStore(ORIGIN, { fetch: server.fetch }), server];
  };

  it('reads whether there is hosting, and what a site may have', async () => {
    const limits = { site_limits: MOST, archives: { ratio: 50 } };
    for (const [answer, found] of [
      [json({ enabled: true, ...limits }), { enabled: true, most: MOST, ratio: 50 }],
      [json({ enabled: 'yes', ...limits }), { enabled: false, most: MOST, ratio: 50 }],
      [json({ ...limits, archives: {} }), undefined],
      [json({ site_limits: MOST }), undefined],
      [json({ archives: { ratio: 50 } }), undefined],
      [json([]), undefined],
      ['lost', undefined],
    ] as const) {
      const [session] = store('GET /hosting', answer);
      await expect(readHosting(session)).resolves.toEqual(found);
    }
  });

  it('reads all pages of the sites, and never runs in circles', async () => {
    const other = { zone: 'example.net', name: 'b', address: 'b.example.net' };
    const [session, server] = store(
      'GET /sites',
      json({ sites: [site()], next: 1 }),
      json({ sites: [site(undefined, other)], next: 1 }),
    );
    await expect(readTargets(session)).resolves.toEqual({
      kind: 'read',
      items: [TARGET, { domain: 'example.net', name: 'b', address: 'b.example.net' }],
    });
    expect(server.seen.map(({ url }) => new URL(url).search)).toEqual(['', '?after=1']);
    const [another, asked] = store('GET /sites', json({ sites: [site()], next: '5' }));
    await expect(readTargets(another)).resolves.toEqual({ kind: 'read', items: [TARGET] });
    expect(asked.seen).toHaveLength(1);
  });

  it('leaves out the texts, which take no files', async () => {
    const text = { title: 'Notes', files: 1, etag: '"t"' };
    const [session] = store(
      'GET /sites',
      json({ sites: [site(undefined, { name: 'notes', text }), site()] }),
    );
    await expect(readTargets(session)).resolves.toEqual({ kind: 'read', items: [TARGET] });
  });

  it.each([
    [json({ sites: [{ meta: null }] }), 'unreachable'],
    [json({ sites: [site(undefined, { zone: 1 })] }), 'unreachable'],
    [json({ sites: [site(undefined, { name: 1 })] }), 'unreachable'],
    [json({ sites: [site(undefined, { address: 1 })] }), 'unreachable'],
    [json({}), 'unreachable'],
    [problem(401, 'unauthenticated'), 'signed-out'],
    ['lost' as const, 'unreachable'],
  ])('shows no list that it does not understand: %#', async (answer, found) => {
    const [session] = store('GET /sites', answer);
    await expect(readTargets(session)).resolves.toEqual({ kind: found });
  });

  it.each([
    [{}],
    [{ meta: 1 }],
    [site(undefined, { etag: 1 })],
    [site(undefined, { state: 'other' })],
    [site(version({ id: 1 }))],
    [site(version({ state: 'other' }))],
    [site(version({ usage: {} }))],
  ])('takes no other document for a site: %#', async (document) => {
    const [session] = store(SITE, json(document));
    await expect(readSite(session, TARGET)).resolves.toEqual({ kind: 'unreachable' });
  });
});

describe('the texts', () => {
  it('has one for each reason of the server, and one for the reasons of a newer one', () => {
    const reasons = [
      ['unreadable', 'no ZIP archive'],
      ['ambiguous', 'in two ways'],
      ['encrypted', 'encrypted. Make'],
      ['link', 'has a link'],
      ['hidden-name', 'begin with a dot'],
      ['name', 'with this name'],
      ['duplicate', 'the same name'],
      ['type', 'of this type'],
      ['too-much', 'too much'],
      ['ratio', 'can be 1,000 times its size'],
      ['no-index', 'no index.html'],
      ['tomorrow', 'does not take'],
      [undefined, 'does not take'],
    ] as const;
    for (const [reason, text] of reasons) {
      expect(archiveText({ reason, entry: undefined }, 1000)).toContain(text);
    }
    expect(archiveText({ reason: 'link', entry: 'a' }, 100)).toMatch(/there\. It is about: a$/);
  });

  it('has one for each mistake, with the numbers', () => {
    expect(mistakeText({ kind: 'no-index' }, MOST)).toContain('no index.html');
    expect(mistakeText({ kind: 'hidden', paths: ['.a'] }, MOST)).toMatch(/this one out: \.a$/);
    expect(mistakeText({ kind: 'hidden', paths: ['.a', '.b'] }, MOST)).toMatch(/ 2 out.*\.a, \.b$/);
    expect(mistakeText({ kind: 'too-many', files: 7 }, MOST)).toBe(
      'There are 7 files. A site can have 5.',
    );
    expect(mistakeText({ kind: 'too-large', bytes: 2_000_000 }, MOST)).toBe(
      'The files have 2 MB. A site can have 1 MB.',
    );
    expect(mistakeText({ kind: 'full', entry: 'a/b' }, MOST)).toMatch(
      /1 MB, 5 files and 5 folders.*It is about: a\/b$/,
    );
    expect(namesText(['a', 'b', 'c', 'd', 'e', 'f'])).toBe('a, b, c, d, e');
  });
});
