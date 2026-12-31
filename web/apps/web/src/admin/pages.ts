import type { Component } from 'svelte';
import { ADMIN_PATH } from '../account/paths.ts';
import type { SessionStore } from '../account/session.ts';
import type { AdminKey } from '../i18n/pages/admin.ts';
import type { Role } from './resources.ts';

/** What the frame gives the page of an admin address. */
export interface AdminPageProps {
  readonly session: SessionStore;
  /** Whose password a step-up asks for. */
  readonly login: string;
  /** The id of the page's `<h1>`. */
  readonly headingId: string;
  /** The session has ended, or another tab has renewed it: the frame finds out. */
  readonly onsignedout: () => void;
  /** The server says that this account may not do it. */
  readonly onforbidden: () => void;
}

export interface AdminPage {
  /** The last segment of the address. */
  readonly id: string;
  readonly title: AdminKey;
  readonly about: AdminKey;
  /** Whether the server lets moderators do what is on it. */
  readonly forModerators?: true;
  readonly load: () => Promise<{ readonly default: Component<AdminPageProps> }>;
}

/** The pages of the admin area, in the order of the overview. Each one is a chunk of its own. */
export const ADMIN_PAGES: readonly AdminPage[] = [
  {
    id: 'users',
    title: 'admin.people.title',
    about: 'admin.people.about',
    load: () => import('./pages/People.svelte'),
  },
  {
    id: 'sign-up',
    title: 'admin.signup.title',
    about: 'admin.signup.about',
    load: () => import('./pages/SignUp.svelte'),
  },
  {
    id: 'second-factor',
    title: 'admin.factor.title',
    about: 'admin.factor.about',
    load: () => import('./pages/RequiredFactor.svelte'),
  },
  {
    id: 'single-sign-on',
    title: 'admin.sso.title',
    about: 'admin.sso.about',
    load: () => import('./pages/SingleSignOn.svelte'),
  },
  {
    id: 'provider-only',
    title: 'admin.provider.title',
    about: 'admin.provider.about',
    load: () => import('./pages/ProviderOnly.svelte'),
  },
  {
    id: 'invitations',
    title: 'admin.invite.title',
    about: 'admin.invite.about',
    load: () => import('./pages/Invitations.svelte'),
  },
  {
    id: 'reset-link',
    title: 'admin.resetLink.title',
    about: 'admin.resetLink.about',
    load: () => import('./pages/ResetLink.svelte'),
  },
  {
    id: 'mail',
    title: 'admin.smtp.title',
    about: 'admin.smtp.about',
    load: () => import('./pages/Smtp.svelte'),
  },
  {
    id: 'secrets',
    title: 'admin.secrets.title',
    about: 'admin.secrets.about',
    load: () => import('./pages/Secrets.svelte'),
  },
  {
    id: 'reserved-names',
    title: 'admin.names.title',
    about: 'admin.names.about',
    load: () => import('./pages/ReservedNames.svelte'),
  },
  {
    id: 'zones',
    title: 'admin.zones.title',
    about: 'admin.zones.about',
    load: () => import('./pages/Zones.svelte'),
  },
  {
    id: 'quotas',
    title: 'admin.quotas.title',
    about: 'admin.quotas.about',
    load: () => import('./pages/Quotas.svelte'),
  },
  {
    id: 'usage',
    title: 'admin.usage.title',
    about: 'admin.usage.about',
    load: () => import('./pages/Usage.svelte'),
  },
  {
    id: 'reports',
    title: 'admin.reports.title',
    about: 'admin.reports.about',
    forModerators: true,
    load: () => import('./pages/Reports.svelte'),
  },
  {
    id: 'blocklist',
    title: 'admin.blocklist.title',
    about: 'admin.blocklist.about',
    load: () => import('./pages/BlocklistLimits.svelte'),
  },
  {
    id: 'lifetimes',
    title: 'admin.lifetimes.title',
    about: 'admin.lifetimes.about',
    load: () => import('./pages/Lifetimes.svelte'),
  },
  {
    id: 'texts',
    title: 'admin.texts.title',
    about: 'admin.texts.about',
    load: () => import('./pages/Texts.svelte'),
  },
  {
    id: 'archives',
    title: 'admin.archives.title',
    about: 'admin.archives.about',
    load: () => import('./pages/Archives.svelte'),
  },
  {
    id: 'anonymous-sites',
    title: 'admin.anonymous.title',
    about: 'admin.anonymous.about',
    load: () => import('./pages/AnonymousSites.svelte'),
  },
  {
    id: 'service-accounts',
    title: 'admin.service.title',
    about: 'admin.service.about',
    load: () => import('./pages/ServiceAccounts.svelte'),
  },
  {
    id: 'tokens',
    title: 'admin.token.title',
    about: 'admin.token.about',
    load: () => import('./pages/Tokens.svelte'),
  },
  {
    id: 'token-limits',
    title: 'admin.tokens.title',
    about: 'admin.tokens.about',
    load: () => import('./pages/TokenLimits.svelte'),
  },
  {
    id: 'tools',
    title: 'admin.tools.title',
    about: 'admin.tools.about',
    load: () => import('./pages/ToolSwitches.svelte'),
  },
  {
    id: 'legal',
    title: 'admin.legal.title',
    about: 'admin.legal.about',
    load: () => import('./pages/Legal.svelte'),
  },
  {
    id: 'audit',
    title: 'admin.audit.title',
    about: 'admin.audit.about',
    load: () => import('./pages/AuditLog.svelte'),
  },
  {
    id: 'season',
    title: 'admin.season.title',
    about: 'admin.season.about',
    load: () => import('./pages/Season.svelte'),
  },
];

/** The pages of an account with this role; none for a user. */
export function pagesFor(role: Role): readonly AdminPage[] {
  return role === 'admin'
    ? ADMIN_PAGES
    : ADMIN_PAGES.filter(({ forModerators }) => role === 'moderator' && forModerators === true);
}

export function adminPath(page: AdminPage): string {
  return `${ADMIN_PATH}/${page.id}`;
}
