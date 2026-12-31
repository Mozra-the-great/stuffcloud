import { t, type AdminKey } from '../i18n/pages/admin.ts';

/**
 * Who did something, as the audit log names it (ADR 0035): `user:7`, with `/session` or `/token:3` when the
 * credential is known and `/provider` when a login through the provider did it, and `site:4/edit-link` for whoever has the edit link of a text
 * (ADR 0069), `anonymous` for whoever makes a site without an account and `site:4/key` for whoever has its key (ADR 0083), in words. What this page does not know is shown as it is.
 */

const ACTOR = /^user:(\d+)(?:\/(session|provider)|\/token:(\d+))?$/;
const OF_SITE = /^site:(\d+)\/(edit-link|key)$/;

/** The actors that are nobody in particular. */
const NAMELESS: ReadonlyMap<string, AdminKey> = new Map([
  ['anonymous', 'admin.actor.anonymous'],
  ['bootstrap', 'admin.actor.bootstrap'],
]);

/** `name`: who the account is, when the page knows it; otherwise its number stands for it. */
export function actorText(actor: string, name?: string): string {
  const match = ACTOR.exec(actor);
  const ofSite = OF_SITE.exec(actor);
  if (ofSite !== null) {
    const [, site, how] = ofSite;
    return t(how === 'key' ? 'admin.actor.siteKey' : 'admin.actor.editLink', {
      site: String(site),
    });
  }
  if (match === null) {
    const nameless = NAMELESS.get(actor);
    return nameless === undefined ? actor : t(nameless);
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
