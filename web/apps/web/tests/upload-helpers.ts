/** An `XMLHttpRequest` that asks the fake server of the test, for the upload of a site (#52). */
import { vi } from 'vitest';
import { json, type FakeServer } from './account-helpers.ts';

export interface Carried {
  readonly body: unknown;
  /** The headers as they were set. */
  readonly headers: ReadonlyMap<string, string>;
  readonly aborted: () => boolean;
}

/** Replaces the one of the browser; what was sent through it, and the parts of the body that it says have gone. */
export function carryTo(
  server: () => FakeServer,
  parts: readonly number[] = [0.5, 1],
): readonly Carried[] {
  const carried: Carried[] = [];
  vi.stubGlobal(
    'XMLHttpRequest',
    class extends EventTarget {
      readonly upload = new EventTarget();
      status = 0;
      responseText = '';
      #method = '';
      #url = '';
      #answer: Headers | undefined;
      #aborted = false;
      readonly #headers = new Map<string, string>();

      open(method: string, url: string): void {
        this.#method = method;
        this.#url = url;
      }

      setRequestHeader(name: string, value: string): void {
        this.#headers.set(name, value);
      }

      getResponseHeader(name: string): string | null {
        return this.#answer?.get(name) ?? null;
      }

      abort(): void {
        this.#aborted = true;
        this.dispatchEvent(new Event('abort'));
      }

      send(body: Blob): void {
        carried.push({ body, headers: this.#headers, aborted: () => this.#aborted });
        for (const part of parts) {
          const loaded = Math.round(part * body.size);
          this.upload.dispatchEvent(new ProgressEvent('progress', { loaded, total: body.size }));
        }
        void server()
          .fetch(this.#url, { method: this.#method, headers: [...this.#headers], body: 'archive' })
          .then(
            async (response) => {
              this.status = response.status;
              this.responseText = await response.text();
              this.#answer = response.headers;
              this.dispatchEvent(new Event('load'));
            },
            () => this.dispatchEvent(new Event('error')),
          );
      }
    },
  );
  return carried;
}

export const TARGET = { domain: 'example.org', name: 'garden', address: 'garden.example.org' };
export const MOST = { bytes: 1_000_000, files: 5, folders: 5 };

export const version = (more: object = {}): object => ({
  id: 'v1',
  state: 'draft',
  usage: { bytes: 2000, files: 3, folders: 1 },
  ...more,
});

/** The document of a site. */
export const site = (waiting?: object | null, meta: object = {}): object => ({
  visibility: 'public',
  meta: {
    id: 1,
    etag: '"1"',
    zone: TARGET.domain,
    name: TARGET.name,
    address: TARGET.address,
    state: 'published',
    usage: { bytes: 1, files: 1, folders: 0 },
    ...(waiting === undefined ? {} : { version: waiting }),
    ...meta,
  },
});

export const stored = (count = 0, names: readonly string[] = [], resource?: object): Response =>
  json(
    {
      result: 'updated',
      dry_run: false,
      diff: [],
      resource: resource ?? site(version(), { etag: '"2"' }),
      archive: { left_out: { count, names }, usage: { bytes: 1, files: 1, folders: 0 } },
    },
    201,
  );
export const written = (): Response => json({ result: 'updated', dry_run: false, diff: [] });
