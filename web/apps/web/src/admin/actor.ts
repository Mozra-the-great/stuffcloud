import { t } from '../i18n/pages/admin.ts';

/**
 * Who did something, as the audit log names it (ADR 0035): `user:7`, with `/session` or `/token:3` when the
 * credential is known and `/provider` when a login through the provider did it, and `site:4/edit-link` for whoever has the edit link of a text
 * (ADR 0069), in words. What this page does not know is shown as it is.
 */

const ACTOR = /^user:(\d+)(?:\/(session|provider)|\/token:(\d+))?$/;
const EDIT_LINK = /^site:(\d+)\/edit-link$/;

/** `name`: who the account is, when the page knows it; otherwise its number stands for it. */
export function actorText(actor: string, name?: string): string {
  const match = ACTOR.exec(actor);
  const site = EDIT_LINK.exec(actor)?.[1];
  if (site !== undefined) {
    return t('admin.actor.editLink', { site });
  }
  if (match === null) {
    return actor === 'bootstrap' ? t('admin.actor.bootstrap') : actor;
  }
  const [, id, by, token] = match;
  const who = name ?? t('admin.actor.account', { id: String(id) });
  if (token !== undefined) {
    return t('admin.actor.token', { who, token });
  }
  if (by === undefined) {
    return who;
  }
  return t(by === 'session' ? 'admin.actor.session' : 'admin.actor.provider', { who });
}
