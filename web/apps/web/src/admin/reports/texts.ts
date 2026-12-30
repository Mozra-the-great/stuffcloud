import { i18n } from '../../i18n/index.ts';
import { t, type ReportsKey } from '../../i18n/pages/reports.ts';
import type { SiteState } from '../../account/usage/usage.ts';
import type { Handling, Reason, ReasonCount, ReportedSite } from '../reports.ts';

/** The words for what the pages of the reports show (#55). */

export const REASON_TEXTS: Readonly<Record<Reason, ReportsKey>> = {
  phishing: 'reports.reason.phishing',
  malware: 'reports.reason.malware',
  illegal: 'reports.reason.illegal',
  rights: 'reports.reason.rights',
  other: 'reports.reason.other',
};

export const STATE_TEXTS: Readonly<Record<SiteState, ReportsKey>> = {
  draft: 'reports.state.draft',
  published: 'reports.state.published',
  expired: 'reports.state.expired',
  unpublished: 'reports.state.unpublished',
};

export function reasonsText(reasons: readonly ReasonCount[]): string {
  return reasons
    .map(({ reason, count }) =>
      t('reports.reasonCount', { reason: t(REASON_TEXTS[reason]), count: i18n.number(count) }),
    )
    .join(', ');
}

export function whenText(time: Date | undefined): string {
  return time === undefined ? '' : i18n.date(time, { dateStyle: 'medium', timeStyle: 'short' });
}

/** Who gets the site. */
export function whoText({ visibility, hasPassword }: ReportedSite): string {
  const who = t(visibility === 'public' ? 'reports.public' : 'reports.internal');
  return hasPassword ? t('reports.withPassword', { who }) : who;
}

/** What came of a case; nothing while it waits. */
export function outcomeText(handling: Handling | undefined): string {
  return handling === undefined
    ? ''
    : t(handling.takenDown ? 'reports.takenDown' : 'reports.nothingDone');
}
