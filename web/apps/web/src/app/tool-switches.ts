/**
 * Asks the server which tools an admin has switched off (ADR 0038). A chunk of its own, loaded after the
 * first page: the API client does not belong into the shell.
 */
import { createStuffcloudClient } from '@stuffcloud/api-client';

/** The module, as `ShownTools.update` loads it. */
export interface ToolSwitchesReader {
  readonly readSwitchedOff: typeof readSwitchedOff;
}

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
