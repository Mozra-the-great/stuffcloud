<script lang="ts">
  import { t } from '../../i18n/pages/factor-needed.ts';
</script>

<!-- What an account reads whose time for a second factor is over (ADR 0080). The heading is of the page. -->
<p>{t('factor.lockedWhat')}</p>
<p>{t('factor.lockedStays')}</p>

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }
</style>
