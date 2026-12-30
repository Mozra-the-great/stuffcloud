import { isRecord } from '../answers.ts';
import { stopOf, timeOf, type ListResult, type Stop } from '../desk/lists.ts';
import type { SessionStore } from '../session.ts';
import { readAllSites } from '../sites.ts';
import { isBlocked, SITE_STATES, type SiteState } from '../usage/usage.ts';

/** The own texts and their edit links (#51, ADR 0069). The link comes in the answer that makes it and never again. */

export interface OwnText {
  /** The two parts of its address in the API. */
  readonly domain: string;
  readonly name: string;
  readonly address: string;
  /** Empty when it has none. */
  readonly title: string;
  readonly state: SiteState;
  /** A moderator took it down (#55): it is offline, whatever its state is. */
  readonly blocked: boolean;
  /** Since when it has an edit link; `undefined`: it has none. */
  readonly since: Date | undefined;
}

const isText = (value: unknown): value is string => typeof value === 'string';

/** A site of the list: a text, `'other'` when it is none, `undefined` when the page does not understand it. */
function textOf({ meta }: Readonly<Record<string, unknown>>): OwnText | 'other' | undefined {
  if (!isRecord(meta)) {
    return undefined;
  }
  const { zone: domain, name, address, text } = meta;
  // Missing or null when it is none.
  if (!isRecord(text)) {
    return 'other';
  }
  const state = SITE_STATES.find((one) => one === meta['state']);
  const title = text['title'] ?? '';
  const linked = text['edit_link_since'] ?? undefined;
  // None without a link too.
  const since = timeOf(linked);
  return isText(domain) &&
    isText(name) &&
    isText(address) &&
    isText(title) &&
    state !== undefined &&
    (linked === undefined) === (since === undefined)
    ? { domain, name, address, title, state, blocked: isBlocked(meta), since }
    : undefined;
}

export async function readTexts(session: SessionStore): Promise<ListResult<OwnText>> {
  const found = await readAllSites(session, textOf);
  return found.kind === 'read'
    ? { kind: 'read', items: found.items.filter((item) => item !== 'other') }
    : found;
}

export interface LinkMade {
  readonly kind: 'done';
  readonly link: string;
}

/**
 * Without `If-Match`: every change through the link makes another version of the text, so whoever has the link could go on changing it and
 * keep its owner from ending the link.
 */
const paramsOf = ({ domain, name }: OwnText) => ({ params: { path: { domain, name } } }) as const;

/** Makes the edit link of a text. The one it had opens nothing any more. */
export async function makeLink(session: SessionStore, text: OwnText): Promise<LinkMade | Stop> {
  const reply = await session.write((client) =>
    client.POST('/api/v1/sites/{domain}/{name}/text/edit-link', paramsOf(text)),
  );
  const data: unknown = reply?.data;
  return isRecord(data) && isText(data['link'])
    ? { kind: 'done', link: data['link'] }
    : stopOf(reply);
}

export interface LinkGone {
  readonly kind: 'done';
  /** Whether a version was just being published. It was sent before, maybe with the link, and still appears. */
  readonly pending: boolean;
}

/** Whether the site of an answer has a version that is being published. */
function publishing(data: Readonly<Record<string, unknown>>): boolean {
  const resource = data['resource'];
  const meta = isRecord(resource) ? resource['meta'] : undefined;
  const version = isRecord(meta) ? meta['version'] : undefined;
  return isRecord(version) && version['state'] === 'publishing';
}

/** Withdraws the edit link: from the answer on it takes no change any more. */
export async function withdrawLink(session: SessionStore, text: OwnText): Promise<LinkGone | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/sites/{domain}/{name}/text/edit-link', paramsOf(text)),
  );
  const data: unknown = reply?.data;
  return isRecord(data) ? { kind: 'done', pending: publishing(data) } : stopOf(reply);
}
