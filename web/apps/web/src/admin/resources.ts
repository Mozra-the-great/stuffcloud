import type { components } from '@stuffcloud/api-client';
import type { AdminKey } from '../i18n/pages/admin.ts';

/** The roles of an account, and its login name (#39). */

export type Role = components['schemas']['Role'];
export const ROLES = ['user', 'moderator', 'admin'] as const satisfies readonly Role[];

export const ROLE_TEXTS: Readonly<Record<Role, AdminKey>> = {
  user: 'admin.role.user',
  moderator: 'admin.role.moderator',
  admin: 'admin.role.admin',
};

/** Whether `to` may do less than `from`. */
export function isLower(from: Role, to: Role): boolean {
  return ROLES.indexOf(to) < ROLES.indexOf(from);
}

/** What the server takes as a login name (`Login` in crates/core); said here before anything is sent. */
export function isLogin(text: string): boolean {
  return /^[a-z0-9][a-z0-9._-]{1,30}[a-z0-9]$/.test(text);
}
