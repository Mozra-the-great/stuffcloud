import type { Request } from '@playwright/test';
import type { components } from '@stuffcloud/api-client';
import { problem, type Answer } from './account-api.ts';

// The texts of the mocked API and their edit links (#51, ADR 0069).

type File = components['schemas']['TextFileSpec'];

/** The secrets of two edit links. A new link has the one that the text does not have now. */
export const EDIT_SECRET = '7c'.repeat(32);
export const NEXT_EDIT_SECRET = '3e'.repeat(32);

export interface MockText {
  readonly address: string;
  title: string;
  files: readonly File[];
  /** The secret of its edit link; `undefined`: it has none. */
  secret?: string | undefined;
  state?: components['schemas']['SiteState'];
}

const LINK = /^(POST|DELETE) \/sites\/([a-z0-9.-]+)\/([a-z0-9-]+)\/text\/edit-link$/;
const LINKED = /^(GET|PUT) \/edit-link\/text$/;

export class MockTexts {
  list: MockText[] = [];
  /** Every change of a text or its link makes another version of all. */
  #version = 1;
  readonly #origin: string;

  constructor(origin: string) {
    this.#origin = origin;
  }

  /** Ends every edit link; returns how many there were. */
  endLinks(): number {
    const linked = this.list.filter(({ secret }) => secret !== undefined);
    for (const text of linked) {
      text.secret = undefined;
    }
    return linked.length;
  }

  /** Somebody else changes the texts. */
  changed(): void {
    this.#version += 1;
  }

  /** The version that a change is based on. */
  get etag(): string {
    return `"text-${String(this.#version)}"`;
  }

  /** Somebody else changes the text. */
  change(text: MockText, title: string): void {
    text.title = title;
    this.#version += 1;
  }

  /** What the list of the own sites says about them. */
  metas(): readonly object[] {
    return this.list.map((text) => this.#meta(text));
  }

  #meta({ address, title, files, secret, state = 'published' }: MockText): object {
    return {
      address,
      state,
      etag: this.etag,
      usage: { bytes: 1000, files: files.length + 1, folders: 1 },
      text: {
        title,
        files: files.length,
        pictures_shown: false,
        ...(secret === undefined ? {} : { edit_link_since: '2026-12-01T10:00:00Z' }),
      },
    };
  }

  /** The answer to a call about a text; `undefined` when it is none. */
  answer(operation: string, request: Request, signedIn: boolean): Answer | undefined {
    const [, method, zone, name] = LINK.exec(operation) ?? [];
    if (method !== undefined) {
      const text = this.list.find(({ address }) => address === `${String(name)}.${String(zone)}`);
      return signedIn ? this.#link(method, text, request) : problem(401, 'unauthenticated');
    }
    return LINKED.test(operation) ? this.#linked(request) : undefined;
  }

  #link(method: string, text: MockText | undefined, request: Request): Answer {
    if (text === undefined) {
      return problem(404, 'not-found');
    }
    if (![undefined, this.etag].includes(request.headers()['if-match'])) {
      return problem(412, 'precondition-failed');
    }
    this.#version += 1;
    if (method === 'POST') {
      text.secret = text.secret === EDIT_SECRET ? NEXT_EDIT_SECRET : EDIT_SECRET;
    } else {
      text.secret = undefined;
    }
    const written = {
      result: 'updated',
      dry_run: false,
      resource: { visibility: 'public', meta: this.#meta(text) },
    };
    return method === 'POST'
      ? {
          status: 201,
          body: { ...written, link: `${this.#origin}/edit#text=${String(text.secret)}` },
        }
      : { status: 200, body: written };
  }

  #linked(request: Request): Answer {
    const text = this.list.find(
      ({ secret, state = 'published' }) =>
        secret !== undefined &&
        state === 'published' &&
        request.headers()['authorization'] === `EditLink ${secret}`,
    );
    if (text === undefined) {
      return problem(401, 'unauthenticated');
    }
    if (request.method() === 'PUT') {
      const based = request.headers()['if-match'];
      if (based !== this.etag) {
        return based === undefined
          ? problem(428, 'precondition-required')
          : problem(412, 'precondition-failed');
      }
      const { title, files } = request.postDataJSON() as components['schemas']['LinkedTextSpec'];
      Object.assign(text, { title: title.trim(), files });
      this.#version += 1;
      return { status: 200, body: { result: 'updated', dry_run: false, etag: this.etag } };
    }
    const { address, title, files } = text;
    return {
      status: 200,
      body: {
        title,
        files,
        meta: { address, etag: this.etag, pictures_shown: false },
      } satisfies components['schemas']['LinkedTextDocument'],
    };
  }
}
