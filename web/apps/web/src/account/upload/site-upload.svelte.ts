import { failureText } from '../failure.ts';
import type { Text } from '../desk/desk.svelte.ts';
import type { Stop } from '../desk/lists.ts';
import type { Failure, SessionStore } from '../session.ts';
import type { Files } from '../usage/usage.ts';
import { archiveText, mistakeText } from './texts.ts';
import { t, type UploadKey } from '../../i18n/pages/upload.ts';
import { mistakeIn } from './check.ts';
import type { Selection } from './picked.ts';
import type { BundleRunner } from './runner.ts';
import {
  dropVersion,
  publishVersion,
  readSite,
  sendArchive,
  type HostingOff,
  type NewVersion,
  type Sent,
  type SiteNow,
  type Target,
} from './site.ts';

/**
 * The upload of a folder or an archive to one site, and its publication (#52, ADR 0065).
 *
 * The server keeps an archive as a whole or not at all, and publishing names one version, so nothing is ever half done.
 * What this has to see to is the answer that does not come:
 *
 * - **Nothing is sent again before the site was read.** After a lost answer or a cancelled upload the site says whether there is
 *   a new version. There is one at most, and an upload is refused while there is one, so nothing is there twice.
 * - **A version that is found is shown, not used.** It can be the one that was sent, or one that a program made at
 *   the same time: only the person knows. They publish it or throw it away.
 * - An upload is based on the state of the site that was read before it (`If-Match`), and so is publishing.
 */

export type Phase =
  /** The site is being read. */
  | { readonly kind: 'reading' }
  /** The site did not answer. */
  | { readonly kind: 'silent' }
  | { readonly kind: 'choosing' }
  | { readonly kind: 'packing' }
  | { readonly kind: 'sending' }
  /** Everything has gone, and the server looks through it. */
  | { readonly kind: 'checking' }
  /** There is a new version that is not published. */
  | {
      readonly kind: 'waiting';
      readonly version: NewVersion;
      readonly etag: string;
      /** What the server left out; only known of what this page has just sent. */
      readonly leftOut: LeftOut | undefined;
    }
  | { readonly kind: 'published' };

export type LeftOut = Extract<Sent, { kind: 'stored' }>['leftOut'];

/** The states of an upload that is on its way: the visitor waits, and can cancel. */
const UNDER_WAY: ReadonlySet<Phase['kind']> = new Set(['packing', 'sending', 'checking']);

/** How often the site is asked while the server still works on its new version, and how long the page waits in between. */
export const LOOKS = 5;
export const LOOK_AGAIN_MS = 1000;

/** Why something did not work, where the upload has a text of its own. */
const REASONS = {
  forbidden: 'upload.forbidden',
  'hosting-off': 'upload.hostingOff',
  gone: 'upload.gone',
  changed: 'upload.changed',
  conflict: 'upload.changed',
  'content-blocked': 'upload.contentBlocked',
} as const satisfies Partial<Record<(Stop | HostingOff)['kind'], UploadKey>>;

const pause = (ms: number): Promise<void> =>
  new Promise((resolve) => {
    setTimeout(resolve, ms);
  });

export interface UploadOptions {
  readonly session: SessionStore;
  readonly target: Target;
  readonly most: Files;
  /** How many times its own size may come out of an archive. */
  readonly ratio: number;
  readonly runner: BundleRunner;
  readonly onsignedout: () => void;
}

export class SiteUpload {
  phase = $state.raw<Phase>({ kind: 'reading' });
  /** How much is done, between 0 and 1; `undefined` when nobody knows. */
  share = $state<number | undefined>();
  /** Publishing or throwing away is under way. */
  working = $state(false);
  /** What went wrong. */
  notice = $state.raw<Text | undefined>();
  /** What went well. */
  result = $state.raw<Text | undefined>();
  /** The archive of the last attempt, when it can be sent again as it is. */
  archive = $state.raw<Blob | undefined>();
  readonly #options: UploadOptions;
  #open = true;
  #stop = new AbortController();

  constructor(options: UploadOptions) {
    this.#options = options;
  }

