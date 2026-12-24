<script lang="ts">
  import { Table } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/zones.ts';
  import { waysOut, whyText, type Stranded } from '../zones.ts';

  /** The sites that a refused change would strand, and what the admin can do about them. */
  interface Props {
    domain: string;
    stranded: Stranded;
  }

  let { domain, stranded }: Props = $props();

  const more = $derived(stranded.total - stranded.sites.length);
</script>

<p>{t('zones.blockedWhat', { domain, count: stranded.total })}</p>
<Table
  stack
  caption={t('zones.blockedTable')}
  columns={[
    { key: 'address', label: t('zones.site'), rowHeader: true },
    { key: 'visibility', label: t('zones.visibility') },
    { key: 'why', label: t('zones.why') },
  ]}
  rows={stranded.sites.map((site) => ({
    address: site.address,
    visibility: t(site.visibility === 'public' ? 'zones.publicSite' : 'zones.internal'),
    why: whyText(site),
  }))}
/>
{#if more > 0}
  <p>{t('zones.blockedMore', { count: more })}</p>
{/if}
<h3>{t('zones.whatToDo')}</h3>
{#each waysOut(stranded.sites) as way (way)}
  <p>{way}</p>
{/each}

<style>
  h3 {
    margin: 0;
    font-size: var(--k-text-lg);
    font-weight: 500;
  }
</style>
