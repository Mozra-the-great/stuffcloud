<script lang="ts">
  import { t } from '../../i18n/pages/factor-needed.ts';
  import { DATA_PATH, PASSKEYS_PATH, withNext } from '../paths.ts';

  interface Props {
    /** Where the visitor wanted to go. */
    next: string;
  }

  /** What else somebody can do who has to set up a second factor: a passkey, or leaving for good. */
  let { next }: Props = $props();
</script>

<p><a href={withNext(PASSKEYS_PATH, next)}>{t('factor.orPasskey')}</a></p>
<p>{t('factor.orLeave')} <a href={DATA_PATH}>{t('factor.toDeletion')}</a></p>

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
