import {
  ACCOUNT_PATH,
  ADMIN_PATH,
  ANONYMOUS_PATH,
  DATA_PATH,
  EDIT_PATH,
  LINKS_PATH,
  LOGIN_PATH,
  PASSKEYS_PATH,
  PASSWORD_PATH,
  PROVIDER_PATH,
  REGISTER_PATH,
  RESET_PATH,
  SECOND_FACTOR_PATH,
  SESSIONS_PATH,
  TEXTS_PATH,
  TOKENS_PATH,
  UPLOAD_PATH,
  USAGE_PATH,
} from '../account/paths.ts';
import { IMPRINT_PATH, PRIVACY_PATH } from '../legal/paths.ts';
import type { RouteDefinition, RouteModule } from './router/router.svelte.ts';
import { toolPath, type ToolEntry } from './tools.ts';

export interface RouteTable {
  readonly routes: readonly RouteDefinition[];
  readonly notFound: RouteDefinition;
}

export const HOME_PATH = '/';
export const TOOLS_PATH = '/tools';

/** The frame of the admin area; it loads the page of the address itself (#39). */
const loadAdmin = (): Promise<RouteModule> => import('../admin/Admin.svelte');

/**
 * Every page is a dynamic import (its own chunk). Each tool gets its own route
 * (`/tools/<id>`), so a deep link loads the shell and that one tool only. A tool that `shows` says no to
 * (an admin switched it off, ADR 0038) has an unknown address.
 */
export function buildRoutes(
  tools: readonly ToolEntry[],
  shows: (id: string) => boolean = () => true,
): RouteTable {
  return {
    routes: [
      { id: 'home', path: HOME_PATH, load: () => import('./pages/Home.svelte') },
      { id: 'tools', path: TOOLS_PATH, load: () => import('./pages/Tools.svelte') },
      { id: 'privacy', path: PRIVACY_PATH, load: () => import('./pages/Privacy.svelte') },
      { id: 'imprint', path: IMPRINT_PATH, load: () => import('./pages/Imprint.svelte') },
      { id: 'login', path: LOGIN_PATH, load: () => import('../account/pages/Login.svelte') },
      {
        id: 'provider',
        path: PROVIDER_PATH,
        load: () => import('../account/provider/Return.svelte'),
      },
      { id: 'account', path: ACCOUNT_PATH, load: () => import('../account/pages/Account.svelte') },
      {
        id: 'password',
        path: PASSWORD_PATH,
        load: () => import('../account/pages/Password.svelte'),
      },
      {
        id: 'second-factor',
        path: SECOND_FACTOR_PATH,
        load: () => import('../account/second-factor/SecondFactor.svelte'),
      },
      {
        id: 'passkeys',
        path: PASSKEYS_PATH,
        load: () => import('../account/passkeys/Passkeys.svelte'),
      },
      {
        id: 'account-provider',
        path: LINKS_PATH,
        load: () => import('../account/provider/Links.svelte'),
      },
      {
        id: 'account-sessions',
        path: SESSIONS_PATH,
        load: () => import('../account/sessions/Sessions.svelte'),
      },
      {
        id: 'account-tokens',
        path: TOKENS_PATH,
        load: () => import('../account/tokens/Tokens.svelte'),
      },
      {
        id: 'account-data',
        path: DATA_PATH,
        load: () => import('../account/data/Data.svelte'),
      },
      {
        id: 'account-usage',
        path: USAGE_PATH,
        load: () => import('../account/usage/Usage.svelte'),
      },
      {
        id: 'account-upload',
        path: UPLOAD_PATH,
        load: () => import('../account/upload/Upload.svelte'),
      },
      {
        id: 'account-texts',
        path: TEXTS_PATH,
        load: () => import('../account/texts/Texts.svelte'),
      },
      { id: 'edit', path: EDIT_PATH, load: () => import('../account/texts/Edit.svelte') },
      {
        id: 'anonymous',
        path: ANONYMOUS_PATH,
        load: () => import('../account/anonymous/Anonymous.svelte'),
      },
      { id: 'admin', path: ADMIN_PATH, load: loadAdmin },
      { id: 'admin-page', path: `${ADMIN_PATH}/:page`, load: loadAdmin },
      {
        id: 'register',
        path: REGISTER_PATH,
        load: () => import('../account/pages/Register.svelte'),
      },
      {
        id: 'password-reset',
        path: RESET_PATH,
        load: () => import('../account/pages/PasswordReset.svelte'),
      },
      ...tools.map((tool): RouteDefinition => ({
        id: `tool:${tool.id}`,
        path: toolPath(tool.id),
        load: tool.load,
        available: () => shows(tool.id),
      })),
    ],
    notFound: {
      id: 'not-found',
      path: '*',
      load: () => import('./pages/NotFound.svelte'),
    },
  };
}
