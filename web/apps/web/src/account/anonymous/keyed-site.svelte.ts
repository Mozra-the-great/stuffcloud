import { t } from '../../i18n/pages/anonymous.ts';
import type { Text } from '../desk/desk.svelte.ts';
import type { Draft } from '../texts/linked.ts';
import type { SiteFile } from '../upload/bundle.ts';
import type { Done, KeyClient, KeySite, Lifetime, Refusal } from './key.ts';
import { refusalText } from './texts.ts';

/**
 * One site without an account and what is done with it (#54): one thing at a time, and no answer that ends in silence.
 *
 * A new version goes file by file. Publishing names it, so nothing is ever half online, and a file can be sent again: after a lost
 * answer or a pause that the server asks for, it goes on where it was. What was left behind by an upload that nobody goes on with
 * is dropped before the next one begins.
 */

export type Doing =
  | 'sending'
  | 'publishing'
  /** Everything else. */
  | 'working';

interface Attempt {
  readonly files: readonly SiteFile[];
  /** `undefined`: the site keeps the end that it has. */
  readonly lifetime: Lifetime | undefined;
  /** The version that the files go into. */
  readonly version: string | undefined;
  /** How many files are there. */
  readonly sent: number;
}

/** What became of an attempt that is not published. */
interface Halt {
  readonly text: Text;
  /** It can go on; otherwise something else has to be chosen. */
  readonly again: boolean;
}

export type TextSaved =
  | { readonly kind: 'saved' }
  | { readonly kind: 'fields'; readonly fields: ReadonlyMap<string, string> }
  /** `outdated`: somebody else with the key has written it meanwhile. */
  | { readonly kind: 'not-saved'; readonly outdated: boolean };

export interface KeyedSiteOptions {
  readonly client: KeyClient;
  readonly site: KeySite;
  readonly maxDays: number;
  /** It was made just now: its key was never shown. */
  readonly fresh: boolean;
}

export class KeyedSite {
  readonly client: KeyClient;
  readonly maxDays: number;
  site: KeySite;
  doing = $state<Doing | undefined>();
  /** How much of the files has gone, between 0 and 1. */
  share = $state(0);
  notice = $state.raw<Text | undefined>();
  result = $state.raw<Text | undefined>();
  /** The key is shown, until somebody says that they have it. */
  showsKey = $state(false);
  /** The key opens nothing any more. */
  dead = $state(false);
  #attempt = $state.raw<Attempt | undefined>();
  #stop = new AbortController();
  #open = true;

  constructor({ client, site, maxDays, fresh }: KeyedSiteOptions) {
    this.client = client;
    this.maxDays = maxDays;
    this.site = $state.raw(site);
    this.showsKey = fresh;
  }

  /** The last upload was not finished, and can go on. */
  get waits(): boolean {
    return this.#attempt !== undefined && this.doing === undefined;
  }

  /** The visitor leaves: what is on its way ends. */
  close(): void {
    this.#open = false;
    this.#stop.abort();
  }

  cancel(): void {
    this.#stop.abort();
  }

  clear(): void {
    this.notice = undefined;
    this.result = undefined;
  }

