import type { components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../account/answers.ts';
import {
  every,
  readList,
  stillServedOf,
  stopOf,
  timeOf,
  type ListResult,
  type StillServed,
  type Stop,
} from '../account/desk/lists.ts';
import type { Reply, SessionStore } from '../account/session.ts';
import { i18n } from '../i18n/index.ts';
import { t, type ZonesKey } from '../i18n/pages/zones.ts';
import { differences, type Difference } from './compare.ts';
import { namesOf, type Row } from './groups.ts';
import { heldNameOf, type HeldName } from './held-names.ts';
import { hostingMovesOf, type HostingMoves } from './hosting-moves.ts';
import { ROLE_TEXTS, ROLES, type Role } from './resources.ts';

/**
 * The zones that sites are hosted on (#46, SPEC 5.2 and 10.3, ADR 0047): reading them, writing one with the
 * version it is based on, and what the page says about them in words.
 */

export type ZoneSettings = components['schemas']['Zone'];
export type StrandingReason = components['schemas']['StrandingReason'];
type Schema = components['schemas'];

/** A zone as it is on the server. */
export interface Zone {
  readonly domain: string;
  /** What the names of its sites are directly below. */
  readonly siteBase: string;
  readonly derived: readonly Schema['DerivedName'][];
  readonly settings: ZoneSettings;
  readonly etag: string;
  readonly changed: Date;
  readonly managed: boolean;
}

/** What applies to a new zone until the admin says something else (SPEC 5.2). */
export const NEW_ZONE: ZoneSettings = {
  sub_level: null,
  enabled: true,
  hosting_roles: ROLES,
  hosting_accounts: null,
  anonymous_hosting: false,
  public_sites: false,
  reserved_names: [],
  interstitial: true,
  dns_provider: null,
};

const isText = (value: unknown): value is string => typeof value === 'string';
const isSwitch = (value: unknown): value is boolean => typeof value === 'boolean';
const isTextOrNull = (value: unknown): value is string | null => value === null || isText(value);
const isTexts = (value: unknown): value is readonly string[] =>
  Array.isArray(value) && value.every(isText);

function settingsOf(entry: Readonly<Record<string, unknown>>): ZoneSettings | undefined {
  const { sub_level, enabled, hosting_roles, hosting_accounts, anonymous_hosting } = entry;
  const { public_sites, reserved_names, interstitial, dns_provider } = entry;
  return isTextOrNull(sub_level) &&
    isSwitch(enabled) &&
    isTexts(hosting_roles) &&
    hosting_roles.every((role): role is Role => ROLES.some((one) => one === role)) &&
    (hosting_accounts === null || isTexts(hosting_accounts)) &&
    isSwitch(anonymous_hosting) &&
    isSwitch(public_sites) &&
    isTexts(reserved_names) &&
    isSwitch(interstitial) &&
    isTextOrNull(dns_provider)
    ? {
        sub_level,
        enabled,
        hosting_roles,
        hosting_accounts,
        anonymous_hosting,
        public_sites,
        reserved_names,
        interstitial,
        dns_provider,
      }
    : undefined;
}

function derivedOf({
  name,
  from,
  address,
}: Readonly<Record<string, unknown>>): Schema['DerivedName'] | undefined {
  return isText(name) &&
    isText(address) &&
    (from === 'app' || from === 'former_app' || from === 'zone')
    ? { name, from, address }
    : undefined;
}

function zoneOf(entry: Readonly<Record<string, unknown>>): Zone | undefined {
  const settings = settingsOf(entry);
  const { meta } = entry;
  if (settings === undefined || !isRecord(meta)) {
    return undefined;
  }
  const { domain, site_base: siteBase, etag } = meta;
  const derived = every(meta['derived_names'], derivedOf);
  const changed = timeOf(meta['updated_at']);
  return isText(domain) &&
    isText(siteBase) &&
    isText(etag) &&
    derived !== undefined &&
    changed !== undefined
    ? { domain, siteBase, derived, settings, etag, changed, managed: meta['managed'] === true }
    : undefined;
}

export function readZones(session: SessionStore): Promise<ListResult<Zone>> {
  return readList(session, (client) => client.GET('/api/v1/zones'), 'zones', zoneOf);
}

/** A site that a change would strand. */
export interface AffectedSite {
  readonly address: string;
  readonly visibility: Schema['Visibility'];
  readonly reason: StrandingReason;
}

/** The server refuses the change because of these sites. */
export interface Stranded {
  readonly kind: 'stranded';
  /** All of them; the server names the first hundred. */
  readonly total: number;
  readonly sites: readonly AffectedSite[];
}

export type ZoneWrite =
  /** Written, or after a dry run: what it would be. */
  | {
      readonly kind: 'done';
      readonly unchanged: boolean;
      readonly zone: Zone;
      /** The name of a deleted site that the zone takes, or lies below (#457). */
      readonly heldName: HeldName | undefined;
      /** The published sites whose owners may not host here any more, or may again. */
      readonly hosting: HostingMoves;
    }
  /** The server does not take the domain. */
  | { readonly kind: 'domain' }
  | StillServed
  | Stranded
  | Stop;

export type ZoneDelete = { readonly kind: 'done' } | StillServed | Stranded | Stop;

const REASON_TEXTS: Readonly<Record<StrandingReason, readonly [why: ZonesKey, way: ZonesKey]>> = {
  sub_level: ['zones.why.subLevel', 'zones.way.subLevel'],
  public_sites: ['zones.why.public', 'zones.way.public'],
  reserved_name: ['zones.why.reserved', 'zones.way.reserved'],
  nested_zone: ['zones.why.nested', 'zones.way.nested'],
  zone_deleted: ['zones.why.deleted', 'zones.way.deleted'],
  app_address: ['zones.why.app', 'zones.way.app'],
  account_deleted: ['zones.why.account', 'zones.way.account'],
};

/** What the change would do to the site. */
export function whyText({ reason }: AffectedSite): string {
  return t(REASON_TEXTS[reason][0]);
}

/** What the admin can do about the sites, once for each reason. */
export function waysOut(sites: readonly AffectedSite[]): readonly string[] {
  return [...new Set(sites.map(({ reason }) => t(REASON_TEXTS[reason][1])))];
}

function siteOf({
  address,
  visibility,
  reason,
}: Readonly<Record<string, unknown>>): AffectedSite | undefined {
  return isText(address) &&
    (visibility === 'internal' || visibility === 'public') &&
    isText(reason) &&
    Object.hasOwn(REASON_TEXTS, reason)
    ? { address, visibility, reason: reason as StrandingReason }
    : undefined;
}

/** The sites in the way of a write; a list that is not understood is no list. */
export function strandedOf(reply: Reply | undefined): Stranded | undefined {
  const error = reply?.error;
  const affected =
    isProblem(error, 'stranded-sites') && isRecord(error) ? error['affected_sites'] : undefined;
  if (isRecord(affected)) {
    const { total } = affected;
    const sites = every(affected['sites'], siteOf);
    if (typeof total === 'number' && sites !== undefined) {
      return { kind: 'stranded', total, sites };
    }
  }
  return undefined;
}

/** Why a write did not simply succeed. */
function refusedOf(reply: Reply | undefined): StillServed | Stranded | Stop {
  return strandedOf(reply) ?? stillServedOf(reply) ?? stopOf(reply);
}

/** Creates the zone, or replaces the settings of `base`, the version the visitor has seen. `dryRun` only asks. */
export async function putZone(
  session: SessionStore,
  domain: string,
  settings: ZoneSettings,
  base: Zone | undefined,
  dryRun: boolean,
): Promise<ZoneWrite> {
  const header = base === undefined ? { 'If-None-Match': '*' as const } : { 'If-Match': base.etag };
  const reply = await session.write((client) =>
    client.PUT('/api/v1/zones/{domain}', {
      params: { path: { domain }, header, ...(dryRun ? { query: { dry_run: true } } : {}) },
      body: settings,
    }),
  );
  const data = reply?.data;
  if (isRecord(data) && isRecord(data['resource'])) {
    const zone = zoneOf(data['resource']);
    if (zone !== undefined) {
      const held = data['held_name'];
      const heldName = isRecord(held) ? heldNameOf(held) : undefined;
      return {
        kind: 'done',
        unchanged: data['result'] === 'unchanged',
        zone,
        heldName,
        hosting: hostingMovesOf(data),
      };
    }
  }
  return base === undefined && isProblem(reply?.error, 'bad-request')
    ? { kind: 'domain' }
    : refusedOf(reply);
}

/** Deletes the zone as the visitor has seen it. `dryRun` only asks whether sites are in the way. */
export async function deleteZone(
  session: SessionStore,
  { domain, etag }: Zone,
  dryRun: boolean,
): Promise<ZoneDelete> {
  const reply = await session.write((client) =>
    client.DELETE('/api/v1/zones/{domain}', {
      params: {
        path: { domain },
        header: { 'If-Match': etag },
        ...(dryRun ? { query: { dry_run: true } } : {}),
      },
    }),
  );
  return isRecord(reply?.data) ? { kind: 'done' } : refusedOf(reply);
}

/** The settings as the fields of the form have them. */
export interface ZoneDraft {
  sub_level: string;
  enabled: boolean;
  /** Who decides about hosting: the roles, or the list of accounts. */
  who: string;
  roles: Record<Role, boolean>;
  hosting_accounts: string;
  anonymous_hosting: boolean;
  public_sites: boolean;
  reserved_names: string;
  interstitial: boolean;
  dns_provider: string;
}

export function toDraft(settings: ZoneSettings): ZoneDraft {
  const has = (role: Role): boolean => settings.hosting_roles.includes(role);
  return {
    sub_level: settings.sub_level ?? '',
    enabled: settings.enabled,
    who: settings.hosting_accounts === null ? 'roles' : 'accounts',
    roles: { user: has('user'), moderator: has('moderator'), admin: has('admin') },
    hosting_accounts: (settings.hosting_accounts ?? []).join('\n'),
    anonymous_hosting: settings.anonymous_hosting,
    public_sites: settings.public_sites,
    reserved_names: settings.reserved_names.join('\n'),
    interstitial: settings.interstitial,
    dns_provider: settings.dns_provider ?? '',
  };
}

export function toSettings(draft: ZoneDraft): ZoneSettings {
  const textOrNull = (text: string): string | null => text.trim().toLowerCase() || null;
  return {
    sub_level: textOrNull(draft.sub_level),
    enabled: draft.enabled,
    hosting_roles: ROLES.filter((role) => draft.roles[role]),
    hosting_accounts: draft.who === 'accounts' ? namesOf(draft.hosting_accounts) : null,
    anonymous_hosting: draft.anonymous_hosting,
    public_sites: draft.public_sites,
    reserved_names: namesOf(draft.reserved_names),
    interstitial: draft.interstitial,
    // As it was typed: in small letters a credential that was pasted here could pass as a name (#457).
    dns_provider: draft.dns_provider.trim() || null,
  };
}

/** The domain as the server wants it. */
export function domainOf(text: string): string {
  return text.trim().toLowerCase();
}

/** Whether the text looks like the domain of a zone. The server knows every rule (`Domain` in crates/core). */
export function isDomain(text: string): boolean {
  return /^[a-z0-9-]+(?:\.[a-z0-9-]+)+$/.test(text);
}

const yesNo = (on: boolean): string => t(on ? 'zones.on' : 'zones.off');
/** Names in one order, whatever order they were typed in: the server keeps them as sets. */
const sorted = (names: readonly string[], none: ZonesKey): string =>
  names.length === 0 ? t(none) : [...names].sort().join(', ');

function rolesText({ hosting_roles: roles }: ZoneSettings): string {
  const names = ROLES.filter((role) => roles.includes(role)).map((role) => t(ROLE_TEXTS[role]));
  return names.length === 0 ? t('zones.nobody') : names.join(', ');
}

/** Who may host in the zone, for the list. */
export function whoText(settings: ZoneSettings): string {
  const { hosting_accounts: accounts } = settings;
  return accounts === null ? rolesText(settings) : sorted(accounts, 'zones.nobody');
}

/** Every setting in words. Two zones are set alike exactly when these lines are the same. */
export function describe(settings: ZoneSettings): readonly Row<ZonesKey>[] {
  const { hosting_accounts: accounts } = settings;
  const roles = rolesText(settings);
  return [
    { label: 'zones.subLevel', text: settings.sub_level ?? t('zones.none') },
    { label: 'zones.enabled', text: yesNo(settings.enabled) },
    { label: 'zones.roles', text: accounts === null ? roles : t('zones.rolesUnused', { roles }) },
    {
      label: 'zones.accounts',
      text: accounts === null ? t('zones.rolesDecide') : sorted(accounts, 'zones.nobody'),
    },
    { label: 'zones.anonymous', text: yesNo(settings.anonymous_hosting) },
    { label: 'zones.public', text: yesNo(settings.public_sites) },
    { label: 'zones.interstitial', text: yesNo(settings.interstitial) },
    { label: 'zones.reserved', text: sorted(settings.reserved_names, 'zones.none') },
    { label: 'zones.dns', text: settings.dns_provider ?? t('zones.none') },
  ];
}

export function changesOf(
  before: ZoneSettings,
  after: ZoneSettings,
): readonly Difference<ZonesKey>[] {
  // Stryker disable next-line StringLiteral: `describe` has a line for every label, so the text for a missing one is never used
  return differences(describe(before), describe(after), '');
}

/** The entries at `places` (counted from 1) of a list that was sent. */
const at = (list: readonly string[], places: readonly number[]): string =>
  new Intl.ListFormat(i18n.locale).format(places.map((place) => String(list[place - 1])));

/** What to say about a field of `sent` that the server did not take. */
export function invalidTexts(
  sent: ZoneSettings,
): Readonly<Record<string, (places: readonly number[]) => string>> {
  return {
    sub_level: () => t('zones.subLevelInvalid'),
    hosting_accounts: (places) =>
      places.length === 0
        ? t('zones.accountsTooMany')
        : t('zones.accountsInvalid', { names: at(sent.hosting_accounts ?? [], places) }),
    reserved_names: (places) =>
      places.length === 0
        ? t('admin.names.tooMany')
        : t('zones.reservedInvalid', { names: at(sent.reserved_names, places) }),
    dns_provider: () => t('zones.dnsInvalid'),
  };
}
