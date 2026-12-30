<script lang="ts">
  import { t } from '../../i18n/pages/factor-needed.ts';

  interface Props {
    /** The page gives it the focus. */
    heading: HTMLElement | undefined;
  }

  /** What an account reads whose time for a second factor is over (ADR 0080). */
  let { heading = $bindable() }: Props = $props();
</script>

<h2 tabindex="-1" bind:this={heading}>{t('factor.lockedTitle')}</h2>
<p>{t('factor.lockedWhat')}</p>
<p>{t('factor.lockedStays')}</p>

<style>
  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }
</style>
