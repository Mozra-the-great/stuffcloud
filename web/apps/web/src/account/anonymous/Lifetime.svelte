<script lang="ts">
  import { Select } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/anonymous.ts';
  import type { AnonymousHosting, Lifetime } from './key.ts';
  import { LIFETIME_TEXTS } from './texts.ts';

  /** How long a site is there. */
  interface Props {
    hosting: AnonymousHosting;
    value: Lifetime;
    disabled?: boolean;
  }

  let { hosting, value = $bindable(), disabled = false }: Props = $props();
</script>

<Select
  label={t('anon.lifetime')}
  hint={t('anon.lifetimeHint', { count: hosting.maxDays })}
  options={hosting.lifetimes.map((one) => ({ value: one, label: t(LIFETIME_TEXTS[one]) }))}
  {disabled}
  bind:value
/>
