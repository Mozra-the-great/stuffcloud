import { tick } from 'svelte';
import { failureText } from '../failure.ts';
import { keepingFocus } from '../focus.ts';
import type { Failure } from '../session.ts';
import { t } from '../../i18n/pages/tokens.ts';
import type { ListResult, Stop } from './lists.ts';

/** A text that follows the language of the page. */
export type Text = () => string;

/** What the frame of the page does with an answer that ends it. */
export interface Exits {
  readonly onsignedout: () => void;
  readonly onforbidden: () => void;
}

/** What a page has to say about an answer itself, instead of the usual text. */
export type Texts = Readonly<Partial<Record<Stop['kind'], Text>>>;

/**
 * The state of a page with a list (#39, #418): what is on it, what it says, and that it does one thing at a
 * time. No answer ends in silence: each kind of `Stop` has a text or leaves the page.
 */
export class Desk<Item> {
  /** The list; `undefined` while there is none to show. */
  items = $state.raw<readonly Item[] | undefined>();
  /** Reading the list did not work. */
  silent = $state(false);
  working = $state(false);
  notice = $state.raw<Text | undefined>();
  result = $state.raw<Text | undefined>();
  /** The heading of the step the page is at; `undefined` while none is shown, and after the page is left. */
  heading = $state<HTMLElement | undefined>();
  #open = true;
  readonly #read: () => Promise<ListResult<Item>>;
  readonly #exits: () => Exits;

  constructor(read: () => Promise<ListResult<Item>>, exits: () => Exits) {
    this.#read = read;
    this.#exits = exits;
  }

  /** Whether the visitor has left; asked again after every answer. */
  closed(): boolean {
    return !this.#open;
  }

  close(): void {
    this.#open = false;
  }

  clear(): void {
    this.notice = undefined;
    this.result = undefined;
  }

  /** The focus goes to the heading of the step that is shown now. */
  async arrive(): Promise<void> {
    await tick();
    this.heading?.focus();
  }

  /** Reads the list; whether it is there. */
  async load(): Promise<boolean> {
    this.silent = false;
    const found = await this.#read();
    if (this.closed()) {
      return false;
    }
    if (found.kind === 'read') {
      this.items = found.items;
      return true;
    }
    const shown = this.items !== undefined;
    this.items = undefined;
    this.silent = true;
    this.#say(found, {});
    if (shown) {
      // What the visitor was at has gone with the list.
      await this.arrive();
    }
    return false;
  }

  /**
   * Reads the list again after a change that it does not show yet. The one of before is not shown meanwhile:
   * an action on one of its rows would be about a version that is no longer there.
   */
  async renew(): Promise<void> {
    this.items = undefined;
    await this.arrive();
    await this.load();
    await tick();
    // Unless the visitor has gone on to something else.
    if (document.activeElement === document.body) {
      this.heading?.focus();
    }
  }

  /**
   * Says why a write changed nothing. When the list is out of date it is read again; `lost` says what became
   * of a write without an answer, from the list before and the list now.
   */
  async stop(
    stop: Stop,
    texts: Texts,
    lost?: (before: readonly Item[], now: readonly Item[]) => Text,
  ): Promise<void> {
    if (stop.kind === 'unreachable' && lost !== undefined) {
      const before = this.items ?? [];
      await this.load();
      if (!this.closed()) {
        // Without an answer to that either there is no list.
        const now = this.items;
        this.notice = now === undefined ? (): string => t('list.lost') : lost(before, now);
      }
    } else if (stop.kind === 'changed' || stop.kind === 'gone') {
      if (await this.load()) {
        this.#say(stop, texts);
      }
    } else {
      this.#say(stop, texts);
    }
  }

  #say(stop: Stop, texts: Texts): void {
    const own = texts[stop.kind];
    if (own !== undefined) {
      this.notice = own;
    } else if (stop.kind === 'signed-out') {
      this.#exits().onsignedout();
    } else if (stop.kind === 'forbidden') {
      this.#exits().onforbidden();
    } else if (stop.kind === 'changed') {
      this.notice = (): string => t('list.changed');
    } else if (stop.kind === 'gone') {
      this.notice = (): string => t('list.gone');
    } else {
      // What a page has no text of its own for is no mistake of the visitor: the server refused. Every other
      // kind is a failure, and `failureText` knows them all.
      const failure: Failure =
        stop.kind === 'fields' ||
        stop.kind === 'conflict' ||
        stop.kind === 'limit' ||
        stop.kind === 'content-blocked' ||
        stop.kind === 'step-up-needed'
          ? { kind: 'refused' }
          : stop;
      this.notice = (): string => failureText(failure);
    }
  }

  /** Does one thing at a time, and gives the focus back to the button that was pressed. */
  async run(work: () => Promise<unknown>): Promise<void> {
    if (this.working) {
      return;
    }
    this.working = true;
    await keepingFocus(async () => {
      await work();
      this.working = false;
      await tick();
    });
    // The button is gone, with its row or with the list.
    if (document.activeElement === document.body) {
      this.heading?.focus();
    }
  }
}
