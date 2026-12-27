<script lang="ts">
  import { t } from '../../i18n/pages/factor-needed.ts';

  interface Props {
    /** The last factor is about to go: what follows then. */
    after?: boolean;
  }

  /** Why the server asks this account for a second factor (ADR 0077). */
  let { after = false }: Props = $props();
</script>

<p>{t(after ? 'factor.neededAfter' : 'factor.needed')}</p>

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }
</style>
