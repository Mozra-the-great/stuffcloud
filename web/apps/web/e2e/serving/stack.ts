import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { test as base } from '@playwright/test';

const SCRIPT = resolve(import.meta.dirname, '../../../../../tests/serving/browser_stack.py');
const BASE = 'sites.localhost';

/** A request that reached `app`. */
export interface Received {
  readonly target: string;
  readonly cookie: string | null;
}

export interface Serving {
  /** The app, on the listener of the local network. */
  readonly app: string;
  /** A site on the listener of the local network. */
  readonly lan: (name: string) => string;
  /** A site as it is reached through the tunnel. */
  readonly tunnel: (name: string) => string;
  /** What `app` has got so far, from every test of this worker. */
  readonly received: () => Promise<readonly Received[]>;
}

/** One Caddy for each worker. */
export const test = base.extend<object, { serving: Serving }>({
  serving: [
    // Playwright reads the names of the fixtures from this pattern.
    // eslint-disable-next-line no-empty-pattern
    async ({}, use) => {
      const child = spawn('python3', [SCRIPT], { stdio: ['pipe', 'pipe', 'inherit'] });
      const ended = once(child, 'exit');
      const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
      const read = async (): Promise<unknown> => {
        const line = await lines.next();
        if (line.done === true) {
          throw new Error('the stack has ended (its reason is above)');
        }
        return JSON.parse(line.value);
      };
      const { lan, tunnel } = (await read()) as { readonly lan: number; readonly tunnel: number };
      await use({
        app: `https://stuff.${BASE}:${String(lan)}`,
        lan: (name) => `https://${name}.${BASE}:${String(lan)}`,
        tunnel: (name) => `https://${name}.${BASE}:${String(tunnel)}`,
        received: async () => {
          child.stdin.write('\n');
          return (await read()) as readonly Received[];
        },
      });
      child.stdin.end();
      await ended;
    },
    { scope: 'worker' },
  ],
});

export { expect } from '@playwright/test';
