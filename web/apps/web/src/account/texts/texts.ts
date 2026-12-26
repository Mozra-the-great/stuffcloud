import { isRecord } from '../answers.ts';
import { stopOf, timeOf, type ListResult, type Stop } from '../desk/lists.ts';
import type { SessionStore } from '../session.ts';
import { readAllSites } from '../sites.ts';
import { SITE_STATES, type SiteState } from '../usage/usage.ts';

/** The own texts and their edit links (#51, ADR 0069). The link comes in the answer that makes it and never again. */

export interface OwnText {
  /** The two parts of its address in the API. */
  readonly domain: string;
  readonly name: string;
  readonly address: string;
  /** Empty when it has none. */
  readonly title: string;
  readonly state: SiteState;
  /** For `If-Match`: what is written is based on this state. */
  readonly etag: string;
  /** Since when it has an edit link; `undefined`: it has none. */
  readonly since: Date | undefined;
}

const isText = (value: unknown): value is string => typeof value === 'string';

/** A site of the list: a text, `'other'` when it is none, `undefined` when the page does not understand it. */
function textOf({ meta }: Readonly<Record<string, unknown>>): OwnText | 'other' | undefined {
  if (!isRecord(meta)) {
    return undefined;
  }
  const { zone: domain, name, address, etag, text } = meta;
  // Missing or null when it is none.
  if (!isRecord(text)) {
    return 'other';
  }
  const state = SITE_STATES.find((one) => one === meta['state']);
  const title = text['title'] ?? '';
  const linked = text['edit_link_since'] ?? undefined;
  const since = linked === undefined ? undefined : timeOf(linked);
  return isText(domain) &&
    isText(name) &&
    isText(address) &&
    isText(etag) &&
    isText(title) &&
    state !== undefined &&
    (linked === undefined) === (since === undefined)
    ? { domain, name, address, title, state, etag, since }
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

const paramsOf = ({ domain, name, etag }: OwnText) =>
  ({ params: { path: { domain, name }, header: { 'If-Match': etag } } }) as const;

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

/** Withdraws the edit link: from the answer on nobody changes the text with it. */
export async function withdrawLink(
  session: SessionStore,
  text: OwnText,
): Promise<{ readonly kind: 'done' } | Stop> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/sites/{domain}/{name}/text/edit-link', paramsOf(text)),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : stopOf(reply);
}
