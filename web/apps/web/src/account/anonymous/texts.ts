import { i18n } from '../../i18n/index.ts';
import { t, type AnonymousKey } from '../../i18n/pages/anonymous.ts';
import type { Text } from '../desk/desk.svelte.ts';
import { failureText } from '../failure.ts';
import type { KeySite, Lifetime, Refusal } from './key.ts';

/** What the page says about a site without an account (#54). */

export const LIFETIME_TEXTS: Readonly<Record<Lifetime, AnonymousKey>> = {
  '1h': 'anon.hour',
  '1d': 'anon.day',
  '7d': 'anon.week',
  '30d': 'anon.month',
};

export function stateText({ blocked, state, ends }: KeySite): string {
  if (blocked) {
    return t('anon.state.blocked');
  }
  if (state === 'draft') {
    return t('anon.state.draft');
  }
  const time =
    ends === undefined ? '' : i18n.date(ends, { dateStyle: 'medium', timeStyle: 'short' });
  switch (state) {
    case 'published':
      return t('anon.state.published', { time });
    case 'unpublished':
      return t('anon.state.unpublished', { time });
    case 'expired':
      return t('anon.state.expired', { time });
  }
}

/** Why something was not done. What a file, a field or a limit has to say is said where it is known. */
export function refusalText(refusal: Refusal, maxDays: number): Text {
  switch (refusal.kind) {
    case 'dead':
      return () => t('anon.dead');
    case 'forbidden':
      return () => t('anon.forbidden');
    case 'hosting-off':
      return () => t('anon.hostingOff');
    case 'limit':
      return () => t('anon.full');
    case 'fields':
      return () => t('anon.tooLong', { count: maxDays });
    case 'gone':
    case 'changed':
    case 'conflict':
      return () => t('anon.changed');
    case 'step-up-needed':
      return () => failureText({ kind: 'refused' });
    case 'wait':
    case 'locked':
    case 'app-unavailable':
    case 'unreachable':
    case 'refused':
      return () => failureText(refusal);
  }
}