  /** Whether the visitor has left; asked again after every answer. */
  #closed(): boolean {
    return !this.#open;
  }

  get underWay(): boolean {
    return UNDER_WAY.has(this.phase.kind);
  }

  /** The visitor leaves the page: what is on its way ends, and the server drops it. */
  close(): void {
    this.#open = false;
    this.#stop.abort();
  }

  cancel(): void {
    this.#stop.abort();
  }

  #clear(): void {
    this.notice = undefined;
    this.result = undefined;
  }

  /** Says why something did not work, unless the session has ended. */
  #say(stop: Stop | HostingOff): void {
    if (stop.kind === 'signed-out') {
      this.#options.onsignedout();
      return;
    }
    const { [stop.kind]: own }: Partial<Record<string, UploadKey>> = REASONS;
    if (own !== undefined) {
      this.notice = (): string => t(own);
      return;
    }
    const failure: Failure =
      stop.kind === 'wait' || stop.kind === 'unreachable' ? stop : { kind: 'refused' };
    this.notice = (): string => failureText(failure);
  }

  /** The site as it is, once the server is done with its new version or has worked on it for long. */
  async #settled(): Promise<SiteNow | Stop> {
    const { session, target } = this.#options;
    for (let look = 1; ; look += 1) {
      const site = await readSite(session, target);
      const read: { readonly kind: string; readonly version?: NewVersion | undefined } = site;
      const busy = read.version !== undefined && read.version.state !== 'draft';
      if (!busy || look === LOOKS || this.#closed()) {
        return site;
      }
      await pause(LOOK_AGAIN_MS);
    }
  }

  /** Reads the site and goes to the step that fits it. What it was, or `undefined` when there is nothing more to say. */
  async #arrive(): Promise<SiteNow | undefined> {
    this.phase = { kind: 'reading' };
    const site = await this.#settled();
    if (this.#closed()) {
      return undefined;
    }
    if (site.kind !== 'site') {
      this.phase = { kind: 'silent' };
      this.#say(site);
      return undefined;
    }
    const { version, etag } = site;
    this.phase =
      version === undefined
        ? { kind: 'choosing' }
        : { kind: 'waiting', version, etag, leftOut: undefined };
    return site;
  }

  /** The first look, and every one that the visitor asks for. */
  async look(): Promise<void> {
    this.#clear();
    await this.#arrive();
  }

  /** Packs what was chosen and sends it. */
  async start(
    selection: Selection | { readonly kind: 'unreadable'; readonly path: string },
  ): Promise<void> {
    if (this.#closed()) {
      // The visitor left while the folder was being read.
      return;
    }
    this.#clear();
    this.archive = undefined;
    if (selection.kind === 'unreadable') {
      const { path } = selection;
      this.notice = (): string => t('upload.unreadable', { path });
      return;
    }
    if (selection.kind === 'archive') {
      await this.#send(selection.archive);
      return;
    }
    const { files } = selection;
    const mistake = mistakeIn(files, this.#options.most);
    if (mistake !== undefined) {
      this.notice = (): string => mistakeText(mistake, this.#options.most);
      return;
    }
    const { signal } = (this.#stop = new AbortController());
    this.share = 0;
    this.phase = { kind: 'packing' };
    const packed = await this.#options.runner
      .run(files, {
        signal,
        onProgress: ({ completed, total }) => {
          this.share = completed / total;
        },
      })
      .catch(() => undefined);
    if (this.#closed()) {
      return;
    }
    if (packed?.kind === 'packed') {
      await this.#send(packed.archive);
      return;
    }
    this.phase = { kind: 'choosing' };
    if (signal.aborted) {
      this.result = (): string => t('upload.cancelled');
    } else if (packed === undefined) {
      this.notice = (): string => t('upload.notPacked');
    } else if (packed.kind === 'unreadable') {
      const { path } = packed;
      this.notice = (): string => t('upload.unreadable', { path });
    } else {
      this.notice = (): string => t('upload.archiveTooLarge');
    }
  }

  /** Sends the archive of the last attempt again. */
  async again(): Promise<void> {
    const { archive } = this;
    if (archive !== undefined) {
      this.#clear();
      await this.#send(archive);
    }
  }

  async #send(archive: Blob): Promise<void> {
    const { session, target } = this.#options;
    const { signal } = (this.#stop = new AbortController());
    this.archive = undefined;
    this.share = 0;
    this.phase = { kind: 'sending' };
    const site = await readSite(session, target);
    if (this.#closed()) {
      return;
    }
    if (site.kind !== 'site') {
      this.phase = { kind: 'choosing' };
      this.archive = archive;
      this.#say(site);
      return;
    }
    if (site.version !== undefined) {
      // Somebody has started one since this page looked.
      const { version, etag } = site;
      this.phase = { kind: 'waiting', version, etag, leftOut: undefined };
      this.notice = (): string => t('upload.found');
      return;
    }
    const sent = await sendArchive(
      session,
      target,
      site.etag,
      archive,
      (bytes) => {
        const all = bytes >= archive.size;
        this.share = all ? undefined : bytes / archive.size;
        this.phase = { kind: all ? 'checking' : 'sending' };
      },
      signal,
    );
    if (this.#closed()) {
      return;
    }
    if (sent.kind === 'stored') {
      this.phase = { ...sent, kind: 'waiting' };
      this.result = (): string => t('upload.stored');
    } else if (sent.kind === 'unreachable' || sent.kind === 'changed' || sent.kind === 'conflict') {
      await this.#afterwards(signal.aborted, archive, sent.kind);
    } else {
      this.phase = { kind: 'choosing' };
      if (sent.kind === 'archive-refused') {
        this.notice = (): string => archiveText(sent, this.#options.ratio);
      } else if (sent.kind === 'full') {
        this.notice = (): string => mistakeText(sent, this.#options.most);
      } else {
        this.archive = archive;
        this.#say(sent);
      }
    }
  }

  /** What became of an upload without an answer, or of one that the state of the site was in the way of. */
  async #afterwards(
    cancelled: boolean,
    archive: Blob,
    why: 'unreachable' | 'changed' | 'conflict',
  ): Promise<void> {
    const site = await this.#arrive();
    if (site === undefined) {
      return;
    }
    if (site.version !== undefined) {
      this.notice = (): string => t('upload.found');
    } else if (cancelled) {
      this.result = (): string => t('upload.cancelled');
    } else {
      this.archive = archive;
      this.notice = (): string => t(why === 'unreachable' ? 'upload.lost' : 'upload.changed');
    }
  }

  /** Does something with the version that waits, one thing at a time. */
  async #withVersion(
    work: (waiting: Extract<Phase, { kind: 'waiting' }>) => Promise<void>,
  ): Promise<void> {
    const { phase } = this;
    if (phase.kind !== 'waiting' || this.working) {
      return;
    }
    this.#clear();
    this.working = true;
    await work(phase);
    this.working = false;
  }

  publish(): Promise<void> {
    const { session, target } = this.#options;
    return this.#withVersion(async ({ version, etag }) => {
      const answer = await publishVersion(session, target, version.id, etag);
      if (this.#closed()) {
        return;
      }
      if (answer.kind === 'published') {
        this.phase = { kind: 'published' };
      } else if (answer.kind === 'unreachable') {
        const site = await this.#arrive();
        if (site?.version?.id === version.id) {
          this.notice = (): string => t('upload.notPublished');
        } else if (site?.version === undefined && site?.state === 'published') {
          this.phase = { kind: 'published' };
          this.notice = (): string => t('upload.perhapsPublished');
        } else if (site !== undefined) {
          this.notice = (): string => t('upload.changed');
        }
      } else {
        await this.#refused(answer);
      }
    });
  }

  discard(): Promise<void> {
    const { session, target } = this.#options;
    return this.#withVersion(async ({ version }) => {
      const answer = await dropVersion(session, target, version.id);
      if (this.#closed()) {
        return;
      }
      if (answer.kind === 'dropped') {
        this.phase = { kind: 'choosing' };
        this.result = (): string => t('upload.discarded');
      } else if (answer.kind === 'unreachable') {
        const site = await this.#arrive();
        if (site?.version?.id === version.id) {
          this.notice = (): string => t('upload.notDiscarded');
        }
      } else {
        await this.#refused(answer);
      }
    });
  }

  /** The version is another one by now, or gone, or the server does not let this account. */
  async #refused(stop: Stop | HostingOff): Promise<void> {
    if (stop.kind === 'changed' || stop.kind === 'conflict' || stop.kind === 'gone') {
      if ((await this.#arrive()) !== undefined) {
        this.#say({ kind: 'changed' });
      }
    } else {
      this.#say(stop);
    }
  }
}
