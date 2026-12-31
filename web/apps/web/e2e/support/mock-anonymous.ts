import type { Request } from '@playwright/test';
import type { components } from '@stuffcloud/api-client';
import { problem, type Answer } from './account-api.ts';

// Hosting without an account in the mocked API (#54, ADR 0083): one site at most, for whoever has its key.

type Schemas = components['schemas'];

/** The key of the site that is made. */
export const SITE_KEY = '4b'.repeat(32);
export const ANONYMOUS_ADDRESS = 'k7f3q9.example.org';
const VERSION = '3c'.repeat(16);
const FILES = `/anonymous-site/versions/${VERSION}/files/`;

interface MockSite {
  state: Schemas['SiteState'];
  ends: string | undefined;
  /** The files of the version that is not published. */
  waiting: string[] | undefined;
  files: readonly string[];
  text: Schemas['LinkedTextSpec'] | undefined;
}

const ENDS: Readonly<Record<string, string>> = {
  '1h': '2026-12-31T13:00:00Z',
  '1d': '2027-01-01T12:00:00Z',
  '7d': '2027-01-07T12:00:00Z',
  '30d': '2027-01-30T12:00:00Z',
};

export class MockAnonymous {
  /** Whether it is possible for the visitor. */
  available = false;
  site: MockSite | undefined;

  /** The answer to a call about it; `undefined` when it is none. */
  answer(operation: string, request: Request): Answer | undefined {
    if (operation === 'GET /anonymous-hosting') {
      return { status: 200, body: this.#hosting() };
    }
    if (operation === 'POST /anonymous-sites') {
      this.site = {
        state: 'draft',
        ends: undefined,
        waiting: undefined,
        files: [],
        text: undefined,
      };
      return { status: 201, body: { ...this.#written(this.site, 'created'), key: SITE_KEY } };
    }
    if (!/^[A-Z]+ \/anonymous-site(?:\/|$)/.test(operation)) {
      return undefined;
    }
    const { site } = this;
    return site === undefined || request.headers()['authorization'] !== `SiteKey ${SITE_KEY}`
      ? problem(401, 'unauthenticated')
      : this.#ofKey(operation, site, request);
  }

  #hosting(): Schemas['AnonymousHostingDocument'] {
    return {
      available: this.available,
      zones: this.available ? [{ domain: 'example.org', site_base: 'example.org' }] : [],
      default_lifetime: '7d',
      max_days: 30,
      site_limits: { bytes: 10_000_000, files: 100, folders: 100 },
      texts: { files: 50, file_bytes: 1_000_000, bytes: 2_000_000 },
      entry_bytes: 4096,
    };
  }

  #document({ state, ends, waiting, text }: MockSite): object {
    return {
      visibility: 'internal',
      meta: {
        address: ANONYMOUS_ADDRESS,
        state,
        etag: '"site-1"',
        ...(ends === undefined ? {} : { expires_at: ends }),
        ...(text === undefined ? {} : { text: { title: text.title, files: text.files.length } }),
        ...(waiting === undefined
          ? {}
          : {
              version: {
                id: VERSION,
                state: 'draft',
                usage: { bytes: 1, files: waiting.length, folders: 0 },
              },
            }),
      },
    };
  }

  #written(site: MockSite, result = 'updated'): object {
    return { result, dry_run: false, diff: [], resource: this.#document(site) };
  }

  #ofKey(operation: string, site: MockSite, request: Request): Answer {
    const done = (): Answer => ({ status: 200, body: this.#written(site) });
    if (operation.startsWith(`PUT ${FILES}`)) {
      const path = decodeURIComponent(operation.slice(`PUT ${FILES}`.length));
      if (path.endsWith('.exe')) {
        return problem(400, 'bad-request');
      }
      site.waiting?.push(path);
      return { status: 201, body: { result: 'created' } };
    }
    switch (operation) {
      case 'GET /anonymous-site':
        return { status: 200, body: this.#document(site) };
      case 'DELETE /anonymous-site':
        this.site = undefined;
        return { status: 200, body: { result: 'deleted', dry_run: false, diff: [] } };
      case 'POST /anonymous-site/versions':
        if (site.waiting !== undefined) {
          return problem(409, 'conflict');
        }
        site.waiting = [];
        return { ...done(), status: 201 };
      case `DELETE /anonymous-site/versions/${VERSION}`:
        site.waiting = undefined;
        return done();
      case `POST /anonymous-site/versions/${VERSION}/publish`: {
        const { lifetime } = request.postDataJSON() as Schemas['PublishRequest'];
        site.ends = ENDS[String(lifetime)] ?? site.ends;
        site.files = site.waiting ?? [];
        site.waiting = undefined;
        site.state = 'published';
        return done();
      }
      case 'POST /anonymous-site/take-down':
        site.state = 'unpublished';
        return done();
      case 'POST /anonymous-site/put-up':
        site.state = 'published';
        return done();
      case 'PUT /anonymous-site/lifetime':
        site.ends = ENDS[(request.postDataJSON() as Schemas['LifetimeRequest']).lifetime];
        return done();
      case 'GET /anonymous-site/text':
        return site.text === undefined
          ? problem(404, 'not-found')
          : {
              status: 200,
              body: {
                ...site.text,
                meta: { address: ANONYMOUS_ADDRESS, etag: '"text-1"', pictures_shown: false },
              } satisfies Schemas['LinkedTextDocument'],
            };
      case 'PUT /anonymous-site/text':
        site.text = request.postDataJSON() as Schemas['LinkedTextSpec'];
        site.ends ??= ENDS[String(new URL(request.url()).searchParams.get('lifetime'))];
        site.state = site.state === 'unpublished' ? 'unpublished' : 'published';
        return done();
      default:
        return problem(404, 'not-found');
    }
  }
}
