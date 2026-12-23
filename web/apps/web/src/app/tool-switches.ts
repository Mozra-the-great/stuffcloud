/**
 * Asks the server which tools an admin has switched off (ADR 0038). A chunk of its own, loaded after the
 * first page: neither the API client nor this belongs into the shell.
 */
import { createStuffcloudClient } from '@stuffcloud/api-client';
import { SWITCHED_OFF_KEY, type ShownTools } from './shown-tools.svelte.ts';

/**
 * The ids of `GET /api/v1/settings/tools`: none when the group was never written (`404`), `undefined`
 * when there is no answer to go by (offline, an error, no API behind the page). Never throws.
 */
export async function readSwitchedOff(
  origin: string,
  fetchImpl?: typeof fetch,
): Promise<readonly string[] | undefined> {
  const client = createStuffcloudClient(
    fetchImpl === undefined ? { baseUrl: origin } : { baseUrl: origin, fetch: fetchImpl },
  );
  try {
    const { data, response } = await client.GET('/api/v1/settings/tools');
    if (response.status === 404) {
      return [];
    }
    const disabled: unknown = data?.disabled;
    return Array.isArray(disabled) ? disabled.map(String) : undefined;
  } catch {
    return undefined;
  }
}

/** Makes the app follow an answer of the server, and remembers it for the next visit. */
export function switchOff(tools: ShownTools, ids: readonly string[]): void {
  tools.off = ids;
  try {
    localStorage.setItem(SWITCHED_OFF_KEY, JSON.stringify(ids));
  } catch {
    // Not remembered: the next visit starts with every tool until the answer is there.
  }
}

/** Asks the server of this page once; without an answer everything stays as it is. */
export async function follow(
  tools: ShownTools,
  origin: string,
  fetchImpl?: typeof fetch,
): Promise<void> {
  const ids = await readSwitchedOff(origin, fetchImpl);
  if (ids !== undefined) {
    switchOff(tools, ids);
  }
}
