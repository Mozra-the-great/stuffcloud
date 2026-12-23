import type { ToolEntry } from './tools.ts';

/** Where the last answer about the switched-off tools is kept (this browser only). */
export const SWITCHED_OFF_KEY = 'stuffcloud.tools-off';

/**
 * The tools the app shows (ADR 0038): those of the build without the ones an admin switched off. It starts
 * with the last answer of the server, so nothing waits for it; `tool-switches.ts`, which loads after the first
 * page, brings a new one. Not an access rule: the code of a tool is static and stays reachable.
 */
export class ShownTools {
  /** Every tool of the build, also one that is switched off. */
  readonly every: readonly ToolEntry[];
  /** The ids that are switched off; ids this build does not know do no harm. */
  off = $state.raw<readonly unknown[]>([]);
  readonly #list = $derived.by(() => this.every.filter(({ id }) => this.shows(id)));

  constructor(every: readonly ToolEntry[]) {
    this.every = every;
    try {
      // Without storage, or with something else in it, every tool of the build is shown.
      this.off = [...(JSON.parse(localStorage.getItem(SWITCHED_OFF_KEY) ?? '[]') as unknown[])];
    } catch {
      // `off` stays empty.
    }
  }

  get list(): readonly ToolEntry[] {
    return this.#list;
  }

  shows(id: string): boolean {
    return !this.off.includes(id);
  }
}
