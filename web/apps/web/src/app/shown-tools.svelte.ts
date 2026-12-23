import type { ToolSwitchesReader } from './tool-switches.ts';
import type { ToolEntry } from './tools.ts';

/** Where the last answer about the switched-off tools is kept (this browser only). */
export const SWITCHED_OFF_KEY = 'stuffcloud.tools-off';

function remembered(win: Window): readonly string[] {
  try {
    const known: unknown = JSON.parse(win.localStorage.getItem(SWITCHED_OFF_KEY) ?? '[]');
    return Array.isArray(known) ? known.map(String) : [];
  } catch {
    // No storage, or something else in it: then every tool of the build is shown.
    return [];
  }
}

/**
 * The tools the app shows (ADR 0038): those of the build without the ones an admin switched off. It starts
 * with the last answer of the server, so nothing waits for it, and follows a new one. Not an access rule:
 * the code of a tool is static and stays reachable.
 */
export class ShownTools {
  /** Every tool of the build, also one that is switched off. */
  readonly every: readonly ToolEntry[];
  readonly #window: Window;
  #off = $state.raw<ReadonlySet<string>>(new Set());
  readonly #list = $derived.by(() => this.every.filter(({ id }) => this.shows(id)));

  constructor(every: readonly ToolEntry[], win: Window = window) {
    this.every = every;
    this.#window = win;
    this.#off = new Set(remembered(win));
  }

  get list(): readonly ToolEntry[] {
    return this.#list;
  }

  shows(id: string): boolean {
    return !this.#off.has(id);
  }

  /** Follows an answer of the server and remembers it; ids this build does not know do no harm. */
  take(off: readonly string[]): void {
    this.#off = new Set(off);
    try {
      this.#window.localStorage.setItem(SWITCHED_OFF_KEY, JSON.stringify(off));
    } catch {
      // Not remembered: the next visit starts with every tool until the answer is there.
    }
  }

  /** Asks the server once; without an answer everything stays as it is. */
  async update(
    load: () => Promise<ToolSwitchesReader> = () => import('./tool-switches.ts'),
  ): Promise<void> {
    const off = await load()
      .then((reader) => reader.readSwitchedOff(this.#window.location.origin))
      .catch(() => undefined);
    if (off !== undefined) {
      this.take(off);
    }
  }
}
