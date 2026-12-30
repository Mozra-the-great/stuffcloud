import { isRecord } from '../account/answers.ts';
import { i18n } from '../i18n/index.ts';
import { t } from '../i18n/pages/admin.ts';

/** Published sites whose owners may not host them any more after a change (#525): they stay online for some days. */
export interface SitesLosing {
  readonly sites: number;
  readonly accounts: number;
  /** When the first of them goes offline, and when the last. */
  readonly first: Date;
  readonly last: Date;
}

/** What a change of a zone or of a role means for the published sites. */
export interface HostingMoves {
  readonly losing: SitesLosing | undefined;
  /** Those whose owners may host them again. */
  readonly returning: { readonly sites: number; readonly accounts: number } | undefined;
}

function numbersOf(
  value: unknown,
): { readonly sites: number; readonly accounts: number } | undefined {
  if (!isRecord(value)) {
    return undefined;
  }
  const { sites, accounts } = value;
  return typeof sites === 'number' && typeof accounts === 'number'
    ? { sites, accounts }
    : undefined;
}

function dateOf(value: unknown): Date | undefined {
  const date = new Date(typeof value === 'string' ? value : Number.NaN);
  return Number.isNaN(date.getTime()) ? undefined : date;
}

/** Reads them from the answer to a write; what is missing or not understood is nothing to say. */
export function hostingMovesOf(data: Readonly<Record<string, unknown>>): HostingMoves {
  const lost = data['hosting_lost'];
  const numbers = numbersOf(lost);
  const first = isRecord(lost) ? dateOf(lost['first_until']) : undefined;
  const last = isRecord(lost) ? dateOf(lost['last_until']) : undefined;
  return {
    losing:
      numbers === undefined || first === undefined || last === undefined
        ? undefined
        : { ...numbers, first, last },
    returning: numbersOf(data['hosting_returned']),
  };
}

/** The same in sentences; empty when there is nothing to say. */
export function hostingMovesText({ losing, returning }: HostingMoves): readonly string[] {
  const time = (at: Date): string => i18n.date(at, { dateStyle: 'medium', timeStyle: 'short' });
  const accounts = (count: number): string => t('admin.hosting.accounts', { count });
  const lines: string[] = [];
  if (losing !== undefined) {
    const { sites: count, first, last } = losing;
    lines.push(t('admin.hosting.lost', { count, accounts: accounts(losing.accounts) }));
    lines.push(
      time(first) === time(last)
        ? t('admin.hosting.until', { first: time(first) })
        : t('admin.hosting.between', { first: time(first), last: time(last) }),
    );
  }
  if (returning !== undefined) {
    const { sites: count } = returning;
    lines.push(t('admin.hosting.returned', { count, accounts: accounts(returning.accounts) }));
  }
  return lines;
}
