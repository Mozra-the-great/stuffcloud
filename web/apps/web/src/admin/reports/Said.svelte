<script lang="ts">
  import type { Appeal } from '../reports.ts';
  import { t } from '../../i18n/pages/reports.ts';
  import { whenText } from './texts.ts';

  /** What the owner of a site says against its block (#55, ADR 0084): the words of a stranger, shown as text. */
  interface Props {
    appeal: Appeal;
  }

  let { appeal }: Props = $props();
</script>

<h3>{t('reports.appeal')}</h3>
<p>{t('reports.appealAt', { date: whenText(appeal.at) })}</p>
<blockquote dir="auto">{appeal.text}</blockquote>

<style>
  h3,
  p,
  blockquote {
    margin: 0;
  }

  h3 {
    font-size: var(--k-text-lg);
    font-weight: 500;
  }

  blockquote {
    max-width: var(--k-prose-measure);
    padding-inline-start: var(--k-space-4);
    border-inline-start: var(--k-border-w) solid var(--k-border);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
