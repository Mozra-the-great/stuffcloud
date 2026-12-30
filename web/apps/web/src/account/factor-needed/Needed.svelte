<script lang="ts">
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/factor-needed.ts';

  interface Props {
    /** The last factor is about to go: what follows then. */
    after?: boolean;
    /** Until when the account has time for a new one (ADR 0080); not when the server does not say. */
    until?: Date | undefined;
  }

  /** Why the server asks this account for a second factor (ADR 0077), and until when. */
  let { after = false, until }: Props = $props();

  function untilText(end: Date): string {
    if (end.getTime() <= Date.now()) {
      return t(after ? 'factor.overAfter' : 'factor.over');
    }
    const date = i18n.date(end, { dateStyle: 'long', timeStyle: 'short' });
    return t(after ? 'factor.untilAfter' : 'factor.until', { date });
  }
</script>

<p>{t(after ? 'factor.neededAfter' : 'factor.needed')}</p>
{#if until !== undefined}
  <p>{untilText(until)}</p>
{/if}

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }
</style>