  #refuse(refusal: Refusal): Text {
    this.dead ||= refusal.kind === 'dead';
    return refusalText(refusal, this.maxDays);
  }

  /** Does one thing at a time; what it says is shown when the visitor is still there. */
  async #during(doing: Doing, work: () => Promise<void>): Promise<void> {
    if (this.doing !== undefined) {
      return;
    }
    this.clear();
    this.doing = doing;
    await work();
    this.doing = undefined;
  }

  /** Sends the files as a new version and publishes it. */
  async send(files: readonly SiteFile[], lifetime: Lifetime | undefined): Promise<void> {
    this.#attempt = { files, lifetime, version: undefined, sent: 0 };
    await this.goOn();
  }

  /** Goes on with the last upload. */
  async goOn(): Promise<void> {
    const attempt = this.#attempt;
    if (attempt === undefined) {
      return;
    }
    await this.#during('sending', async () => {
      const { signal } = (this.#stop = new AbortController());
      const halt = await this.#carry(attempt, signal);
      if (!this.#open) {
        return;
      }
      if (halt === undefined) {
        this.#attempt = undefined;
        this.result = (): string => t('anon.published');
      } else if (signal.aborted) {
        await this.#dropRest();
        this.result = (): string => t('anon.cancelled');
      } else {
        if (!halt.again) {
          this.#attempt = undefined;
        }
        this.notice = halt.text;
      }
    });
  }

  async #dropRest(): Promise<void> {
    const version = this.#attempt?.version;
    this.#attempt = undefined;
    if (version !== undefined) {
      this.#take(await this.client.drop(version));
    }
  }

  #take(answer: Done | Refusal): void {
    if (answer.kind === 'done') {
      this.site = answer.site;
    }
  }

  /** Brings the attempt to its end; `undefined`: it is online. */
  async #carry(attempt: Attempt, signal: AbortSignal): Promise<Halt | undefined> {
    const { files } = attempt;
    let { sent } = attempt;
    this.share = sent / files.length;
    const version = attempt.version ?? (await this.#begin());
    if (typeof version !== 'string') {
      return version;
    }
    this.#attempt = { ...attempt, version };
    for (const { path, file } of files.slice(sent)) {
      const halt = await this.#sendOne(attempt, version, path, file, signal);
      if (halt !== undefined) {
        return halt;
      }
      sent += 1;
      this.#attempt = { ...attempt, version, sent };
      this.share = sent / files.length;
    }
    this.doing = 'publishing';
    return this.#publish(attempt, version);
  }

  /** A new version, in place of one that an upload before has left behind. */
  async #begin(): Promise<string | Halt> {
    let answer = await this.client.read();
    if (answer.kind === 'done' && answer.site.version !== undefined) {
      answer = await this.client.drop(answer.site.version.id);
    }
    if (answer.kind === 'done') {
      answer = await this.client.start();
    }
    if (answer.kind !== 'done') {
      return { text: this.#refuse(answer), again: !this.dead };
    }
    this.site = answer.site;
    return answer.site.version?.id ?? { text: () => t('anon.changed'), again: true };
  }

  async #sendOne(
    attempt: Attempt,
    version: string,
    path: string,
    file: Blob,
    signal: AbortSignal,
  ): Promise<Halt | undefined> {
    let content: ArrayBuffer;
    try {
      content = await file.arrayBuffer();
    } catch {
      return { text: () => t('anon.unreadable', { path }), again: false };
    }
    const answer = await this.client.put(version, path, content, signal);
    if (answer.kind === 'stored') {
      return undefined;
    }
    return answer.kind === 'refused'
      ? { text: () => t('anon.refusedFile', { path }), again: false }
      : this.#halt(attempt, answer);
  }

  #halt(attempt: Attempt, refusal: Refusal): Halt {
    if (refusal.kind === 'limit') {
      return { text: () => t('anon.noRoom'), again: false };
    }
    if (refusal.kind === 'gone' || refusal.kind === 'conflict') {
      // The version was dropped or published elsewhere: the next try makes another one.
      this.#attempt = { ...attempt, version: undefined, sent: 0 };
    }
    return { text: this.#refuse(refusal), again: !this.dead };
  }

  async #publish(attempt: Attempt, version: string): Promise<Halt | undefined> {
    const answer = await this.client.publish(version, attempt.lifetime);
    this.#take(answer);
    if (answer.kind === 'done') {
      return undefined;
    }
    if (answer.kind === 'unreachable') {
      // Nobody knows whether it was done: the site says so.
      const now = await this.client.read();
      this.#take(now);
      if (now.kind === 'done' && now.site.version === undefined && now.site.state === 'published') {
        return undefined;
      }
    }
    return this.#halt(attempt, answer);
  }

  /** One change of the site; without an answer the site is read, and shown as it is now. */
  async #change(change: () => Promise<Done | Refusal>, done: Text): Promise<boolean> {
    let changed = false;
    await this.#during('working', async () => {
      const answer = await change();
      if (!this.#open) {
        return;
      }
      if (answer.kind === 'done') {
        changed = true;
        this.site = answer.site;
        this.result = done;
        return;
      }
      this.notice = this.#refuse(answer);
      if (answer.kind === 'unreachable' || answer.kind === 'conflict') {
        this.#take(await this.client.read());
      }
    });
    return changed;
  }

  takeDown(): Promise<boolean> {
    return this.#change(
      () => this.client.takeDown(),
      () => t('anon.tookDown'),
    );
  }

  putUp(): Promise<boolean> {
    return this.#change(
      () => this.client.putUp(),
      () => t('anon.putUp'),
    );
  }

  setEnd(lifetime: Lifetime): Promise<boolean> {
    return this.#change(
      () => this.client.setEnd(lifetime),
      () => t('anon.endSet'),
    );
  }

  /** Whether the site is gone. */
  async remove(): Promise<boolean> {
    let gone = false;
    await this.#during('working', async () => {
      const answer = await this.client.remove();
      gone = answer.kind === 'deleted';
      if (answer.kind === 'unreachable') {
        // The key goes with the site.
        const now = await this.client.read();
        this.#take(now);
        gone = now.kind === 'dead';
      }
      this.notice = gone || answer.kind === 'deleted' ? undefined : this.#refuse(answer);
    });
    return gone;
  }

  /** The text that the site shows, and what a change of it is based on. */
  async readText(): Promise<(Draft & { readonly etag: string }) | undefined> {
    let read: (Draft & { readonly etag: string }) | undefined;
    await this.#during('working', async () => {
      const answer = await this.client.readText();
      if (answer.kind === 'read') {
        read = answer.text;
      } else {
        this.notice = this.#refuse(answer);
      }
    });
    return read;
  }

  async saveText(
    draft: Draft,
    etag: string | undefined,
    lifetime: Lifetime | undefined,
  ): Promise<TextSaved> {
    let saved: TextSaved = { kind: 'not-saved', outdated: false };
    await this.#during('working', async () => {
      const answer = await this.client.saveText(draft, etag, lifetime);
      if (answer.kind === 'saved' || answer.kind === 'fields') {
        saved = answer;
      } else if (answer.kind === 'changed') {
        saved = { kind: 'not-saved', outdated: true };
        this.notice = (): string => t('edit.changed');
      } else {
        this.notice = answer.kind === 'limit' ? () => t('anon.noRoom') : this.#refuse(answer);
      }
      if (answer.kind === 'saved') {
        this.#take(await this.client.read());
        this.result = (): string =>
          t(this.site.state === 'published' ? 'anon.published' : 'anon.savedOffline');
      }
    });
    return saved;
  }
}
