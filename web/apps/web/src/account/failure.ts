import { t } from '../i18n/pages/account.ts';
import type { Failure } from './session.ts';
import { waitOf } from './wait.ts';

function waitText(seconds: number | undefined): string {
  if (seconds === undefined) {
    return t('login.wait');
  }
  const { unit, count } = waitOf(seconds);
  switch (unit) {
    case 'seconds':
      return t('login.wait.seconds', { count });
    case 'minutes':
      return t('login.wait.minutes', { count });
    case 'hours':
      return t('login.wait.hours', { count });
  }
}

/** What the page says about a request that failed; the reason `unreachable` is often worth a text of its own. */
export function failureText(failure: Failure): string {
  switch (failure.kind) {
    case 'wait':
      return waitText(failure.seconds);
    case 'locked':
      return t('login.locked');
    case 'app-unavailable':
      return t('login.appUnavailable');
    case 'unreachable':
      return t('login.unreachable');
    case 'refused':
      return t('login.refused');
  }
}
